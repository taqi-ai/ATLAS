// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Commands that preview, change, undo and browse. File changes go through the
//! engine's journalled operations only.

use crate::state::{blocking, lock, share, task, App, Inner};
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use atlas_core::classify::Kind;
use atlas_core::plan::{Bucket, Plan};
use atlas_core::settings::Settings;
use atlas_core::tree::{Meta, Tree};
use atlas_core::util::{extension_of, long_path, path_key, Cancel};
use atlas_core::{
    cleanup, connectors, dupes, events, journal, media, ops, organize, similar, winfs,
};
use std::path::Path;
use tauri::{AppHandle, State};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Saved {
    meta: Meta,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    version: &'static str,
    settings: Settings,
    drives: Vec<winfs::Drive>,
    scans: Vec<Saved>,
    portable: bool,
    data_folder: String,
    recovery: ops::Recovery,
    memory_total: u64,
}

fn saved_scans(inner: &Inner) -> Vec<Saved> {
    let mut out: Vec<Saved> = std::fs::read_dir(inner.paths.scans())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "atlastree"))
        .filter_map(|e| Tree::peek(&e.path()).ok())
        .map(|meta| Saved { meta })
        .collect();
    out.sort_by_key(|s| std::cmp::Reverse(s.meta.scanned_at));
    out
}

#[tauri::command]
pub async fn bootstrap(state: State<'_, App>) -> Result<Bootstrap, String> {
    let app = state.inner().clone();
    blocking(move || {
        let inner = &app.0;
        Ok(Bootstrap {
            version: env!("CARGO_PKG_VERSION"),
            settings: inner.settings(),
            drives: winfs::list_drives(),
            scans: saved_scans(inner),
            portable: inner.paths.portable,
            data_folder: inner.paths.root.to_string_lossy().into_owned(),
            recovery: inner.recovery.clone(),
            memory_total: winfs::memory_status().0,
        })
    })
    .await
}

#[tauri::command]
pub async fn drives(state: State<'_, App>) -> Result<(Vec<winfs::Drive>, Vec<Saved>), String> {
    let app = state.inner().clone();
    blocking(move || Ok((winfs::list_drives(), saved_scans(&app.0)))).await
}

#[tauri::command]
pub async fn save_settings(state: State<'_, App>, settings: Settings) -> Result<Settings, String> {
    let app = state.inner().clone();
    blocking(move || {
        for t in &settings.templates {
            organize::validate_template(t)?;
        }
        for p in settings.protected.iter().chain(&settings.unlocked) {
            if !Path::new(p).is_absolute() {
                bail!("{p} is not a full path");
            }
        }
        for w in &settings.watched {
            if !Path::new(&w.folder).is_absolute() || !Path::new(&w.destination).is_absolute() {
                bail!("A watched folder needs a folder and a destination");
            }
        }
        // Hold the lock while writing so two saves cannot interleave.
        let mut current = lock(&app.0.settings);
        app.0.paths.save_settings(&settings)?;
        *current = settings.clone();
        Ok(settings)
    })
    .await
}

#[tauri::command]
pub fn cancel(state: State<'_, App>, task_id: u64) {
    if let Some(c) = lock(&state.0.tasks).get(&task_id) {
        c.cancel();
    }
}

fn explorer(argument: String) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let root = atlas_core::util::env_dir("SystemRoot").ok_or_else(|| anyhow!("Windows folder unknown"))?;
    std::process::Command::new(root.join("explorer.exe"))
        .raw_arg(argument)
        .spawn()?;
    Ok(())
}

fn existing(path: &str) -> Result<()> {
    if path.contains('"') || !Path::new(path).is_absolute() || !long_path(Path::new(path)).exists() {
        bail!("That file or folder is no longer there");
    }
    Ok(())
}

/// Show a file in File Explorer.
#[tauri::command]
pub fn reveal(path: String) -> Result<(), String> {
    existing(&path)
        .and_then(|()| explorer(format!("/select,\"{path}\"")))
        .map_err(|e| e.to_string())
}

/// Open pictures, media and plain documents. Programs and scripts are never
/// started from here.
#[tauri::command]
pub fn open_file(path: String) -> Result<(), String> {
    let run = || {
        existing(&path)?;
        let ext = extension_of(&path);
        let safe = matches!(Kind::of_extension(&ext), Kind::Image | Kind::Video | Kind::Audio)
            && ext != "svg"
            || matches!(ext.as_str(), "pdf" | "txt" | "md" | "csv");
        if !safe || !long_path(Path::new(&path)).is_file() {
            bail!("Use Show in folder to open this kind of file");
        }
        explorer(format!("\"{path}\""))
    };
    run().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_windows(target: String) -> Result<(), String> {
    // A fixed list: nothing from the interface is passed to Explorer.
    let argument = match target.as_str() {
        "recycleBin" => "shell:RecycleBinFolder".to_string(),
        "storageSettings" => "ms-settings:storagesense".to_string(),
        "apps" => "ms-settings:appsfeatures".to_string(),
        "source" => env!("CARGO_PKG_REPOSITORY").to_string(),
        "notices" => notices().map_err(|e| e.to_string())?,
        _ => return Err("Unknown Windows page".into()),
    };
    explorer(argument).map_err(|e| e.to_string())
}

/// Select the credit terms among the licence files beside the program.
fn notices() -> Result<String> {
    let file = std::env::current_exe()?.with_file_name("NOTICE.md");
    if !file.is_file() {
        bail!("The licence files are in the project's source code");
    }
    Ok(format!("/select,\"{}\"", file.display()))
}

#[tauri::command]
pub async fn duplicates(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    root: String,
    node: u32,
) -> Result<dupes::Report, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let shared = inner.tree(&root)?;
        let loaded = shared.read().unwrap_or_else(|e| e.into_inner());
        let under = if loaded.tree.node(node).is_some() {
            node
        } else {
            0
        };
        dupes::find(
            &inner.conn()?,
            &loaded.tree,
            under,
            inner.settings().duplicate_min_bytes,
            &inner.guard(),
            cancel,
            |p| report.send(p.stage.clone(), p.current.clone(), share(p.done, p.total)),
        )
    })
    .await
}

/// Only one change runs at a time.
fn changing(inner: &Inner) -> Result<std::fs::File> {
    inner.paths.lock_changes()
}

/// Keep the library and indexes in step with what a batch did.
fn after_change(inner: &Inner, outcome: &ops::Outcome, undone: bool) -> Result<()> {
    let mut conn = inner.conn()?;
    let moves: Vec<(String, String)> = journal::entries(&conn, outcome.batch)?
        .into_iter()
        .filter(|e| e.action == "move" && e.state == if undone { "undone" } else { "done" })
        .map(|e| {
            if undone {
                (e.dst, e.src)
            } else {
                (e.src, e.dst)
            }
        })
        .collect();
    media::relocate(&mut conn, &moves)?;
    inner.files_changed(&outcome.touched);
    Ok(())
}

#[tauri::command]
pub async fn remove_duplicates(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    removals: Vec<dupes::Removal>,
) -> Result<ops::Outcome, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let _only = changing(inner)?;
        report.send("Checking every copy again", "", None);
        let out = dupes::remove(&mut inner.conn()?, &removals, &inner.guard(), cancel, |p| {
            report.send("Moving to the Recycle Bin", p.current.clone(), share(p.done, p.total));
        })?;
        after_change(inner, &out, false)?;
        Ok(out)
    })
    .await
}

#[tauri::command]
pub fn presets() -> Vec<organize::Template> {
    organize::presets()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Planned {
    plan_id: u64,
    plan: Plan,
    undecided: Vec<events::Unmatched>,
    undecided_total: u64,
    unrelated: u64,
}

#[tauri::command]
pub async fn organise_preview(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    request: organize::Request,
) -> Result<Planned, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let plan = organize::build_plan(
            &request,
            &inner.guard(),
            &inner.scan_options(),
            cancel,
            |current| report.send("Reading files", current, None),
        )?;
        Ok(Planned {
            plan_id: inner.keep_plan(plan.clone()),
            plan,
            undecided: vec![],
            undecided_total: 0,
            unrelated: 0,
        })
    })
    .await
}

#[tauri::command]
pub async fn events_preview(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    request: events::Request,
) -> Result<Planned, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let preview = events::build_plan(
            &request,
            &inner.guard(),
            &inner.scan_options(),
            cancel,
            |current| report.send("Reading photos and videos", current, None),
        )?;
        // The event definitions are the user's approved preferences.
        events::save(&inner.conn()?, &request.events)?;
        Ok(Planned {
            plan_id: inner.keep_plan(preview.plan.clone()),
            plan: preview.plan,
            undecided: preview.undecided,
            undecided_total: preview.undecided_total,
            unrelated: preview.unrelated,
        })
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    id: u32,
    dest: String,
    /// Heading in the preview, which for events names the collection.
    group: String,
}

/// The user corrected where some files should go.
#[tauri::command]
pub async fn plan_edit(
    state: State<'_, App>,
    plan_id: u64,
    edits: Vec<Edit>,
    selected: Vec<u32>,
) -> Result<Plan, String> {
    let app = state.inner().clone();
    blocking(move || {
        let guard = app.0.guard();
        let mut plans = lock(&app.0.plans);
        let plan = plans
            .get_mut(&plan_id)
            .ok_or_else(|| anyhow!("This preview has expired. Make it again"))?;
        let mut keep: std::collections::HashSet<u32> = selected.into_iter().collect();
        let by_id: std::collections::HashMap<u32, Edit> =
            edits.into_iter().map(|e| (e.id, e)).collect();
        for item in plan.items.iter_mut() {
            if let Some(e) = by_id.get(&item.id) {
                if !Path::new(&e.dest).is_absolute() {
                    bail!("{} is not a full path", e.dest);
                }
                item.dest = e.dest.clone();
                item.group = e.group.clone();
                // A person chose this destination, so it is no longer a guess.
                item.confidence = 1.0;
                item.reason = "You chose this destination".into();
                keep.insert(item.id);
            }
        }
        plan.validate(&guard);
        for item in plan.items.iter_mut() {
            item.selected =
                keep.contains(&item.id) && matches!(item.bucket, Bucket::Ready | Bucket::Review);
        }
        Ok(plan.clone())
    })
    .await
}

#[tauri::command]
pub async fn plan_keep_both(state: State<'_, App>, plan_id: u64) -> Result<Plan, String> {
    let app = state.inner().clone();
    blocking(move || {
        let guard = app.0.guard();
        let mut plans = lock(&app.0.plans);
        let plan = plans
            .get_mut(&plan_id)
            .ok_or_else(|| anyhow!("This preview has expired. Make it again"))?;
        plan.keep_both(&guard);
        Ok(plan.clone())
    })
    .await
}

fn selected_plan(inner: &Inner, plan_id: u64, selected: &[u32]) -> Result<Plan> {
    let mut plan = lock(&inner.plans)
        .get(&plan_id)
        .cloned()
        .ok_or_else(|| anyhow!("This preview has expired. Make it again"))?;
    let keep: std::collections::HashSet<u32> = selected.iter().copied().collect();
    for item in plan.items.iter_mut() {
        item.selected =
            keep.contains(&item.id) && matches!(item.bucket, Bucket::Ready | Bucket::Review);
    }
    Ok(plan)
}

/// `Saira Wedding / Mehndi` into its two parts.
fn collection(group: &str) -> (&str, &str) {
    group.split_once(" / ").unwrap_or((group, ""))
}

#[tauri::command]
pub async fn execute_plan(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    plan_id: u64,
    selected: Vec<u32>,
    options: ops::ExecOptions,
) -> Result<ops::Outcome, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let _only = changing(inner)?;
        let plan = selected_plan(inner, plan_id, &selected)?;
        let out = ops::execute(
            &mut inner.conn()?,
            &inner.guard(),
            &plan,
            options,
            cancel,
            |p| report.send("Moving files", p.current.clone(), share(p.done, p.total)),
        )?;
        // A used preview cannot be run twice.
        lock(&inner.plans).remove(&plan_id);
        after_change(inner, &out, false)?;
        if plan.kind == "events" {
            report.send("Adding to your library", "", None);
            let mut conn = inner.conn()?;
            media::index_folder(
                &mut conn,
                &plan.destination,
                &inner.scan_options(),
                &Cancel::new(),
                |_| {},
            )?;
            for item in plan.items.iter().filter(|i| i.selected) {
                if Path::new(&item.dest).exists() {
                    let (e, s) = collection(&item.group);
                    media::assign(&mut conn, std::slice::from_ref(&item.dest), e, s)?;
                }
            }
        }
        Ok(out)
    })
    .await
}

/// Show the event collections in the library without moving any file.
#[tauri::command]
pub async fn collect_plan(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    plan_id: u64,
    selected: Vec<u32>,
) -> Result<u64, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let plan = lock(&inner.plans)
            .get(&plan_id)
            .cloned()
            .ok_or_else(|| anyhow!("This preview has expired. Make it again"))?;
        let chosen: std::collections::HashSet<u32> = selected.into_iter().collect();
        let items: Vec<_> = plan
            .items
            .iter()
            .filter(|i| chosen.contains(&i.id))
            .collect();
        let mut folders: Vec<String> = items
            .iter()
            .filter_map(|i| Path::new(&i.source).parent())
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        folders.sort_by_key(|f| path_key(f));
        let mut tops: Vec<String> = Vec::new();
        for f in folders {
            if !tops.iter().any(|t| atlas_core::util::is_within(&f, t)) {
                tops.push(f);
            }
        }
        let mut conn = inner.conn()?;
        for f in tops {
            media::index_folder(&mut conn, &f, &inner.scan_options(), cancel, |p| {
                report.send("Adding to your library", p.current.clone(), None)
            })?;
        }
        let mut count = 0;
        for i in items {
            let (e, s) = collection(&i.group);
            media::assign(&mut conn, std::slice::from_ref(&i.source), e, s)?;
            count += 1;
        }
        Ok(count)
    })
    .await
}

#[tauri::command]
pub async fn batches(state: State<'_, App>) -> Result<Vec<journal::Batch>, String> {
    let app = state.inner().clone();
    blocking(move || Ok(journal::batches(&app.0.conn()?, 200)?)).await
}

#[tauri::command]
pub async fn batch_entries(
    state: State<'_, App>,
    batch: i64,
) -> Result<Vec<journal::Entry>, String> {
    let app = state.inner().clone();
    blocking(move || {
        let mut v = journal::entries(&app.0.conn()?, batch)?;
        v.truncate(5000);
        Ok(v)
    })
    .await
}

#[tauri::command]
pub async fn undo(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    batch: i64,
) -> Result<ops::Outcome, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let _only = changing(inner)?;
        let out = ops::undo(&mut inner.conn()?, &inner.guard(), batch, cancel, |p| {
            report.send("Putting files back", p.current.clone(), share(p.done, p.total))
        })?;
        after_change(inner, &out, true)?;
        Ok(out)
    })
    .await
}

#[tauri::command]
pub async fn cleanup_scan(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
) -> Result<Vec<cleanup::Finding>, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        report.send("Looking for files that can be removed", "", None);
        let found = cleanup::scan(&cleanup::Locations::from_system(), &inner.guard(), cancel)?;
        *lock(&inner.findings) = found.clone();
        // The interface shows a sample; totals cover everything.
        Ok(found
            .into_iter()
            .map(|mut f| {
                f.items.truncate(1000);
                f
            })
            .collect())
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    rule: String,
    /// Every file the rule found. Only allowed for safe rules.
    all: bool,
    paths: Vec<String>,
}

#[tauri::command]
pub async fn cleanup_run(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    choices: Vec<Choice>,
) -> Result<ops::Outcome, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let _only = changing(inner)?;
        let found = lock(&inner.findings).clone();
        let mut selections = Vec::new();
        for c in choices {
            let paths = if c.all {
                let f = found
                    .iter()
                    .find(|f| f.rule == c.rule)
                    .ok_or_else(|| anyhow!("Look for files again first"))?;
                if f.safety != cleanup::Safety::Safe {
                    bail!("\"{}\" needs each file to be ticked", f.title);
                }
                f.items.iter().map(|i| i.path.clone()).collect()
            } else {
                c.paths
            };
            if !paths.is_empty() {
                selections.push(cleanup::Selection { rule: c.rule, paths });
            }
        }
        let settings = inner.settings();
        let out = cleanup::execute(
            &mut inner.conn()?,
            &cleanup::Locations::from_system(),
            &inner.guard(),
            &selections,
            settings.clean_permanently,
            cancel,
            |p| report.send("Cleaning", p.current.clone(), share(p.done, p.total)),
        )?;
        inner.files_changed(&out.touched);
        Ok(out)
    })
    .await
}

#[tauri::command]
pub async fn remove_empty_folders(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    paths: Vec<String>,
) -> Result<ops::Outcome, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, _| {
        let _only = changing(inner)?;
        let out = ops::recycle_empty_folders(&mut inner.conn()?, &inner.guard(), &paths, cancel)?;
        inner.files_changed(&out.touched);
        Ok(out)
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Indexed {
    found: u64,
    new_or_changed: u64,
    removed: u64,
}

#[tauri::command]
pub async fn library_index(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    folder: String,
) -> Result<Indexed, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let mut conn = inner.conn()?;
        let r = media::index_folder(&mut conn, &folder, &inner.scan_options(), cancel, |p| {
            report.send(
                if p.total > 0 {
                    format!("{} of {} read", p.done, p.total)
                } else {
                    "Finding photos and videos".into()
                },
                p.current.clone(),
                share(p.done, p.total),
            )
        })?;
        Ok(Indexed {
            found: r.found,
            new_or_changed: r.new_or_changed,
            removed: r.removed,
        })
    })
    .await
}

#[tauri::command]
pub async fn library_query(
    state: State<'_, App>,
    query: media::Query,
) -> Result<media::Page, String> {
    let app = state.inner().clone();
    blocking(move || media::query(&app.0.conn()?, &query)).await
}

#[tauri::command]
pub async fn library_overview(state: State<'_, App>) -> Result<media::Overview, String> {
    let app = state.inner().clone();
    blocking(move || media::overview(&app.0.conn()?)).await
}

#[tauri::command]
pub async fn library_similar(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
) -> Result<Vec<similar::Group>, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let mut conn = inner.conn()?;
        similar::hash_library(&mut conn, &inner.paths.thumbs(), cancel, |p| {
            report.send(
                format!("Comparing pictures, {} of {}", p.done, p.total),
                p.current.clone(),
                share(p.done, p.total),
            )
        })?;
        similar::groups(&conn, 6, 300)
    })
    .await
}

#[tauri::command]
pub async fn library_assign(
    state: State<'_, App>,
    paths: Vec<String>,
    event: String,
    sub_event: String,
) -> Result<(), String> {
    let app = state.inner().clone();
    blocking(move || {
        media::assign(&mut app.0.conn()?, &paths, event.trim(), sub_event.trim())
    })
    .await
}

#[tauri::command]
pub async fn events_saved(state: State<'_, App>) -> Result<Vec<events::Event>, String> {
    let app = state.inner().clone();
    blocking(move || events::saved(&app.0.conn()?)).await
}

#[tauri::command]
pub async fn events_save(state: State<'_, App>, list: Vec<events::Event>) -> Result<(), String> {
    let app = state.inner().clone();
    blocking(move || events::save(&app.0.conn()?, &list)).await
}

#[tauri::command]
pub async fn events_delete(state: State<'_, App>, name: String) -> Result<(), String> {
    let app = state.inner().clone();
    blocking(move || events::delete(&app.0.conn()?, &name)).await
}

#[tauri::command]
pub async fn events_suggest(state: State<'_, App>) -> Result<Vec<events::Suggestion>, String> {
    let app = state.inner().clone();
    blocking(move || events::suggest(&app.0.conn()?)).await
}

#[tauri::command]
pub async fn manifest_export(state: State<'_, App>, file: String) -> Result<u64, String> {
    let app = state.inner().clone();
    blocking(move || {
        if extension_of(&file) != "json" {
            bail!("Save the manifest as a .json file");
        }
        connectors::export(&app.0.conn()?, Path::new(&file))
    })
    .await
}

#[tauri::command]
pub async fn manifest_import(state: State<'_, App>, file: String) -> Result<u64, String> {
    let app = state.inner().clone();
    blocking(move || connectors::import(&mut app.0.conn()?, Path::new(&file))).await
}
