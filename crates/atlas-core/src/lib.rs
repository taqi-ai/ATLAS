// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! ATLAS engine. No user interface code lives here.

pub mod ai;
pub mod classify;
pub mod cleanup;
pub mod connectors;
pub mod dates;
pub mod db;
pub mod dupes;
pub mod events;
pub mod explain;
pub mod insights;
pub mod journal;
pub mod media;
pub mod ops;
pub mod organize;
pub mod plan;
pub mod protect;
pub mod scan;
pub mod settings;
pub mod similar;
pub mod thumbs;
mod thumbs_native;
pub mod tree;
pub mod util;
pub mod winfs;

pub use rusqlite;
