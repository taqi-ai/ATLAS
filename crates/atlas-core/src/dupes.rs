// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Files with identical content, proven by hashing every byte.

use crate::ops;
use crate::protect::Guard;
use crate::tree::{Tree, FLAG_HARDLINK};
use crate::util::{long_path, path_key, Cancel};
use crate::winfs;
use anyhow::{bail, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Copy {
    pub path: String,
    pub modified: i64,
    /// Why this copy should not be removed, if there is a reason.
    pub protected: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub hash: String,
    pub size: u64,
    /// Space freed if one copy were kept.
    pub wasted: u64,
    pub copies: Vec<Copy>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub stage: String,
    pub done: u64,
    pub total: u64,
    pub current: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub groups: Vec<Group>,
    pub total_groups: u64,
    pub wasted: u64,
    pub unreadable: u64,
}

/// Names such as `Copy of x`, `x - Copy` and `x (2)`.
fn looks_like_copy(path: &str) -> bool {
    let name = crate::util::file_name_of(path).to_lowercase();
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
    let numbered = stem
        .strip_suffix(')')
        .and_then(|s| s.rsplit_once(" ("))
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    numbered || stem.starts_with("copy of ") || stem.contains(" - copy")
}

/// A quick fingerprint of the start and end of a file.
fn edges(path: &Path, size: u64) -> std::io::Result<blake3::Hash> {
    const CHUNK: u64 = 64 * 1024;
    let mut f = std::fs::File::open(long_path(path))?;
    let mut h = blake3::Hasher::new();
    let mut buf = vec![0u8; CHUNK as usize];
    let n = f.read(&mut buf)?;
    h.update(&buf[..n]);
    if size > CHUNK {
        f.seek(SeekFrom::Start(size.saturating_sub(CHUNK).max(CHUNK)))?;
        let n = f.read(&mut buf)?;
        h.update(&buf[..n]);
    }
    Ok(h.finalize())
}

pub fn find(
    conn: &Connection,
    tree: &Tree,
    under: u32,
    min_size: u64,
    guard: &Guard,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&Progress),
) -> Result<Report> {
    // Stage 1: only files of equal size can be identical.
    let mut by_size: HashMap<u64, Vec<u32>> = HashMap::new();
    tree.walk(under, |id, n| {
        if !n.is_dir()
            && n.size >= min_size.max(1)
            && n.flags & FLAG_HARDLINK == 0
            && !winfs::is_cloud_only(n.attributes)
            && n.attributes & (winfs::ATTR_SYSTEM | winfs::ATTR_REPARSE) == 0
        {
            by_size.entry(n.size).or_default().push(id);
        }
        // Windows and installed programs share files on purpose.
        !(n.is_dir()
            && matches!(
                n.category(),
                crate::classify::Category::System | crate::classify::Category::Apps
            ))
    });
    let mut sizes: Vec<(u64, Vec<u32>)> = by_size.into_iter().filter(|(_, v)| v.len() > 1).collect();
    sizes.sort_by(|a, b| (b.0 * b.1.len() as u64).cmp(&(a.0 * a.1.len() as u64)));

    let mut report = Report::default();
    let total: u64 = sizes.iter().map(|(_, v)| v.len() as u64).sum();
    let mut done = 0u64;
    for (size, ids) in sizes {
        // Stage 2: compare the beginnings and ends.
        let mut by_edge: HashMap<blake3::Hash, Vec<(String, i64)>> = HashMap::new();
        for id in ids {
            cancel.check()?;
            done += 1;
            let path = tree.path(id);
            // The disk is the truth; the index may be old.
            let Ok(meta) = std::fs::symlink_metadata(long_path(Path::new(&path))) else {
                continue;
            };
            if !meta.is_file() || meta.len() != size {
                continue;
            }
            if done.is_multiple_of(20) {
                on_progress(&Progress {
                    stage: "Comparing files".into(),
                    done,
                    total,
                    current: path.clone(),
                });
            }
            match edges(Path::new(&path), size) {
                Ok(h) => by_edge
                    .entry(h)
                    .or_default()
                    .push((path, crate::util::file_mtime(&meta))),
                Err(_) => report.unreadable += 1,
            }
        }
        // Stage 3: hash the whole content of the survivors.
        for candidates in by_edge.into_values().filter(|v| v.len() > 1) {
            let mut by_full: HashMap<String, Vec<(String, i64)>> = HashMap::new();
            for (path, mtime) in candidates {
                cancel.check()?;
                on_progress(&Progress {
                    stage: "Verifying content".into(),
                    done,
                    total,
                    current: path.clone(),
                });
                match full_hash(conn, &path, size, mtime, cancel) {
                    Ok(h) => by_full.entry(h).or_default().push((path, mtime)),
                    Err(_) => {
                        cancel.check()?;
                        report.unreadable += 1;
                    }
                }
            }
            for (hash, mut files) in by_full {
                if files.len() < 2 {
                    continue;
                }
                // The first copy is offered as the one to keep, so put a name
                // that does not look like a copy first.
                files.sort_by_cached_key(|(path, mtime)| {
                    (looks_like_copy(path), *mtime, path.len(), path.clone())
                });
                let wasted = size * (files.len() as u64 - 1);
                report.total_groups += 1;
                report.wasted += wasted;
                report.groups.push(Group {
                    hash,
                    size,
                    wasted,
                    copies: files
                        .into_iter()
                        .map(|(path, modified)| {
                            let v = guard.check(&path);
                            Copy {
                                protected: if v.is_open() { String::new() } else { v.reason },
                                path,
                                modified,
                            }
                        })
                        .collect(),
                });
            }
        }
        // Keep memory bounded while still keeping the largest savings.
        if report.groups.len() > 4000 {
            report.groups.sort_by_key(|g| std::cmp::Reverse(g.wasted));
            report.groups.truncate(2000);
        }
    }
    report.groups.sort_by_key(|g| std::cmp::Reverse(g.wasted));
    report.groups.truncate(2000);
    Ok(report)
}

fn full_hash(
    conn: &Connection,
    path: &str,
    size: u64,
    mtime: i64,
    cancel: &Cancel,
) -> Result<String> {
    let key = path_key(path);
    let cached: Option<String> = conn
        .query_row(
            "SELECT full FROM hashes WHERE key=?1 AND size=?2 AND mtime=?3",
            params![key, size as i64, mtime],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(h) = cached {
        return Ok(h);
    }
    let h = ops::hash_file(Path::new(path), cancel)?;
    conn.execute(
        "INSERT OR REPLACE INTO hashes(key, size, mtime, full) VALUES (?1,?2,?3,?4)",
        params![key, size as i64, mtime, h],
    )?;
    Ok(h)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Removal {
    /// The copy that stays.
    pub keep: String,
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Approved {
    pub path: String,
    pub size: u64,
    pub modified: i64,
}

/// Re-verify, byte for byte, that every file to be removed still equals the
/// copy being kept. Hashes are computed again, not taken from the cache.
pub fn verify_removal(
    removals: &[Removal],
    guard: &Guard,
    cancel: &Cancel,
) -> Result<(Vec<Approved>, Vec<ops::Problem>)> {
    let mut approved = Vec::new();
    let mut refused = Vec::new();
    let keepers: std::collections::HashSet<String> =
        removals.iter().map(|r| path_key(&r.keep)).collect();
    for r in removals {
        let keep = Path::new(&r.keep);
        let keep_meta = std::fs::symlink_metadata(long_path(keep));
        if !keep_meta.map(|m| m.is_file()).unwrap_or(false) {
            bail!("The copy to keep is missing: {}", r.keep);
        }
        let keep_hash = ops::hash_file(keep, cancel)?;
        let keep_id = file_identity(keep);
        for path in &r.remove {
            cancel.check()?;
            let p = Path::new(path);
            let mut refuse = |reason: &str| {
                refused.push(ops::Problem {
                    path: path.clone(),
                    reason: reason.into(),
                })
            };
            if keepers.contains(&path_key(path)) {
                refuse("This file is the copy being kept");
                continue;
            }
            let v = guard.check(path);
            if !v.is_open() {
                refuse(&format!("Protected: {}", v.reason));
                continue;
            }
            let Ok(meta) = std::fs::symlink_metadata(long_path(p)) else {
                refuse("It is no longer there");
                continue;
            };
            if !meta.is_file() {
                refuse("Not an ordinary file");
                continue;
            }
            if keep_id.is_some() && file_identity(p) == keep_id {
                refuse("Both names are the same file, so removing it frees nothing");
                continue;
            }
            match ops::hash_file(p, cancel) {
                Ok(h) if h == keep_hash => approved.push(Approved {
                    path: path.clone(),
                    size: meta.len(),
                    modified: crate::util::file_mtime(&meta),
                }),
                Ok(_) => refuse("The content is no longer identical"),
                Err(e) => refuse(&ops::plain_error(&e)),
            }
        }
    }
    Ok((approved, refused))
}

/// The file system's id, which is the same for hard links and for one file
/// reached through two different paths.
fn file_identity(path: &Path) -> Option<u64> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    let mut entries = Vec::new();
    winfs::list_dir(path.parent()?, &mut Vec::new(), &mut entries).ok()?;
    entries
        .into_iter()
        .find(|e| e.name.to_lowercase() == name)
        .map(|e| e.file_id)
        .filter(|&id| id != 0)
}

/// Move verified duplicates to the Recycle Bin, journalled so they can return.
pub fn remove(
    conn: &mut Connection,
    removals: &[Removal],
    guard: &Guard,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&ops::Progress),
) -> Result<ops::Outcome> {
    let (approved, refused) = verify_removal(removals, guard, cancel)?;
    let mut out = ops::Outcome {
        skipped: refused.len() as u64,
        problems: refused,
        ..Default::default()
    };
    if approved.is_empty() {
        bail!(
            "Nothing was removed. {}",
            out.problems.first().map(|p| p.reason.as_str()).unwrap_or("Nothing is selected")
        );
    }
    let batch = crate::journal::create_batch(
        conn,
        &format!("Removed {} duplicate files", approved.len()),
        "duplicates",
    )?;
    out.batch = batch;
    let total = approved.len() as u64;
    for (n, a) in approved.iter().enumerate() {
        if cancel.is_cancelled() {
            out.cancelled = true;
            break;
        }
        on_progress(&ops::Progress {
            done: n as u64,
            total,
            current: a.path.clone(),
        });
        let id = crate::journal::add_entry(
            conn, batch, "recycle", &a.path, "", a.size, a.modified, "started",
        )?;
        match ops::recycle_one(Path::new(&a.path)) {
            Ok(()) => {
                crate::journal::set_state(conn, id, "done", "")?;
                out.moved += 1;
                out.bytes += a.size;
                out.touched
                    .extend(Path::new(&a.path).parent().map(|p| p.to_path_buf()));
            }
            Err(e) => {
                let reason = ops::plain_error(&e);
                crate::journal::set_state(conn, id, "failed", &reason)?;
                out.failed += 1;
                out.problems.push(ops::Problem {
                    path: a.path.clone(),
                    reason,
                });
            }
        }
    }
    crate::journal::set_batch_status(
        conn,
        batch,
        if out.cancelled { "interrupted" } else { "done" },
    )?;
    out.touched.sort();
    out.touched.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn copy_names_are_recognised() {
        for yes in [r"D:\Copy of a.jpg", r"D:\a - Copy.jpg", r"D:\a (2).jpg"] {
            assert!(looks_like_copy(yes), "{yes}");
        }
        for no in [r"D:\a.jpg", r"D:\trip (Goa).jpg", r"D:\copyright.pdf"] {
            assert!(!looks_like_copy(no), "{no}");
        }
    }

    #[test]
    fn only_byte_identical_files_group_and_removal_is_reverified() {
        let d = crate::util::test_dir();
        let root = d.path().join("data");
        fs::create_dir_all(root.join("copy")).unwrap();
        let mut body = vec![5u8; 300_000];
        fs::write(root.join("a.bin"), &body).unwrap();
        fs::write(root.join("copy/b.bin"), &body).unwrap();
        // Same size, same start and end, different middle.
        body[150_000] = 6;
        fs::write(root.join("c.bin"), &body).unwrap();
        fs::hard_link(root.join("c.bin"), root.join("c-link.bin")).unwrap();
        let tree = crate::scan::scan(
            &root.to_string_lossy(),
            &Default::default(),
            &Cancel::new(),
            |_| {},
        )
        .unwrap();
        let conn = crate::db::open(&d.path().join("db")).unwrap();
        let guard = Guard::new(&[], &[d.path().to_string_lossy().into_owned()], None);
        let r = find(&conn, &tree, 0, 1, &guard, &Cancel::new(), |_| {}).unwrap();
        assert_eq!(r.total_groups, 1, "{:?}", r.groups);
        assert_eq!(r.wasted, 300_000);

        let p = |s: &str| root.join(s).to_string_lossy().into_owned();
        let removal = [Removal {
            keep: p("a.bin"),
            remove: vec![p(r"copy\b.bin"), p("c.bin"), p("a.bin")],
        }];
        let (ok, no) = verify_removal(&removal, &guard, &Cancel::new()).unwrap();
        assert_eq!(ok.len(), 1);
        assert_eq!(no.len(), 2);
        let links = [Removal {
            keep: p("c.bin"),
            remove: vec![p("c-link.bin")],
        }];
        let (ok, _) = verify_removal(&links, &guard, &Cancel::new()).unwrap();
        assert!(ok.is_empty());
    }
}
