// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
// Before-and-after folder structures for a preview.

import { folderOf, within } from "./format";
import type { PlanItem } from "./types";

export interface FolderRow {
  path: string;
  name: string;
  depth: number;
  /** Files sitting directly in this folder. */
  files: number;
}

/**
 * Folders holding the given files, indented under their shared ancestors.
 * `pick` chooses which side of a move to show.
 */
export function structure(items: PlanItem[], pick: "source" | "dest"): FolderRow[] {
  const direct = new Map<string, number>();
  for (const i of items) {
    const f = folderOf(i[pick]);
    direct.set(f, (direct.get(f) ?? 0) + 1);
  }
  if (!direct.size) return [];
  const folders = [...direct.keys()];
  // The deepest folder that contains everything.
  let base = folders[0];
  while (base && !folders.every((f) => within(f, base))) {
    const up = folderOf(base);
    base = up === base ? "" : up;
  }
  const all = new Set<string>();
  for (const f of folders) {
    let cur = f;
    while (cur && (!base || within(cur, base))) {
      all.add(cur);
      const up = folderOf(cur);
      if (up === cur) break;
      cur = up;
    }
  }
  // Sorting by parts keeps children directly under their parent.
  const key = (p: string) => p.toLowerCase().replace(/\\/g, "\u0001");
  const depthOf = (p: string) => p.split("\\").filter(Boolean).length;
  const root = base ? depthOf(base) : 1;
  return [...all]
    .sort((a, b) => (key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0))
    .map((path) => ({
      path,
      name: path === base || depthOf(path) <= root ? path : path.slice(path.lastIndexOf("\\") + 1),
      depth: Math.max(0, depthOf(path) - root),
      files: direct.get(path) ?? 0,
    }));
}
