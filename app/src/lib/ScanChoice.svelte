<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { pickFolder } from "./api";
  import { app, scan } from "./state.svelte";

  // Which scanned location a view looks at.
  async function scanFolder() {
    const folder = await pickFolder("Choose a folder to scan");
    if (folder) await scan(folder);
  }
</script>

<div class="row">
  {#if app.boot?.scans.length}
    <label class="row">Look in
      <select bind:value={app.root}>
        {#each app.boot.scans as s}<option value={s.meta.root}>{s.meta.root}</option>{/each}
      </select>
    </label>
  {:else}
    {#each app.boot?.drives.filter((d) => d.ready) ?? [] as d}
      <button onclick={() => scan(d.root)}>Scan {d.letter}</button>
    {/each}
  {/if}
  <button class="plain" onclick={scanFolder}>Scan a folder</button>
</div>
