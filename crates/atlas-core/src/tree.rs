// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! The storage index: every scanned file and folder in one arena.
//! A folder's children occupy one contiguous range of the arena.

use crate::classify::{category_of_dir, is_project_marker, Category, Kind, CATEGORIES, KINDS};
use crate::util::{extension_of, long_path};
use crate::winfs::{self, DirEntry};
use serde::{Deserialize, Serialize};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;

pub const ROOT: u32 = 0;
const NONE: u32 = u32::MAX;

pub const FLAG_DENIED: u16 = 1;
pub const FLAG_LINK: u16 = 2;
/// Another name for data already counted elsewhere (hard link).
pub const FLAG_HARDLINK: u16 = 4;
pub const FLAG_PROJECT: u16 = 8;
/// Removed since the scan. Ignored everywhere and dropped on compaction.
pub const FLAG_GONE: u16 = 16;

#[derive(Debug, Clone)]
pub struct Node {
    pub name: Box<str>,
    pub parent: u32,
    pub first_child: u32,
    pub child_count: u32,
    /// Logical bytes. For folders, the total of everything inside.
    pub size: u64,
    /// Bytes occupied on disk, with hard links counted once.
    pub allocated: u64,
    pub modified: i64,
    pub created: i64,
    pub attributes: u32,
    pub flags: u16,
    pub category: u8,
    pub kind: u8,
    pub files: u32,
    pub dirs: u32,
    pub file_id: u64,
}

impl Node {
    pub fn is_dir(&self) -> bool {
        self.attributes & winfs::ATTR_DIRECTORY != 0
    }
    pub fn gone(&self) -> bool {
        self.flags & FLAG_GONE != 0
    }
    pub fn kind(&self) -> Kind {
        Kind::from_u8(self.kind)
    }
    pub fn category(&self) -> Category {
        Category::from_u8(self.category)
    }
    /// Category used for grouping: a file in an ordinary location is described
    /// by what it is, a file in a system, app or game location by where it is.
    pub fn effective_category(&self) -> Category {
        let here = self.category();
        if self.is_dir() || here.is_sticky() {
            return here;
        }
        match self.kind() {
            Kind::Image | Kind::Video | Kind::Audio => Category::Media,
            Kind::Document => Category::Documents,
            _ => here,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skipped {
    pub path: String,
    pub reason: String,
}

/// What the scan could and could not see.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Coverage {
    pub denied: u64,
    pub links_not_followed: u64,
    pub other_errors: u64,
    pub cloud_only_files: u64,
    pub hard_link_duplicates: u64,
    /// The first entries only; the counters above are complete.
    pub examples: Vec<Skipped>,
    pub cancelled: bool,
    /// Used bytes on the volume, set when a whole drive was scanned.
    pub volume_used: Option<u64>,
}

impl Coverage {
    pub fn complete(&self) -> bool {
        !self.cancelled && self.denied == 0 && self.other_errors == 0
    }
    pub fn note(&mut self, path: String, reason: impl Into<String>) {
        if self.examples.len() < 500 {
            self.examples.push(Skipped {
                path,
                reason: reason.into(),
            });
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub root: String,
    pub scanned_at: i64,
    pub duration_ms: u64,
    pub coverage: Coverage,
}

#[derive(Debug, Clone)]
pub struct Tree {
    pub meta: Meta,
    pub nodes: Vec<Node>,
}

impl Tree {
    pub fn new(root: &str) -> Tree {
        let name = crate::util::strip_verbatim(root);
        let cat = root_category(&name);
        Tree {
            meta: Meta {
                root: name.clone(),
                scanned_at: crate::util::now_unix(),
                duration_ms: 0,
                coverage: Coverage::default(),
            },
            nodes: vec![Node {
                name: name.into_boxed_str(),
                parent: NONE,
                first_child: 0,
                child_count: 0,
                size: 0,
                allocated: 0,
                modified: 0,
                created: 0,
                attributes: winfs::ATTR_DIRECTORY,
                flags: 0,
                category: cat as u8,
                kind: Kind::Other as u8,
                files: 0,
                dirs: 0,
                file_id: 0,
            }],
        }
    }

    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.get(id as usize).filter(|n| !n.gone())
    }

    /// Append the listing of folder `dir`. Returns the new node ids in order.
    pub fn add_children(&mut self, dir: u32, entries: &[DirEntry]) -> std::ops::Range<u32> {
        let start = self.nodes.len() as u32;
        let (parent_cat, parent_name, at_root) = {
            let d = &self.nodes[dir as usize];
            let n = d.name.to_string();
            (d.category(), n, d.parent == NONE && is_drive_root(&d.name))
        };
        let project = !at_root && entries.iter().any(|e| is_project_marker(&e.name));
        if project && (!parent_cat.is_sticky() || parent_cat == Category::Temporary) {
            self.nodes[dir as usize].category = Category::Projects as u8;
            self.nodes[dir as usize].flags |= FLAG_PROJECT;
        }
        let inherited = self.nodes[dir as usize].category();
        for e in entries {
            let mut flags = 0u16;
            if e.is_link() {
                flags |= FLAG_LINK;
            }
            // A system, app, game or project location owns everything below it.
            let category = if e.is_dir() {
                match category_of_dir(&e.name, &parent_name, at_root) {
                    Some(c) if !inherited.is_sticky() || c == Category::Temporary => c,
                    _ => inherited,
                }
            } else {
                inherited
            };
            let kind = if e.is_dir() {
                Kind::Other
            } else {
                Kind::of_extension(&extension_of(&e.name))
            };
            let category = if at_root && !e.is_dir() && e.attributes & winfs::ATTR_SYSTEM != 0 {
                Category::System
            } else {
                category
            };
            let own = !e.is_dir() && !e.is_link();
            self.nodes.push(Node {
                name: e.name.clone().into_boxed_str(),
                parent: dir,
                first_child: 0,
                child_count: 0,
                size: if own { e.size } else { 0 },
                allocated: if own { e.allocated } else { 0 },
                modified: e.modified,
                created: e.created,
                attributes: e.attributes,
                flags,
                category: category as u8,
                kind: kind as u8,
                files: 0,
                dirs: 0,
                file_id: e.file_id,
            });
        }
        let d = &mut self.nodes[dir as usize];
        d.first_child = start;
        d.child_count = entries.len() as u32;
        start..self.nodes.len() as u32
    }

    /// Roll file totals up into folders. Children always follow their parent
    /// in the arena, so one backwards pass is enough.
    pub fn aggregate(&mut self) {
        for n in &mut self.nodes {
            if n.is_dir() {
                n.size = 0;
                n.allocated = 0;
                n.files = 0;
                n.dirs = 0;
            }
        }
        for i in (1..self.nodes.len()).rev() {
            let (parent, size, alloc, files, dirs, modified) = {
                let n = &self.nodes[i];
                if n.gone() {
                    continue;
                }
                let (f, d) = if n.is_dir() {
                    (n.files, n.dirs + 1)
                } else {
                    (1, 0)
                };
                (n.parent as usize, n.size, n.allocated, f, d, n.modified)
            };
            if let Some(p) = self.nodes.get_mut(parent) {
                p.size += size;
                p.allocated += alloc;
                p.files += files;
                p.dirs += dirs;
                p.modified = p.modified.max(modified);
            }
        }
    }

    pub fn children(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        let (start, count) = self
            .node(id)
            .map(|n| (n.first_child, n.child_count))
            .unwrap_or((0, 0));
        (start..start + count).filter(|&c| !self.nodes[c as usize].gone())
    }

    pub fn path(&self, id: u32) -> String {
        let mut parts = Vec::new();
        let mut cur = id;
        while cur != NONE {
            let n = &self.nodes[cur as usize];
            parts.push(&*n.name);
            cur = n.parent;
        }
        parts.reverse();
        let mut s = parts[0].to_string();
        for p in &parts[1..] {
            if !s.ends_with('\\') {
                s.push('\\');
            }
            s.push_str(p);
        }
        s
    }

    /// Ancestors from the root down to and including `id`.
    pub fn chain(&self, id: u32) -> Vec<u32> {
        let mut v = Vec::new();
        let mut cur = id;
        while cur != NONE && (cur as usize) < self.nodes.len() {
            v.push(cur);
            cur = self.nodes[cur as usize].parent;
        }
        v.reverse();
        v
    }

    pub fn find(&self, path: &str) -> Option<u32> {
        let want = crate::util::path_key(path);
        let root = crate::util::path_key(&self.meta.root);
        if want == root {
            return Some(ROOT);
        }
        if !crate::util::is_within(&want, &root) {
            return None;
        }
        let mut cur = ROOT;
        for part in want[root.len()..].split('\\').filter(|p| !p.is_empty()) {
            cur = self
                .children(cur)
                .find(|&c| self.nodes[c as usize].name.to_lowercase() == part)?;
        }
        Some(cur)
    }

    /// Visit every live node under `id` (excluding `id`).
    pub fn walk(&self, id: u32, mut f: impl FnMut(u32, &Node) -> bool) {
        let mut stack: Vec<u32> = self.children(id).collect();
        while let Some(i) = stack.pop() {
            let n = &self.nodes[i as usize];
            if f(i, n) && n.is_dir() {
                stack.extend(self.children(i));
            }
        }
    }

    /// The `limit` largest files under `id` that pass `filter`.
    pub fn largest_files(
        &self,
        id: u32,
        limit: usize,
        filter: impl Fn(u32, &Node) -> bool,
    ) -> Vec<u32> {
        use std::cmp::Reverse;
        let mut heap = std::collections::BinaryHeap::with_capacity(limit + 1);
        self.walk(id, |i, n| {
            if !n.is_dir() && n.allocated > 0 && filter(i, n) {
                heap.push(Reverse((n.allocated, i)));
                if heap.len() > limit {
                    heap.pop();
                }
            }
            true
        });
        let mut v: Vec<_> = heap.into_iter().map(|Reverse(x)| x).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        v.into_iter().map(|(_, i)| i).collect()
    }

    /// Bytes on disk and file counts per kind and per category under `id`.
    pub fn breakdown(&self, id: u32) -> (Vec<Slice>, Vec<Slice>) {
        let mut kinds = [(0u64, 0u64); KINDS.len()];
        let mut cats = [(0u64, 0u64); CATEGORIES.len()];
        self.walk(id, |_, n| {
            if !n.is_dir() {
                let k = &mut kinds[n.kind() as usize];
                k.0 += n.allocated;
                k.1 += 1;
                let c = &mut cats[n.effective_category() as usize];
                c.0 += n.allocated;
                c.1 += 1;
            }
            true
        });
        let slice = |key: String, label: &str, v: (u64, u64)| Slice {
            key,
            label: label.to_string(),
            bytes: v.0,
            files: v.1,
        };
        let key = |v: serde_json::Value| v.as_str().unwrap_or_default().to_string();
        let mut k: Vec<Slice> = KINDS
            .iter()
            .map(|&k| {
                slice(
                    key(serde_json::json!(k)),
                    k.label(),
                    kinds[k as usize],
                )
            })
            .filter(|s| s.files > 0)
            .collect();
        let mut c: Vec<Slice> = CATEGORIES
            .iter()
            .map(|&c| {
                slice(
                    key(serde_json::json!(c)),
                    c.label(),
                    cats[c as usize],
                )
            })
            .filter(|s| s.files > 0)
            .collect();
        k.sort_by(|a, b| b.bytes.cmp(&a.bytes));
        c.sort_by(|a, b| b.bytes.cmp(&a.bytes));
        (k, c)
    }

    /// Mark a node and everything inside it as removed and update totals.
    pub fn remove(&mut self, id: u32) {
        if id == ROOT || self.node(id).is_none() {
            return;
        }
        let (size, alloc, files, dirs, mut parent) = {
            let n = &self.nodes[id as usize];
            let (f, d) = if n.is_dir() {
                (n.files, n.dirs + 1)
            } else {
                (1, 0)
            };
            (n.size, n.allocated, f, d, n.parent)
        };
        let mut stack = vec![id];
        while let Some(i) = stack.pop() {
            stack.extend(self.children(i));
            self.nodes[i as usize].flags |= FLAG_GONE;
        }
        while parent != NONE {
            let p = &mut self.nodes[parent as usize];
            p.size = p.size.saturating_sub(size);
            p.allocated = p.allocated.saturating_sub(alloc);
            p.files = p.files.saturating_sub(files);
            p.dirs = p.dirs.saturating_sub(dirs);
            parent = p.parent;
        }
    }

    /// Replace the contents of folder `id` with a fresh scan of that folder.
    pub fn graft(&mut self, id: u32, sub: &Tree) {
        let old: Vec<u32> = self.children(id).collect();
        for c in old {
            self.remove(c);
        }
        let mut queue = std::collections::VecDeque::from([(ROOT, id)]);
        while let Some((from, to)) = queue.pop_front() {
            let start = self.nodes.len() as u32;
            let mut count = 0;
            for c in sub.children(from) {
                let mut n = sub.nodes[c as usize].clone();
                n.parent = to;
                n.first_child = 0;
                n.child_count = 0;
                // Keep the ownership of the enclosing location.
                let outer = self.nodes[to as usize].category();
                if outer.is_sticky() && n.category() != Category::Temporary {
                    n.category = outer as u8;
                }
                if n.is_dir() {
                    queue.push_back((c, start + count));
                }
                self.nodes.push(n);
                count += 1;
            }
            let t = &mut self.nodes[to as usize];
            t.first_child = start;
            t.child_count = count;
        }
        self.aggregate();
        if self.garbage() > self.nodes.len() / 5 {
            self.compact();
        }
    }

    fn garbage(&self) -> usize {
        self.nodes.iter().filter(|n| n.gone()).count()
    }

    /// Rebuild the arena without removed nodes. Node ids change.
    pub fn compact(&mut self) {
        let mut nodes = vec![self.nodes[0].clone()];
        let mut queue = std::collections::VecDeque::from([(ROOT, ROOT)]);
        while let Some((old, new)) = queue.pop_front() {
            let start = nodes.len() as u32;
            let mut count = 0;
            for c in self.children(old) {
                let mut n = self.nodes[c as usize].clone();
                n.parent = new;
                n.first_child = 0;
                n.child_count = 0;
                if n.is_dir() {
                    queue.push_back((c, start + count));
                }
                nodes.push(n);
                count += 1;
            }
            nodes[new as usize].first_child = start;
            nodes[new as usize].child_count = count;
        }
        self.nodes = nodes;
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        let tmp = file.with_extension("tmp");
        {
            let mut w = BufWriter::with_capacity(1 << 20, std::fs::File::create(long_path(&tmp))?);
            w.write_all(MAGIC)?;
            let meta = serde_json::to_vec(&self.meta)?;
            w.write_all(&(meta.len() as u32).to_le_bytes())?;
            w.write_all(&meta)?;
            w.write_all(&(self.nodes.len() as u32).to_le_bytes())?;
            for n in &self.nodes {
                w.write_all(&(n.name.len() as u16).to_le_bytes())?;
                w.write_all(n.name.as_bytes())?;
                for v in [n.parent, n.first_child, n.child_count, n.attributes, n.files, n.dirs] {
                    w.write_all(&v.to_le_bytes())?;
                }
                for v in [n.size, n.allocated, n.file_id] {
                    w.write_all(&v.to_le_bytes())?;
                }
                w.write_all(&n.modified.to_le_bytes())?;
                w.write_all(&n.created.to_le_bytes())?;
                w.write_all(&n.flags.to_le_bytes())?;
                w.write_all(&[n.category, n.kind])?;
            }
            w.into_inner()?.sync_all()?;
        }
        std::fs::rename(long_path(&tmp), long_path(file))
    }

    /// What a snapshot is about, without reading all of it.
    pub fn peek(file: &Path) -> io::Result<Meta> {
        let mut r = BufReader::new(std::fs::File::open(long_path(file))?);
        let mut magic = [0u8; 8];
        r.read_exact(&mut magic)?;
        let len = read_u32(&mut r)? as usize;
        if &magic != MAGIC || len > 16 << 20 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Not a scan snapshot",
            ));
        }
        let mut meta = vec![0u8; len];
        r.read_exact(&mut meta)?;
        Ok(serde_json::from_slice(&meta)?)
    }

    pub fn load(file: &Path) -> io::Result<Tree> {
        let bad = |m: &str| io::Error::new(io::ErrorKind::InvalidData, m.to_string());
        let mut r = BufReader::with_capacity(1 << 20, std::fs::File::open(long_path(file))?);
        let length = r.get_ref().metadata()?.len();
        let mut magic = [0u8; 8];
        r.read_exact(&mut magic)?;
        if &magic != MAGIC {
            return Err(bad("Not a scan snapshot, or made by a different version"));
        }
        let meta_len = read_u32(&mut r)? as u64;
        if meta_len > length {
            return Err(bad("Damaged snapshot"));
        }
        let mut meta = vec![0u8; meta_len as usize];
        r.read_exact(&mut meta)?;
        let meta: Meta = serde_json::from_slice(&meta)?;
        let count = read_u32(&mut r)? as u64;
        // Each node takes at least 70 bytes.
        if count == 0 || count > length / 70 + 1 {
            return Err(bad("Damaged snapshot"));
        }
        let mut nodes = Vec::with_capacity(count as usize);
        for i in 0..count {
            let mut l = [0u8; 2];
            r.read_exact(&mut l)?;
            let mut name = vec![0u8; u16::from_le_bytes(l) as usize];
            r.read_exact(&mut name)?;
            let name = String::from_utf8(name).map_err(|_| bad("Damaged name"))?;
            let mut u = [0u32; 6];
            for v in &mut u {
                *v = read_u32(&mut r)?;
            }
            let mut q = [0u64; 5];
            for v in &mut q {
                let mut b = [0u8; 8];
                r.read_exact(&mut b)?;
                *v = u64::from_le_bytes(b);
            }
            let mut tail = [0u8; 4];
            r.read_exact(&mut tail)?;
            let (parent, first_child, child_count) = (u[0], u[1], u[2]);
            let parent_ok = if i == 0 {
                parent == NONE
            } else {
                (parent as u64) < i
            };
            let children_ok = child_count == 0
                || ((first_child as u64) > i && first_child as u64 + child_count as u64 <= count);
            if !parent_ok || !children_ok {
                return Err(bad("Damaged snapshot links"));
            }
            nodes.push(Node {
                name: name.into_boxed_str(),
                parent,
                first_child,
                child_count,
                attributes: u[3],
                files: u[4],
                dirs: u[5],
                size: q[0],
                allocated: q[1],
                file_id: q[2],
                modified: q[3] as i64,
                created: q[4] as i64,
                flags: u16::from_le_bytes([tail[0], tail[1]]),
                category: tail[2],
                kind: tail[3],
            });
        }
        Ok(Tree { meta, nodes })
    }
}

const MAGIC: &[u8; 8] = b"ATLTREE1";

fn read_u32(r: &mut impl Read) -> io::Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Slice {
    pub key: String,
    pub label: String,
    pub bytes: u64,
    pub files: u64,
}

fn is_drive_root(path: &str) -> bool {
    path.len() == 3 && path.ends_with(":\\")
}

/// Category of a scan that starts below the drive root.
fn root_category(path: &str) -> Category {
    let parts: Vec<&str> = path.split('\\').filter(|p| !p.is_empty()).collect();
    let mut cat = Category::Other;
    for (i, part) in parts.iter().enumerate().skip(1) {
        if let Some(c) = category_of_dir(part, parts[i - 1], i == 1) {
            if !cat.is_sticky() || c == Category::Temporary {
                cat = c;
            }
        }
    }
    cat
}
