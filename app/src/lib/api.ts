// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import type * as T from "./types";

export const api = {
  bootstrap: () => invoke<T.Boot>("bootstrap"),
  drives: () => invoke<[T.Drive[], T.Boot["scans"]]>("drives"),
  saveSettings: (settings: T.Settings) => invoke<T.Settings>("save_settings", { settings }),
  cancel: (taskId: number) => invoke("cancel", { taskId }),
  reveal: (path: string) => invoke("reveal", { path }),
  openFile: (path: string) => invoke("open_file", { path }),
  openWindows: (target: "recycleBin" | "storageSettings" | "apps" | "source" | "notices") =>
    invoke("open_windows", { target }),

  scan: (taskId: number, root: string) => invoke<T.Summary>("scan", { taskId, root }),
  summary: (root: string) => invoke<T.Summary>("summary", { root }),
  treemap: (root: string, node: number, mode: string, depth: number) =>
    invoke<T.StorageMapData>("treemap", { root, node, mode, depth }),
  folders: (root: string, node: number) => invoke<T.Entry[]>("folders", { root, node }),
  list: (root: string, node: number, query: object) =>
    invoke<T.Listing>("list", { root, node, query }),
  explain: (root: string, node: number) => invoke<T.Explanation>("explain", { root, node }),
  refresh: (taskId: number, root: string, node: number) =>
    invoke("refresh", { taskId, root, node }),
  forgetScan: (root: string) => invoke("forget_scan", { root }),
  insight: (taskId: number, root: string, which: string) =>
    invoke<T.InsightRow[]>("insight", { taskId, root, which }),
  history: (root: string) =>
    invoke<{ at: number; bytes: number; files: number; top: [string, number][] }[]>("history", {
      root,
    }),

  duplicates: (taskId: number, root: string, node: number) =>
    invoke<T.DuplicateReport>("duplicates", { taskId, root, node }),
  removeDuplicates: (taskId: number, removals: { keep: string; remove: string[] }[]) =>
    invoke<T.Outcome>("remove_duplicates", { taskId, removals }),

  presets: () => invoke<T.Template[]>("presets"),
  organisePreview: (taskId: number, request: object) =>
    invoke<T.Planned>("organise_preview", { taskId, request }),
  eventsPreview: (taskId: number, request: object) =>
    invoke<T.Planned>("events_preview", { taskId, request }),
  planEdit: (
    planId: number,
    edits: { id: number; dest: string; group: string }[],
    selected: number[],
  ) => invoke<T.Plan>("plan_edit", { planId, edits, selected }),
  planKeepBoth: (planId: number) => invoke<T.Plan>("plan_keep_both", { planId }),
  executePlan: (taskId: number, planId: number, selected: number[], removeSources: boolean) =>
    invoke<T.Outcome>("execute_plan", {
      taskId,
      planId,
      selected,
      options: { removeSourcesAcrossDrives: removeSources },
    }),
  collectPlan: (taskId: number, planId: number, selected: number[]) =>
    invoke<number>("collect_plan", { taskId, planId, selected }),

  batches: () => invoke<T.Batch[]>("batches"),
  batchEntries: (batch: number) => invoke<T.JournalEntry[]>("batch_entries", { batch }),
  undo: (taskId: number, batch: number) => invoke<T.Outcome>("undo", { taskId, batch }),

  cleanupScan: (taskId: number) => invoke<T.Finding[]>("cleanup_scan", { taskId }),
  cleanupRun: (taskId: number, choices: { rule: string; all: boolean; paths: string[] }[]) =>
    invoke<T.Outcome>("cleanup_run", { taskId, choices }),
  removeEmptyFolders: (taskId: number, paths: string[]) =>
    invoke<T.Outcome>("remove_empty_folders", { taskId, paths }),

  libraryIndex: (taskId: number, folder: string) =>
    invoke<{ found: number; newOrChanged: number; removed: number }>("library_index", {
      taskId,
      folder,
    }),
  libraryQuery: (query: T.MediaQuery) =>
    invoke<{ total: number; items: T.MediaItem[] }>("library_query", { query }),
  libraryOverview: () => invoke<T.LibraryOverview>("library_overview"),
  librarySimilar: (taskId: number) => invoke<T.SimilarGroup[]>("library_similar", { taskId }),
  libraryAssign: (paths: string[], event: string, subEvent: string) =>
    invoke("library_assign", { paths, event, subEvent }),
  eventsSaved: () => invoke<T.EventSpec[]>("events_saved"),
  eventsSave: (list: T.EventSpec[]) => invoke("events_save", { list }),
  eventsDelete: (name: string) => invoke("events_delete", { name }),
  eventsSuggest: () => invoke<T.Suggestion[]>("events_suggest"),
  manifestExport: (file: string) => invoke<number>("manifest_export", { file }),
  manifestImport: (file: string) => invoke<number>("manifest_import", { file }),

  aiStatus: () => invoke<T.AiStatus>("ai_status"),
  aiDownload: (taskId: number, id: string) => invoke("ai_download", { taskId, id }),
  aiRemove: (id: string) => invoke("ai_remove", { id }),
  aiImport: (file: string) => invoke("ai_import", { file }),
  aiTest: (taskId: number) =>
    invoke<{ text: string; tokens: number; seconds: number; tokensPerSecond: number }>("ai_test", {
      taskId,
    }),
  aiPlanEvents: (taskId: number, description: string) =>
    invoke<{ events: T.EventSpec[]; warnings: string[] }>("ai_plan_events", {
      taskId,
      description,
    }),
  aiExplain: (taskId: number, root: string, node: number) =>
    invoke<string>("ai_explain", { taskId, root, node }),
  aiScene: (taskId: number, path: string) => invoke<string>("ai_scene", { taskId, path }),
  aiUnload: () => invoke("ai_unload"),
};

export async function pickFolder(title: string): Promise<string | null> {
  const r = await open({ directory: true, multiple: false, title });
  return typeof r === "string" ? r : null;
}

export async function pickFile(title: string, extension: string): Promise<string | null> {
  const r = await open({
    multiple: false,
    title,
    filters: [{ name: extension.toUpperCase(), extensions: [extension] }],
  });
  return typeof r === "string" ? r : null;
}

export const pickSave = (title: string, name: string) =>
  save({ title, defaultPath: name, filters: [{ name: "JSON", extensions: ["json"] }] });

export const thumbUrl = (path: string, px: number) =>
  `${convertFileSrc(path, "thumb")}?s=${px}`;
