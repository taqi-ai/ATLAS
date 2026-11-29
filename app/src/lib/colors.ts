// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
// A colour belongs to a thing, never to its rank, so it does not change when
// the view is filtered.

const CATEGORY: Record<string, string> = {
  games: "--c1",
  media: "--c2",
  projects: "--c3",
  appData: "--c4",
  apps: "--c5",
  // Small groups of the user's own files share the neutral colour.
  documents: "--c0",
  downloads: "--c0",
  cloud: "--c6",
  temporary: "--c7",
  system: "--c8",
  other: "--c0",
};

const KIND: Record<string, string> = {
  video: "--c1",
  image: "--c2",
  audio: "--c3",
  document: "--c4",
  archive: "--c5",
  installer: "--c5",
  diskImage: "--c5",
  application: "--c6",
  code: "--c7",
  data: "--c8",
  other: "--c0",
};

export function token(group: string, mode: "folder" | "kind" | "category"): string {
  return (mode === "kind" ? KIND[group] : CATEGORY[group]) ?? "--c0";
}

export const colour = (group: string, mode: "folder" | "kind" | "category") =>
  `var(${token(group, mode)})`;
