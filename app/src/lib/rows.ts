// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
// Where each row of a long list sits.

export interface Rows {
  total: number;
  at: (index: number) => number;
  size: (index: number) => number;
  count: number;
}

export function rows(count: number, height: number | ((index: number) => number)): Rows {
  if (typeof height === "number") {
    return { count, total: count * height, at: (i) => i * height, size: () => height };
  }
  const offsets = new Array<number>(count + 1);
  offsets[0] = 0;
  for (let i = 0; i < count; i++) offsets[i + 1] = offsets[i] + height(i);
  return {
    count,
    total: offsets[count],
    at: (i) => offsets[i],
    size: (i) => offsets[i + 1] - offsets[i],
  };
}

/** The row covering a scroll position. */
export function indexAt(r: Rows, position: number): number {
  let lo = 0;
  let hi = r.count - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (r.at(mid) <= position) lo = mid;
    else hi = mid - 1;
  }
  return Math.max(0, lo);
}
