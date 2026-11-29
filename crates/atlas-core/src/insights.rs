// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Questions about a scanned drive: what is large, old, empty or odd, and how
//! it changed. Read only.

use crate::classify::{Category, Kind};
use crate::media::Com;
use crate::tree::{Tree, FLAG_DENIED, FLAG_LINK, ROOT};
use crate::util::{self, extension_of, human_size, long_path, Cancel};
use crate::winfs;
use anyhow::Result;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: u32,
    pub path: String,
    pub name: String,
    pub size: u64,
    pub modified: i64,
    pub note: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Statement {
    /// A plain sentence about the drive.
    pub text: String,
    pub folder: Option<u32>,
    pub bytes: u64,
}

fn row(tree: &Tree, id: u32, note: String) -> Row {
    let n = &tree.nodes[id as usize];
    Row {
        id,
        path: tree.path(id),
        name: n.name.to_string(),
        size: n.allocated,
        modified: n.modified,
        note,
    }
}

/// Folders the user can act on: not Windows, programs, games or projects.
fn personal(c: Category) -> bool {
    !matches!(
        c,
        Category::System | Category::Apps | Category::AppData | Category::Games | Category::Projects
    )
}

pub fn largest_files(tree: &Tree, under: u32, limit: usize) -> Vec<Row> {
    tree.largest_files(under, limit, |_, _| true)
        .into_iter()
        .map(|i| row(tree, i, tree.nodes[i as usize].effective_category().label().into()))
        .collect()
}

/// Large folders, preferring the deepest one that explains the size, so the
/// list is not just a chain of parents.
pub fn largest_folders(tree: &Tree, under: u32, limit: usize) -> Vec<Row> {
    let total = tree.node(under).map(|n| n.allocated).unwrap_or(0);
    let floor = (total / 500).max(1);
    let mut found = Vec::new();
    tree.walk(under, |i, n| {
        if !n.is_dir() || n.allocated < floor {
            return false;
        }
        let dominated = tree.children(i).any(|c| {
            let c = &tree.nodes[c as usize];
            c.is_dir() && c.allocated > n.allocated / 10 * 8
        });
        if !dominated {
            found.push(i);
        }
        true
    });
    found.sort_by_key(|&i| std::cmp::Reverse(tree.nodes[i as usize].allocated));
    found.truncate(limit);
    found
        .into_iter()
        .map(|i| {
            let n = &tree.nodes[i as usize];
            row(tree, i, format!("{} files", n.files))
        })
        .collect()
}

/// Large personal files not modified for a long time. Not the same as unused:
/// Windows does not reliably record when a file was last opened.
pub fn old_files(tree: &Tree, under: u32, years: i64, min_size: u64, limit: usize) -> Vec<Row> {
    let cutoff = util::now_unix() - years * 365 * 86_400;
    tree.largest_files(under, limit, |_, n| {
        personal(n.category())
            && n.size >= min_size
            && n.modified > 0
            && n.modified < cutoff
            && n.created < cutoff
    })
    .into_iter()
    .map(|i| row(tree, i, "Not changed for a long time".into()))
    .collect()
}

pub fn empty_folders(tree: &Tree, under: u32, limit: usize) -> Vec<Row> {
    let mut out = Vec::new();
    tree.walk(under, |i, n| {
        if !n.is_dir() {
            return false;
        }
        if !personal(n.category())
            || n.attributes & (winfs::ATTR_HIDDEN | winfs::ATTR_SYSTEM) != 0
            || n.flags & (FLAG_LINK | FLAG_DENIED) != 0
        {
            return false;
        }
        // Report only the top of a tree that holds no files at all.
        if n.files == 0 && out.len() < limit && !has_unread(tree, i) {
            out.push(row(
                tree,
                i,
                if n.dirs == 0 {
                    "Empty".into()
                } else {
                    format!("Holds {} empty folders", n.dirs)
                },
            ));
            return false;
        }
        true
    });
    out
}

fn has_unread(tree: &Tree, id: u32) -> bool {
    let mut unread = false;
    tree.walk(id, |_, n| {
        unread |= n.flags & (FLAG_DENIED | FLAG_LINK) != 0;
        !unread
    });
    unread
}

/// Files whose content says they are something else than their name says.
pub fn wrong_extensions(
    tree: &Tree,
    under: u32,
    limit: usize,
    cancel: &Cancel,
) -> Result<Vec<Row>> {
    let mut candidates = Vec::new();
    tree.walk(under, |i, n| {
        if n.is_dir() {
            return personal(n.category()) && n.category() != Category::Temporary;
        }
        if matches!(
            n.kind(),
            Kind::Image | Kind::Video | Kind::Audio | Kind::Document | Kind::Archive
        ) && n.size > 0
            && !winfs::is_cloud_only(n.attributes)
        {
            candidates.push(i);
        }
        true
    });
    candidates.truncate(40_000);
    let mut out = Vec::new();
    for i in candidates {
        cancel.check()?;
        if out.len() >= limit {
            break;
        }
        let path = tree.path(i);
        let Ok(mut f) = std::fs::File::open(long_path(Path::new(&path))) else {
            continue;
        };
        let mut head = [0u8; 512];
        let Ok(n) = std::io::Read::read(&mut f, &mut head) else {
            continue;
        };
        let Some(found) = infer::get(&head[..n]) else {
            continue;
        };
        let ext = extension_of(&path);
        if let Some(note) = mismatch(&ext, found.extension()) {
            out.push(row(tree, i, note));
        }
    }
    Ok(out)
}

/// Only mismatches worth a person's attention.
fn mismatch(ext: &str, real: &str) -> Option<String> {
    if matches!(real, "exe" | "dll" | "elf") && !matches!(ext, "exe" | "dll") {
        return Some(format!(
            "Named .{ext} but it is a program. Do not open it unless you trust it"
        ));
    }
    let class = |e: &str| Kind::of_extension(e);
    let (a, b) = (class(ext), class(real));
    // Office documents and many app formats are zip files inside.
    if b == Kind::Archive && a != Kind::Image && a != Kind::Video {
        return None;
    }
    // Containers shared by audio and video.
    let media = |k| matches!(k, Kind::Video | Kind::Audio);
    if a == b || (media(a) && media(b)) || b == Kind::Other {
        return None;
    }
    Some(format!("Named .{ext} but the content is .{real}"))
}

/// Shortcuts whose target no longer exists.
pub fn broken_shortcuts(tree: &Tree, under: u32, limit: usize, cancel: &Cancel) -> Result<Vec<Row>> {
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH};
    let mut links = Vec::new();
    tree.walk(under, |i, n| {
        if n.is_dir() {
            return n.category() != Category::System;
        }
        if extension_of(&n.name) == "lnk" {
            links.push(i);
        }
        true
    });
    let _com = Com::init();
    let mut out = Vec::new();
    for i in links.into_iter().take(20_000) {
        cancel.check()?;
        if out.len() >= limit {
            break;
        }
        let path = tree.path(i);
        let name = HSTRING::from(path.as_str());
        // SAFETY: COM is initialised and the buffer is valid for its length.
        // Resolve is never called, so nothing is searched for or changed.
        let target = unsafe {
            (|| -> windows::core::Result<String> {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                link.cast::<IPersistFile>()?
                    .Load(PCWSTR(name.as_ptr()), STGM_READ)?;
                let mut buf = [0u16; 1024];
                link.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                Ok(String::from_utf16_lossy(&buf[..end]))
            })()
        };
        let Ok(target) = target else { continue };
        let b = target.as_bytes();
        // Only local fixed paths can be judged. Network, removable and shell
        // targets may be fine even when absent now.
        if b.len() < 3 || b[1] != b':' || target.contains('%') {
            continue;
        }
        let root = &target[..3];
        if !winfs::list_drives()
            .iter()
            .any(|d| d.root.eq_ignore_ascii_case(root) && matches!(d.kind.as_str(), "system" | "data"))
        {
            continue;
        }
        if matches!(Path::new(&target).try_exists(), Ok(false)) {
            out.push(row(tree, i, format!("Points to {target}, which is missing")));
        }
    }
    Ok(out)
}

/// A few useful sentences about the drive, each tied to a folder to explore.
pub fn statements(tree: &Tree) -> Vec<Statement> {
    let mut out = Vec::new();
    let total = tree.nodes[ROOT as usize].allocated.max(1);
    let (kinds, cats) = tree.breakdown(ROOT);
    for c in cats.iter().take(3) {
        if c.bytes * 20 < total {
            continue;
        }
        let advice = match c.key.as_str() {
            "games" => "Game launchers manage these, so move or remove games from inside the launcher.",
            "apps" => "Remove programs you no longer use from Settings > Apps.",
            "system" => "Windows needs these. Use Windows Storage settings for old update files.",
            "projects" => "These are development projects and are left alone.",
            "appData" => "Programs keep their own data here. Clean Up only touches known safe caches.",
            "media" => "You can browse them in Libraries or organise them.",
            "downloads" => "Check Downloads for installers and files you no longer need.",
            "temporary" => "See Clean Up for what is safe to remove.",
            _ => "Explore them to see what they are.",
        };
        out.push(Statement {
            text: format!("{}: {}. {advice}", c.label, human_size(c.bytes)),
            folder: None,
            bytes: c.bytes,
        });
    }
    for r in largest_folders(tree, ROOT, 40) {
        if out.len() >= 8 {
            break;
        }
        if !personal(tree.nodes[r.id as usize].category()) {
            continue;
        }
        let (k, _) = tree.breakdown(r.id);
        let Some(top) = k.first() else { continue };
        let share = top.bytes * 100 / r.size.max(1);
        if share < 60 {
            continue;
        }
        let big = tree
            .largest_files(r.id, 10_000, |_, n| n.allocated > 2 << 30)
            .len();
        let extra = if big > 1 {
            format!(" {big} files are larger than 2 GB.")
        } else {
            String::new()
        };
        out.push(Statement {
            text: format!(
                "{} holds {}, mostly {}.{extra}",
                r.path,
                human_size(r.size),
                top.label.to_lowercase()
            ),
            folder: Some(r.id),
            bytes: r.size,
        });
    }
    if let Some(v) = kinds.iter().find(|k| k.key == "installer").filter(|k| k.bytes > 1 << 30) {
        out.push(Statement {
            text: format!(
                "Installers add up to {}. They can usually be downloaded again.",
                human_size(v.bytes)
            ),
            folder: None,
            bytes: v.bytes,
        });
    }
    out
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub at: i64,
    pub bytes: u64,
    pub files: u64,
    pub top: Vec<(String, u64)>,
}

/// Remember the totals of a complete scan so changes can be shown later.
pub fn record(conn: &Connection, tree: &Tree) -> Result<()> {
    if tree.meta.coverage.cancelled {
        return Ok(());
    }
    let mut top: Vec<(String, u64)> = tree
        .children(ROOT)
        .filter(|&c| tree.nodes[c as usize].is_dir())
        .map(|c| {
            let n = &tree.nodes[c as usize];
            (n.name.to_string(), n.allocated)
        })
        .collect();
    top.sort_by(|a, b| b.1.cmp(&a.1));
    top.truncate(40);
    let root = util::path_key(&tree.meta.root);
    conn.execute(
        "INSERT INTO history(root, at, bytes, files, top) VALUES (?1,?2,?3,?4,?5)",
        params![
            root,
            tree.meta.scanned_at,
            tree.nodes[0].allocated as i64,
            tree.nodes[0].files,
            serde_json::to_string(&top)?
        ],
    )?;
    conn.execute(
        "DELETE FROM history WHERE root=?1 AND id NOT IN
         (SELECT id FROM history WHERE root=?1 ORDER BY at DESC, id DESC LIMIT 60)",
        [root],
    )?;
    Ok(())
}

pub fn history(conn: &Connection, root: &str) -> Result<Vec<Snapshot>> {
    let mut q = conn.prepare(
        "SELECT at, bytes, files, top FROM history WHERE root=?1 ORDER BY at, id",
    )?;
    let rows = q.query_map([util::path_key(root)], |r| {
        Ok(Snapshot {
            at: r.get(0)?,
            bytes: r.get::<_, i64>(1)? as u64,
            files: r.get::<_, i64>(2)? as u64,
            top: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mismatches_that_matter() {
        assert!(mismatch("jpg", "exe").is_some());
        assert!(mismatch("jpg", "png").is_none());
        assert!(mismatch("mp4", "pdf").is_some());
        assert!(mismatch("docx", "zip").is_none());
        assert!(mismatch("m4a", "mp4").is_none());
    }

    #[test]
    fn empty_folders_and_history() {
        let d = crate::util::test_dir();
        let root = d.path().join("r");
        std::fs::create_dir_all(root.join("hollow/inner")).unwrap();
        std::fs::create_dir_all(root.join("full")).unwrap();
        std::fs::write(root.join("full/a.jpg"), b"MZ\x90\x00 not really a picture").unwrap();
        let t = crate::scan::scan(
            &root.to_string_lossy(),
            &Default::default(),
            &Cancel::new(),
            |_| {},
        )
        .unwrap();
        // The scan root lives under a temporary folder; judge it as ordinary.
        let mut t = t;
        for n in &mut t.nodes {
            n.category = Category::Other as u8;
        }
        let e = empty_folders(&t, ROOT, 10);
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].name, "hollow");
        assert_eq!(wrong_extensions(&t, ROOT, 10, &Cancel::new()).unwrap().len(), 1);
        let conn = crate::db::open(&d.path().join("db")).unwrap();
        record(&conn, &t).unwrap();
        record(&conn, &t).unwrap();
        assert_eq!(history(&conn, &t.meta.root).unwrap().len(), 2);
    }
}
