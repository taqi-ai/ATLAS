// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Parallel, read-only directory scanner.

use crate::tree::{Tree, FLAG_DENIED, FLAG_HARDLINK, ROOT};
use crate::util::{path_key, Cancel};
use crate::winfs::{self, DirEntry};
use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Performance {
    /// Few threads at background priority.
    Battery,
    #[default]
    Balanced,
    Fast,
}

impl Performance {
    pub fn threads(self) -> usize {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        match self {
            Performance::Battery => 1,
            Performance::Balanced => (cores / 2).clamp(2, 8),
            Performance::Fast => cores.clamp(4, 24),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub performance: Performance,
    /// Folders to leave out entirely.
    pub exclude: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub current: String,
    pub elapsed_ms: u64,
    /// Share of the volume's used space seen so far. Only for whole drives.
    pub fraction: Option<f64>,
    pub skipped: u64,
}

struct State {
    tree: Tree,
    queue: Vec<(u32, PathBuf)>,
    active: usize,
    seen_ids: HashSet<u64>,
    progress: Progress,
    done: bool,
}

pub fn scan(
    root: &str,
    opts: &Options,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&Progress),
) -> anyhow::Result<Tree> {
    let started = Instant::now();
    let mut root = crate::util::strip_verbatim(root).replace('/', "\\");
    if root.len() == 2 && root.ends_with(':') {
        root.push('\\');
    } else if root.len() > 3 {
        root = root.trim_end_matches('\\').to_string();
    }
    let root_path = PathBuf::from(&root);
    if !root_path.is_absolute() {
        bail!("Choose a full path, for example D:\\Photos");
    }
    let meta = std::fs::metadata(crate::util::long_path(&root_path))
        .with_context(|| format!("Cannot open {root}"))?;
    if !meta.is_dir() {
        bail!("{root} is not a folder");
    }
    // Fail early with a clear message if the root itself cannot be listed.
    let mut probe = Vec::new();
    winfs::list_dir(&root_path, &mut Vec::new(), &mut probe)
        .with_context(|| format!("Cannot list {root}"))?;
    drop(probe);

    let mut tree = Tree::new(&root);
    if root.len() == 3 {
        tree.meta.coverage.volume_used =
            winfs::disk_space(&root_path).map(|(t, f)| t.saturating_sub(f));
    }
    let used = tree.meta.coverage.volume_used;
    let exclude: HashSet<String> = opts.exclude.iter().map(|p| path_key(p)).collect();

    let state = Mutex::new(State {
        tree,
        queue: vec![(ROOT, root_path)],
        active: 0,
        seen_ids: HashSet::new(),
        progress: Progress::default(),
        done: false,
    });
    let wake = Condvar::new();
    let finished = Condvar::new();

    std::thread::scope(|scope| {
        for _ in 0..opts.performance.threads() {
            scope.spawn(|| worker(&state, &wake, &finished, opts, &exclude, cancel));
        }
        // The calling thread reports progress until the workers are done.
        let mut guard = state.lock().unwrap();
        while !guard.done {
            let (g, _) = finished
                .wait_timeout(guard, Duration::from_millis(150))
                .unwrap();
            guard = g;
            let mut p = guard.progress.clone();
            drop(guard);
            p.elapsed_ms = started.elapsed().as_millis() as u64;
            p.fraction = used
                .filter(|&u| u > 0)
                .map(|u| (p.bytes as f64 / u as f64).min(0.99));
            on_progress(&p);
            guard = state.lock().unwrap();
        }
    });

    let state = state.into_inner().unwrap();
    let mut tree = state.tree;
    tree.meta.coverage.cancelled = cancel.is_cancelled();
    tree.aggregate();
    tree.meta.duration_ms = started.elapsed().as_millis() as u64;
    Ok(tree)
}

fn worker(
    state: &Mutex<State>,
    wake: &Condvar,
    finished: &Condvar,
    opts: &Options,
    exclude: &HashSet<String>,
    cancel: &Cancel,
) {
    if opts.performance == Performance::Battery {
        winfs::enter_background_mode();
    }
    let mut buf = Vec::new();
    let mut entries: Vec<DirEntry> = Vec::new();
    loop {
        let (id, path) = {
            let mut s = state.lock().unwrap();
            loop {
                if cancel.is_cancelled() || (s.queue.is_empty() && s.active == 0) {
                    s.done = true;
                    wake.notify_all();
                    finished.notify_all();
                    return;
                }
                if let Some(job) = s.queue.pop() {
                    s.active += 1;
                    break job;
                }
                s = wake.wait_timeout(s, Duration::from_millis(100)).unwrap().0;
            }
        };

        let listing = winfs::list_dir(&path, &mut buf, &mut entries);

        let mut guard = state.lock().unwrap();
        let s = &mut *guard;
        s.active -= 1;
        match listing {
            Ok(()) => {
                if !exclude.is_empty() {
                    entries.retain(|e| {
                        !e.is_dir()
                            || !exclude.contains(&path_key(&path.join(&e.name).to_string_lossy()))
                    });
                }
                let range = s.tree.add_children(id, &entries);
                s.progress.folders += 1;
                for (child, e) in range.zip(entries.iter()) {
                    if e.is_link() {
                        s.tree.meta.coverage.links_not_followed += 1;
                        let p = path.join(&e.name).to_string_lossy().into_owned();
                        s.tree
                            .meta
                            .coverage
                            .note(p, "Link to another location, not followed");
                        s.progress.skipped += 1;
                    } else if e.is_dir() {
                        s.queue.push((child, path.join(&e.name)));
                    } else {
                        s.progress.files += 1;
                        if winfs::is_cloud_only(e.attributes) {
                            s.tree.meta.coverage.cloud_only_files += 1;
                        }
                        // Count each file's disk space once however many
                        // names point at it.
                        if e.file_id != 0 && e.allocated > 0 && !s.seen_ids.insert(e.file_id) {
                            let n = &mut s.tree.nodes[child as usize];
                            n.allocated = 0;
                            n.flags |= FLAG_HARDLINK;
                            s.tree.meta.coverage.hard_link_duplicates += 1;
                        } else {
                            s.progress.bytes += e.allocated;
                        }
                    }
                }
                s.progress.current = path.to_string_lossy().into_owned();
            }
            Err(err) => {
                let denied = err.kind() == std::io::ErrorKind::PermissionDenied;
                if denied {
                    s.tree.meta.coverage.denied += 1;
                    s.tree.nodes[id as usize].flags |= FLAG_DENIED;
                } else {
                    s.tree.meta.coverage.other_errors += 1;
                }
                let reason = if denied {
                    "Windows denied access".to_string()
                } else {
                    err.to_string()
                };
                s.tree
                    .meta
                    .coverage
                    .note(path.to_string_lossy().into_owned(), reason);
                s.progress.skipped += 1;
            }
        }
        drop(guard);
        wake.notify_all();
    }
}

/// Scan one folder again and merge the result into an existing index.
pub fn refresh(
    tree: &mut Tree,
    folder: &Path,
    opts: &Options,
    cancel: &Cancel,
) -> anyhow::Result<()> {
    // Walk up until we reach a folder that still exists and is in the index.
    let mut p = Some(folder.to_path_buf());
    while let Some(cur) = p {
        if let Some(id) = tree.find(&cur.to_string_lossy()) {
            if crate::util::long_path(&cur).is_dir() {
                let sub = scan(&cur.to_string_lossy(), opts, cancel, |_| {})?;
                cancel.check()?;
                tree.graft(id, &sub);
                return Ok(());
            }
        }
        p = cur.parent().map(Path::to_path_buf);
    }
    bail!("That folder is not part of this scan")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn run(p: &Path) -> Tree {
        scan(
            &p.to_string_lossy(),
            &Options::default(),
            &Cancel::new(),
            |_| {},
        )
        .unwrap()
    }

    #[test]
    fn totals_match_what_was_written() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("a/b/empty")).unwrap();
        fs::write(d.path().join("a/one.bin"), vec![1u8; 5000]).unwrap();
        fs::write(d.path().join("a/b/two.jpg"), vec![2u8; 70_000]).unwrap();
        for i in 0..1500 {
            fs::write(d.path().join(format!("a/b/f{i}.txt")), b"x").unwrap();
        }
        let t = run(d.path());
        assert_eq!(t.nodes[0].size, 5000 + 70_000 + 1500);
        assert_eq!(t.nodes[0].files, 1502);
        assert_eq!(t.nodes[0].dirs, 3);
        assert!(t.meta.coverage.complete());
        let two = t.find(&d.path().join("A/B/TWO.JPG").to_string_lossy()).unwrap();
        assert_eq!(t.nodes[two as usize].size, 70_000);
        assert_eq!(t.largest_files(0, 1, |_, _| true), vec![two]);
    }

    #[test]
    fn junctions_are_not_followed_and_hard_links_count_once() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("real")).unwrap();
        fs::write(d.path().join("real/big.bin"), vec![7u8; 100_000]).unwrap();
        fs::hard_link(d.path().join("real/big.bin"), d.path().join("real/again.bin")).unwrap();
        // A junction needs no special privilege, unlike a symbolic link.
        let ok = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(d.path().join("loop"))
            .arg(d.path())
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "could not create a junction");
        let t = run(d.path());
        assert_eq!(t.meta.coverage.links_not_followed, 1);
        assert_eq!(t.meta.coverage.hard_link_duplicates, 1);
        assert!(t.nodes[0].allocated < 150_000);
        assert_eq!(t.nodes[0].size, 200_000);
    }

    #[test]
    fn snapshot_round_trip_and_refresh() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("keep")).unwrap();
        fs::write(d.path().join("keep/a.txt"), b"hello").unwrap();
        let mut t = run(d.path());
        let snap = d.path().join("snap.bin");
        t.save(&snap).unwrap();
        let loaded = Tree::load(&snap).unwrap();
        assert_eq!(loaded.nodes.len(), t.nodes.len());
        assert_eq!(loaded.nodes[0].size, 5);
        fs::remove_file(&snap).unwrap();

        fs::write(d.path().join("keep/b.txt"), b"world!!").unwrap();
        refresh(&mut t, &d.path().join("keep"), &Options::default(), &Cancel::new()).unwrap();
        assert_eq!(t.nodes[0].size, 12);
        assert_eq!(t.nodes[0].files, 2);
        t.compact();
        assert_eq!(t.nodes[0].size, 12);
        assert!(Tree::load(&d.path().join("keep/a.txt")).is_err());
    }

    #[test]
    fn project_folders_are_recognised() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("app/src")).unwrap();
        fs::write(d.path().join("app/package.json"), b"{}").unwrap();
        fs::write(d.path().join("app/src/logo.png"), b"png").unwrap();
        let t = run(d.path());
        let logo = t.find(&d.path().join("app/src/logo.png").to_string_lossy()).unwrap();
        assert_eq!(
            t.nodes[logo as usize].effective_category(),
            crate::classify::Category::Projects
        );
    }
}
