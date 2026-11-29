// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Optional on-device AI. Nothing here runs unless the user turns it on, and
//! nothing here can move or delete a file: a model only returns text, which is
//! validated before the engine uses it.

pub mod catalog;
pub mod download;
mod grounding;
pub mod planner;
pub mod runtime;
