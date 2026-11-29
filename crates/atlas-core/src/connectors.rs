// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Optional integration with other tools through versioned JSON files.
//! The contract is documented in docs/CONNECTORS.md. Other applications never
//! need this app's database.

use crate::media;
use crate::util;
use anyhow::{bail, Result};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const SCHEMA: &str = "atlas.media-manifest";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Asset {
    pub asset_id: String,
    pub media_type: String,
    pub path: String,
    pub title: String,
    pub creator: String,
    pub source: String,
    pub duration_ms: u64,
    pub captured_at: String,
    pub format: String,
    pub artwork_path: String,
    pub tags: Vec<String>,
    pub collections: Vec<String>,
    pub size: u64,
    /// `blake3:<hex>` when computed.
    pub checksum: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Manifest {
    pub schema: String,
    pub schema_version: u32,
    pub generator: String,
    pub generated_at: String,
    pub assets: Vec<Asset>,
}

/// Stable for a file as long as it is not edited, wherever it is moved.
pub fn asset_id(path: &str, size: u64, modified: i64) -> String {
    let name = util::file_name_of(path).to_lowercase();
    let h = blake3::hash(format!("{name}|{size}|{modified}").as_bytes()).to_hex();
    format!("atlas1-{}", &h[..32])
}

pub fn export(conn: &Connection, file: &Path) -> Result<u64> {
    let mut assets = Vec::new();
    let mut offset = 0;
    loop {
        let page = media::query(
            conn,
            &media::Query {
                offset,
                limit: 5000,
                sort: "oldest".into(),
                ..Default::default()
            },
        )?;
        if page.items.is_empty() {
            break;
        }
        offset += page.items.len() as u64;
        for m in page.items {
            let mut collections = Vec::new();
            if !m.event.is_empty() {
                collections.push(if m.sub_event.is_empty() {
                    m.event.clone()
                } else {
                    format!("{}/{}", m.event, m.sub_event)
                });
            }
            assets.push(Asset {
                asset_id: asset_id(&m.path, m.size, m.modified),
                media_type: m.kind,
                title: Path::new(&m.name)
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                format: util::extension_of(&m.name),
                duration_ms: m.duration_ms,
                // Wall clock time at capture, with no time zone claimed.
                captured_at: m
                    .taken
                    .filter(|_| m.taken_source != "modified")
                    .map(|t| crate::dates::from_wall(t).format("%Y-%m-%dT%H:%M:%S").to_string())
                    .unwrap_or_default(),
                collections,
                size: m.size,
                path: m.path,
                ..Default::default()
            });
        }
    }
    let count = assets.len() as u64;
    let manifest = Manifest {
        schema: SCHEMA.into(),
        schema_version: VERSION,
        generator: format!("ATLAS {}", env!("CARGO_PKG_VERSION")),
        generated_at: chrono::Utc::now().to_rfc3339(),
        assets,
    };
    let out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(util::long_path(file))?;
    serde_json::to_writer_pretty(std::io::BufWriter::new(out), &manifest)?;
    Ok(count)
}

/// Add collection labels from another tool's manifest to media already in the
/// library. It adds no files and changes none.
pub fn import(conn: &mut Connection, file: &Path) -> Result<u64> {
    let meta = std::fs::metadata(util::long_path(file))?;
    if meta.len() > 256 * 1024 * 1024 {
        bail!("This manifest is too large");
    }
    let manifest: Manifest = serde_json::from_slice(&std::fs::read(util::long_path(file))?)?;
    if manifest.schema != SCHEMA {
        bail!("This is not a media manifest");
    }
    if manifest.schema_version > VERSION {
        bail!("This manifest was made by a newer version");
    }
    let tx = conn.transaction()?;
    let mut changed = 0;
    for a in manifest.assets {
        let Some(c) = a.collections.first() else {
            continue;
        };
        let (event, sub) = c.split_once('/').unwrap_or((c, ""));
        changed += tx.execute(
            "UPDATE media SET event=?2, sub_event=?3 WHERE key=?1 AND event=''",
            params![util::path_key(&a.path), event, sub],
        )? as u64;
    }
    tx.commit()?;
    Ok(changed)
}
