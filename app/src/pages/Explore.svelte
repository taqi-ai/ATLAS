<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { ChevronRight, Folder, FolderOpen, RefreshCw, Search } from "@lucide/svelte";
  import { api, pickFolder } from "../lib/api";
  import { colour } from "../lib/colors";
  import { count, folderOf, plural, size, when } from "../lib/format";
  import { app, attempt, run, save, scan } from "../lib/state.svelte";
  import StorageMap from "../lib/StorageMap.svelte";
  import Thumb from "../lib/Thumb.svelte";
  import VirtualList from "../lib/VirtualList.svelte";
  import type { Box, Entry, Explanation, Listing, StorageMapData } from "../lib/types";

  type View = "map" | "rings" | "list" | "grid";
  let view = $state<View>((app.tab.explore as View) ?? "map");
  let mode = $state<"folder" | "kind" | "category">("folder");
  let search = $state("");
  let kind = $state("");
  let minSize = $state(0);
  let olderDays = $state(0);
  let sort = $state("size");
  let ascending = $state(false);

  let map = $state.raw<StorageMapData | null>(null);
  let listing = $state.raw<Listing | null>(null);
  let rows = $state.raw<Entry[]>([]);
  let selected = $state.raw<Box | null>(null);
  let selectedId = $state<number | null>(null);
  let detail = $state.raw<Explanation | null>(null);
  let modelText = $state("");
  let loading = $state(false);
  let error = $state("");
  let tree = $state<{ entry: Entry; depth: number; open: boolean }[]>([]);
  let gridWidth = $state(600);

  const filtering = $derived(!!(search || kind || minSize || olderDays));
  const tabular = $derived(view === "list" || view === "grid" || filtering);
  const roots = $derived(app.boot?.scans.map((s) => s.meta.root) ?? []);
  const summary = $derived(app.summaries[app.root]);
  const crumbs = $derived((tabular ? listing?.crumbs : map?.crumbs) ?? map?.crumbs ?? []);
  const columns = $derived(Math.max(2, Math.floor(gridWidth / 170)));
  const thumbnails = $derived(app.boot!.settings.showThumbnails);
  const isMedia = (e: Entry) => e.kind === "image" || e.kind === "video";

  const query = $derived({
    search,
    kind,
    minSize,
    olderDays,
    sort,
    ascending,
    // Grid view and filters look through sub-folders.
    deep: filtering || view === "grid",
  });

  let request = 0;
  $effect(() => {
    const [root, node, q, m, t] = [app.root, app.node, query, mode, tabular];
    app.revision;
    summary?.scannedAt;
    if (!root) return;
    const mine = ++request;
    loading = true;
    const timer = setTimeout(async () => {
      try {
        if (t) {
          const l = await api.list(root, node, { ...q, offset: 0, limit: 500 });
          if (mine !== request) return;
          listing = l;
          rows = l.rows;
        } else {
          const d = await api.treemap(root, node, m, 3);
          if (mine !== request) return;
          map = d;
          selected = null;
        }
        error = "";
      } catch (e) {
        if (mine === request) error = String(e);
      }
      if (mine === request) loading = false;
    }, q.search ? 180 : 0);
    return () => clearTimeout(timer);
  });

  let fetching = false;
  async function more() {
    if (fetching || !listing || rows.length >= listing.total) return;
    fetching = true;
    const mine = request;
    const next = await attempt(() =>
      api.list(app.root, app.node, { ...query, offset: rows.length, limit: 500 }),
    );
    if (next && mine === request) rows = [...rows, ...next.rows];
    fetching = false;
  }

  // The folder tree on the left.
  $effect(() => {
    const root = app.root;
    app.revision;
    summary?.scannedAt;
    tree = [];
    if (root) {
      attempt(() => api.folders(root, 0)).then((f) => {
        if (f && root === app.root) tree = f.map((entry) => ({ entry, depth: 0, open: false }));
      });
    }
  });

  async function toggle(i: number) {
    const row = tree[i];
    if (row.open) {
      let end = i + 1;
      while (end < tree.length && tree[end].depth > row.depth) end++;
      tree.splice(i + 1, end - i - 1);
      row.open = false;
    } else {
      const kids = await attempt(() => api.folders(app.root, row.entry.id));
      if (!kids) return;
      row.open = true;
      const at = tree.indexOf(row);
      tree.splice(at + 1, 0, ...kids.map((entry) => ({ entry, depth: row.depth + 1, open: false })));
    }
  }

  async function inspect(id: number | null) {
    selectedId = id;
    modelText = "";
    detail = null;
    if (id === null) return;
    const e = await attempt(() => api.explain(app.root, id));
    if (selectedId === id) detail = e ?? null;
  }

  function open(id: number) {
    app.node = id;
    search = "";
    inspect(null);
  }

  function up() {
    if (crumbs.length > 1) open(crumbs[crumbs.length - 2][0]);
  }

  function changeRoot(root: string) {
    // Nothing would reload if the location stayed the same.
    if (root === app.root) return;
    app.root = root;
    app.node = 0;
    map = null;
    listing = null;
    inspect(null);
  }

  async function scanFolder() {
    const folder = await pickFolder("Choose a folder to scan");
    if (folder) await scan(folder);
  }

  function setView(v: View) {
    view = v;
    app.tab.explore = v;
  }

  function sortBy(key: string) {
    if (sort === key) ascending = !ascending;
    else {
      sort = key;
      ascending = key === "name";
    }
  }

  async function reread() {
    await run("Reading the folder again", (id) => api.refresh(id, app.root, app.node));
    const s = await attempt(() => api.summary(app.root));
    if (s) app.summaries[app.root] = s;
    app.revision++;
  }

  async function askModel() {
    const id = selectedId;
    if (id === null) return;
    const text = await run("Asking the model", (t) => api.aiExplain(t, app.root, id));
    if (text && selectedId === id) modelText = text;
  }

  const legend = $derived(
    (mode === "kind" ? summary?.kinds : summary?.categories)?.filter((s) => s.bytes > 0) ?? [],
  );

  const advice: Record<Explanation["advice"], [string, string]> = {
    keep: ["Keep it", "good"],
    yourCall: ["Your decision", ""],
    safeToRemove: ["Safe to remove", "good"],
    useSettings: ["Remove it the proper way", "warn"],
  };
</script>

<div class="explore">
  <header>
    <div class="row">
      <h1>Explore Storage</h1>
      <span class="grow"></span>
      {#if roots.length}
        <select aria-label="Scanned location" value={app.root} onchange={(e) => changeRoot(e.currentTarget.value)}>
          {#each roots as r}<option value={r}>{r}</option>{/each}
        </select>
      {/if}
      <button onclick={scanFolder}>Scan a folder</button>
      {#if app.root}<button onclick={() => scan(app.root)}><RefreshCw size={15} />Scan again</button>{/if}
    </div>
    {#if app.root}
      <div class="row">
        <div class="segmented" role="group" aria-label="View">
          {#each [["map", "Map"], ["rings", "Rings"], ["list", "List"], ["grid", "Grid"]] as const as [id, label]}
            <button aria-pressed={view === id} onclick={() => setView(id)}>{label}</button>
          {/each}
        </div>
        {#if !tabular}
          <select aria-label="Colour and group by" bind:value={mode}>
            <option value="folder">By folder</option>
            <option value="kind">By file type</option>
            <option value="category">By purpose</option>
          </select>
        {/if}
        {#if view !== "rings"}
          <label class="switch">
            <input type="checkbox" role="switch" checked={thumbnails} onchange={(e) => { const on = e.currentTarget.checked; save((s) => (s.showThumbnails = on)); }} />
            Thumbnails
          </label>
        {/if}
        <label class="search">
          <Search size={15} aria-hidden="true" />
          <input type="search" placeholder="Search this folder" aria-label="Search this folder" bind:value={search} />
        </label>
        <select aria-label="File type" bind:value={kind}>
          <option value="">All types</option>
          {#each summary?.kinds ?? [] as k}<option value={k.key}>{k.label}</option>{/each}
        </select>
        <select aria-label="Minimum size" bind:value={minSize}>
          <option value={0}>Any size</option>
          <option value={10485760}>Over 10 MB</option>
          <option value={104857600}>Over 100 MB</option>
          <option value={1073741824}>Over 1 GB</option>
        </select>
        <select aria-label="Age" bind:value={olderDays}>
          <option value={0}>Any age</option>
          <option value={30}>Unchanged 30 days</option>
          <option value={365}>Unchanged 1 year</option>
          <option value={1095}>Unchanged 3 years</option>
        </select>
      </div>
      <div class="row crumbs">
        <nav aria-label="Folder path" class="row">
          {#each crumbs as [id, name], i (id)}
            {#if i}<ChevronRight size={13} aria-hidden="true" />{/if}
            <button class="plain" aria-current={i === crumbs.length - 1 ? "location" : undefined} onclick={() => open(id)}>{name}</button>
          {/each}
        </nav>
        <button class="plain" onclick={reread} title="Read this folder again">Update folder</button>
        <span class="grow"></span>
        <span class="quiet small">
          {#if tabular && listing}
            {plural(listing.total, "item")}, {size(listing.bytes)}
          {:else if map}
            {size(map.node.size)} in {plural(map.node.files, "file")}
          {/if}
        </span>
      </div>
      {#if summary?.stale}
        <div class="notice warn">Files have changed since this scan. Scan again to update the figures.</div>
      {/if}
    {/if}
  </header>

  {#if !app.root}
    <div class="blank">
      <div class="empty">
        <h2>Nothing scanned yet</h2>
        <p>A scan reads file names and sizes. It changes nothing.</p>
        <div class="row">
          {#each app.boot?.drives.filter((d) => d.ready) ?? [] as d}
            <button class="primary" onclick={() => scan(d.root)}>Scan {d.letter}</button>
          {/each}
          <button onclick={scanFolder}>Scan a folder</button>
        </div>
      </div>
    </div>
  {:else}
    <div class="body" class:has-detail={detail || (selected && selected.id === null)}>
      <aside class="tree" aria-label="Folders">
        <VirtualList count={tree.length} rowHeight={30} label="Folder tree">
          {#snippet row(i)}
            {@const r = tree[i]}
            {#if r}
              <div class="node" class:current={app.node === r.entry.id} style:padding-left="{r.depth * 14 + 4}px">
                <button class="plain twist" aria-label={r.open ? "Collapse" : "Expand"} aria-expanded={r.open} onclick={() => toggle(i)}>
                  <ChevronRight size={13} style="transform: rotate({r.open ? 90 : 0}deg)" />
                </button>
                <button class="plain name" onclick={() => open(r.entry.id)} title={r.entry.path}>
                  <span class="swatch" style:background={colour(r.entry.category, "folder")}></span>
                  <span class="path">{r.entry.name}</span>
                </button>
                <span class="num small quiet">{size(r.entry.size)}</span>
              </div>
            {/if}
          {/snippet}
        </VirtualList>
      </aside>

      <section class="content" aria-busy={loading}>
        {#if error}
          <div class="empty">
            <h2>This view could not be loaded</h2>
            <p class="wrap">{error}</p>
            <button class="primary" onclick={() => scan(app.root)}>Scan {app.root}</button>
          </div>
        {:else if !tabular}
          {#if map}
            <div class="canvas">
              <StorageMap
                data={map.map}
                view={view === "rings" ? "rings" : "map"}
                {mode}
                {selected}
                pictures={thumbnails}
                onselect={(b) => { selected = b; inspect(b.id); }}
                onopen={(b) => { if (b.id !== null) open(b.id); }}
                onup={up}
              />
            </div>
            <ul class="legend">
              {#each legend as s (s.key)}
                <li><span class="swatch" style:background={colour(s.key, mode)}></span>{s.label} <span class="quiet">{size(s.bytes)}</span></li>
              {/each}
            </ul>
          {:else}
            <p class="quiet pad" role="status">Drawing the map</p>
          {/if}
        {:else if listing && !rows.length}
          <div class="empty"><h2>Nothing matches</h2><p>Change the search or filters.</p></div>
        {:else if view === "grid"}
          <div class="gridbox" bind:clientWidth={gridWidth}>
            <VirtualList count={Math.ceil(rows.length / columns)} rowHeight={168} label="Files" onend={more} resetKey="{app.node}{JSON.stringify(query)}">
              {#snippet row(line)}
                <div class="tiles" style:grid-template-columns="repeat({columns}, minmax(0, 1fr))">
                  {#each rows.slice(line * columns, (line + 1) * columns) as e (e.id)}
                    <button class="tile" aria-pressed={selectedId === e.id} onclick={() => inspect(e.id)} ondblclick={() => e.isFolder && open(e.id)} title={e.path}>
                      <span class="pic">
                        {#if e.isFolder}<Folder size={36} />
                        {:else if thumbnails}<Thumb path={e.path} />
                        {:else}<span class="flat" style:background={colour(e.kind, "kind")}></span>{/if}
                      </span>
                      <span class="path">{e.name}</span>
                      <span class="small quiet">{size(e.size)}</span>
                    </button>
                  {/each}
                </div>
              {/snippet}
            </VirtualList>
          </div>
        {:else}
          <div class="head line">
            <button class="plain" onclick={() => sortBy("name")}>Name {sort === "name" ? (ascending ? "↑" : "↓") : ""}</button>
            <button class="plain end" onclick={() => sortBy("modified")}>Changed {sort === "modified" ? (ascending ? "↑" : "↓") : ""}</button>
            <button class="plain end" onclick={() => sortBy("size")}>Size {sort === "size" ? (ascending ? "↑" : "↓") : ""}</button>
          </div>
          <div class="listbox">
            <VirtualList count={rows.length} rowHeight={46} label="Files and folders" onend={more} resetKey="{app.node}{JSON.stringify(query)}">
              {#snippet row(i)}
                {@const e = rows[i]}
                {#if e}
                  <button class="line item" aria-pressed={selectedId === e.id} onclick={() => inspect(e.id)} ondblclick={() => e.isFolder && open(e.id)}>
                    <span class="who">
                      {#if e.isFolder}<span class="lead"><Folder size={16} /></span>
                      {:else if thumbnails && isMedia(e)}<span class="lead"><Thumb path={e.path} px={96} /></span>
                      {:else}<span class="lead"><span class="swatch" style:background={colour(e.kind, "kind")}></span></span>{/if}
                      <span class="grow">
                        <span class="path block">{e.name}</span>
                        <span class="path block small quiet">{filtering ? folderOf(e.path) : e.isFolder ? plural(e.files, "file") : ""}{e.denied ? "Windows denied access" : ""}{e.link ? "Link, not followed" : ""}</span>
                      </span>
                    </span>
                    <span class="num quiet">{when(e.modified)}</span>
                    <span class="num">{size(e.size)}</span>
                  </button>
                {/if}
              {/snippet}
            </VirtualList>
          </div>
        {/if}
      </section>

      <aside class="inspect" aria-label="Details">
        {#if detail || selected}
          <button class="plain close" onclick={() => { selected = null; inspect(null); }}>Close details</button>
        {/if}
        {#if detail}
          {#if !detail.isFolder}<div class="preview"><Thumb path={detail.path} px={1280} fit="contain" /></div>{/if}
          <div class="stack">
            <div>
              <h2>{detail.name}</h2>
              <p class="small quiet wrap">{detail.path}</p>
            </div>
            <div class="row">
              <strong class="big">{size(detail.size)}</strong>
              <span class="tag {advice[detail.advice][1]}">{advice[detail.advice][0]}</span>
            </div>
            <div class="row">
              {#if detail.isFolder && selectedId !== null && selectedId !== app.node}
                <button class="primary" onclick={() => open(selectedId!)}><FolderOpen size={15} />Open here</button>
              {/if}
              <button onclick={() => attempt(() => api.reveal(detail!.path))}>Show in folder</button>
              {#if !detail.isFolder}<button onclick={() => attempt(() => api.openFile(detail!.path))}>Open</button>{/if}
            </div>
            <dl>
              <dt>What is this?</dt><dd>{detail.what}</dd>
              <dt>Why is it this size?</dt><dd>{detail.whyLarge}</dd>
              <dt>What happens if you delete it?</dt><dd>{detail.ifDeleted}</dd>
              <dt>Recommendation</dt><dd>{detail.recommendation}</dd>
            </dl>
            {#if detail.protection}<div class="notice warn small">{detail.protection}</div>{/if}
            <div class="small">
              <strong>Read from your drive</strong>
              <ul>{#each detail.facts as f}<li>{f}</li>{/each}</ul>
              <p class="quiet">
                The description is an inference from the name and location. Confidence: {detail.confidence}.
              </p>
            </div>
            {#if app.boot?.settings.ai.enabled}
              <button onclick={askModel}>Ask the local model</button>
              {#if modelText}<div class="notice small"><strong>Model's guess, not verified</strong><p>{modelText}</p></div>{/if}
            {/if}
          </div>
        {:else if selected && selected.id === null}
          <h2>{selected.name}</h2>
          <p>{size(selected.size)} in {count(selected.files)} files. Open the folder or use the List view to see them.</p>
        {:else}
          <p class="quiet">Select anything to see what it is, why it is that size and whether it is safe to remove.</p>
        {/if}
      </aside>
    </div>
  {/if}
</div>

<style>
  .explore {
    height: 100%;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    /* The map keeps a usable height; a short window scrolls to it. */
    grid-template-rows: auto minmax(260px, 1fr);
    overflow: auto;
  }
  header {
    display: grid;
    gap: 10px;
    padding: 16px 20px 10px;
    border-bottom: 1px solid var(--rule);
  }
  .search {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 1 1 180px;
    max-width: 320px;
  }
  .search input {
    flex: 1;
  }
  .crumbs nav {
    gap: 0;
  }
  .crumbs button {
    min-height: 28px;
    padding: 0 6px;
  }
  .crumbs [aria-current] {
    font-weight: 600;
  }
  .blank {
    padding: 24px;
  }
  .body {
    display: grid;
    grid-template-columns: 240px minmax(0, 1fr) 320px;
    min-height: 0;
  }
  .tree {
    border-right: 1px solid var(--rule);
    min-height: 0;
    padding: 6px 0;
  }
  .node {
    display: flex;
    align-items: center;
    gap: 2px;
    height: 30px;
    padding-right: 8px;
  }
  .node.current {
    background: var(--accent-soft);
  }
  .node button {
    min-height: 26px;
  }
  .twist {
    width: 22px;
    padding: 0;
  }
  .name {
    flex: 1;
    min-width: 0;
    justify-content: flex-start;
    padding: 0 4px;
  }
  .content {
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--panel);
  }
  .canvas {
    flex: 1;
    min-height: 0;
    margin: 8px 8px 0;
  }
  .legend {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 16px;
    margin: 0;
    padding: 9px 12px;
    list-style: none;
    font-size: 12px;
  }
  .legend li {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .pad {
    padding: 20px;
  }
  .listbox,
  .gridbox {
    flex: 1;
    min-height: 0;
  }
  .line {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 110px 90px;
    gap: 12px;
    align-items: center;
    padding: 0 14px;
  }
  .head {
    border-bottom: 1px solid var(--rule);
  }
  .head button {
    justify-content: flex-start;
    padding: 0;
    color: var(--quiet);
    font-size: 12px;
  }
  .head .end {
    justify-content: flex-end;
  }
  .item {
    width: 100%;
    height: 46px;
    border: 0;
    border-bottom: 1px solid var(--rule);
    border-radius: 0;
    text-align: left;
  }
  .item[aria-pressed="true"],
  .tile[aria-pressed="true"] {
    background: var(--accent-soft);
  }
  .who {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }
  .block {
    display: block;
  }
  .switch {
    display: flex;
    align-items: center;
    gap: 7px;
    cursor: pointer;
  }
  .lead {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    flex: none;
    overflow: hidden;
    border-radius: 4px;
  }
  .flat {
    width: 44px;
    height: 44px;
    border-radius: var(--radius);
  }
  .tiles {
    display: grid;
    gap: 8px;
    padding: 4px 10px;
  }
  .tile {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: 106px auto auto;
    gap: 2px;
    height: 160px;
    padding: 6px;
    justify-items: stretch;
    text-align: left;
  }
  .pic {
    display: grid;
    place-items: center;
    height: 106px;
    overflow: hidden;
    border-radius: var(--radius);
  }
  .inspect {
    border-left: 1px solid var(--rule);
    overflow: auto;
    padding: 16px 16px 80px;
  }
  .preview {
    height: 170px;
    margin-bottom: 12px;
    overflow: hidden;
    border-radius: var(--radius);
  }
  .big {
    font-size: 20px;
    font-variant-numeric: tabular-nums;
  }
  dl {
    margin: 0;
  }
  dt {
    font-weight: 600;
    font-size: 13px;
  }
  dd {
    margin: 0 0 10px;
  }
  ul {
    padding-left: 18px;
  }
  .close {
    display: none;
  }
  @media (max-width: 1180px) {
    .body {
      grid-template-columns: minmax(0, 1fr) 280px;
    }
    .tree {
      display: none;
    }
  }
  /* In a small window the map gets the whole width until something is picked. */
  @media (max-width: 1020px) {
    .body {
      grid-template-columns: minmax(0, 1fr);
    }
    .body.has-detail {
      grid-template-columns: minmax(0, 1fr) 260px;
    }
    .body:not(.has-detail) .inspect {
      display: none;
    }
    .close {
      display: inline-flex;
      margin-bottom: 8px;
    }
  }
  /* A short window keeps the heading and filters compact. */
  @media (max-height: 720px) {
    header {
      gap: 6px;
      padding-block: 8px 6px;
    }
    header h1 {
      font-size: 16px;
    }
    header .notice {
      padding-block: 4px;
    }
    .legend {
      flex-wrap: nowrap;
      overflow-x: auto;
      white-space: nowrap;
      padding-block: 6px;
    }
  }
</style>
