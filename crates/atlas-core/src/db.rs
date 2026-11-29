// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! SQLite storage for the journal, media index, hashes, history and events.

use anyhow::{bail, Context};
use rusqlite::Connection;
use std::path::Path;

const VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS batches (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  title TEXT NOT NULL,
  kind TEXT NOT NULL,
  created INTEGER NOT NULL,
  status TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS entries (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  batch_id INTEGER NOT NULL REFERENCES batches(id),
  action TEXT NOT NULL,
  src TEXT NOT NULL,
  dst TEXT NOT NULL,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  hash TEXT NOT NULL DEFAULT '',
  state TEXT NOT NULL,
  error TEXT NOT NULL DEFAULT '',
  at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS entries_batch ON entries(batch_id, id);
CREATE TABLE IF NOT EXISTS media (
  key TEXT PRIMARY KEY,
  path TEXT NOT NULL,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  kind TEXT NOT NULL,
  taken INTEGER,
  taken_source TEXT NOT NULL,
  width INTEGER NOT NULL,
  height INTEGER NOT NULL,
  duration_ms INTEGER NOT NULL,
  camera TEXT NOT NULL,
  phash INTEGER,
  event TEXT NOT NULL DEFAULT '',
  sub_event TEXT NOT NULL DEFAULT '',
  added INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS media_taken ON media(taken);
CREATE TABLE IF NOT EXISTS hashes (
  key TEXT PRIMARY KEY,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  full TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS history (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  root TEXT NOT NULL,
  at INTEGER NOT NULL,
  bytes INTEGER NOT NULL,
  files INTEGER NOT NULL,
  top TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
  name TEXT PRIMARY KEY,
  spec TEXT NOT NULL,
  updated INTEGER NOT NULL
);
";

pub fn open(file: &Path) -> anyhow::Result<Connection> {
    let conn = Connection::open(file)
        .with_context(|| format!("Cannot open the database {}", file.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(10))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    // The journal must survive a power cut.
    conn.pragma_update(None, "synchronous", "FULL")?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > VERSION {
        bail!("This data was written by a newer version of ATLAS");
    }
    conn.execute_batch(SCHEMA)?;
    conn.pragma_update(None, "user_version", VERSION)?;
    Ok(conn)
}
