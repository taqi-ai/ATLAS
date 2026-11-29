// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
import { listen } from "@tauri-apps/api/event";
import { api } from "./api";
import { plural, size } from "./format";
import type { Boot, Outcome, Planned, Settings, Summary } from "./types";

export type Page =
  | "overview"
  | "explore"
  | "organise"
  | "cleanup"
  | "libraries"
  | "activity"
  | "settings";

export interface Task {
  id: number;
  label: string;
  note: string;
  detail: string;
  fraction: number | null;
  cancellable: boolean;
}

export interface Toast {
  id: number;
  text: string;
  tone: "good" | "warn" | "danger";
  action?: { label: string; run: () => void };
}

export interface Question {
  title: string;
  lines: string[];
  confirm: string;
  danger?: boolean;
  /** An extra choice the person can switch on before confirming. */
  option?: { label: string; value: boolean };
  resolve: (answer: boolean) => void;
}

export const app = $state({
  boot: null as Boot | null,
  failed: "",
  page: "overview" as Page,
  /** The scanned location being looked at. */
  root: "",
  /** Folder the explorer should open on. */
  node: 0,
  summaries: {} as Record<string, Summary>,
  tasks: [] as Task[],
  toasts: [] as Toast[],
  question: null as Question | null,
  /** Increases whenever files change, so views reload. */
  revision: 0,
  tab: {} as Record<string, string>,
  planned: null as Planned | null,
});

let nextId = Date.now() % 1_000_000;

export function toast(text: string, tone: Toast["tone"] = "good", action?: Toast["action"]) {
  const id = nextId++;
  // Older messages make way; errors stay until dismissed.
  const errors = app.toasts.filter((t) => t.tone === "danger");
  const rest = app.toasts.filter((t) => t.tone !== "danger").slice(-1);
  app.toasts = [...errors.slice(-3), ...rest, { id, text, tone, action }];
  if (tone !== "danger") setTimeout(() => dismiss(id), action ? 15000 : 6000);
}

export function dismiss(id: number) {
  app.toasts = app.toasts.filter((t) => t.id !== id);
}

export function go(page: Page, tab?: string) {
  app.page = page;
  if (tab) app.tab[page] = tab;
}

export function ask(q: Omit<Question, "resolve">): Promise<boolean> {
  app.question?.resolve(false);
  return new Promise((resolve) => {
    app.question = {
      ...q,
      resolve: (answer) => {
        app.question = null;
        resolve(answer);
      },
    };
  });
}

/** Run a command, show it in the progress area, and report failure plainly. */
export async function run<T>(
  label: string,
  work: (taskId: number) => Promise<T>,
  cancellable = true,
): Promise<T | undefined> {
  const id = nextId++;
  app.tasks.push({ id, label, note: "", detail: "", fraction: null, cancellable });
  try {
    return await work(id);
  } catch (e) {
    const text = String(e);
    toast(text === "Cancelled" ? `${label} was stopped` : text, text === "Cancelled" ? "warn" : "danger");
    return undefined;
  } finally {
    app.tasks = app.tasks.filter((t) => t.id !== id);
  }
}

/** A quick call whose failure should be shown but needs no progress. */
export async function attempt<T>(work: () => Promise<T>): Promise<T | undefined> {
  try {
    return await work();
  } catch (e) {
    toast(String(e), "danger");
    return undefined;
  }
}

export function reportOutcome(o: Outcome, verb: string) {
  const parts = [`${verb} ${plural(o.moved, "item")}`];
  if (o.copied) parts.push(`copied ${plural(o.copied, "file")} and kept the originals`);
  if (o.bytes) parts.push(size(o.bytes));
  if (o.failed + o.skipped) parts.push(`${plural(o.failed + o.skipped, "item")} left alone`);
  if (o.cancelled) parts.push("stopped early");
  toast(`${parts.join(", ")}.`, o.failed || o.cancelled ? "warn" : "good", {
    label: "View in Activity",
    run: () => go("activity"),
  });
  app.revision++;
}

export async function reloadDrives() {
  const r = await attempt(api.drives);
  if (r && app.boot) {
    [app.boot.drives, app.boot.scans] = r;
  }
}

export async function scan(root: string) {
  if (app.tasks.some((t) => t.label === `Scanning ${root}`)) return;
  const summary = await run(`Scanning ${root}`, (id) => api.scan(id, root));
  if (!summary) return;
  app.summaries[summary.root] = summary;
  app.root = summary.root;
  app.node = 0;
  app.revision++;
  await reloadDrives();
}

export async function loadSummary(root: string) {
  const s = await attempt(() => api.summary(root));
  if (s) app.summaries[root] = s;
}

export async function save(change: (s: Settings) => void): Promise<boolean> {
  if (!app.boot) return false;
  const next = $state.snapshot(app.boot.settings) as Settings;
  change(next);
  const saved = await attempt(() => api.saveSettings(next));
  if (!saved) return false;
  app.boot.settings = saved;
  applyTheme();
  return true;
}

const dark = matchMedia("(prefers-color-scheme: dark)");

export function applyTheme() {
  const choice = app.boot?.settings.theme ?? "system";
  const theme = choice === "system" ? (dark.matches ? "dark" : "light") : choice;
  document.documentElement.dataset.theme = theme;
  dispatchEvent(new Event("themechange"));
}

export async function start() {
  dark.addEventListener("change", applyTheme);
  applyTheme();
  try {
    await listen<{ taskId: number; note: string; detail: string; fraction: number | null }>(
      "progress",
      ({ payload }) => {
        const t = app.tasks.find((t) => t.id === payload.taskId);
        if (t) Object.assign(t, { note: payload.note, detail: payload.detail, fraction: payload.fraction });
      },
    );
    await listen<{ folder: string; moved: number; waiting: number; error: string }>(
      "watch",
      ({ payload: w }) => {
        if (w.error) toast(`Could not check ${w.folder}. ${w.error}`, "warn");
        else if (w.moved)
          toast(`Tidied ${plural(w.moved, "file")} from ${w.folder}.`, "good", {
            label: "View in Activity",
            run: () => go("activity"),
          });
        else
          toast(`${plural(w.waiting, "file")} in ${w.folder} could be organised.`, "good", {
            label: "Review",
            run: () => go("organise"),
          });
        app.revision++;
      },
    );
    app.boot = await api.bootstrap();
    applyTheme();
    const first = app.boot.scans[0];
    if (first) {
      app.root = first.meta.root;
      for (const s of app.boot.scans.slice(0, 6)) loadSummary(s.meta.root);
    }
  } catch (e) {
    app.failed = String(e);
  }
}
