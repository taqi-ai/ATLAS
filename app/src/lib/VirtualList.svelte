<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import type { Snippet } from "svelte";
  import { indexAt, rows } from "./rows";

  // Draws only the rows in view, so very long lists stay quick.
  let {
    count,
    rowHeight,
    row,
    label,
    onend,
    resetKey = "",
  }: {
    count: number;
    /** One height for every row, or a height per row. */
    rowHeight: number | ((index: number) => number);
    row: Snippet<[number]>;
    label: string;
    onend?: () => void;
    resetKey?: string | number;
  } = $props();

  let top = $state(0);
  let height = $state(400);
  let box: HTMLDivElement | undefined = $state();

  const layout = $derived(rows(count, rowHeight));
  const first = $derived(Math.max(0, indexAt(layout, top) - 4));
  const last = $derived(count ? Math.min(count, indexAt(layout, top + height) + 5) : 0);
  const visible = $derived(Array.from({ length: Math.max(0, last - first) }, (_, i) => first + i));

  $effect(() => {
    resetKey;
    if (box) box.scrollTop = 0;
    top = 0;
  });

  $effect(() => {
    if (count > 0 && last >= count) onend?.();
  });
</script>

<div
  class="scroll"
  bind:this={box}
  bind:clientHeight={height}
  onscroll={() => (top = box?.scrollTop ?? 0)}
  role="list"
  aria-label={label}
>
  <div style:height="{layout.total}px" style:position="relative">
    {#each visible as i (i)}
      <div class="slot" role="listitem" style:top="{layout.at(i)}px" style:height="{layout.size(i)}px">
        {@render row(i)}
      </div>
    {/each}
  </div>
</div>

<style>
  .scroll {
    height: 100%;
    overflow: auto;
    min-height: 0;
  }
  .slot {
    position: absolute;
    left: 0;
    right: 0;
    overflow: hidden;
  }
</style>
