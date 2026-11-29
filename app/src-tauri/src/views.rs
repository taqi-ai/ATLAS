// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Read-only views over the storage index.

use crate::state::{blocking, share, task, App, Inner, Loaded};
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use atlas_core::classify::{Category, Kind};
use atlas_core::tree::{Coverage, Slice, Tree, FLAG_DENIED, FLAG_LINK, ROOT};
use atlas_core::util::human_size;
use atlas_core::{explain as explainer, insights, scan as scanner};
use std::sync::{Arc, RwLock};
use tauri::{AppHandle, State};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    root: String,
    scanned_at: i64,
    duration_ms: u64,
    size: u64,
    files: u32,
    folders: u32,
    coverage: Coverage,
    complete: bool,
    stale: bool,
    kinds: Vec<Slice>,
    categories: Vec<Slice>,
    statements: Vec<insights::Statement>,
    top: Vec<Entry>,
    notes: Vec<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    id: u32,
    name: String,
    path: String,
    size: u64,
    logical: u64,
    modified: i64,
    is_folder: bool,
    files: u32,
    kind: Kind,
    category: Category,
    denied: bool,
    link: bool,
}

fn entry(tree: &Tree, id: u32) -> Entry {
    let n = &tree.nodes[id as usize];
    Entry {
        id,
        name: n.name.to_string(),
        path: tree.path(id),
        size: n.allocated,
        logical: n.size,
        modified: n.modified,
        is_folder: n.is_dir(),
        files: n.files,
        kind: n.kind(),
        category: n.effective_category(),
        denied: n.flags & FLAG_DENIED != 0,
        link: n.flags & FLAG_LINK != 0,
    }
}

fn read<T>(
    inner: &Inner,
    root: &str,
    f: impl FnOnce(&Tree, bool) -> Result<T>,
) -> Result<T> {
    let shared: Arc<RwLock<Loaded>> = inner.tree(root)?;
    let loaded = shared.read().unwrap_or_else(|e| e.into_inner());
    f(&loaded.tree, loaded.stale)
}

fn node_or_root(tree: &Tree, id: u32) -> u32 {
    if tree.node(id).is_some() {
        id
    } else {
        ROOT
    }
}

fn summarise(tree: &Tree, stale: bool) -> Summary {
    let n = &tree.nodes[0];
    let (kinds, categories) = tree.breakdown(ROOT);
    let mut top: Vec<u32> = tree.children(ROOT).collect();
    top.sort_by_key(|&i| std::cmp::Reverse(tree.nodes[i as usize].allocated));
    top.truncate(12);
    let c = &tree.meta.coverage;
    let mut notes = Vec::new();
    if let Some(used) = c.volume_used {
        let unexplained = used.saturating_sub(n.allocated);
        if unexplained > used / 50 && unexplained > 1 << 30 {
            notes.push(format!(
                "Windows reports {} more in use than this scan can see. Restore points, file system records and folders that could not be opened account for such space.",
                human_size(unexplained)
            ));
        }
    }
    for s in &categories {
        if s.key == "games" && s.bytes > 5 << 30 {
            notes.push(format!(
                "{} of games here are managed by game launchers. Leave their folders where they are, and move or remove games from inside the launcher.",
                human_size(s.bytes)
            ));
        }
    }
    Summary {
        root: tree.meta.root.clone(),
        scanned_at: tree.meta.scanned_at,
        duration_ms: tree.meta.duration_ms,
        size: n.allocated,
        files: n.files,
        folders: n.dirs,
        complete: c.complete(),
        coverage: c.clone(),
        stale,
        kinds,
        categories,
        statements: insights::statements(tree),
        top: top.into_iter().map(|i| entry(tree, i)).collect(),
        notes,
    }
}

#[tauri::command]
pub async fn scan(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    root: String,
) -> Result<Summary, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let tree = scanner::scan(&root, &inner.scan_options(), cancel, |p| {
            let note = format!(
                "{} files, {}, {} s",
                p.files,
                human_size(p.bytes),
                p.elapsed_ms / 1000
            );
            report.send(note, p.current.clone(), p.fraction);
        })?;
        // A cancelled scan is shown but never replaces a complete one on disk.
        if !tree.meta.coverage.cancelled {
            report.send("Saving", "", share(1, 1));
            tree.save(&inner.paths.snapshot_for(&tree.meta.root))?;
            insights::record(&inner.conn()?, &tree)?;
        }
        let summary = summarise(&tree, false);
        let key = atlas_core::util::path_key(&tree.meta.root);
        crate::state::lock(&inner.trees)
            .insert(key, Arc::new(RwLock::new(Loaded { tree, stale: false })));
        Ok(summary)
    })
    .await
}

#[tauri::command]
pub async fn summary(state: State<'_, App>, root: String) -> Result<Summary, String> {
    let app = state.inner().clone();
    blocking(move || read(&app.0, &root, |t, stale| Ok(summarise(t, stale)))).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Box_ {
    /// Missing for groups and for the "smaller items" box.
    id: Option<u32>,
    name: String,
    size: u64,
    files: u64,
    is_folder: bool,
    /// Colour group: a category or a kind key.
    group: String,
    /// Set for pictures and videos, so a preview can be drawn.
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    children: Vec<Box_>,
}

fn preview_path(tree: &Tree, id: u32) -> Option<String> {
    let n = &tree.nodes[id as usize];
    (!n.is_dir()
        && matches!(n.kind(), Kind::Image | Kind::Video)
        && !atlas_core::winfs::is_cloud_only(n.attributes))
    .then(|| tree.path(id))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Map {
    crumbs: Vec<(u32, String)>,
    node: Entry,
    map: Box_,
    stale: bool,
}

fn key<T: Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

/// Folder hierarchy, keeping only boxes large enough to see.
fn nest(tree: &Tree, id: u32, floor: u64, depth: u32, budget: &mut usize) -> Box_ {
    let n = &tree.nodes[id as usize];
    let mut out = Box_ {
        id: Some(id),
        name: n.name.to_string(),
        size: n.allocated,
        files: if n.is_dir() { n.files as u64 } else { 1 },
        is_folder: n.is_dir(),
        group: key(n.effective_category()),
        path: preview_path(tree, id),
        children: vec![],
    };
    if !n.is_dir() || depth == 0 {
        return out;
    }
    let mut kids: Vec<u32> = tree
        .children(id)
        .filter(|&c| tree.nodes[c as usize].allocated > 0)
        .collect();
    kids.sort_by_key(|&c| std::cmp::Reverse(tree.nodes[c as usize].allocated));
    let (mut rest_size, mut rest_count) = (0u64, 0u64);
    for c in kids {
        let size = tree.nodes[c as usize].allocated;
        if size < floor || *budget == 0 {
            rest_size += size;
            rest_count += 1;
        } else {
            *budget -= 1;
            out.children
                .push(nest(tree, c, floor, depth - 1, budget));
        }
    }
    if rest_count > 0 && !out.children.is_empty() {
        out.children.push(Box_ {
            id: None,
            name: format!("{rest_count} smaller items"),
            size: rest_size,
            files: rest_count,
            is_folder: false,
            group: "small".into(),
            path: None,
            children: vec![],
        });
    }
    out
}

/// Files grouped by type or by purpose, largest shown individually.
fn grouped(tree: &Tree, id: u32, by_kind: bool) -> Box_ {
    let (kinds, cats) = tree.breakdown(id);
    let slices = if by_kind { kinds } else { cats };
    let group_of = |n: &atlas_core::tree::Node| {
        if by_kind {
            key(n.kind())
        } else {
            key(n.effective_category())
        }
    };
    let mut children = Vec::new();
    for s in &slices {
        let largest = tree.largest_files(id, 60, |_, n| group_of(n) == s.key);
        let floor = s.bytes / 300;
        let mut files = Vec::new();
        let mut shown = 0;
        for f in largest {
            let n = &tree.nodes[f as usize];
            if n.allocated < floor {
                break;
            }
            shown += n.allocated;
            files.push(Box_ {
                id: Some(f),
                name: n.name.to_string(),
                size: n.allocated,
                files: 1,
                is_folder: false,
                group: s.key.clone(),
                path: preview_path(tree, f),
                children: vec![],
            });
        }
        let shown_count = files.len() as u64;
        if s.bytes > shown {
            files.push(Box_ {
                id: None,
                name: format!("{} smaller files", s.files - shown_count),
                size: s.bytes - shown,
                files: s.files - shown_count,
                is_folder: false,
                group: s.key.clone(),
                path: None,
                children: vec![],
            });
        }
        children.push(Box_ {
            id: None,
            name: s.label.clone(),
            size: s.bytes,
            files: s.files,
            is_folder: true,
            group: s.key.clone(),
            path: None,
            children: files,
        });
    }
    let n = &tree.nodes[id as usize];
    Box_ {
        id: Some(id),
        name: n.name.to_string(),
        size: n.allocated,
        files: n.files as u64,
        is_folder: true,
        group: key(n.effective_category()),
        path: None,
        children,
    }
}

#[tauri::command]
pub async fn treemap(
    state: State<'_, App>,
    root: String,
    node: u32,
    mode: String,
    depth: u32,
) -> Result<Map, String> {
    let app = state.inner().clone();
    blocking(move || {
        read(&app.0, &root, |tree, stale| {
            let id = node_or_root(tree, node);
            let map = match mode.as_str() {
                "kind" => grouped(tree, id, true),
                "category" => grouped(tree, id, false),
                _ => {
                    let floor = (tree.nodes[id as usize].allocated / 2500).max(1);
                    nest(tree, id, floor, depth.clamp(1, 5), &mut 2500)
                }
            };
            Ok(Map {
                crumbs: tree
                    .chain(id)
                    .into_iter()
                    .map(|i| (i, tree.nodes[i as usize].name.to_string()))
                    .collect(),
                node: entry(tree, id),
                map,
                stale,
            })
        })
    })
    .await
}

/// Sub-folders of a folder, for the folder tree.
#[tauri::command]
pub async fn folders(state: State<'_, App>, root: String, node: u32) -> Result<Vec<Entry>, String> {
    let app = state.inner().clone();
    blocking(move || {
        read(&app.0, &root, |tree, _| {
            let mut ids: Vec<u32> = tree
                .children(node_or_root(tree, node))
                .filter(|&i| tree.nodes[i as usize].is_dir())
                .collect();
            ids.sort_by_key(|&i| std::cmp::Reverse(tree.nodes[i as usize].allocated));
            ids.truncate(500);
            Ok(ids.into_iter().map(|i| entry(tree, i)).collect())
        })
    })
    .await
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ListQuery {
    search: String,
    kind: String,
    min_size: u64,
    /// Only items not changed for this many days.
    older_days: i64,
    /// size | name | modified
    sort: String,
    ascending: bool,
    /// Look in sub-folders too.
    deep: bool,
    offset: usize,
    limit: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listing {
    rows: Vec<Entry>,
    total: usize,
    bytes: u64,
    crumbs: Vec<(u32, String)>,
}

#[tauri::command]
pub async fn list(
    state: State<'_, App>,
    root: String,
    node: u32,
    query: ListQuery,
) -> Result<Listing, String> {
    let app = state.inner().clone();
    blocking(move || {
        read(&app.0, &root, |tree, _| {
            let id = node_or_root(tree, node);
            let q = query;
            let needle = q.search.trim().to_lowercase();
            let cutoff = atlas_core::util::now_unix() - q.older_days * 86_400;
            let deep = q.deep || !needle.is_empty();
            let filtering = deep && (!q.kind.is_empty() || q.min_size > 0 || q.older_days > 0);
            let accept = |n: &atlas_core::tree::Node| {
                (needle.is_empty() || n.name.to_lowercase().contains(&needle))
                    && (q.kind.is_empty() || (!n.is_dir() && key(n.kind()) == q.kind))
                    && n.allocated >= q.min_size
                    && (q.older_days == 0 || (n.modified > 0 && n.modified < cutoff))
            };
            let mut ids = Vec::new();
            if deep {
                tree.walk(id, |i, n| {
                    // A deep list shows files; folders appear when searched for.
                    if accept(n) && (!n.is_dir() || (!needle.is_empty() && !filtering)) {
                        ids.push(i);
                    }
                    true
                });
            } else {
                ids.extend(tree.children(id).filter(|&i| accept(&tree.nodes[i as usize])));
            }
            // In a deep list a folder's files may also be listed, so only
            // files are added up there.
            let bytes = ids
                .iter()
                .map(|&i| &tree.nodes[i as usize])
                .filter(|n| !deep || !n.is_dir())
                .map(|n| n.allocated)
                .sum();
            match q.sort.as_str() {
                "name" => ids.sort_by_cached_key(|&i| tree.nodes[i as usize].name.to_lowercase()),
                "modified" => ids.sort_unstable_by_key(|&i| tree.nodes[i as usize].modified),
                _ => ids.sort_unstable_by_key(|&i| tree.nodes[i as usize].allocated),
            }
            if !q.ascending {
                ids.reverse();
            }
            let total = ids.len();
            let limit = q.limit.clamp(1, 5000);
            Ok(Listing {
                rows: ids
                    .into_iter()
                    .skip(q.offset)
                    .take(limit)
                    .map(|i| entry(tree, i))
                    .collect(),
                total,
                bytes,
                crumbs: tree
                    .chain(id)
                    .into_iter()
                    .map(|i| (i, tree.nodes[i as usize].name.to_string()))
                    .collect(),
            })
        })
    })
    .await
}

#[tauri::command]
pub async fn explain(
    state: State<'_, App>,
    root: String,
    node: u32,
) -> Result<explainer::Explanation, String> {
    let app = state.inner().clone();
    blocking(move || {
        let guard = app.0.guard();
        read(&app.0, &root, |tree, _| {
            explainer::explain(tree, node, &guard).ok_or_else(|| anyhow!("It is no longer there"))
        })
    })
    .await
}

#[tauri::command]
pub async fn refresh(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    root: String,
    node: u32,
) -> Result<(), String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, report| {
        let shared = inner.tree(&root)?;
        let folder = {
            let loaded = shared.read().unwrap_or_else(|e| e.into_inner());
            loaded.tree.path(node_or_root(&loaded.tree, node))
        };
        report.send("Reading the folder again", folder.clone(), None);
        let sub = scanner::scan(&folder, &inner.scan_options(), cancel, |p| {
            report.send(format!("{} files", p.files), p.current.clone(), None);
        })?;
        cancel.check()?;
        let mut loaded = shared.write().unwrap_or_else(|e| e.into_inner());
        let id = loaded
            .tree
            .find(&folder)
            .ok_or_else(|| anyhow!("The folder is no longer in the scan"))?;
        loaded.tree.graft(id, &sub);
        if id == ROOT {
            loaded.stale = false;
        }
        loaded.tree.save(&inner.paths.snapshot_for(&root))?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn forget_scan(state: State<'_, App>, root: String) -> Result<(), String> {
    let app = state.inner().clone();
    blocking(move || {
        crate::state::lock(&app.0.trees).remove(&atlas_core::util::path_key(&root));
        // Removes only the app's own index file.
        let file = app.0.paths.snapshot_for(&root);
        if file.exists() {
            std::fs::remove_file(file)?;
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn insight(
    app: AppHandle,
    state: State<'_, App>,
    task_id: u64,
    root: String,
    which: String,
) -> Result<Vec<insights::Row>, String> {
    task(app, state.inner().clone(), task_id, move |inner, cancel, _| {
        read(inner, &root, |tree, _| {
            Ok(match which.as_str() {
                "files" => insights::largest_files(tree, ROOT, 200),
                "folders" => insights::largest_folders(tree, ROOT, 100),
                "old" => insights::old_files(tree, ROOT, 2, 50 << 20, 200),
                "empty" => insights::empty_folders(tree, ROOT, 500),
                "shortcuts" => insights::broken_shortcuts(tree, ROOT, 300, cancel)?,
                "extensions" => insights::wrong_extensions(tree, ROOT, 200, cancel)?,
                other => return Err(anyhow!("Unknown insight {other}")),
            })
        })
    })
    .await
}

#[tauri::command]
pub async fn history(
    state: State<'_, App>,
    root: String,
) -> Result<Vec<insights::Snapshot>, String> {
    let app = state.inner().clone();
    blocking(move || insights::history(&app.0.conn()?, &root)).await
}
