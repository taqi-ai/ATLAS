// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
// Preview pictures for drawing on a canvas. Loaded only for the boxes chosen to
// show them, and kept so redrawing costs nothing.

import { thumbUrl } from "./api";

/** The most pictures one view may show. */
export const PER_VIEW = 300;
/** Below this many pixels a picture cannot be made out. */
const SMALLEST = 28;
// Room for two full views, so a picture on screen is never forgotten.
const LIMIT = PER_VIEW * 2;
const cache = new Map<string, HTMLImageElement | null>();

/** The picture if it is ready. Otherwise starts loading it and returns null. */
export function picture(path: string, px: number, onready: () => void): HTMLImageElement | null {
  const key = `${px}|${path}`;
  const known = cache.get(key);
  if (known !== undefined) {
    // Move to the back of the queue: the least recently drawn goes first.
    cache.delete(key);
    cache.set(key, known);
    return known?.complete && known.naturalWidth ? known : null;
  }
  if (cache.size >= LIMIT) cache.delete(cache.keys().next().value!);
  const image = new Image();
  image.decoding = "async";
  image.onload = onready;
  // A file Windows cannot preview keeps its colour.
  image.onerror = () => {
    if (cache.has(key)) cache.set(key, null);
  };
  image.src = thumbUrl(path, px);
  cache.set(key, image);
  return null;
}

/** The boxes that get a picture: big enough to see, largest first. */
export function withPictures<T extends { w: number; h: number; box: { path?: string } }>(
  shapes: T[],
): Set<T> {
  return new Set(
    shapes
      .filter((s) => s.box.path && s.w >= SMALLEST && s.h >= SMALLEST)
      .sort((a, b) => b.w * b.h - a.w * a.h)
      .slice(0, PER_VIEW),
  );
}

/** The part of a picture that fills a box without stretching. */
export function cover(imageW: number, imageH: number, boxW: number, boxH: number) {
  const scale = Math.max(boxW / imageW, boxH / imageH);
  const w = boxW / scale;
  const h = boxH / scale;
  return { x: (imageW - w) / 2, y: (imageH - h) / 2, w, h };
}
