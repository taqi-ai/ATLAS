<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { api } from "./api";
  import { plural, size, when } from "./format";
  import ScanChoice from "./ScanChoice.svelte";
  import { app, ask, attempt, go, reportOutcome, run } from "./state.svelte";
  import VirtualList from "./VirtualList.svelte";
  import type { InsightRow } from "./types";

  let { group }: { group: "large" | "empty" | "odd" } = $props();

  const choices = {
    large: [["files", "Largest files"], ["folders", "Largest folders"], ["old", "Old large files"]],
    empty: [["empty", "Empty folders"]],
    odd: [["shortcuts", "Broken shortcuts"], ["extensions", "Unexpected file types"]],
  };
  const explain: Record<string, string> = {
    files: "The biggest single files. Large does not mean unnecessary.",
    folders: "Folders where the space is concentrated.",
    old: "Personal files over 50 MB that have not changed for two years. Windows does not reliably record when a file was last opened, so some may still be in use.",
    empty: "Folders holding no files, outside Windows, programs, games and projects.",
    shortcuts: "Shortcuts pointing to something that no longer exists on a local drive.",
    extensions: "Files whose contents do not match their extension. A picture that is really a program deserves care.",
  };

  // svelte-ignore state_referenced_locally
  let which = $state(choices[group][0][0]);
  let rows = $state.raw<InsightRow[] | null>(null);
  const ticked = new SvelteSet<string>();

  $effect(() => {
    which;
    app.root;
    rows = null;
    ticked.clear();
  });

  async function look() {
    const w = which;
    const r = await run("Looking through the scan", (id) => api.insight(id, app.root, w));
    if (r && w === which) rows = r;
  }

  function show(r: InsightRow) {
    app.node = r.id;
    app.tab.explore = which === "folders" || which === "empty" ? "map" : "list";
    go("explore");
  }

  async function removeEmpty() {
    const paths = [...ticked];
    const yes = await ask({
      title: `Remove ${plural(paths.length, "empty folder")}?`,
      lines: ["They go to the Recycle Bin. A folder that has gained a file since the scan is left alone."],
      confirm: "Remove folders",
      danger: true,
    });
    if (!yes) return;
    const out = await run("Removing empty folders", (id) => api.removeEmptyFolders(id, paths));
    if (out) {
      reportOutcome(out, "Removed");
      await look();
    }
  }
</script>

<section class="stack">
  <div class="row between">
    <div class="row">
      <ScanChoice />
      {#if choices[group].length > 1}
        <div class="segmented" role="group" aria-label="What to look for">
          {#each choices[group] as [id, label]}<button aria-pressed={which === id} onclick={() => (which = id)}>{label}</button>{/each}
        </div>
      {/if}
    </div>
    <button class="primary" disabled={!app.root} onclick={look}>Show</button>
  </div>
  <p class="small quiet">{explain[which]}</p>
  {#if rows && !rows.length}
    <div class="empty"><h2>Nothing found</h2><p>Nothing in this scan matches.</p></div>
  {:else if rows}
    <div class="list">
      <VirtualList count={rows.length} rowHeight={52} label={which} resetKey={which}>
        {#snippet row(n)}
          {@const r = rows![n]}
          {#if r}
            <div class="line">
              {#if which === "empty"}
                <input type="checkbox" aria-label="Remove {r.name}" checked={ticked.has(r.path)} onchange={(e) => (e.currentTarget.checked ? ticked.add(r.path) : ticked.delete(r.path))} />
              {/if}
              <span class="grow"><span class="path block" title={r.path}>{r.path}</span><span class="path block small quiet">{r.note}</span></span>
              <span class="small quiet">{when(r.modified)}</span>
              <span class="num">{which === "empty" ? "" : size(r.size)}</span>
              <button class="plain" onclick={() => show(r)}>Explain</button>
              <button class="plain" onclick={() => attempt(() => api.reveal(r.path))}>Show in folder</button>
            </div>
          {/if}
        {/snippet}
      </VirtualList>
    </div>
    {#if which === "empty"}
      <div class="row between">
        <button onclick={() => rows!.forEach((r) => ticked.add(r.path))}>Tick all</button>
        <button class="primary" disabled={!ticked.size} onclick={removeEmpty}>Remove {plural(ticked.size, "folder")}</button>
      </div>
    {/if}
  {/if}
</section>

<style>
  .list {
    height: min(60vh, 640px);
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--panel);
  }
  .line {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 52px;
    padding: 0 12px;
    border-bottom: 1px solid var(--rule);
  }
  .block {
    display: block;
  }
</style>
