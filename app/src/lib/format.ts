// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
export function size(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let v = bytes;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  if (u === 0) return `${bytes} B`;
  return `${v >= 100 ? v.toFixed(0) : v.toFixed(1)} ${units[u]}`;
}

export const count = (n: number) => n.toLocaleString("en-GB");

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${count(n)} ${n === 1 ? one : many}`;
}

/** A real instant, shown in local time. */
export function when(unix: number): string {
  if (!unix) return "";
  return new Date(unix * 1000).toLocaleDateString("en-GB", {
    day: "numeric",
    month: "short",
    year: "numeric",
  });
}

export function whenExact(unix: number): string {
  if (!unix) return "";
  return new Date(unix * 1000).toLocaleString("en-GB", {
    dateStyle: "medium",
    timeStyle: "short",
  });
}

/** A capture time is wall clock time stored as UTC, so format it as UTC. */
export function captured(wall: number | null): string {
  if (wall === null) return "No date";
  return new Date(wall * 1000).toLocaleString("en-GB", {
    dateStyle: "medium",
    timeStyle: "short",
    timeZone: "UTC",
  });
}

export function capturedDay(wall: number): string {
  return new Date(wall * 1000).toLocaleDateString("en-GB", {
    weekday: "long",
    day: "numeric",
    month: "long",
    year: "numeric",
    timeZone: "UTC",
  });
}

export function duration(ms: number): string {
  if (!ms) return "";
  const s = Math.round(ms / 1000);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const pad = (n: number) => String(n).padStart(2, "0");
  return h ? `${h}:${pad(m)}:${pad(s % 60)}` : `${m}:${pad(s % 60)}`;
}

export const fileName = (p: string) => p.slice(p.lastIndexOf("\\") + 1) || p;

export function folderOf(p: string): string {
  const i = p.lastIndexOf("\\");
  const dir = i < 0 ? "" : p.slice(0, i);
  return /^[a-z]:$/i.test(dir) ? `${dir}\\` : dir;
}

export function joinPath(folder: string, name: string): string {
  return folder.endsWith("\\") ? folder + name : `${folder}\\${name}`;
}

/** Windows paths ignore letter case. */
export function within(child: string, parent: string): boolean {
  const c = child.toLowerCase().replace(/\\+$/, "");
  const p = parent.toLowerCase().replace(/\\+$/, "");
  return c === p || c.startsWith(`${p}\\`);
}

/** A folder written relative to `base` when it lies inside it. */
export function shorten(path: string, base: string): string {
  if (!base || /^[a-z]:\\?$/i.test(base) || !within(path, base)) return path;
  const rest = path.slice(base.replace(/\\+$/, "").length).replace(/^\\+/, "");
  return rest || fileName(base);
}

export const MONTHS = [
  "January", "February", "March", "April", "May", "June",
  "July", "August", "September", "October", "November", "December",
];
