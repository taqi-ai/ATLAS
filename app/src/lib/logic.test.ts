// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
import { describe, expect, it } from "vitest";
import { duration, folderOf, joinPath, size, within } from "./format";
import { hit, rectangles, rings } from "./mapLayout";
import { PER_VIEW, withPictures } from "./pictures";
import { structure } from "./planTree";
import { indexAt, rows } from "./rows";
import type { Box, PlanItem } from "./types";

const box = (name: string, bytes: number, children?: Box[]): Box => ({
  id: 1, name, size: bytes, files: 1, isFolder: !!children, group: "other", children,
});

const data = box("root", 1000, [
  box("big", 700, [box("a", 400), box("b", 300)]),
  box("small", 300),
]);

describe("formatting and paths", () => {
  it("formats sizes and durations", () => {
    expect(size(512)).toBe("512 B");
    expect(size(1536)).toBe("1.5 KB");
    expect(size(200 * 1024 ** 3)).toBe("200 GB");
    expect(duration(3_725_000)).toBe("1:02:05");
  });
  it("handles drive roots and letter case", () => {
    expect(folderOf("D:\\a.txt")).toBe("D:\\");
    expect(joinPath("D:\\", "x")).toBe("D:\\x");
    expect(within("d:\\Photos\\x", "D:\\photos")).toBe(true);
    expect(within("D:\\PhotosOld", "D:\\Photos")).toBe(false);
  });
});

describe("storage map geometry", () => {
  it("gives each rectangle an area in proportion to its size", () => {
    const shapes = rectangles(data, 1000, 600);
    const area = (n: string) => {
      const s = shapes.find((x) => x.box.name === n)!;
      return s.w * s.h;
    };
    expect(area("big") / area("small")).toBeGreaterThan(2);
    expect(area("big") / area("small")).toBeLessThan(2.7);
    for (const s of shapes) {
      expect(s.x).toBeGreaterThanOrEqual(0);
      expect(s.x + s.w).toBeLessThanOrEqual(1000);
      expect(s.y + s.h).toBeLessThanOrEqual(600);
    }
  });
  it("finds the deepest item under the pointer", () => {
    const shapes = rectangles(data, 1000, 600);
    const a = shapes.find((s) => s.box.name === "a")!;
    expect(hit(shapes, "map", a.x + a.w / 2, a.y + a.h / 2, 1000, 600)?.box.name).toBe("a");
    expect(hit(shapes, "map", -5, -5, 1000, 600)).toBeNull();
  });
  it("lays out rings clockwise from the top", () => {
    const shapes = rings(data, 600, 600);
    const big = shapes.find((s) => s.box.name === "big")!;
    expect(big.a0).toBe(0);
    expect(big.a1).toBeCloseTo(Math.PI * 1.4);
    const r = (big.r0 + big.r1) / 2;
    expect(hit(shapes, "rings", 300 + r, 300, 600, 600)?.box.name).toBe("big");
  });
  it("draws nothing in a space too small to read", () => {
    expect(rectangles(data, 5, 5)).toEqual([]);
  });
});

describe("long lists", () => {
  it("finds the row at a scroll position, with equal or mixed heights", () => {
    const equal = rows(1000, 40);
    expect([equal.total, indexAt(equal, 0), indexAt(equal, 399), indexAt(equal, 400)]).toEqual([40000, 0, 9, 10]);
    const mixed = rows(4, (i) => (i % 2 ? 100 : 30));
    expect([mixed.total, mixed.at(2), indexAt(mixed, 29), indexAt(mixed, 30), indexAt(mixed, 9999)]).toEqual([260, 130, 0, 1, 3]);
    expect(indexAt(rows(0, 40), 100)).toBe(0);
  });
});

describe("map thumbnails", () => {
  it("asks for no more than one view's worth, largest first", () => {
    const shapes = Array.from({ length: 2000 }, (_, i) => ({
      w: 40 + (i % 50),
      h: 40,
      box: { path: `D:\\${i}.jpg` },
    }));
    shapes.push({ w: 20, h: 900, box: { path: "D:\\thin.jpg" } });
    const chosen = withPictures(shapes);
    expect(chosen.size).toBe(PER_VIEW);
    expect(Math.min(...[...chosen].map((s) => s.w))).toBeGreaterThan(80);
  });
});

describe("before and after folders", () => {
  const item = (source: string, dest: string) => ({ source, dest }) as PlanItem;
  it("nests folders under what they share and counts files", () => {
    const rows = structure(
      [
        item("D:\\mix\\a.jpg", "D:\\Events\\Sara\\Mehndi\\a.jpg"),
        item("D:\\mix\\b.jpg", "D:\\Events\\Sara\\Mehndi\\b.jpg"),
        item("D:\\mix\\c.jpg", "D:\\Events\\Ali\\c.jpg"),
      ],
      "dest",
    );
    expect(rows.map((r) => [r.name, r.depth, r.files])).toEqual([
      ["D:\\Events", 0, 0],
      ["Ali", 1, 1],
      ["Sara", 1, 0],
      ["Mehndi", 2, 2],
    ]);
  });
  it("copes with files on different drives", () => {
    const rows = structure([item("C:\\a\\x", "x"), item("D:\\b\\y", "y")], "source");
    expect(rows.map((r) => r.path)).toContain("C:\\a");
    expect(rows.map((r) => r.path)).toContain("D:\\b");
  });
});
