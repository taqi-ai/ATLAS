<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { api, pickFolder } from "../lib/api";
  import { colour } from "../lib/colors";
  import { plural, size, when, whenExact } from "../lib/format";
  import { app, attempt, go, loadSummary, scan } from "../lib/state.svelte";
  import type { Batch, Drive } from "../lib/types";

  let batches = $state.raw<Batch[]>([]);
  let trend = $state.raw<Record<string, number>>({});

  const drives = $derived(app.boot?.drives ?? []);
  const folderScans = $derived(
    app.boot?.scans.filter((s) => !drives.some((d) => d.root.toLowerCase() === s.meta.root.toLowerCase())) ?? [],
  );
  const scanned = $derived(Object.values(app.summaries));
  const consumers = $derived(
    scanned
      .flatMap((s) => s.top.map((e) => ({ ...e, root: s.root })))
      .sort((a, b) => b.size - a.size)
      .slice(0, 8),
  );

  $effect(() => {
    app.revision;
    attempt(api.batches).then((b) => (batches = b?.slice(0, 5) ?? []));
  });

  $effect(() => {
    for (const s of app.boot?.scans ?? []) {
      const root = s.meta.root;
      if (!app.summaries[root]) loadSummary(root);
      s.meta.scannedAt;
      api.history(root).then((h) => {
        if (h.length > 1) trend[root] = h[h.length - 1].bytes - h[h.length - 2].bytes;
        trend = { ...trend };
      }).catch(() => {});
    }
  });

  const kindName: Record<Drive["kind"], string> = {
    system: "System drive",
    data: "Data drive",
    removable: "Removable drive",
    network: "Network drive",
    optical: "Disc drive",
    ram: "Memory drive",
  };

  const excluded = (d: Drive) => app.boot?.settings.excludedDrives.includes(d.root) ?? false;

  function explore(root: string, node = 0) {
    app.root = root;
    app.node = node;
    go("explore");
  }

  async function scanFolder() {
    const folder = await pickFolder("Choose a folder to scan");
    if (folder) await scan(folder);
  }
</script>

<div class="page">
  <div class="inner">
    <div class="row between">
      <div>
        <h1>Overview</h1>
        <p class="quiet">Scanning only reads. Nothing is moved or removed unless you approve it.</p>
      </div>
      <button onclick={scanFolder}>Scan a folder</button>
    </div>

    {#if app.boot?.recovery.needsAttention.length}
      <div class="notice warn">
        <h2>A change was interrupted last time</h2>
        <p>
          {plural(app.boot.recovery.needsAttention.length, "item")} need a look.
          <button class="link" onclick={() => go("activity")}>Open Activity</button>
        </p>
      </div>
    {/if}

    <section class="panel flush" aria-label="Drives">
      {#each drives as d (d.root)}
        {@const s = app.summaries[d.root]}
        {@const used = d.total - d.free}
        <article>
          <div class="row between">
            <div>
              <h2>{d.letter} {d.label}</h2>
              <p class="small quiet">{kindName[d.kind]}{d.fileSystem ? `, ${d.fileSystem}` : ""}</p>
            </div>
            <div class="row">
              {#if excluded(d)}<span class="tag">Left out of scans</span>{/if}
              {#if s}<button onclick={() => explore(d.root)}>Explore</button>{/if}
              <button class:primary={!s} disabled={excluded(d)} onclick={() => scan(d.root)}>{s ? "Scan again" : "Scan"}</button>
            </div>
          </div>
          {#if d.ready && d.total}
            <div
              class="shelf"
              role="img"
              aria-label="{Math.round((used / d.total) * 100)}% used"
            >
              {#if s}
                {#each s.categories.filter((c) => c.bytes / d.total > 0.004) as c (c.key)}
                  <i style:width="{(c.bytes / d.total) * 100}%" style:background={colour(c.key, "category")} title="{c.label}: {size(c.bytes)}"></i>
                {/each}
                <i class="rest" style:width="{(Math.max(0, used - s.categories.filter((c) => c.bytes / d.total > 0.004).reduce((a, c) => a + c.bytes, 0)) / d.total) * 100}%" title="Other and unaccounted"></i>
              {:else}
                <i class="rest" style:width="{(used / d.total) * 100}%"></i>
              {/if}
            </div>
            <div class="row between figures">
              <span><strong>{size(used)}</strong> used of {size(d.total)} ({Math.round((used / d.total) * 100)}%)</span>
              <span><strong>{size(d.free)}</strong> free</span>
            </div>
          {:else}
            <p class="quiet">Space is read when you scan this drive.</p>
          {/if}
          {#if s}
            <ul class="legend">
              {#each s.categories.slice(0, 6) as c (c.key)}
                <li><span class="swatch" style:background={colour(c.key, "category")}></span>{c.label} <span class="quiet">{size(c.bytes)}</span></li>
              {/each}
            </ul>
            <p class="small quiet">
              Scanned {whenExact(s.scannedAt)}. {plural(s.files, "file")}.
              {#if !s.complete}
                {s.coverage.cancelled ? "The scan was stopped early." : `${plural(s.coverage.denied + s.coverage.otherErrors, "folder")} could not be read.`}
              {/if}
              {#if trend[s.root]}
                {size(Math.abs(trend[s.root]))} {trend[s.root] > 0 ? "more" : "less"} than the scan before.
              {/if}
            </p>
            {#each s.notes as n}<div class="notice small">{n}</div>{/each}
          {/if}
        </article>
      {/each}
      {#each folderScans as f (f.meta.root)}
        {@const s = app.summaries[f.meta.root]}
        <article class="row between">
          <div class="grow">
            <h3 class="path">{f.meta.root}</h3>
            <p class="small quiet">Folder scanned {when(f.meta.scannedAt)}{s ? `, ${size(s.size)}` : ""}</p>
          </div>
          <button class="plain" onclick={async () => { await attempt(() => api.forgetScan(f.meta.root)); delete app.summaries[f.meta.root]; app.boot!.scans = app.boot!.scans.filter((x) => x.meta.root !== f.meta.root); if (app.root === f.meta.root) app.root = ""; }}>Forget</button>
          <button onclick={() => explore(f.meta.root)}>Explore</button>
        </article>
      {/each}
    </section>

    {#if scanned.length}
      <div class="two">
        <section class="stack">
          <h2>What is using space</h2>
          <div class="panel flush">
            <table>
              <thead><tr><th>Folder or file</th><th class="num">Size</th></tr></thead>
              <tbody>
                {#each consumers as c (c.root + c.id)}
                  <tr>
                    <td class="wrap"><button class="link" onclick={() => (c.isFolder ? explore(c.root, c.id) : explore(c.root))}>{c.path}</button></td>
                    <td class="num">{size(c.size)}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </section>
        <section class="stack">
          <h2>Worth knowing</h2>
          <div class="panel stack">
            {#each scanned.flatMap((s) => s.statements.map((x) => ({ ...x, root: s.root }))).sort((a, b) => b.bytes - a.bytes).slice(0, 6) as st}
              <p class="wrap">
                {st.text}
                {#if st.folder !== null}<button class="link" onclick={() => explore(st.root, st.folder!)}>Show it</button>{/if}
              </p>
            {/each}
          </div>
        </section>
      </div>
    {/if}

    <div class="two">
      <section class="stack">
        <h2>Free up space</h2>
        <div class="panel stack">
          <p>Clean Up finds temporary files and caches that programs can rebuild, and keeps your own files separate for review.</p>
          <div class="row">
            <button class="primary" onclick={() => go("cleanup", "safe")}>Find what can be cleaned</button>
            <button onclick={() => go("cleanup", "duplicates")}>Find duplicates</button>
            <button onclick={() => go("cleanup", "large")}>Large and old files</button>
          </div>
          <div class="row">
            <button class="plain" onclick={() => go("organise")}>Organise a folder</button>
            <button class="plain" onclick={() => go("libraries", "events")}>Sort photos into events</button>
          </div>
        </div>
      </section>
      <section class="stack">
        <h2>Recent changes</h2>
        <div class="panel stack">
          {#each batches as b (b.id)}
            <div class="row between">
              <span class="grow wrap">{b.title}</span>
              <span class="small quiet">{when(b.created)}</span>
            </div>
          {:else}
            <p class="quiet">Nothing has been changed yet. Every change you approve is recorded here and in Activity.</p>
          {/each}
          {#if batches.length}<button class="link" onclick={() => go("activity")}>See all and undo</button>{/if}
        </div>
      </section>
    </div>
  </div>
</div>

<style>
  article {
    display: grid;
    gap: 10px;
    padding: 18px;
    border-bottom: 1px solid var(--rule);
  }
  article:last-child {
    border-bottom: 0;
  }
  article.row {
    display: flex;
  }
  .shelf {
    display: flex;
    gap: 2px;
    height: 18px;
    background: var(--sunken);
    border-radius: 5px;
    overflow: hidden;
  }
  .shelf i {
    display: block;
    height: 100%;
    flex: none;
  }
  .shelf .rest {
    background: var(--c0);
    flex-shrink: 1;
  }
  .figures {
    font-variant-numeric: tabular-nums;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 18px;
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: 13px;
  }
  .legend li {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .two {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(340px, 1fr));
    gap: 20px;
    align-items: start;
  }
  td .link {
    white-space: normal;
    text-align: left;
    justify-content: flex-start;
  }
</style>
