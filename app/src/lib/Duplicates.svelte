<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import { api } from "./api";
  import { folderOf, plural, size, when } from "./format";
  import ScanChoice from "./ScanChoice.svelte";
  import { app, ask, attempt, reportOutcome, run } from "./state.svelte";
  import Thumb from "./Thumb.svelte";
  import type { DuplicateReport } from "./types";

  let report = $state.raw<DuplicateReport | null>(null);
  let shown = $state(30);
  /** Per group: the copy to keep. */
  const keep = new SvelteMap<string, string>();
  const remove = new SvelteSet<string>();

  async function find() {
    const r = await run("Finding duplicates", (id) => api.duplicates(id, app.root, 0));
    if (!r) return;
    report = r;
    shown = 30;
    keep.clear();
    remove.clear();
  }

  function setKeep(hash: string, path: string) {
    keep.set(hash, path);
    remove.delete(path);
  }

  function others(g: DuplicateReport["groups"][number]) {
    const kept = keep.get(g.hash) ?? g.copies[0].path;
    keep.set(g.hash, kept);
    for (const c of g.copies) if (c.path !== kept && !c.protected) remove.add(c.path);
  }

  const removals = $derived(
    (report?.groups ?? [])
      .map((g) => ({
        keep: keep.get(g.hash) ?? "",
        size: g.size,
        remove: g.copies.map((c) => c.path).filter((p) => remove.has(p) && p !== keep.get(g.hash)),
        // Groups where every copy is ticked have nothing to keep.
      }))
      .filter((r) => r.remove.length),
  );
  const number = $derived(removals.reduce((a, r) => a + r.remove.length, 0));
  const bytes = $derived(removals.reduce((a, r) => a + r.remove.length * r.size, 0));

  async function recycle() {
    const yes = await ask({
      title: `Remove ${plural(number, "duplicate")}?`,
      lines: [
        `${size(bytes)} in ${plural(number, "file")} will go to the Recycle Bin. One chosen copy of each stays.`,
        "Each file is compared with the kept copy again, byte for byte, before it is removed.",
      ],
      confirm: `Remove ${plural(number, "file")}`,
      danger: true,
    });
    if (!yes) return;
    const out = await run("Removing duplicates", (id) =>
      api.removeDuplicates(id, removals.map(({ keep, remove }) => ({ keep, remove }))),
    );
    if (out) {
      reportOutcome(out, "Removed");
      report = null;
    }
  }
</script>

<section class="stack">
  <div class="row between">
    <ScanChoice />
    <button class="primary" disabled={!app.root} onclick={find}>Find identical files</button>
  </div>
  <p class="small quiet">
    Files count as duplicates only when every byte is the same. Pictures that merely look alike are under Libraries, Similar.
  </p>
  {#if report}
    <p><strong>{plural(report.totalGroups, "group")}</strong>, {size(report.wasted)} in extra copies.{report.unreadable ? ` ${plural(report.unreadable, "file")} could not be read.` : ""}</p>
    {#each report.groups.slice(0, shown) as g (g.hash)}
      <div class="panel stack">
        <div class="row between">
          <strong>{plural(g.copies.length, "copy", "copies")} of {size(g.size)} each</strong>
          <button onclick={() => others(g)}>Tick all but the kept copy</button>
        </div>
        <div class="copies">
          {#each g.copies as c (c.path)}
            <div class="copy" class:kept={keep.get(g.hash) === c.path}>
              <div class="pic"><Thumb path={c.path} fit="contain" /></div>
              <span class="wrap small"><strong>{c.path.slice(c.path.lastIndexOf("\\") + 1)}</strong><br />{folderOf(c.path)}<br /><span class="quiet">Changed {when(c.modified)}</span></span>
              {#if c.protected}<span class="tag warn">{c.protected}</span>{/if}
              <label class="check"><input type="radio" name={g.hash} checked={keep.get(g.hash) === c.path} onchange={() => setKeep(g.hash, c.path)} />Keep</label>
              <label class="check">
                <input type="checkbox" disabled={!!c.protected || !keep.get(g.hash) || keep.get(g.hash) === c.path} checked={remove.has(c.path)} onchange={(e) => (e.currentTarget.checked ? remove.add(c.path) : remove.delete(c.path))} />
                Remove
              </label>
              <button class="plain" onclick={() => attempt(() => api.reveal(c.path))}>Show in folder</button>
            </div>
          {/each}
        </div>
      </div>
    {:else}
      <div class="empty"><h2>No duplicates found</h2><p>Nothing above the minimum size in Settings appears twice.</p></div>
    {/each}
    {#if report.groups.length > shown}<div><button onclick={() => (shown += 30)}>Show more groups</button></div>{/if}
    {#if report.groups.length}
      <div class="bar row between">
        <span>{plural(number, "file")} ticked, {size(bytes)}</span>
        <button class="primary" disabled={!number} onclick={recycle}>Move to Recycle Bin</button>
      </div>
    {/if}
  {/if}
</section>

<style>
  .copies {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(210px, 1fr));
    gap: 10px;
  }
  .copy {
    display: grid;
    gap: 6px;
    align-content: start;
    padding: 8px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }
  .copy.kept {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .pic {
    height: 110px;
    overflow: hidden;
  }
  .bar {
    position: sticky;
    bottom: -32px;
    padding: 10px 0;
    background: var(--page);
    border-top: 1px solid var(--rule);
  }
</style>
