<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { SvelteSet } from "svelte/reactivity";
  import { api } from "../lib/api";
  import { count, fileName, folderOf, plural, size, when } from "../lib/format";
  import { app, ask, attempt, go, reportOutcome, run } from "../lib/state.svelte";
  import Duplicates from "../lib/Duplicates.svelte";
  import Insights from "../lib/Insights.svelte";
  import VirtualList from "../lib/VirtualList.svelte";
  import type { Finding } from "../lib/types";

  type Tab = "safe" | "duplicates" | "large" | "empty" | "odd" | "protected";
  const tab = $derived((app.tab.cleanup as Tab) || "safe");
  const tabs: [Tab, string][] = [
    ["safe", "Cleanup"], ["duplicates", "Duplicates"], ["large", "Large and old"],
    ["empty", "Empty folders"], ["odd", "Odd files"], ["protected", "Never cleaned"],
  ];

  let findings = $state.raw<Finding[] | null>(null);
  /** Safe rules ticked as a whole. */
  const rules = new SvelteSet<string>();
  /** Individual files ticked in review rules. */
  const files = new SvelteSet<string>();
  let openRule = $state("");

  const safe = $derived(findings?.filter((f) => f.safety === "safe") ?? []);
  const review = $derived(findings?.filter((f) => f.safety === "review") ?? []);
  const chosenSafe = $derived(safe.filter((f) => rules.has(f.rule) && f.count));
  const chosenReview = $derived(review.map((f) => ({ f, items: f.items.filter((i) => files.has(i.path)) })).filter((x) => x.items.length));
  const total = $derived(
    chosenSafe.reduce((a, f) => a + f.bytes, 0) +
    chosenReview.reduce((a, x) => a + x.items.reduce((b, i) => b + i.size, 0), 0),
  );
  const number = $derived(chosenSafe.reduce((a, f) => a + f.count, 0) + chosenReview.reduce((a, x) => a + x.items.length, 0));
  const permanent = $derived(app.boot!.settings.cleanPermanently);

  async function look() {
    const r = await run("Looking for cleanup", api.cleanupScan);
    if (!r) return;
    findings = r;
    rules.clear();
    files.clear();
    // Smart Clean ticks only the rules the user allows in Settings.
    for (const f of r) if (f.safety === "safe" && f.count && app.boot!.settings.smartCleanRules.includes(f.rule)) rules.add(f.rule);
  }

  async function clean() {
    const lines = [
      ...chosenSafe.map((f) => `${f.title}: ${plural(f.count, "file")}, ${size(f.bytes)}`),
      ...chosenReview.map((x) => `${x.f.title}: ${plural(x.items.length, "file")} that you ticked`),
    ];
    if (permanent && chosenSafe.length) {
      lines.push("Temporary files and caches will be deleted permanently, as set in Settings. They cannot be restored.");
      if (chosenReview.length) lines.push("Your own files go to the Recycle Bin.");
    } else {
      lines.push("Everything goes to the Recycle Bin. The space is freed when you empty it. Files in use are skipped.");
    }
    const yes = await ask({ title: `Clean ${plural(number, "file")}?`, lines, confirm: `Clean ${size(total)}`, danger: permanent && !!chosenSafe.length });
    if (!yes) return;
    const choices = [
      ...chosenSafe.map((f) => ({ rule: f.rule, all: true, paths: [] })),
      ...chosenReview.map((x) => ({ rule: x.f.rule, all: false, paths: x.items.map((i) => i.path) })),
    ];
    const out = await run("Cleaning", (id) => api.cleanupRun(id, choices));
    if (out) {
      reportOutcome(out, "Removed");
      await look();
    }
  }
</script>

<div class="page">
  <div class="inner">
    <div>
      <h1>Clean Up</h1>
      <p class="quiet">Cleaning removes files. It is separate from organising, and nothing is removed until you confirm.</p>
    </div>
    <div class="tabs" role="tablist">
      {#each tabs as [id, label]}
        <button role="tab" aria-selected={tab === id} onclick={() => go("cleanup", id)}>{label}</button>
      {/each}
    </div>

    {#if tab === "safe"}
      {#if !findings}
        <div class="empty">
          <h2>Find what can be cleaned</h2>
          <p>Looks in temporary folders, caches, crash reports and your Downloads. Looking changes nothing.</p>
          <button class="primary" onclick={look}>Look now</button>
        </div>
      {:else}
        <section class="stack">
          <h2>Safe to clean</h2>
          <p class="small quiet">Disposable or rebuildable data, matched by fixed rules. Ticked rules are the ones Smart Clean is allowed to use.</p>
          <div class="panel flush">
            {#each safe as f (f.rule)}
              <article>
                <label class="check">
                  <input type="checkbox" disabled={!f.count} checked={rules.has(f.rule)} onchange={(e) => (e.currentTarget.checked ? rules.add(f.rule) : rules.delete(f.rule))} />
                  <span><strong>{f.title}</strong><br /><span class="small">{f.description}</span><br /><span class="small quiet">If removed: {f.ifRemoved}</span></span>
                </label>
                <div class="totals">
                  <strong class="num">{size(f.bytes)}</strong>
                  <span class="small quiet">{plural(f.count, "file")}</span>
                  {#if f.count}<button class="link" aria-expanded={openRule === f.rule} onclick={() => (openRule = openRule === f.rule ? "" : f.rule)}>{openRule === f.rule ? "Hide" : "Show"} files</button>{/if}
                </div>
                {#if openRule === f.rule}
                  <ul class="sample">
                    {#each f.items.slice(0, 40) as i}<li><span class="path grow" title={i.path}>{i.path}</span><span class="num small">{size(i.size)}</span></li>{/each}
                    {#if f.count > 40}<li class="quiet small">and {count(f.count - 40)} more</li>{/if}
                  </ul>
                {/if}
              </article>
            {/each}
          </div>

          <h2>Needs review</h2>
          <p class="small quiet">These may matter to you, so each file has to be ticked.</p>
          <div class="panel flush">
            {#each review as f (f.rule)}
              <article>
                <div><strong>{f.title}</strong><br /><span class="small">{f.description}</span><br /><span class="small quiet">If removed: {f.ifRemoved}</span></div>
                <div class="totals">
                  <strong class="num">{size(f.bytes)}</strong>
                  <span class="small quiet">{plural(f.count, "file")}</span>
                  {#if f.count}<button class="link" aria-expanded={openRule === f.rule} onclick={() => (openRule = openRule === f.rule ? "" : f.rule)}>{openRule === f.rule ? "Hide" : "Choose"} files</button>{/if}
                </div>
                {#if openRule === f.rule}
                  <div class="pick">
                    <VirtualList count={f.items.length} rowHeight={44} label={f.title}>
                      {#snippet row(n)}
                        {@const i = f.items[n]}
                        {#if i}
                          <div class="file">
                            <input type="checkbox" aria-label="Remove {fileName(i.path)}" checked={files.has(i.path)} onchange={(e) => (e.currentTarget.checked ? files.add(i.path) : files.delete(i.path))} />
                            <span class="grow"><span class="path block" title={i.path}>{fileName(i.path)}</span><span class="path block small quiet">{folderOf(i.path)}</span></span>
                            <span class="small quiet">{when(i.modified)}</span>
                            <span class="num">{size(i.size)}</span>
                            <button class="plain" onclick={() => attempt(() => api.reveal(i.path))}>Show</button>
                          </div>
                        {/if}
                      {/snippet}
                    </VirtualList>
                  </div>
                {/if}
              </article>
            {/each}
          </div>
          <div class="row between">
            <div class="row">
              <button onclick={look}>Look again</button>
              <button class="plain" onclick={() => api.openWindows("recycleBin")}>Open Recycle Bin</button>
              <button class="plain" onclick={() => api.openWindows("storageSettings")}>Windows storage settings</button>
            </div>
            <button class="primary" disabled={!number} onclick={clean}>Clean {plural(number, "file")}, {size(total)}</button>
          </div>
        </section>
      {/if}
    {:else if tab === "duplicates"}
      <Duplicates />
    {:else if tab === "protected"}
      <section class="panel stack">
        <h2>Never cleaned automatically</h2>
        <p>No rule in this app removes these. Duplicate removal and empty-folder removal also refuse them.</p>
        <ul>
          <li>Windows system files and drivers</li>
          <li>Installed applications and their databases</li>
          <li>Game libraries managed by launchers</li>
          <li>Development projects and environments</li>
          <li>Folders synced with OneDrive, Dropbox, Google Drive or iCloud</li>
          <li>Backups and personal photos, videos and music</li>
          <li>Any folder you mark as protected</li>
        </ul>
        {#if app.boot!.settings.protected.length}
          <h3>Your protected folders</h3>
          <ul>{#each app.boot!.settings.protected as p}<li class="wrap">{p}</li>{/each}</ul>
        {/if}
        <div><button onclick={() => go("settings")}>Change protected folders</button></div>
      </section>
    {:else}
      {#key tab}<Insights group={tab} />{/key}
    {/if}
  </div>
</div>

<style>
  article {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 130px;
    gap: 10px 16px;
    padding: 14px 16px;
    border-bottom: 1px solid var(--rule);
  }
  article:last-child {
    border-bottom: 0;
  }
  .totals {
    display: grid;
    justify-items: end;
    align-content: start;
  }
  .sample,
  .pick {
    grid-column: 1 / -1;
  }
  .sample {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .sample li {
    display: flex;
    gap: 12px;
  }
  .pick {
    height: 320px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }
  .file {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 44px;
    padding: 0 10px;
    border-bottom: 1px solid var(--rule);
  }
  .block {
    display: block;
  }
</style>
