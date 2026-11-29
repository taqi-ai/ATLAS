// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Removing files, only through rules written here. Separate from organising.
//! No other module and no AI model can add a rule or widen one.

use crate::classify::Kind;
use crate::journal;
use crate::ops::{self, Outcome, Problem};
use crate::protect::Guard;
use crate::util::{env_dir, extension_of, is_within, long_path, path_key, Cancel};
use crate::winfs::{self, DirEntry};
use anyhow::{bail, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The folders the rules are resolved against.
#[derive(Debug, Clone)]
pub struct Locations {
    pub local_app_data: Option<PathBuf>,
    pub system_root: Option<PathBuf>,
    pub user_profile: Option<PathBuf>,
}

impl Locations {
    pub fn from_system() -> Locations {
        Locations {
            local_app_data: env_dir("LOCALAPPDATA"),
            system_root: env_dir("SystemRoot"),
            user_profile: env_dir("USERPROFILE"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Safety {
    /// Rebuildable or disposable. Smart Clean may use it if the user allows.
    Safe,
    /// The user's own files or costly caches. Each item must be ticked.
    Review,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Match {
    Any,
    ThumbnailDb,
    Dump,
    Installer,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub if_removed: &'static str,
    pub safety: Safety,
    pub min_age_days: i64,
    roots: Vec<PathBuf>,
    matcher: Match,
    recurse: bool,
}

pub fn default_smart_rules() -> Vec<String> {
    [
        "user-temp",
        "windows-temp",
        "thumbnail-cache",
        "crash-dumps",
        "error-reports",
        "shader-cache",
    ]
    .map(String::from)
    .to_vec()
}

/// Folders one level down, used for browser profiles.
fn subfolders(root: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(long_path(root))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| root.join(e.file_name()))
                .collect()
        })
        .unwrap_or_default()
}

pub fn rules(loc: &Locations) -> Vec<Rule> {
    let local = |p: &str| loc.local_app_data.as_ref().map(|l| l.join(p));
    let profile = |p: &str| loc.user_profile.as_ref().map(|l| l.join(p));
    let some = |v: Vec<Option<PathBuf>>| v.into_iter().flatten().collect::<Vec<_>>();

    let mut browser = Vec::new();
    for base in [
        r"Google\Chrome\User Data",
        r"Microsoft\Edge\User Data",
        r"BraveSoftware\Brave-Browser\User Data",
    ] {
        if let Some(base) = local(base) {
            for p in subfolders(&base) {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if name == "Default" || name.starts_with("Profile ") {
                    for c in ["Cache", "Code Cache", "GPUCache"] {
                        browser.push(p.join(c));
                    }
                }
            }
        }
    }
    if let Some(base) = local(r"Mozilla\Firefox\Profiles") {
        browser.extend(subfolders(&base).into_iter().map(|p| p.join("cache2")));
    }

    let rule = |id, title, description, if_removed, safety, min_age_days, roots, matcher, recurse| {
        Rule {
            id,
            title,
            description,
            if_removed,
            safety,
            min_age_days,
            roots,
            matcher,
            recurse,
        }
    };
    use Safety::*;
    vec![
        rule("user-temp", "Your temporary files",
            "Working files programs leave in your temporary folder, untouched for a week.",
            "Nothing you need. Programs create new ones.",
            Safe, 7, some(vec![local("Temp")]), Match::Any, true),
        rule("windows-temp", "Windows temporary files",
            "The shared Windows temporary folder. Some files need administrator rights and are skipped.",
            "Nothing you need. Windows creates new ones.",
            Safe, 7, some(vec![loc.system_root.as_ref().map(|r| r.join("Temp"))]), Match::Any, true),
        rule("thumbnail-cache", "Explorer thumbnail cache",
            "Small preview pictures Windows keeps. Files Explorer is using are skipped.",
            "Windows draws the previews again the next time you open a folder.",
            Safe, 0, some(vec![local(r"Microsoft\Windows\Explorer")]), Match::ThumbnailDb, false),
        rule("crash-dumps", "Old crash dumps",
            "Memory snapshots saved when a program crashed more than two weeks ago.",
            "You can no longer debug those old crashes.",
            Safe, 14, some(vec![local("CrashDumps")]), Match::Dump, true),
        rule("error-reports", "Old error reports",
            "Windows Error Reporting files older than two weeks.",
            "The old reports are gone from Windows' history.",
            Safe, 14, some(vec![local(r"Microsoft\Windows\WER\ReportArchive"), local(r"Microsoft\Windows\WER\ReportQueue")]), Match::Any, true),
        rule("shader-cache", "Graphics shader cache",
            "Compiled graphics code older than a week.",
            "Games and apps rebuild it, with a slower first start.",
            Safe, 7, some(vec![local("D3DSCache")]), Match::Any, true),
        rule("browser-cache", "Web browser caches",
            "Saved copies of web pages in Chrome, Edge, Brave and Firefox. Close the browser first.",
            "Sites load a little slower once. Passwords, history and sign-ins are not touched.",
            Safe, 1, browser, Match::Any, true),
        rule("old-installers", "Old installers in Downloads",
            "Setup files downloaded more than 30 days ago.",
            "You would need to download them again to reinstall.",
            Review, 30, some(vec![profile("Downloads")]), Match::Installer, true),
        rule("old-downloads", "Old downloads",
            "Files in Downloads that have not changed for 180 days. These are your files.",
            "They go away unless you have another copy.",
            Review, 180, some(vec![profile("Downloads")]), Match::Any, true),
        rule("developer-caches", "Developer package caches",
            "Downloaded packages kept by npm and pip.",
            "Tools download packages again when needed, which needs the internet.",
            Review, 30, some(vec![local(r"npm-cache\_cacache"), local(r"pip\cache")]), Match::Any, true),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub path: String,
    pub size: u64,
    pub modified: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    pub rule: String,
    pub title: String,
    pub description: String,
    pub if_removed: String,
    pub safety: Safety,
    pub bytes: u64,
    pub count: u64,
    pub locations: Vec<String>,
    pub unreadable: u64,
    pub items: Vec<Candidate>,
}

fn accepts(rule: &Rule, e: &DirEntry, now: i64) -> bool {
    if e.is_dir() || e.attributes & winfs::ATTR_REPARSE != 0 {
        return false;
    }
    // Both dates must be old: copied files keep an old modified date.
    let newest = e.modified.max(e.created);
    if rule.min_age_days > 0 && now - newest < rule.min_age_days * 86_400 {
        return false;
    }
    let name = e.name.to_ascii_lowercase();
    match rule.matcher {
        Match::Any => name != "desktop.ini",
        Match::ThumbnailDb => {
            (name.starts_with("thumbcache_") || name.starts_with("iconcache_"))
                && name.ends_with(".db")
        }
        Match::Dump => matches!(extension_of(&name).as_str(), "dmp" | "mdmp" | "hdmp"),
        Match::Installer => {
            let ext = extension_of(&name);
            Kind::of_extension(&ext) == Kind::Installer
                || (ext == "exe" && (name.contains("setup") || name.contains("install")))
        }
    }
}

fn collect(rule: &Rule, guard: &Guard, cancel: &Cancel) -> Result<(Vec<Candidate>, u64)> {
    let now = crate::util::now_unix();
    let mut out = Vec::new();
    let mut unreadable = 0;
    let mut buf = Vec::new();
    let mut entries = Vec::new();
    for root in &rule.roots {
        // A rule root that is itself a link could point anywhere.
        match std::fs::symlink_metadata(long_path(root)) {
            Ok(m) if m.is_dir() => {}
            _ => continue,
        }
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            cancel.check()?;
            if winfs::list_dir(&dir, &mut buf, &mut entries).is_err() {
                unreadable += 1;
                continue;
            }
            for e in &entries {
                let path = dir.join(&e.name);
                if e.is_dir() {
                    if rule.recurse && e.attributes & winfs::ATTR_REPARSE == 0 {
                        stack.push(path);
                    }
                } else if accepts(rule, e, now) {
                    let path = path.to_string_lossy().into_owned();
                    if allowed(rule, guard, &path) {
                        out.push(Candidate {
                            path,
                            size: e.size,
                            modified: e.modified,
                        });
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| b.size.cmp(&a.size));
    Ok((out, unreadable))
}

/// Rules over temporary data live inside protected system folders by design,
/// so they only honour the user's own locks. Rules over user files honour all
/// protection.
fn allowed(rule: &Rule, guard: &Guard, path: &str) -> bool {
    match rule.safety {
        Safety::Safe => !guard.user_locked(path),
        Safety::Review if rule.id == "developer-caches" => !guard.user_locked(path),
        Safety::Review => guard.check(path).is_open(),
    }
}

pub fn scan(loc: &Locations, guard: &Guard, cancel: &Cancel) -> Result<Vec<Finding>> {
    let mut out = Vec::new();
    // A file is offered by one rule only.
    let mut claimed = HashSet::new();
    for rule in rules(loc) {
        let (mut items, unreadable) = collect(&rule, guard, cancel)?;
        items.retain(|i| claimed.insert(path_key(&i.path)));
        out.push(Finding {
            rule: rule.id.into(),
            title: rule.title.into(),
            description: rule.description.into(),
            if_removed: rule.if_removed.into(),
            safety: rule.safety,
            bytes: items.iter().map(|i| i.size).sum(),
            count: items.len() as u64,
            locations: rule
                .roots
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            unreadable,
            items,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub rule: String,
    /// The exact files the user saw and approved.
    pub paths: Vec<String>,
}

/// Remove approved files. Each is checked against its rule again first.
pub fn execute(
    conn: &mut Connection,
    loc: &Locations,
    guard: &Guard,
    selections: &[Selection],
    permanently: bool,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&ops::Progress),
) -> Result<Outcome> {
    let all = rules(loc);
    let mut approved: Vec<(Candidate, bool)> = Vec::new();
    let mut out = Outcome::default();
    for sel in selections {
        let Some(rule) = all.iter().find(|r| r.id == sel.rule) else {
            bail!("Unknown cleanup rule {}", sel.rule);
        };
        let wanted: HashSet<String> = sel.paths.iter().map(|p| path_key(p)).collect();
        let (now_valid, _) = collect(rule, guard, cancel)?;
        let mut found = HashSet::new();
        for c in now_valid {
            let key = path_key(&c.path);
            if wanted.contains(&key) && rule.roots.iter().any(|r| is_within(&key, &r.to_string_lossy()))
            {
                found.insert(key);
                // Only disposable data may skip the Recycle Bin.
                approved.push((c, permanently && rule.safety == Safety::Safe));
            }
        }
        for missing in sel.paths.iter().filter(|p| !found.contains(&path_key(p))) {
            out.skipped += 1;
            if out.problems.len() < 500 {
                out.problems.push(Problem {
                    path: missing.clone(),
                    reason: "No longer matches the rule, so it was left alone".into(),
                });
            }
        }
    }
    if approved.is_empty() {
        bail!("None of the selected files can be removed");
    }
    let title = format!("Cleanup of {} files", approved.len());
    let batch = journal::create_batch(conn, &title, "clean")?;
    out.batch = batch;
    let total = approved.len() as u64;
    let mut done = 0u64;
    for chunk in approved.chunks(100) {
        if cancel.is_cancelled() {
            out.cancelled = true;
            break;
        }
        on_progress(&ops::Progress {
            done,
            total,
            current: chunk[0].0.path.clone(),
        });
        let tx = conn.transaction()?;
        let mut rows = Vec::new();
        for (c, perm) in chunk {
            let action = if *perm { "delete" } else { "recycle" };
            let id = journal::add_entry(&tx, batch, action, &c.path, "", c.size, c.modified, "started")?;
            rows.push((id, c, *perm));
        }
        tx.commit()?;

        let mut errors: Vec<(i64, String)> = Vec::new();
        let mut to_recycle = Vec::new();
        for (id, c, perm) in &rows {
            let path = Path::new(&c.path);
            if *perm {
                if let Err(e) = std::fs::remove_file(long_path(path)) {
                    errors.push((*id, ops::plain_error(&e.into())));
                }
            } else {
                // A file another program holds open would only fail the batch.
                match ops::check_recycle_available(path).map(|_| in_use(path)) {
                    Ok(false) => to_recycle.push(path),
                    Ok(true) => errors.push((*id, "Another program is using this file".into())),
                    Err(e) => errors.push((*id, e.to_string())),
                }
            }
        }
        let batch_error = if to_recycle.is_empty() {
            None
        } else {
            trash::delete_all(&to_recycle).err().map(|e| e.to_string())
        };
        let tx = conn.transaction()?;
        for (id, c, _) in rows {
            let known = errors.iter().find(|(i, _)| *i == id).map(|(_, e)| e.clone());
            let still_there = std::fs::symlink_metadata(long_path(Path::new(&c.path))).is_ok();
            if still_there {
                let reason = known
                    .or_else(|| batch_error.clone())
                    .unwrap_or_else(|| "It could not be removed".into());
                journal::set_state(&tx, id, "failed", &reason)?;
                out.failed += 1;
                if out.problems.len() < 500 {
                    out.problems.push(Problem {
                        path: c.path.clone(),
                        reason,
                    });
                }
            } else {
                journal::set_state(&tx, id, "done", "")?;
                out.moved += 1;
                out.bytes += c.size;
                out.touched
                    .extend(Path::new(&c.path).parent().map(Path::to_path_buf));
            }
            done += 1;
        }
        tx.commit()?;
    }
    journal::set_batch_status(
        conn,
        batch,
        if out.cancelled { "interrupted" } else { "done" },
    )?;
    out.touched.sort();
    out.touched.dedup();
    on_progress(&ops::Progress {
        done,
        total,
        current: String::new(),
    });
    Ok(out)
}

fn in_use(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    // Asking for delete access while allowing no sharing fails if it is open.
    const DELETE: u32 = 0x0001_0000;
    matches!(
        std::fs::OpenOptions::new()
            .access_mode(DELETE)
            .share_mode(0)
            .open(long_path(path)),
        Err(e) if matches!(e.raw_os_error(), Some(32) | Some(33))
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn age(p: &Path, days: u64) {
        use std::os::windows::fs::FileTimesExt;
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
        let f = fs::File::options().write(true).open(p).unwrap();
        f.set_times(fs::FileTimes::new().set_modified(t).set_created(t))
            .unwrap();
    }

    /// The default: files go to the real Recycle Bin, and can come back. Only
    /// files made by this test are involved.
    #[test]
    fn default_cleanup_uses_the_recycle_bin_skips_open_files_and_undoes() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = crate::util::test_dir();
        let local = d.path().join("Local");
        let temp = local.join("Temp");
        fs::create_dir_all(&temp).unwrap();
        let names: Vec<String> = (0..130).map(|i| format!("old{i}.tmp")).collect();
        for n in &names {
            fs::write(temp.join(n), n).unwrap();
            age(&temp.join(n), 30);
        }
        let held = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(temp.join("old7.tmp"))
            .unwrap();
        let loc = Locations {
            local_app_data: Some(local),
            system_root: None,
            user_profile: None,
        };
        let guard = Guard::new(&[], &[], None);
        let mut conn = crate::db::open(&d.path().join("db")).unwrap();
        let sel = [Selection {
            rule: "user-temp".into(),
            paths: names
                .iter()
                .map(|n| temp.join(n).to_string_lossy().into_owned())
                .collect(),
        }];
        let out = execute(&mut conn, &loc, &guard, &sel, false, &Cancel::new(), |_| {}).unwrap();
        assert_eq!((out.moved, out.failed), (129, 1), "{:?}", out.problems);
        assert!(out.problems[0].reason.contains("using"), "{:?}", out.problems);
        drop(held);
        assert_eq!(fs::read_dir(&temp).unwrap().count(), 1);

        let back = ops::undo(&mut conn, &guard, out.batch, &Cancel::new(), |_| {}).unwrap();
        assert_eq!((back.moved, back.failed), (129, 0), "{:?}", back.problems);
        for n in &names {
            assert_eq!(&fs::read_to_string(temp.join(n)).unwrap(), n);
        }
    }

    #[test]
    fn only_old_matching_files_are_offered_and_removed() {
        let d = crate::util::test_dir();
        let local = d.path().join("Local");
        let temp = local.join("Temp");
        let dumps = local.join("CrashDumps");
        fs::create_dir_all(&temp).unwrap();
        fs::create_dir_all(&dumps).unwrap();
        for (p, days) in [
            (temp.join("old.tmp"), 30),
            (temp.join("new.tmp"), 0),
            (dumps.join("app.dmp"), 30),
            (dumps.join("notes.txt"), 30),
        ] {
            fs::write(&p, b"1234").unwrap();
            age(&p, days);
        }
        let loc = Locations {
            local_app_data: Some(local),
            system_root: None,
            user_profile: None,
        };
        let guard = Guard::new(&[], &[], None);
        let found = scan(&loc, &guard, &Cancel::new()).unwrap();
        let of = |id: &str| found.iter().find(|f| f.rule == id).unwrap();
        assert_eq!(of("user-temp").count, 1);
        assert_eq!(of("crash-dumps").count, 1);

        let mut conn = crate::db::open(&d.path().join("db")).unwrap();
        // A path outside the rule is refused even if it is asked for.
        let outside = d.path().join("precious.txt");
        fs::write(&outside, b"keep").unwrap();
        age(&outside, 100);
        let sel = [Selection {
            rule: "user-temp".into(),
            paths: vec![
                temp.join("old.tmp").to_string_lossy().into_owned(),
                temp.join("new.tmp").to_string_lossy().into_owned(),
                outside.to_string_lossy().into_owned(),
            ],
        }];
        let out = execute(&mut conn, &loc, &guard, &sel, true, &Cancel::new(), |_| {}).unwrap();
        assert_eq!((out.moved, out.skipped), (1, 2));
        assert!(!temp.join("old.tmp").exists());
        assert!(temp.join("new.tmp").exists() && outside.exists());

        // The user's own lock wins over a safe rule.
        let locked = Guard::new(&[dumps.to_string_lossy().into_owned()], &[], None);
        let found = scan(&loc, &locked, &Cancel::new()).unwrap();
        assert_eq!(found.iter().find(|f| f.rule == "crash-dumps").unwrap().count, 0);
    }
}
