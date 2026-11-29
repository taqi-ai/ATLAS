<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { token } from "./colors";
  import { plural, size } from "./format";
  import { HEADER, hit, rectangles, rings, type Shape } from "./mapLayout";
  import { cover, picture, withPictures } from "./pictures";
  import type { Box } from "./types";

  let {
    data,
    view,
    mode,
    selected,
    pictures,
    onselect,
    onopen,
    onup,
  }: {
    data: Box;
    view: "map" | "rings";
    mode: "folder" | "kind" | "category";
    selected: Box | null;
    /** Draw thumbnails inside picture and video rectangles. */
    pictures: boolean;
    onselect: (b: Box) => void;
    onopen: (b: Box) => void;
    onup: () => void;
  } = $props();

  let canvas: HTMLCanvasElement | undefined = $state();
  let width = $state(0);
  let height = $state(0);
  let hover: Shape | null = $state(null);
  let pointer = $state({ x: 0, y: 0 });
  let themeVersion = $state(0);
  /** Where the folder being opened was, so the view can grow out of it. */
  let grow: { x: number; y: number; w: number; h: number } | null = null;
  let progress = 1;
  let frame = 0;

  const shapes = $derived(view === "map" ? rectangles(data, width, height) : rings(data, width, height));
  const chosen = $derived(shapes.find((s) => s.box === selected) ?? null);
  const shown_pictures = $derived(pictures && view === "map" ? withPictures(shapes) : null);

  // The canvas reads colour tokens, so it is redrawn when the theme changes.
  onMount(() => {
    const redraw = () => themeVersion++;
    addEventListener("themechange", redraw);
    return () => removeEventListener("themechange", redraw);
  });

  /** Black or white, whichever reads better on a fill. */
  function inkOn(hex: string): string {
    const v = parseInt(hex.replace("#", ""), 16);
    const lin = (c: number) => {
      const s = c / 255;
      return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    };
    const l = 0.2126 * lin((v >> 16) & 255) + 0.7152 * lin((v >> 8) & 255) + 0.0722 * lin(v & 255);
    return l > 0.2 ? "black" : "white";
  }

  function fit(ctx: CanvasRenderingContext2D, text: string, max: number): string {
    if (ctx.measureText(text).width <= max) return text;
    let lo = 0;
    let hi = text.length;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (ctx.measureText(`${text.slice(0, mid)}…`).width <= max) lo = mid;
      else hi = mid - 1;
    }
    return lo > 1 ? `${text.slice(0, lo)}…` : "";
  }

  function draw() {
    const el = canvas;
    if (!el || width < 20 || height < 20) return;
    const dpr = Math.min(devicePixelRatio || 1, 2);
    if (el.width !== Math.round(width * dpr) || el.height !== Math.round(height * dpr)) {
      el.width = Math.round(width * dpr);
      el.height = Math.round(height * dpr);
    }
    const ctx = el.getContext("2d")!;
    const css = getComputedStyle(document.documentElement);
    const read = (name: string) => css.getPropertyValue(name).trim();
    const panel = read("--panel");
    const ink = read("--ink");
    const sunken = read("--sunken");
    const font = read("--font");
    const fills = new Map<string, string>();
    const fill = (group: string) => {
      let f = fills.get(group);
      if (!f) fills.set(group, (f = read(token(group, mode))));
      return f;
    };
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);
    if (grow && progress < 1) {
      const t = 1 - (1 - progress) ** 3;
      const sx = grow.w / width + (1 - grow.w / width) * t;
      const sy = grow.h / height + (1 - grow.h / height) * t;
      ctx.translate(grow.x * (1 - t), grow.y * (1 - t));
      ctx.scale(sx, sy);
    }
    ctx.textBaseline = "top";

    if (view === "map") {
      for (const s of shapes) {
        if (s.open) {
          ctx.fillStyle = sunken;
          ctx.fillRect(s.x, s.y, s.w, s.h);
          // A band of the folder's colour names what it belongs to.
          ctx.fillStyle = fill(s.box.group);
          ctx.fillRect(s.x, s.y, 3, Math.min(HEADER, s.h));
          if (s.w > 48 && s.h > HEADER * 2) {
            ctx.fillStyle = ink;
            ctx.font = `600 12px ${font}`;
            ctx.fillText(fit(ctx, `${s.box.name}  ${size(s.box.size)}`, s.w - 14), s.x + 8, s.y + 3);
          }
        } else {
          const colour = fill(s.box.group);
          ctx.globalAlpha = s.box.group === "small" || s.box.id === null ? 0.55 : 1;
          ctx.fillStyle = colour;
          ctx.fillRect(s.x, s.y, s.w, s.h);
          ctx.globalAlpha = 1;
          const image = shown_pictures?.has(s)
            ? picture(s.box.path!, Math.max(s.w, s.h) * dpr > 128 ? 256 : 96, redrawSoon)
            : null;
          if (image) {
            // Inset, so a rim of the type's colour stays visible.
            const [x, y, w, h] = [s.x + 2, s.y + 2, s.w - 4, s.h - 4];
            const part = cover(image.naturalWidth, image.naturalHeight, w, h);
            ctx.drawImage(image, part.x, part.y, part.w, part.h, x, y, w, h);
            if (s.w > 54 && s.h > 56) {
              // A solid strip keeps the name readable over any picture.
              ctx.globalAlpha = 0.9;
              ctx.fillStyle = panel;
              ctx.fillRect(x, y + h - 36, w, 36);
              ctx.globalAlpha = 1;
              ctx.fillStyle = ink;
              ctx.font = `600 12px ${font}`;
              ctx.fillText(fit(ctx, s.box.name, w - 8), x + 4, y + h - 33);
              ctx.font = `12px ${font}`;
              ctx.fillText(fit(ctx, size(s.box.size), w - 8), x + 4, y + h - 17);
            }
          } else if (s.w > 54 && s.h > 20) {
            ctx.fillStyle = s.box.id === null ? ink : inkOn(colour);
            ctx.font = `600 12px ${font}`;
            ctx.fillText(fit(ctx, s.box.name, s.w - 10), s.x + 5, s.y + 4);
            if (s.h > 38) {
              ctx.font = `12px ${font}`;
              ctx.fillText(fit(ctx, size(s.box.size), s.w - 10), s.x + 5, s.y + 20);
            }
          }
        }
      }
    } else {
      const cx = width / 2;
      const cy = height / 2;
      for (const s of shapes) {
        ctx.beginPath();
        ctx.arc(cx, cy, s.r1, s.a0 - Math.PI / 2, s.a1 - Math.PI / 2);
        ctx.arc(cx, cy, s.r0, s.a1 - Math.PI / 2, s.a0 - Math.PI / 2, true);
        ctx.closePath();
        ctx.globalAlpha = s.box.id === null && !s.open ? 0.45 : 1 - (s.depth - 1) * 0.14;
        ctx.fillStyle = fill(s.box.group);
        ctx.fill();
        ctx.globalAlpha = 1;
        ctx.strokeStyle = panel;
        ctx.lineWidth = 2;
        ctx.stroke();
      }
      // Name the segments that have room, reading along the ring.
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.font = `600 12px ${font}`;
      for (const s of shapes) {
        const mid = (s.r0 + s.r1) / 2;
        const room = (s.a1 - s.a0) * mid - 12;
        if (room < 36 || s.r1 - s.r0 < 18 || s.box.id === null) continue;
        const along = Math.min(room, mid * 1.6);
        const name = fit(ctx, s.box.name, along);
        if (!name) continue;
        const centre = (s.a0 + s.a1) / 2;
        // Text on the lower half is turned so it is never upside down.
        const flip = centre > Math.PI / 2 && centre < (Math.PI * 3) / 2;
        ctx.save();
        ctx.translate(cx + mid * Math.sin(centre), cy - mid * Math.cos(centre));
        ctx.rotate(flip ? centre + Math.PI : centre);
        // Deeper rings are drawn paler, so dark ink reads better on them.
        ctx.fillStyle = s.depth > 1 ? "black" : inkOn(fill(s.box.group));
        ctx.fillText(name, 0, 0);
        ctx.restore();
      }
      ctx.textBaseline = "top";
      ctx.fillStyle = ink;
      const room = (Math.min(width, height) / 2) * 0.5;
      ctx.font = `600 13px ${font}`;
      ctx.fillText(fit(ctx, data.name, room), cx, cy - 18);
      ctx.font = `600 20px ${font}`;
      ctx.fillText(size(data.size), cx, cy + 1);
      ctx.textAlign = "start";
    }

    for (const [s, w] of [[hover, 1.5], [chosen, 3]] as const) {
      if (!s) continue;
      ctx.strokeStyle = ink;
      ctx.lineWidth = w;
      ctx.beginPath();
      if (view === "map") {
        ctx.rect(s.x + w / 2, s.y + w / 2, Math.max(0, s.w - w), Math.max(0, s.h - w));
      } else {
        ctx.arc(width / 2, height / 2, s.r1, s.a0 - Math.PI / 2, s.a1 - Math.PI / 2);
        ctx.arc(width / 2, height / 2, s.r0, s.a1 - Math.PI / 2, s.a0 - Math.PI / 2, true);
        ctx.closePath();
      }
      ctx.stroke();
    }
  }

  /** Redraw once per frame however many pictures arrive in it. */
  let pending = 0;
  function redrawSoon() {
    pending ||= requestAnimationFrame(() => {
      pending = 0;
      themeVersion++;
    });
  }

  function animate() {
    cancelAnimationFrame(frame);
    const started = performance.now();
    const step = (now: number) => {
      progress = Math.min(1, (now - started) / 260);
      draw();
      if (progress < 1) frame = requestAnimationFrame(step);
      else grow = null;
    };
    frame = requestAnimationFrame(step);
  }

  let shown: Box | null = null;
  $effect(() => {
    shapes; hover; chosen; themeVersion; shown_pictures;
    if (shown !== data) {
      shown = data;
      hover = null;
      if (grow && !matchMedia("(prefers-reduced-motion: reduce)").matches) {
        progress = 0;
        animate();
        return () => cancelAnimationFrame(frame);
      }
      grow = null;
    }
    if (progress >= 1 || !grow) draw();
  });

  function at(e: MouseEvent): Shape | null {
    const r = canvas!.getBoundingClientRect();
    pointer = { x: e.clientX - r.left, y: e.clientY - r.top };
    return hit(shapes, view, pointer.x, pointer.y, width, height);
  }

  function open(s: Shape) {
    if (!s.box.isFolder) return;
    grow = view === "map" ? { x: s.x, y: s.y, w: s.w, h: s.h } : null;
    onopen(s.box);
  }

  function keys(e: KeyboardEvent) {
    if (e.key === "Backspace" || e.key === "Escape") {
      e.preventDefault();
      onup();
    } else if (e.key === "Enter" && chosen) {
      open(chosen);
    } else if (e.key.startsWith("Arrow")) {
      e.preventDefault();
      const level = shapes.filter((s) => s.parent === (chosen?.parent ?? null));
      if (!level.length) return;
      if (e.key === "ArrowDown" && chosen) {
        const child = shapes.find((s) => s.parent === chosen);
        if (child) onselect(child.box);
      } else if (e.key === "ArrowUp" && chosen?.parent) {
        onselect(chosen.parent.box);
      } else {
        const i = chosen ? level.indexOf(chosen) : -1;
        const next = e.key === "ArrowLeft" ? i - 1 : i + 1;
        onselect(level[(next + level.length) % level.length].box);
      }
    }
  }
</script>

<div class="map" bind:clientWidth={width} bind:clientHeight={height}>
  <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions, a11y_no_interactive_element_to_noninteractive_role -->
  <canvas
    bind:this={canvas}
    style:width="{width}px"
    style:height="{height}px"
    tabindex="0"
    role="application"
    aria-label="Storage map of {data.name}. Arrow keys move between items, Enter opens a folder, Backspace goes up. The List view shows the same data as a table."
    onmousemove={(e) => (hover = at(e))}
    onmouseleave={() => (hover = null)}
    onclick={(e) => {
      const s = at(e);
      if (s) onselect(s.box);
      else if (view === "rings" && Math.hypot(pointer.x - width / 2, pointer.y - height / 2) < Math.min(width, height) * 0.14) onup();
    }}
    ondblclick={(e) => { const s = at(e); if (s) open(s.box.isFolder ? s : (s.parent ?? s)); }}
    onkeydown={keys}
  ></canvas>
  <div class="visually-hidden" aria-live="polite">
    {#if selected}{selected.name}, {size(selected.size)}{/if}
  </div>
  {#if hover}
    <div
      class="tip"
      style:left="{Math.min(pointer.x + 14, Math.max(0, width - 280))}px"
      style:top="{pointer.y + 90 > height ? pointer.y - 78 : pointer.y + 16}px"
    >
      <strong class="wrap">{hover.box.name}</strong>
      <div>{size(hover.box.size)}{hover.box.isFolder ? `, ${plural(hover.box.files, "file")}` : ""}</div>
      <div class="small quiet">
        {data.size ? ((hover.box.size / data.size) * 100).toFixed(1) : 0}% of {data.name}
      </div>
    </div>
  {/if}
  {#if !shapes.length}
    <p class="quiet none">This folder takes no space on disk.</p>
  {/if}
</div>

<style>
  .map {
    position: relative;
    width: 100%;
    height: 100%;
    min-height: 0;
    overflow: hidden;
  }
  canvas {
    position: absolute;
    inset: 0;
    cursor: pointer;
  }
  .tip {
    position: absolute;
    width: max-content;
    max-width: 280px;
    padding: 7px 10px;
    background: var(--panel);
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius);
    box-shadow: var(--shadow);
    pointer-events: none;
    z-index: 5;
  }
  .none {
    position: absolute;
    inset: 16px;
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
