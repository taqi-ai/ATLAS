// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Command line over the engine. Also the optional connector interface.

use anyhow::{bail, Context, Result};
use atlas_core::settings::AppPaths;
use atlas_core::util::{human_size, Cancel};
use atlas_core::{cleanup, connectors, db, dupes, events, insights, journal, ops, organize, plan, scan, winfs};
use std::path::Path;

const HELP: &str = "atlas-cli <command>
ATLAS by KRNELL. Free software under GPL-3.0; see NOTICE.md.

Read only
  drives                                  list drives
  scan <folder> [--json]                  what takes the space
  duplicates <folder> [--min-mb N]        byte-identical files
  organise <preset> <source> <dest> [--keep-both]
                                          preview a plan, print it as JSON
  events <events.json> <dest> <source>..  preview event grouping as JSON
  cleanup                                 what cleanup rules would offer
  history                                 past changes
  presets                                 list organisation presets

Changes files
  apply <plan.json> [--remove-originals]  run a previewed plan
  undo <batch>                            reverse a batch
  recover                                 settle changes interrupted by a crash
  dedupe <removals.json>                  recycle verified duplicate copies

Connectors
  manifest export <file.json>             write the media library manifest
  manifest import <file.json>             read collection labels
";

fn main() {
    if let Err(e) = run() {
        eprintln!("{}", ops::plain_error(&e));
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
    };
    let arg = |i: usize| -> Result<&String> { args.get(i).context("Missing argument. Run with no arguments for help") };
    let Some(command) = args.first() else {
        print!("{HELP}");
        return Ok(());
    };
    let cancel = Cancel::new();
    let opts = scan::Options::default();
    // Held until the command ends, so the app cannot change files meanwhile.
    let _lock = match command.as_str() {
        "apply" | "undo" | "recover" | "dedupe" => Some(AppPaths::discover()?.lock_changes()?),
        _ => None,
    };
    match command.as_str() {
        "drives" => {
            for d in winfs::list_drives() {
                println!(
                    "{}  {:<9} {:<20} {:>9} used of {:>9}",
                    d.letter,
                    d.kind,
                    d.label,
                    human_size(d.total - d.free),
                    human_size(d.total)
                );
            }
        }
        "scan" => {
            let tree = scan::scan(arg(1)?, &opts, &cancel, |_| {})?;
            let c = &tree.meta.coverage;
            let (kinds, categories) = tree.breakdown(0);
            if flag("--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "meta": tree.meta, "files": tree.nodes[0].files,
                        "bytesOnDisk": tree.nodes[0].allocated,
                        "kinds": kinds, "categories": categories,
                    }))?
                );
                return Ok(());
            }
            println!(
                "{} files, {} folders, {} on disk, {:.1} s",
                tree.nodes[0].files,
                tree.nodes[0].dirs,
                human_size(tree.nodes[0].allocated),
                tree.meta.duration_ms as f64 / 1000.0
            );
            println!(
                "Not listed: {} denied, {} errors. Links not followed: {}. Hard link copies: {}. Cloud only: {}.",
                c.denied, c.other_errors, c.links_not_followed, c.hard_link_duplicates, c.cloud_only_files
            );
            if let Some(used) = c.volume_used {
                println!(
                    "Volume reports {} used. The scan accounts for {:.1}%.",
                    human_size(used),
                    tree.nodes[0].allocated as f64 / used.max(1) as f64 * 100.0
                );
            }
            println!("\nBy category");
            for s in categories {
                println!("  {:>10}  {}", human_size(s.bytes), s.label);
            }
            println!("\nLargest folders");
            for r in insights::largest_folders(&tree, 0, 15) {
                println!("  {:>10}  {}", human_size(r.size), r.path);
            }
        }
        "duplicates" => {
            let min: u64 = value("--min-mb").map(|v| v.parse()).transpose()?.unwrap_or(1);
            let paths = AppPaths::discover()?;
            let conn = db::open(&paths.database())?;
            let guard = paths.guard(&paths.load_settings());
            let tree = scan::scan(arg(1)?, &opts, &cancel, |_| {})?;
            let report = dupes::find(&conn, &tree, 0, min << 20, &guard, &cancel, |_| {})?;
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        "presets" => {
            for p in organize::presets() {
                println!("{:<12} {}", p.id, p.description);
            }
        }
        "organise" => {
            let paths = AppPaths::discover()?;
            let guard = paths.guard(&paths.load_settings());
            let id = arg(1)?;
            let template = organize::presets()
                .into_iter()
                .find(|p| &p.id == id)
                .context("Unknown preset")?;
            let req = organize::Request {
                sources: vec![arg(2)?.clone()],
                destination: arg(3)?.clone(),
                template,
                ..Default::default()
            };
            let mut plan = organize::build_plan(&req, &guard, &opts, &cancel, |_| {})?;
            if flag("--keep-both") {
                plan.keep_both(&guard);
            }
            println!("{}", serde_json::to_string_pretty(&plan)?);
        }
        "events" => {
            let paths = AppPaths::discover()?;
            let guard = paths.guard(&paths.load_settings());
            let spec: Vec<events::Event> = serde_json::from_slice(&std::fs::read(arg(1)?)?)?;
            if args.len() < 4 {
                bail!("Give at least one source folder");
            }
            let req = events::Request {
                events: spec,
                destination: arg(2)?.clone(),
                sources: args[3..].to_vec(),
                untouched: vec![],
            };
            let preview = events::build_plan(&req, &guard, &opts, &cancel, |_| {})?;
            println!("{}", serde_json::to_string_pretty(&preview)?);
        }
        "apply" => {
            let paths = AppPaths::discover()?;
            let guard = paths.guard(&paths.load_settings());
            let mut conn = db::open(&paths.database())?;
            let text = std::fs::read_to_string(Path::new(arg(1)?))?;
            let value: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
            // Accept either a plan or an events preview that contains one.
            let value = value.get("plan").cloned().unwrap_or(value);
            let plan: plan::Plan = serde_json::from_value(value)?;
            let options = ops::ExecOptions {
                remove_sources_across_drives: flag("--remove-originals"),
            };
            let out = ops::execute(&mut conn, &guard, &plan, options, &cancel, |_| {})?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        "undo" => {
            let paths = AppPaths::discover()?;
            let guard = paths.guard(&paths.load_settings());
            let mut conn = db::open(&paths.database())?;
            let out = ops::undo(&mut conn, &guard, arg(1)?.parse()?, &cancel, |_| {})?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        "recover" => {
            let mut conn = db::open(&AppPaths::discover()?.database())?;
            println!("{}", serde_json::to_string_pretty(&ops::recover(&mut conn)?)?);
        }
        "dedupe" => {
            let paths = AppPaths::discover()?;
            let guard = paths.guard(&paths.load_settings());
            let mut conn = db::open(&paths.database())?;
            let text = std::fs::read_to_string(Path::new(arg(1)?))?;
            let removals: Vec<dupes::Removal> =
                serde_json::from_str(text.trim_start_matches('\u{feff}'))?;
            let out = dupes::remove(&mut conn, &removals, &guard, &cancel, |_| {})?;
            println!("{}", serde_json::to_string_pretty(&out)?);
        }
        "history" => {
            let conn = db::open(&AppPaths::discover()?.database())?;
            for b in journal::batches(&conn, 50)? {
                println!(
                    "{:>4}  {:<12} {:<40} {} done, {} failed",
                    b.id, b.status, b.title, b.done, b.failed
                );
            }
        }
        "cleanup" => {
            let paths = AppPaths::discover()?;
            let guard = paths.guard(&paths.load_settings());
            for f in cleanup::scan(&cleanup::Locations::from_system(), &guard, &cancel)? {
                println!(
                    "{:>10}  {:>7} files  {:?}  {}",
                    human_size(f.bytes),
                    f.count,
                    f.safety,
                    f.title
                );
            }
        }
        "manifest" => {
            let mut conn = db::open(&AppPaths::discover()?.database())?;
            let file = Path::new(arg(2)?);
            match arg(1)?.as_str() {
                "export" => println!("{} assets written", connectors::export(&conn, file)?),
                "import" => println!("{} items labelled", connectors::import(&mut conn, file)?),
                other => bail!("Unknown manifest command {other}"),
            }
        }
        other => bail!("Unknown command {other}. Run with no arguments for help"),
    }
    Ok(())
}
