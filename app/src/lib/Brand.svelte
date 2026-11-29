<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts" module>
  // The drawings live in /brand.
  import atlasBanner from "../../../brand/atlas/atlas-banner.svg?raw";
  import atlasMark from "../../../brand/atlas/atlas-mark-white.svg?raw";
  import atlasWordmark from "../../../brand/atlas/atlas-wordmark-white.svg?raw";
  import krnellLockup from "../../../brand/krnell-lockup-white.svg?raw";
  import krnellWordmark from "../../../brand/krnell-wordmark-white.svg?raw";

  // The banner keeps its own black and white. The others take the text colour,
  // so they read correctly in both themes.
  const tinted = (svg: string) => svg.replace('fill="#ffffff"', 'fill="currentColor"');
  const ART = {
    "atlas-banner": atlasBanner,
    "atlas-mark": tinted(atlasMark),
    "atlas-wordmark": tinted(atlasWordmark),
    "krnell-lockup": tinted(krnellLockup),
    "krnell-wordmark": tinted(krnellWordmark),
  };
</script>

<script lang="ts">
  let { art, height }: { art: keyof typeof ART; height: number } = $props();
</script>

<span style:--height="{height}px">{@html ART[art]}</span>

<style>
  span {
    display: inline-flex;
    max-width: 100%;
    line-height: 0;
  }
  span :global(svg) {
    height: var(--height);
    width: auto;
    max-width: 100%;
  }
</style>
