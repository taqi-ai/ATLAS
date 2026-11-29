// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
// Mirrors the structures the engine sends. Keep in step with the Rust side.

export interface Drive {
  root: string;
  letter: string;
  label: string;
  fileSystem: string;
  kind: "system" | "data" | "removable" | "network" | "optical" | "ram";
  total: number;
  free: number;
  ready: boolean;
}

export interface Coverage {
  denied: number;
  linksNotFollowed: number;
  otherErrors: number;
  cloudOnlyFiles: number;
  hardLinkDuplicates: number;
  examples: { path: string; reason: string }[];
  cancelled: boolean;
  volumeUsed: number | null;
}

export interface ScanMeta {
  root: string;
  scannedAt: number;
  durationMs: number;
  coverage: Coverage;
}

export interface Rule {
  content: string;
  folder: string;
}
export interface Template {
  id: string;
  name: string;
  description: string;
  rules: Rule[];
  fileName: string;
}
export interface Watch {
  folder: string;
  template: string;
  destination: string;
  automatic: boolean;
}

export interface Settings {
  theme: "system" | "light" | "dark";
  language: string;
  performance: "battery" | "balanced" | "fast";
  excludedDrives: string[];
  excludedFolders: string[];
  protected: string[];
  unlocked: string[];
  organiseMode: "automatic" | "guided" | "manual";
  destination: string;
  templates: Template[];
  smartCleanRules: string[];
  cleanPermanently: boolean;
  duplicateMinBytes: number;
  watched: Watch[];
  thumbnailCacheMb: number;
  showThumbnails: boolean;
  ai: {
    enabled: boolean;
    model: string;
    imported: string[];
    threads: number;
    contextSize: number;
    idleUnloadSeconds: number;
  };
}

export interface Problem {
  path: string;
  reason: string;
}

export interface Boot {
  version: string;
  settings: Settings;
  drives: Drive[];
  scans: { meta: ScanMeta }[];
  portable: boolean;
  dataFolder: string;
  recovery: { batches: number; resolved: number; needsAttention: Problem[] };
  memoryTotal: number;
}

export interface Slice {
  key: string;
  label: string;
  bytes: number;
  files: number;
}

export interface Entry {
  id: number;
  name: string;
  path: string;
  size: number;
  logical: number;
  modified: number;
  isFolder: boolean;
  files: number;
  kind: string;
  category: string;
  denied: boolean;
  link: boolean;
}

export interface Summary {
  root: string;
  scannedAt: number;
  durationMs: number;
  size: number;
  files: number;
  folders: number;
  coverage: Coverage;
  complete: boolean;
  stale: boolean;
  kinds: Slice[];
  categories: Slice[];
  statements: { text: string; folder: number | null; bytes: number }[];
  top: Entry[];
  notes: string[];
}

export interface Box {
  id: number | null;
  name: string;
  size: number;
  files: number;
  isFolder: boolean;
  group: string;
  /** Set for pictures and videos. */
  path?: string;
  children?: Box[];
}

export interface StorageMapData {
  crumbs: [number, string][];
  node: Entry;
  map: Box;
  stale: boolean;
}

export interface Listing {
  rows: Entry[];
  total: number;
  bytes: number;
  crumbs: [number, string][];
}

export interface Explanation {
  path: string;
  name: string;
  isFolder: boolean;
  size: number;
  what: string;
  whyLarge: string;
  ifDeleted: string;
  recommendation: string;
  advice: "keep" | "yourCall" | "safeToRemove" | "useSettings";
  confidence: "high" | "medium" | "low";
  facts: string[];
  protection: string;
}

export interface InsightRow {
  id: number;
  path: string;
  name: string;
  size: number;
  modified: number;
  note: string;
}

export type Bucket = "ready" | "review" | "conflict" | "blocked" | "inPlace";

export interface PlanItem {
  id: number;
  source: string;
  dest: string;
  size: number;
  modified: number;
  reason: string;
  confidence: number;
  group: string;
  bucket: Bucket;
  note: string;
  selected: boolean;
}

export interface Plan {
  title: string;
  kind: string;
  destination: string;
  items: PlanItem[];
  leftAlone: Problem[];
  leftAloneTotal: number;
}

export interface Planned {
  planId: number;
  plan: Plan;
  undecided: Problem[];
  undecidedTotal: number;
  unrelated: number;
}

export interface Outcome {
  batch: number;
  moved: number;
  copied: number;
  failed: number;
  skipped: number;
  bytes: number;
  cancelled: boolean;
  problems: Problem[];
}

export interface Batch {
  id: number;
  title: string;
  kind: string;
  created: number;
  status: "running" | "done" | "interrupted" | "undone" | "partlyUndone";
  done: number;
  failed: number;
  pending: number;
  undoable: number;
  bytes: number;
  undone: number;
}

export interface JournalEntry {
  id: number;
  action: string;
  src: string;
  dst: string;
  size: number;
  state: string;
  error: string;
}

export interface Finding {
  rule: string;
  title: string;
  description: string;
  ifRemoved: string;
  safety: "safe" | "review";
  bytes: number;
  count: number;
  locations: string[];
  unreadable: number;
  items: { path: string; size: number; modified: number }[];
}

export interface DuplicateReport {
  groups: {
    hash: string;
    size: number;
    wasted: number;
    copies: { path: string; modified: number; protected: string }[];
  }[];
  totalGroups: number;
  wasted: number;
  unreadable: number;
}

export interface MediaItem {
  path: string;
  name: string;
  size: number;
  modified: number;
  kind: "photo" | "video";
  taken: number | null;
  takenSource: string;
  width: number;
  height: number;
  durationMs: number;
  camera: string;
  event: string;
  subEvent: string;
}

export interface MediaQuery {
  kind?: string;
  year?: number | null;
  month?: number | null;
  event?: string | null;
  subEvent?: string | null;
  search?: string;
  camera?: string;
  unorganised?: boolean;
  sort?: string;
  offset?: number;
  limit?: number;
}

export interface LibraryOverview {
  photos: number;
  videos: number;
  bytes: number;
  unorganised: number;
  months: { year: number; month: number; photos: number; videos: number }[];
  events: { event: string; subEvent: string; count: number; cover: string }[];
  cameras: string[];
}

export interface SimilarGroup {
  relation: "burst" | "resized" | "format" | "lookalike";
  explanation: string;
  versions: {
    path: string;
    size: number;
    width: number;
    height: number;
    taken: number | null;
  }[];
}

export interface SubEvent {
  name: string;
  keywords: string[];
  date: string;
}
export interface EventSpec {
  name: string;
  category: string;
  dateFrom: string;
  dateTo: string;
  keywords: string[];
  subEvents: SubEvent[];
  knownFolders: string[];
}
export interface Suggestion {
  name: string;
  from: string;
  to: string;
  count: number;
  samples: string[];
}

export interface AiModel {
  id: string;
  name: string;
  publisher: string;
  license: string;
  page: string;
  summary: string;
  downloadBytes: number;
  ramBytes: number;
  instructions: boolean;
  planning: boolean;
  images: boolean;
  installed: boolean;
  partialBytes: number;
  imported: boolean;
  fit: { verdict: "good" | "tight" | "no"; explanation: string };
}
export interface AiStatus {
  runtimeInstalled: boolean;
  runtimeVersion: string;
  runtimeBytes: number;
  runtimeSource: string;
  models: AiModel[];
  loaded: string;
  memoryTotal: number;
  memoryAvailable: number;
  avx2: boolean;
}
