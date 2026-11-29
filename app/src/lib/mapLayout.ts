// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
// Geometry for the storage map, kept apart from drawing so it can be tested.

import { hierarchy, partition, treemap, treemapSquarify, type HierarchyNode } from "d3-hierarchy";
import type { Box } from "./types";

export interface Shape {
  box: Box;
  depth: number;
  /** True when its children are drawn inside or outside it. */
  open: boolean;
  parent: Shape | null;
  // Rectangle layout.
  x: number;
  y: number;
  w: number;
  h: number;
  // Ring layout: angles in radians from the top, radii in pixels.
  a0: number;
  a1: number;
  r0: number;
  r1: number;
}

export const HEADER = 19;

function tree(data: Box): HierarchyNode<Box> {
  return (
    hierarchy(data, (d) => d.children)
      // Only leaves carry weight, so a parent is exactly the sum of what shows.
      .sum((d) => (d.children?.length ? 0 : d.size))
      .sort((a, b) => (b.value ?? 0) - (a.value ?? 0))
  );
}

function blank(box: Box, depth: number, open: boolean, parent: Shape | null): Shape {
  return { box, depth, open, parent, x: 0, y: 0, w: 0, h: 0, a0: 0, a1: 0, r0: 0, r1: 0 };
}

export function rectangles(data: Box, width: number, height: number): Shape[] {
  if (width < 20 || height < 20) return [];
  const laid = treemap<Box>()
    .size([width, height])
    .tile(treemapSquarify)
    .paddingInner(2)
    .paddingOuter((d) => (d.depth > 0 && d.children ? 2 : 0))
    .paddingTop((d) => (d.depth > 0 && d.children && d.y1 - d.y0 > HEADER * 2 ? HEADER : d.depth > 0 && d.children ? 2 : 0))
    .round(true)(tree(data));
  const made = new Map<HierarchyNode<Box>, Shape>();
  const out: Shape[] = [];
  // Parents come before their children.
  for (const n of laid.descendants()) {
    if (n.depth === 0) continue;
    const w = n.x1 - n.x0;
    const h = n.y1 - n.y0;
    if (w < 1 || h < 1) continue;
    const s = blank(n.data, n.depth, !!n.children, n.parent ? (made.get(n.parent) ?? null) : null);
    Object.assign(s, { x: n.x0, y: n.y0, w, h });
    made.set(n, s);
    out.push(s);
  }
  return out;
}

export function rings(data: Box, width: number, height: number): Shape[] {
  const radius = Math.min(width, height) / 2 - 4;
  if (radius < 40) return [];
  const root = tree(data);
  const levels = Math.min(root.height, 4);
  const laid = partition<Box>().size([Math.PI * 2, root.height + 1])(root);
  const hole = radius * 0.3;
  const band = (radius - hole) / Math.max(levels, 1);
  const made = new Map<HierarchyNode<Box>, Shape>();
  const out: Shape[] = [];
  for (const n of laid.descendants()) {
    if (n.depth === 0 || n.depth > levels) continue;
    // Slivers thinner than a pixel cannot be seen or clicked.
    if ((n.x1 - n.x0) * (hole + n.depth * band) < 1) continue;
    const s = blank(n.data, n.depth, !!n.children, n.parent ? (made.get(n.parent) ?? null) : null);
    Object.assign(s, {
      a0: n.x0,
      a1: n.x1,
      r0: hole + (n.depth - 1) * band,
      r1: hole + n.depth * band,
    });
    made.set(n, s);
    out.push(s);
  }
  return out;
}

export function hit(
  shapes: Shape[],
  view: "map" | "rings",
  x: number,
  y: number,
  width: number,
  height: number,
): Shape | null {
  const dx = x - width / 2;
  const dy = y - height / 2;
  const r = Math.hypot(dx, dy);
  let a = Math.atan2(dx, -dy);
  if (a < 0) a += Math.PI * 2;
  // Later shapes lie on top of earlier ones.
  for (let i = shapes.length - 1; i >= 0; i--) {
    const s = shapes[i];
    if (view === "map") {
      if (x >= s.x && x < s.x + s.w && y >= s.y && y < s.y + s.h) return s;
    } else if (r >= s.r0 && r < s.r1 && a >= s.a0 && a < s.a1) {
      return s;
    }
  }
  return null;
}
