// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! A preview of changes. Nothing here modifies the file system.

use crate::protect::{Guard, Level};
use crate::util::{file_mtime, is_within, long_path, path_key};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Bucket {
    /// Confident and safe to run.
    Ready,
    /// The engine is unsure. Runs only if the user selects it.
    Review,
    /// The destination is taken.
    Conflict,
    /// Protected, missing or changed. Cannot run.
    Blocked,
    /// Already where it belongs.
    InPlace,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: u32,
    pub source: String,
    pub dest: String,
    pub size: u64,
    pub modified: i64,
    pub reason: String,
    pub confidence: f32,
    /// Heading in the preview, for example "Saira Wedding / Mehndi".
    pub group: String,
    pub bucket: Bucket,
    #[serde(default)]
    pub note: String,
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub title: String,
    /// organise | events | duplicates
    pub kind: String,
    pub destination: String,
    pub items: Vec<Item>,
    /// Files that were looked at but deliberately left alone, with the reason.
    pub left_alone: Vec<LeftAlone>,
    pub left_alone_total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeftAlone {
    pub path: String,
    pub reason: String,
}

pub const READY_CONFIDENCE: f32 = 0.7;

impl Plan {
    pub fn new(title: &str, kind: &str, destination: &str) -> Plan {
        Plan {
            title: title.into(),
            kind: kind.into(),
            destination: destination.into(),
            ..Default::default()
        }
    }

    pub fn leave(&mut self, path: &str, reason: &str) {
        self.left_alone_total += 1;
        if self.left_alone.len() < 1000 {
            self.left_alone.push(LeftAlone {
                path: path.into(),
                reason: reason.into(),
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push(
        &mut self,
        source: String,
        dest: String,
        size: u64,
        modified: i64,
        confidence: f32,
        group: String,
        reason: String,
    ) {
        let id = self.items.len() as u32;
        let bucket = if confidence >= READY_CONFIDENCE {
            Bucket::Ready
        } else {
            Bucket::Review
        };
        self.items.push(Item {
            id,
            source,
            dest,
            size,
            modified,
            reason,
            confidence,
            group,
            bucket,
            note: String::new(),
            selected: bucket == Bucket::Ready,
        });
    }

    /// Check every item against the disk and the protection rules.
    pub fn validate(&mut self, guard: &Guard) {
        let mut claimed: HashSet<String> = HashSet::new();
        for item in &mut self.items {
            let base = if item.confidence >= READY_CONFIDENCE {
                Bucket::Ready
            } else {
                Bucket::Review
            };
            let (bucket, note) = match check(item, guard) {
                Check::InPlace => (Bucket::InPlace, "Already in the right place".to_string()),
                Check::Blocked(why) => (Bucket::Blocked, why),
                Check::Taken(why) => (Bucket::Conflict, why),
                Check::Free => {
                    if claimed.insert(path_key(&item.dest)) {
                        (base, String::new())
                    } else {
                        (
                            Bucket::Conflict,
                            "Another file in this plan has the same destination".to_string(),
                        )
                    }
                }
            };
            let changed = bucket != item.bucket;
            item.bucket = bucket;
            item.note = note;
            if matches!(bucket, Bucket::Blocked | Bucket::Conflict | Bucket::InPlace) {
                item.selected = false;
            } else if changed {
                item.selected = bucket == Bucket::Ready;
            }
        }
    }

    /// Give conflicting files a numbered name so both copies are kept.
    pub fn keep_both(&mut self, guard: &Guard) {
        let mut claimed: HashSet<String> = self
            .items
            .iter()
            .filter(|i| matches!(i.bucket, Bucket::Ready | Bucket::Review))
            .map(|i| path_key(&i.dest))
            .collect();
        for item in self.items.iter_mut() {
            if item.bucket != Bucket::Conflict {
                continue;
            }
            let dest = Path::new(&item.dest);
            let (Some(parent), Some(name)) = (dest.parent(), dest.file_name()) else {
                continue;
            };
            let name = name.to_string_lossy().into_owned();
            let (stem, ext) = match name.rfind('.') {
                Some(i) if i > 0 => name.split_at(i),
                _ => (name.as_str(), ""),
            };
            for n in 2..10_000 {
                let candidate = parent.join(format!("{stem} ({n}){ext}"));
                let key = path_key(&candidate.to_string_lossy());
                if !claimed.contains(&key) && !long_path(&candidate).exists() {
                    claimed.insert(key);
                    item.dest = candidate.to_string_lossy().into_owned();
                    break;
                }
            }
        }
        self.validate(guard);
    }
}

enum Check {
    Free,
    InPlace,
    Taken(String),
    Blocked(String),
}

fn check(item: &Item, guard: &Guard) -> Check {
    if item.source == item.dest {
        return Check::InPlace;
    }
    let meta = match std::fs::symlink_metadata(long_path(Path::new(&item.source))) {
        Ok(m) => m,
        Err(_) => return Check::Blocked("The file is no longer there".into()),
    };
    if !meta.is_file() {
        return Check::Blocked("Only ordinary files are moved".into());
    }
    use std::os::windows::fs::MetadataExt;
    if crate::winfs::is_cloud_only(meta.file_attributes()) {
        return Check::Blocked("Stored in the cloud only. Moving it would download it".into());
    }
    if meta.len() != item.size || file_mtime(&meta) != item.modified {
        return Check::Blocked("The file changed since this preview was made".into());
    }
    for (path, what) in [(&item.source, "Source"), (&item.dest, "Destination")] {
        let v = guard.check(path);
        if v.level != Level::Open {
            return Check::Blocked(format!("{what} is protected: {}", v.reason));
        }
    }
    if is_within(&item.dest, &item.source) {
        return Check::Blocked("A file cannot be moved inside itself".into());
    }
    let dest = long_path(Path::new(&item.dest));
    let case_only = path_key(&item.source) == path_key(&item.dest);
    if !case_only {
        if let Ok(m) = std::fs::symlink_metadata(&dest) {
            return Check::Taken(if m.is_file() && m.len() == item.size {
                "A file with this name and size already exists there".into()
            } else {
                "A different file or folder already has this name".into()
            });
        }
        // A file where a folder is needed would stop the move.
        let mut p = Path::new(&item.dest).parent();
        while let Some(dir) = p {
            if long_path(dir).is_file() {
                return Check::Taken(format!("A file is in the way of the folder {}", dir.display()));
            }
            p = dir.parent();
        }
    }
    Check::Free
}
