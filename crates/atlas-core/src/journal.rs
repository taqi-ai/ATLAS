// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! A persistent record of every change, written before the change happens.

use crate::util::now_unix;
use rusqlite::{params, Connection, Row};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Batch {
    pub id: i64,
    pub title: String,
    /// organise | events | clean | duplicates
    pub kind: String,
    pub created: i64,
    /// running | done | interrupted | undone | partlyUndone
    pub status: String,
    pub done: i64,
    pub failed: i64,
    pub pending: i64,
    pub undoable: i64,
    pub bytes: i64,
    pub undone: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: i64,
    pub batch_id: i64,
    /// move | mkdir | recycle | delete
    pub action: String,
    pub src: String,
    pub dst: String,
    pub size: i64,
    pub mtime: i64,
    pub hash: String,
    /// planned | started | done | copied | failed | undoing | undone
    pub state: String,
    pub error: String,
    pub at: i64,
}

impl Entry {
    fn read(r: &Row) -> rusqlite::Result<Entry> {
        Ok(Entry {
            id: r.get(0)?,
            batch_id: r.get(1)?,
            action: r.get(2)?,
            src: r.get(3)?,
            dst: r.get(4)?,
            size: r.get(5)?,
            mtime: r.get(6)?,
            hash: r.get(7)?,
            state: r.get(8)?,
            error: r.get(9)?,
            at: r.get(10)?,
        })
    }
}

pub fn create_batch(c: &Connection, title: &str, kind: &str) -> rusqlite::Result<i64> {
    c.execute(
        "INSERT INTO batches(title, kind, created, status) VALUES (?1, ?2, ?3, 'running')",
        params![title, kind, now_unix()],
    )?;
    Ok(c.last_insert_rowid())
}

#[allow(clippy::too_many_arguments)]
pub fn add_entry(
    c: &Connection,
    batch: i64,
    action: &str,
    src: &str,
    dst: &str,
    size: u64,
    mtime: i64,
    state: &str,
) -> rusqlite::Result<i64> {
    c.execute(
        "INSERT INTO entries(batch_id, action, src, dst, size, mtime, state, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![batch, action, src, dst, size as i64, mtime, state, now_unix()],
    )?;
    Ok(c.last_insert_rowid())
}

pub fn set_state(c: &Connection, entry: i64, state: &str, error: &str) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE entries SET state = ?2, error = ?3, at = ?4 WHERE id = ?1",
        params![entry, state, error, now_unix()],
    )?;
    Ok(())
}

pub fn set_hash(c: &Connection, entry: i64, hash: &str) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE entries SET hash = ?2 WHERE id = ?1",
        params![entry, hash],
    )?;
    Ok(())
}

pub fn set_batch_status(c: &Connection, batch: i64, status: &str) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE batches SET status = ?2 WHERE id = ?1",
        params![batch, status],
    )?;
    Ok(())
}

pub fn entries(c: &Connection, batch: i64) -> rusqlite::Result<Vec<Entry>> {
    let mut q = c.prepare(
        "SELECT id, batch_id, action, src, dst, size, mtime, hash, state, error, at
         FROM entries WHERE batch_id = ?1 ORDER BY id",
    )?;
    let rows = q.query_map([batch], Entry::read)?;
    rows.collect()
}

pub fn batches(c: &Connection, limit: usize) -> rusqlite::Result<Vec<Batch>> {
    let mut q = c.prepare(
        "SELECT b.id, b.title, b.kind, b.created, b.status,
          COALESCE(SUM(e.action != 'mkdir' AND e.state IN ('done','copied')), 0),
          COALESCE(SUM(e.state = 'failed'), 0),
          COALESCE(SUM(e.state IN ('planned','started')), 0),
          COALESCE(SUM(e.action IN ('move','recycle') AND e.state IN ('done','copied')), 0),
          COALESCE(SUM(CASE WHEN e.action != 'mkdir' AND e.state IN ('done','copied')
                            THEN e.size ELSE 0 END), 0),
          COALESCE(SUM(e.action != 'mkdir' AND e.state = 'undone'), 0)
         FROM batches b LEFT JOIN entries e ON e.batch_id = b.id
         GROUP BY b.id ORDER BY b.id DESC LIMIT ?1",
    )?;
    let rows = q.query_map([limit as i64], |r| {
        Ok(Batch {
            id: r.get(0)?,
            title: r.get(1)?,
            kind: r.get(2)?,
            created: r.get(3)?,
            status: r.get(4)?,
            done: r.get(5)?,
            failed: r.get(6)?,
            pending: r.get(7)?,
            undoable: r.get(8)?,
            bytes: r.get(9)?,
            undone: r.get(10)?,
        })
    })?;
    rows.collect()
}
