// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! The only code that changes the user's files. Every change is journalled
//! before it happens, nothing is overwritten, and moves can be undone.

use crate::journal::{self, Entry};
use crate::plan::{Bucket, Plan};
use crate::protect::{Guard, Level};
use crate::util::{file_mtime, long_path, path_key, Cancel};
use crate::winfs::{self, RenameOutcome};
use anyhow::{anyhow, bail, Context};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ExecOptions {
    /// After copying to another drive and verifying the copy, remove the
    /// original. When false the original stays and only a copy is made.
    pub remove_sources_across_drives: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub batch: i64,
    pub moved: u64,
    pub copied: u64,
    pub failed: u64,
    pub skipped: u64,
    pub bytes: u64,
    pub cancelled: bool,
    pub problems: Vec<Problem>,
    /// Folders whose contents changed.
    #[serde(skip)]
    pub touched: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub done: u64,
    pub total: u64,
    pub current: String,
}

pub fn hash_file(path: &Path, cancel: &Cancel) -> anyhow::Result<String> {
    let mut f = fs::File::open(long_path(path))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        cancel.check()?;
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn exists(p: &Path) -> bool {
    fs::symlink_metadata(long_path(p)).is_ok()
}

/// The file at `path` still has the size and modified time we recorded.
fn matches(path: &Path, size: u64, mtime: i64) -> bool {
    fs::symlink_metadata(long_path(path))
        .map(|m| m.is_file() && m.len() == size && file_mtime(&m) == mtime)
        .unwrap_or(false)
}

fn remove_source(path: &Path) -> std::io::Result<()> {
    let p = long_path(path);
    match fs::remove_file(&p) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let mut perm = fs::metadata(&p)?.permissions();
            if !perm.readonly() {
                return Err(e);
            }
            #[allow(clippy::permissions_set_readonly_false)]
            perm.set_readonly(false);
            fs::set_permissions(&p, perm)?;
            fs::remove_file(&p)
        }
        r => r,
    }
}

fn part_path(dst: &Path, entry: i64) -> PathBuf {
    let mut name = dst.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".atlaspart{entry}"));
    dst.with_file_name(name)
}

enum Moved {
    Moved,
    /// Verified copy made; original deliberately kept.
    Copied,
}

#[cfg(test)]
thread_local! {
    /// Lets tests exercise the copy-and-verify path on a single drive.
    static PRETEND_OTHER_DRIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn first_rename(src: &Path, dst: &Path) -> std::io::Result<RenameOutcome> {
    #[cfg(test)]
    if PRETEND_OTHER_DRIVE.get() {
        return Ok(RenameOutcome::DifferentVolume);
    }
    winfs::rename_no_replace(src, dst)
}

/// Move one file. `dst` must not exist.
fn transfer(
    conn: &Connection,
    entry: i64,
    src: &Path,
    dst: &Path,
    size: u64,
    mtime: i64,
    remove_original: bool,
    cancel: &Cancel,
) -> anyhow::Result<Moved> {
    let case_only = path_key(&src.to_string_lossy()) == path_key(&dst.to_string_lossy());
    if !case_only && exists(dst) {
        bail!("Something already exists at the destination");
    }
    match first_rename(src, dst)? {
        RenameOutcome::Done => Ok(Moved::Moved),
        RenameOutcome::DifferentVolume => {
            if let Some((_, free)) = dst.parent().and_then(winfs::disk_space) {
                if free < size + 64 * 1024 * 1024 {
                    bail!("Not enough free space on the destination drive");
                }
            }
            let part = part_path(dst, entry);
            let result = (|| -> anyhow::Result<String> {
                winfs::copy_preserving(src, &part).context("Copying failed")?;
                let a = hash_file(src, cancel)?;
                let b = hash_file(&part, cancel)?;
                if a != b {
                    bail!("The copy did not match the original, so the original was kept");
                }
                if !matches(src, size, mtime) {
                    bail!("The file changed while it was being copied");
                }
                journal::set_hash(conn, entry, &a)?;
                match winfs::rename_no_replace(&part, dst)? {
                    RenameOutcome::Done => Ok(a),
                    RenameOutcome::DifferentVolume => bail!("Unexpected drive change"),
                }
            })();
            if let Err(e) = result {
                // The partial file is ours, so it is safe to delete.
                if exists(&part) {
                    let _ = remove_source(&part);
                }
                return Err(e);
            }
            if !remove_original {
                return Ok(Moved::Copied);
            }
            match remove_source(src) {
                Ok(()) => Ok(Moved::Moved),
                Err(e) => {
                    journal::set_state(
                        conn,
                        entry,
                        "copied",
                        &format!("Copied, but the original could not be removed: {e}"),
                    )?;
                    Ok(Moved::Copied)
                }
            }
        }
    }
}

/// Create the missing folders above `file`, journalling each one.
fn make_parents(conn: &Connection, batch: i64, file: &Path) -> anyhow::Result<()> {
    let mut missing = Vec::new();
    let mut cur = file.parent();
    while let Some(dir) = cur {
        if long_path(dir).is_dir() {
            break;
        }
        missing.push(dir.to_path_buf());
        cur = dir.parent();
    }
    for dir in missing.into_iter().rev() {
        let id = journal::add_entry(
            conn,
            batch,
            "mkdir",
            "",
            &dir.to_string_lossy(),
            0,
            0,
            "started",
        )?;
        match fs::create_dir(long_path(&dir)) {
            Ok(()) => journal::set_state(conn, id, "done", "")?,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                // Someone else made it; undo must not remove it.
                journal::set_state(conn, id, "failed", "Already existed")?;
            }
            Err(e) => {
                journal::set_state(conn, id, "failed", &e.to_string())?;
                return Err(e).with_context(|| format!("Cannot create {}", dir.display()));
            }
        }
    }
    Ok(())
}

/// Run the selected items of a validated plan.
pub fn execute(
    conn: &mut Connection,
    guard: &Guard,
    plan: &Plan,
    opts: ExecOptions,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&Progress),
) -> anyhow::Result<Outcome> {
    let mut plan = plan.clone();
    // Conditions may have changed since the preview was shown.
    let selected: std::collections::HashSet<u32> = plan
        .items
        .iter()
        .filter(|i| i.selected && matches!(i.bucket, Bucket::Ready | Bucket::Review))
        .map(|i| i.id)
        .collect();
    plan.items.retain(|i| selected.contains(&i.id));
    if plan.items.is_empty() {
        bail!("Nothing is selected");
    }
    plan.validate(guard);

    let tx = conn.transaction()?;
    let batch = journal::create_batch(&tx, &plan.title, &plan.kind)?;
    let mut work = Vec::new();
    let mut out = Outcome {
        batch,
        ..Default::default()
    };
    for item in &plan.items {
        if matches!(item.bucket, Bucket::Ready | Bucket::Review) {
            let id = journal::add_entry(
                &tx,
                batch,
                "move",
                &item.source,
                &item.dest,
                item.size,
                item.modified,
                "planned",
            )?;
            work.push((id, item));
        } else {
            out.skipped += 1;
            out.problems.push(Problem {
                path: item.source.clone(),
                reason: item.note.clone(),
            });
        }
    }
    tx.commit()?;

    let total = work.len() as u64;
    for (n, (entry, item)) in work.into_iter().enumerate() {
        if cancel.is_cancelled() {
            out.cancelled = true;
            break;
        }
        on_progress(&Progress {
            done: n as u64,
            total,
            current: item.source.clone(),
        });
        let src = PathBuf::from(&item.source);
        let dst = PathBuf::from(&item.dest);
        journal::set_state(conn, entry, "started", "")?;
        let result = (|| {
            if !matches(&src, item.size, item.modified) {
                bail!("The file changed since the preview");
            }
            make_parents(conn, batch, &dst)?;
            transfer(
                conn,
                entry,
                &src,
                &dst,
                item.size,
                item.modified,
                opts.remove_sources_across_drives,
                cancel,
            )
        })();
        match result {
            Ok(Moved::Moved) => {
                journal::set_state(conn, entry, "done", "")?;
                out.moved += 1;
                out.bytes += item.size;
                out.touched.extend(src.parent().map(Path::to_path_buf));
                out.touched.extend(dst.parent().map(Path::to_path_buf));
            }
            Ok(Moved::Copied) => {
                // `transfer` may already have recorded why the original stayed.
                let note: String = conn.query_row(
                    "SELECT error FROM entries WHERE id = ?1",
                    [entry],
                    |r| r.get(0),
                )?;
                journal::set_state(conn, entry, "copied", &note)?;
                if !note.is_empty() {
                    out.problems.push(Problem {
                        path: item.source.clone(),
                        reason: note,
                    });
                }
                out.copied += 1;
                out.bytes += item.size;
                out.touched.extend(dst.parent().map(Path::to_path_buf));
            }
            Err(e) => {
                let reason = plain_error(&e);
                let cancelled = cancel.is_cancelled();
                journal::set_state(conn, entry, "failed", &reason)?;
                if cancelled {
                    out.cancelled = true;
                    break;
                }
                out.failed += 1;
                out.problems.push(Problem {
                    path: item.source.clone(),
                    reason,
                });
            }
        }
    }
    let status = if out.cancelled {
        "interrupted"
    } else {
        "done"
    };
    journal::set_batch_status(conn, batch, status)?;
    out.touched.sort();
    out.touched.dedup();
    on_progress(&Progress {
        done: total,
        total,
        current: String::new(),
    });
    Ok(out)
}

/// Turn common Windows failures into words a person can act on.
pub fn plain_error(e: &anyhow::Error) -> String {
    for cause in e.chain() {
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            let text = match io.raw_os_error() {
                Some(32) | Some(33) => "Another program is using this file",
                Some(5) => "Windows denied access",
                Some(2) | Some(3) => "The file or folder is no longer there",
                Some(80) | Some(183) => "Something already exists at the destination",
                Some(112) | Some(39) => "The drive is full",
                Some(19) => "The drive is write protected",
                Some(206) => "The path is too long",
                _ => continue,
            };
            return text.to_string();
        }
    }
    format!("{e:#}")
}

/// Reverse a batch, newest change first.
pub fn undo(
    conn: &mut Connection,
    guard: &Guard,
    batch: i64,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&Progress),
) -> anyhow::Result<Outcome> {
    let mut entries = journal::entries(conn, batch)?;
    if entries.is_empty() {
        bail!("There is nothing to undo");
    }
    entries.reverse();
    let todo: Vec<Entry> = entries
        .into_iter()
        .filter(|e| matches!(e.state.as_str(), "done" | "copied"))
        .collect();
    let total = todo.len() as u64;
    let mut out = Outcome {
        batch,
        ..Default::default()
    };
    // Files go back first, then the folders that were created for them.
    let (dirs, files): (Vec<_>, Vec<_>) = todo.into_iter().partition(|e| e.action == "mkdir");
    let (recycled, files): (Vec<_>, Vec<_>) = files.into_iter().partition(|e| e.action == "recycle");
    let mut n = 0u64;
    restore_recycled(conn, recycled, cancel, &mut out, |current, done| {
        n = done;
        on_progress(&Progress {
            done,
            total,
            current: current.to_string(),
        });
    })?;
    for e in files {
        if cancel.is_cancelled() {
            out.cancelled = true;
            break;
        }
        on_progress(&Progress {
            done: n,
            total,
            current: e.dst.clone(),
        });
        n += 1;
        let was = e.state.clone();
        journal::set_state(conn, e.id, "undoing", &e.error)?;
        match undo_one(conn, guard, &e, &was, cancel) {
            Ok(()) => {
                journal::set_state(conn, e.id, "undone", "")?;
                out.moved += 1;
                out.bytes += e.size as u64;
                for p in [&e.src, &e.dst] {
                    out.touched
                        .extend(Path::new(p).parent().map(Path::to_path_buf));
                }
            }
            Err(err) => {
                let reason = plain_error(&err);
                journal::set_state(conn, e.id, &was, &format!("Not undone: {reason}"))?;
                out.failed += 1;
                out.problems.push(Problem {
                    path: if e.dst.is_empty() { e.src } else { e.dst },
                    reason,
                });
            }
        }
    }
    if !out.cancelled {
        for e in dirs {
            // Only an empty folder is removed.
            match fs::remove_dir(long_path(Path::new(&e.dst))) {
                Ok(()) => journal::set_state(conn, e.id, "undone", "")?,
                Err(_) => journal::set_state(conn, e.id, "done", "Kept: it is not empty")?,
            }
        }
    }
    let status = if out.failed == 0 && !out.cancelled {
        "undone"
    } else {
        "partlyUndone"
    };
    journal::set_batch_status(conn, batch, status)?;
    out.touched.sort();
    out.touched.dedup();
    Ok(out)
}

fn undo_one(
    conn: &Connection,
    guard: &Guard,
    e: &Entry,
    was: &str,
    cancel: &Cancel,
) -> anyhow::Result<()> {
    let size = e.size as u64;
    match e.action.as_str() {
        "move" => {
            let src = PathBuf::from(&e.src);
            let dst = PathBuf::from(&e.dst);
            // Undo writes to the original location, so protection still applies
            // to anything the user has locked since.
            let v = guard.check(&e.src);
            if v.level == Level::Forbidden {
                bail!("The original location is now protected: {}", v.reason);
            }
            if was == "copied" {
                // The original never left. Remove our copy only if both are
                // still identical to what was verified.
                if !matches(&src, size, e.mtime) {
                    bail!("The original changed, so the copy was kept");
                }
                if !matches(&dst, size, e.mtime) {
                    bail!("The copy changed, so it was kept");
                }
                if hash_file(&src, cancel)? != hash_file(&dst, cancel)? {
                    bail!("The two files differ, so the copy was kept");
                }
                recycle_one(&dst)?;
                return Ok(());
            }
            if !exists(&dst) {
                bail!("The file is no longer where it was moved to");
            }
            if !matches(&dst, size, e.mtime) {
                bail!("The file changed after it was moved");
            }
            let case_only = path_key(&e.src) == path_key(&e.dst);
            if !case_only && exists(&src) {
                bail!("Another file is now at the original location");
            }
            if let Some(parent) = src.parent() {
                fs::create_dir_all(long_path(parent))?;
            }
            match transfer(conn, e.id, &dst, &src, size, e.mtime, true, cancel)? {
                Moved::Moved => Ok(()),
                Moved::Copied => bail!("Copied back, but the moved file could not be removed"),
            }
        }
        "delete" => bail!("This file was deleted permanently and cannot be restored"),
        other => bail!("Unknown action {other}"),
    }
}

/// Send one path to the Recycle Bin. Refuses drives that have none.
pub fn recycle_one(path: &Path) -> anyhow::Result<()> {
    check_recycle_available(path)?;
    trash::delete(path).map_err(|e| anyhow!("Could not move to the Recycle Bin: {e}"))
}

pub fn check_recycle_available(path: &Path) -> anyhow::Result<()> {
    let s = path.to_string_lossy();
    let fixed = winfs::list_drives().into_iter().any(|d| {
        matches!(d.kind.as_str(), "system" | "data")
            && s.len() >= 2
            && s[..2].eq_ignore_ascii_case(&d.letter)
    });
    if !fixed {
        bail!("This drive has no Recycle Bin, so the file was left alone");
    }
    Ok(())
}

/// Put recycled files back. The Recycle Bin is read once however many files
/// there are, and Windows is asked to restore them in groups.
fn restore_recycled(
    conn: &Connection,
    entries: Vec<Entry>,
    cancel: &Cancel,
    out: &mut Outcome,
    mut on_progress: impl FnMut(&str, u64),
) -> anyhow::Result<()> {
    use std::collections::HashMap;
    use trash::os_limited;
    if entries.is_empty() {
        return Ok(());
    }
    let mut bin: HashMap<String, Vec<trash::TrashItem>> = HashMap::new();
    for item in os_limited::list().map_err(|e| anyhow!("Cannot read the Recycle Bin: {e}"))? {
        bin.entry(path_key(&item.original_path().to_string_lossy()))
            .or_default()
            .push(item);
    }
    let fail = |out: &mut Outcome, e: &Entry, reason: String| -> anyhow::Result<()> {
        journal::set_state(conn, e.id, "done", &format!("Not undone: {reason}"))?;
        out.failed += 1;
        out.problems.push(Problem {
            path: e.src.clone(),
            reason,
        });
        Ok(())
    };
    let mut done = 0u64;
    for chunk in entries.chunks(100) {
        if cancel.is_cancelled() {
            out.cancelled = true;
            break;
        }
        on_progress(&chunk[0].src, done);
        let mut ready = Vec::new();
        let mut items = Vec::new();
        for e in chunk {
            if exists(Path::new(&e.src)) {
                fail(out, e, "Another file is now at the original location".into())?;
                continue;
            }
            // The copy deleted closest to when the journal says it was.
            let found = bin.get_mut(&path_key(&e.src)).and_then(|list| {
                let (i, gap) = list
                    .iter()
                    .enumerate()
                    .map(|(i, item)| (i, (item.time_deleted - e.at).abs()))
                    .min_by_key(|&(_, gap)| gap)?;
                (gap < 3600).then(|| list.swap_remove(i))
            });
            match found {
                Some(item) => {
                    journal::set_state(conn, e.id, "undoing", "")?;
                    items.push(item);
                    ready.push(e);
                }
                None => fail(out, e, "It is no longer in the Recycle Bin".into())?,
            }
        }
        let error = if items.is_empty() {
            None
        } else {
            os_limited::restore_all(items).err().map(|e| e.to_string())
        };
        // What is on the drive decides, whatever the call reported.
        for e in ready {
            if exists(Path::new(&e.src)) {
                journal::set_state(conn, e.id, "undone", "")?;
                out.moved += 1;
                out.bytes += e.size as u64;
                out.touched
                    .extend(Path::new(&e.src).parent().map(Path::to_path_buf));
            } else {
                let reason = error
                    .clone()
                    .unwrap_or_else(|| "Windows did not restore the file".into());
                fail(out, e, reason)?;
            }
        }
        done += chunk.len() as u64;
    }
    Ok(())
}

/// True when a folder holds nothing but other empty folders.
fn holds_no_files(dir: &Path) -> bool {
    let Ok(entries) = fs::read_dir(long_path(dir)) else {
        return false;
    };
    for e in entries {
        let Ok(e) = e else { return false };
        match e.file_type() {
            Ok(t) if t.is_dir() => {
                if !holds_no_files(&dir.join(e.file_name())) {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// Move folders that contain no files to the Recycle Bin.
pub fn recycle_empty_folders(
    conn: &mut Connection,
    guard: &Guard,
    paths: &[String],
    cancel: &Cancel,
) -> anyhow::Result<Outcome> {
    if paths.is_empty() {
        bail!("Nothing is selected");
    }
    let batch = journal::create_batch(
        conn,
        &format!("Removed {} empty folders", paths.len()),
        "clean",
    )?;
    let mut out = Outcome {
        batch,
        ..Default::default()
    };
    for p in paths {
        if cancel.is_cancelled() {
            out.cancelled = true;
            break;
        }
        let path = Path::new(p);
        let check = (|| {
            let v = guard.check(p);
            if !v.is_open() {
                bail!("Protected: {}", v.reason);
            }
            let m = fs::symlink_metadata(long_path(path))?;
            if !m.is_dir() || !holds_no_files(path) {
                bail!("It is not empty");
            }
            Ok(())
        })();
        let result = check.and_then(|()| {
            let id = journal::add_entry(conn, batch, "recycle", p, "", 0, 0, "started")?;
            match recycle_one(path) {
                Ok(()) => Ok(journal::set_state(conn, id, "done", "")?),
                Err(e) => {
                    journal::set_state(conn, id, "failed", &plain_error(&e))?;
                    Err(e)
                }
            }
        });
        match result {
            Ok(()) => {
                out.moved += 1;
                out.touched.extend(path.parent().map(Path::to_path_buf));
            }
            Err(e) => {
                out.failed += 1;
                out.problems.push(Problem {
                    path: p.clone(),
                    reason: plain_error(&e),
                });
            }
        }
    }
    journal::set_batch_status(
        conn,
        batch,
        if out.cancelled { "interrupted" } else { "done" },
    )?;
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    pub batches: u64,
    pub resolved: u64,
    pub needs_attention: Vec<Problem>,
}

/// Run at start-up: settle entries left half finished by a crash. Only our own
/// partial copies are ever removed.
pub fn recover(conn: &mut Connection) -> anyhow::Result<Recovery> {
    let mut report = Recovery::default();
    let open: Vec<i64> = {
        let mut q = conn.prepare(
            "SELECT id FROM batches WHERE status = 'running'
             OR id IN (SELECT batch_id FROM entries WHERE state IN ('started','undoing'))",
        )?;
        let rows = q.query_map([], |r| r.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    for batch in open {
        report.batches += 1;
        let mut undoing = false;
        for e in journal::entries(conn, batch)? {
            if e.state != "started" && e.state != "undoing" {
                continue;
            }
            undoing |= e.state == "undoing";
            let (state, note) = settle(&e);
            journal::set_state(conn, e.id, state, &note)?;
            report.resolved += 1;
            if !note.is_empty() {
                report.needs_attention.push(Problem {
                    path: if e.src.is_empty() { e.dst } else { e.src },
                    reason: note,
                });
            }
        }
        let status = if undoing {
            "partlyUndone"
        } else {
            "interrupted"
        };
        journal::set_batch_status(conn, batch, status)?;
    }
    Ok(report)
}

fn settle(e: &Entry) -> (&'static str, String) {
    let src = Path::new(&e.src);
    let dst = Path::new(&e.dst);
    let undo = e.state == "undoing";
    match e.action.as_str() {
        "mkdir" => {
            if long_path(dst).is_dir() {
                ("done", String::new())
            } else if undo {
                ("undone", String::new())
            } else {
                ("failed", String::new())
            }
        }
        "move" => {
            for target in [dst, src] {
                let part = part_path(target, e.id);
                if exists(&part) {
                    let _ = remove_source(&part);
                }
            }
            match (exists(src), exists(dst)) {
                (true, false) if undo => ("undone", String::new()),
                (false, true) if undo => ("done", "Undo was interrupted. The file is still at its new location".into()),
                (false, true) => ("done", String::new()),
                (true, false) => ("failed", "Interrupted before the move. The file is where it was".into()),
                (true, true) => (
                    "copied",
                    "Interrupted while moving between drives. Both copies exist; nothing was removed".into(),
                ),
                (false, false) => (
                    "failed",
                    "Neither location holds the file. Check that both drives are connected".into(),
                ),
            }
        }
        "recycle" | "delete" => match (exists(src), undo) {
            (true, true) => ("undone", String::new()),
            (true, false) => ("failed", "Interrupted. The file was not removed".into()),
            (false, true) => ("done", "Restore was interrupted".into()),
            (false, false) => ("done", String::new()),
        },
        _ => ("failed", "Unknown action".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::test_dir;

    fn setup() -> (tempfile::TempDir, Connection, Guard, Plan) {
        let d = test_dir();
        let base = d.path().to_path_buf();
        fs::create_dir_all(base.join("in")).unwrap();
        let mut plan = Plan::new("Test", "organise", &base.join("out").to_string_lossy());
        for (name, body) in [("a.txt", "alpha"), ("b.txt", "beta!!")] {
            let src = base.join("in").join(name);
            fs::write(&src, body).unwrap();
            let m = fs::metadata(&src).unwrap();
            plan.push(
                src.to_string_lossy().into_owned(),
                base.join("out/sub").join(name).to_string_lossy().into_owned(),
                m.len(),
                file_mtime(&m),
                0.9,
                "g".into(),
                "test".into(),
            );
        }
        let conn = crate::db::open(&base.join("db.sqlite")).unwrap();
        let guard = Guard::new(&[], &[base.to_string_lossy().into_owned()], None);
        plan.validate(&guard);
        (d, conn, guard, plan)
    }

    #[test]
    fn move_then_undo_restores_everything() {
        let (d, mut conn, guard, plan) = setup();
        let out = execute(
            &mut conn,
            &guard,
            &plan,
            ExecOptions::default(),
            &Cancel::new(),
            |_| {},
        )
        .unwrap();
        assert_eq!((out.moved, out.failed), (2, 0), "{:?}", out.problems);
        assert!(d.path().join("out/sub/a.txt").exists());
        assert!(!d.path().join("in/a.txt").exists());
        let back = undo(&mut conn, &guard, out.batch, &Cancel::new(), |_| {}).unwrap();
        assert_eq!((back.moved, back.failed), (2, 0), "{:?}", back.problems);
        assert_eq!(fs::read_to_string(d.path().join("in/a.txt")).unwrap(), "alpha");
        assert!(!d.path().join("out").exists(), "created folders are removed");
        assert_eq!(journal::batches(&conn, 5).unwrap()[0].status, "undone");
    }

    #[test]
    fn never_overwrites() {
        let (d, mut conn, guard, plan) = setup();
        fs::create_dir_all(d.path().join("out/sub")).unwrap();
        // Appears after the preview was made.
        fs::write(d.path().join("out/sub/a.txt"), "precious").unwrap();
        let out = execute(
            &mut conn,
            &guard,
            &plan,
            ExecOptions::default(),
            &Cancel::new(),
            |_| {},
        )
        .unwrap();
        assert_eq!((out.moved, out.skipped), (1, 1));
        assert_eq!(
            fs::read_to_string(d.path().join("out/sub/a.txt")).unwrap(),
            "precious"
        );
        assert!(d.path().join("in/a.txt").exists());
        assert!(winfs::rename_no_replace(
            &d.path().join("in/a.txt"),
            &d.path().join("out/sub/a.txt")
        )
        .is_err());
    }

    #[test]
    fn undo_refuses_changed_files() {
        let (d, mut conn, guard, plan) = setup();
        let out = execute(
            &mut conn,
            &guard,
            &plan,
            ExecOptions::default(),
            &Cancel::new(),
            |_| {},
        )
        .unwrap();
        fs::write(d.path().join("out/sub/a.txt"), "edited since").unwrap();
        fs::write(d.path().join("in/b.txt"), "newcomer").unwrap();
        let back = undo(&mut conn, &guard, out.batch, &Cancel::new(), |_| {}).unwrap();
        assert_eq!((back.moved, back.failed), (0, 2));
        assert_eq!(
            fs::read_to_string(d.path().join("in/b.txt")).unwrap(),
            "newcomer"
        );
        assert!(d.path().join("out/sub/b.txt").exists());
    }

    #[test]
    fn locked_file_is_reported_not_lost() {
        let (d, mut conn, guard, plan) = setup();
        use std::os::windows::fs::OpenOptionsExt;
        let _lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(d.path().join("in/a.txt"))
            .unwrap();
        let out = execute(
            &mut conn,
            &guard,
            &plan,
            ExecOptions::default(),
            &Cancel::new(),
            |_| {},
        )
        .unwrap();
        assert_eq!((out.moved, out.failed), (1, 1));
        assert!(
            out.problems[0].reason.contains("using"),
            "{}",
            out.problems[0].reason
        );
    }

    #[test]
    fn other_drive_moves_are_verified_and_keep_metadata() {
        use std::os::windows::fs::{FileTimesExt, MetadataExt};
        let (d, mut conn, guard, _) = setup();
        let src = d.path().join("in/a.txt");
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(400 * 86_400);
        fs::File::options()
            .write(true)
            .open(&src)
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(then).set_created(then))
            .unwrap();
        let mut perm = fs::metadata(&src).unwrap().permissions();
        perm.set_readonly(true);
        fs::set_permissions(&src, perm).unwrap();
        let before = fs::metadata(&src).unwrap();
        let dst = d.path().join("far/a.txt");
        let mut plan = Plan::new("far", "organise", "");
        plan.push(
            src.to_string_lossy().into_owned(),
            dst.to_string_lossy().into_owned(),
            before.len(),
            file_mtime(&before),
            0.9,
            String::new(),
            String::new(),
        );
        plan.validate(&guard);
        PRETEND_OTHER_DRIVE.set(true);

        // Without approval to remove, only a verified copy is made.
        let keep = execute(&mut conn, &guard, &plan, ExecOptions::default(), &Cancel::new(), |_| {})
            .unwrap();
        assert_eq!((keep.copied, keep.moved), (1, 0), "{:?}", keep.problems);
        assert!(src.exists() && dst.exists());
        let back = undo(&mut conn, &guard, keep.batch, &Cancel::new(), |_| {}).unwrap();
        assert_eq!(back.failed, 0, "{:?}", back.problems);
        assert!(src.exists() && !dst.exists());

        let opts = ExecOptions {
            remove_sources_across_drives: true,
        };
        let moved = execute(&mut conn, &guard, &plan, opts, &Cancel::new(), |_| {}).unwrap();
        assert_eq!(moved.moved, 1, "{:?}", moved.problems);
        let after = fs::metadata(&dst).unwrap();
        assert!(!src.exists());
        assert_eq!(after.last_write_time(), before.last_write_time());
        assert_eq!(after.creation_time(), before.creation_time());
        assert!(after.permissions().readonly());
        assert!(!journal::entries(&conn, moved.batch)
            .unwrap()
            .iter()
            .any(|e| e.action == "move" && e.hash.is_empty()));
        let back = undo(&mut conn, &guard, moved.batch, &Cancel::new(), |_| {}).unwrap();
        assert_eq!(back.failed, 0, "{:?}", back.problems);
        assert_eq!(fs::read_to_string(&src).unwrap(), "alpha");
        assert_eq!(fs::metadata(&src).unwrap().creation_time(), before.creation_time());
        PRETEND_OTHER_DRIVE.set(false);
        // Undoing the copy sent it to the Recycle Bin. Remove only what this
        // test put there.
        let mine: Vec<_> = trash::os_limited::list()
            .unwrap()
            .into_iter()
            .filter(|i| {
                crate::util::is_within(
                    &i.original_path().to_string_lossy(),
                    &d.path().to_string_lossy(),
                )
            })
            .collect();
        assert_eq!(mine.len(), 1);
        trash::os_limited::purge_all(mine).unwrap();
        // Let the temporary folder be removed.
        let mut perm = fs::metadata(&src).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        fs::set_permissions(&src, perm).unwrap();
    }

    #[test]
    fn recycled_files_come_back() {
        let (d, mut conn, guard, _plan) = setup();
        fs::create_dir_all(d.path().join("hollow/deeper")).unwrap();
        let hollow = d.path().join("hollow").to_string_lossy().into_owned();
        let full = d.path().join("in").to_string_lossy().into_owned();
        // Uses the real Recycle Bin with files made by this test.
        let out = recycle_empty_folders(
            &mut conn,
            &guard,
            &[hollow.clone(), full.clone()],
            &Cancel::new(),
        )
        .unwrap();
        assert_eq!((out.moved, out.failed), (1, 1), "{:?}", out.problems);
        assert!(!Path::new(&hollow).exists() && Path::new(&full).exists());
        let back = undo(&mut conn, &guard, out.batch, &Cancel::new(), |_| {}).unwrap();
        assert_eq!((back.moved, back.failed), (1, 0), "{:?}", back.problems);
        assert!(Path::new(&hollow).join("deeper").is_dir());
    }

    #[test]
    fn recovery_settles_interrupted_entries() {
        let (d, mut conn, _guard, plan) = setup();
        let batch = journal::create_batch(&conn, "crash", "organise").unwrap();
        // Crash after the rename but before the journal said so.
        let a = &plan.items[0];
        let id_a = journal::add_entry(&conn, batch, "move", &a.source, &a.dest, 5, 0, "started")
            .unwrap();
        fs::create_dir_all(d.path().join("out/sub")).unwrap();
        fs::rename(&a.source, &a.dest).unwrap();
        // Crash during a cross-drive copy: only a partial file exists.
        let b = &plan.items[1];
        let id_b = journal::add_entry(&conn, batch, "move", &b.source, &b.dest, 6, 0, "started")
            .unwrap();
        let part = part_path(Path::new(&b.dest), id_b);
        fs::write(&part, "be").unwrap();
        let report = recover(&mut conn).unwrap();
        assert_eq!(report.resolved, 2);
        let e = journal::entries(&conn, batch).unwrap();
        assert_eq!(e.iter().find(|e| e.id == id_a).unwrap().state, "done");
        assert_eq!(e.iter().find(|e| e.id == id_b).unwrap().state, "failed");
        assert!(!part.exists());
        assert!(Path::new(&b.source).exists());
        assert_eq!(recover(&mut conn).unwrap().batches, 0);
    }
}
