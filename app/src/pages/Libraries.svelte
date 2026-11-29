<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { Play } from "@lucide/svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { api, pickFolder } from "../lib/api";
  import { captured, capturedDay, duration, folderOf, MONTHS, plural, size } from "../lib/format";
  import Dialog from "../lib/Dialog.svelte";
  import EventOrganiser from "../lib/EventOrganiser.svelte";
  import { app, attempt, go, run, toast } from "../lib/state.svelte";
  import Thumb from "../lib/Thumb.svelte";
  import VirtualList from "../lib/VirtualList.svelte";
  import type { LibraryOverview, MediaItem, MediaQuery, SimilarGroup } from "../lib/types";

  type Tab = "timeline" | "events" | "similar" | "organise";
  const tab = $derived((app.tab.libraries as Tab) || "timeline");

  let overview = $state.raw<LibraryOverview | null>(null);
  let items = $state.raw<MediaItem[]>([]);
  let total = $state(0);
  let loaded = $state(false);

  let kind = $state("");
  let year = $state(0);
  let month = $state(0);
  let camera = $state("");
  let search = $state("");
  let sort = $state("newest");
  let unorganised = $state(false);
  let event = $state<string | null>(null);
  let part = $state<string | null>(null);

  const selected = new SvelteSet<string>();
  let viewing = $state.raw<MediaItem | null>(null);
  let scene = $state("");
  let similar = $state.raw<SimilarGroup[] | null>(null);
  let filing = $state(false);
  let fileEvent = $state("");
  let filePart = $state("");
  let width = $state(900);

  const columns = $derived(Math.max(2, Math.floor(width / 168)));
  const events = $derived.by(() => {
    const map = new Map<string, { count: number; cover: string; parts: { name: string; count: number }[] }>();
    for (const e of overview?.events ?? []) {
      const v = map.get(e.event) ?? { count: 0, cover: e.cover, parts: [] };
      v.count += e.count;
      if (e.subEvent) v.parts.push({ name: e.subEvent, count: e.count });
      map.set(e.event, v);
    }
    return [...map];
  });
  const years = $derived([...new Set(overview?.months.map((m) => m.year) ?? [])]);

  const query = $derived<MediaQuery>({
    kind,
    year: year || null,
    month: month || null,
    camera,
    search,
    sort,
    unorganised,
    event: tab === "events" ? event : null,
    subEvent: tab === "events" ? part : null,
  });
  const showGrid = $derived(tab === "timeline" || (tab === "events" && event !== null));

  $effect(() => {
    app.revision;
    attempt(api.libraryOverview).then((o) => (overview = o ?? null));
  });

  let request = 0;
  $effect(() => {
    const q = query;
    app.revision;
    if (!showGrid) return;
    const mine = ++request;
    const t = setTimeout(async () => {
      const r = await attempt(() => api.libraryQuery({ ...q, offset: 0, limit: 400 }));
      if (r && mine === request) {
        items = r.items;
        total = r.total;
        loaded = true;
      }
    }, q.search ? 200 : 0);
    return () => clearTimeout(t);
  });

  let fetching = false;
  async function more() {
    if (fetching || items.length >= total) return;
    fetching = true;
    const mine = request;
    const r = await attempt(() => api.libraryQuery({ ...query, offset: items.length, limit: 400 }));
    if (r && mine === request) items = [...items, ...r.items];
    fetching = false;
  }

  // Timeline rows: a heading for each day, then rows of pictures.
  type Line = { head: string } | { tiles: MediaItem[] };
  const lines = $derived.by(() => {
    const out: Line[] = [];
    const byDay = sort === "newest" || sort === "oldest";
    let last = "";
    let row: MediaItem[] = [];
    const flush = () => {
      if (row.length) out.push({ tiles: row });
      row = [];
    };
    for (const m of items) {
      const day = byDay ? (m.taken === null ? "No date" : capturedDay(m.taken)) : "";
      if (day && day !== last) {
        flush();
        out.push({ head: day });
        last = day;
      }
      row.push(m);
      if (row.length === columns) flush();
    }
    flush();
    return out;
  });

  async function addFolder() {
    const folder = await pickFolder("Add photos and videos from a folder");
    if (!folder) return;
    const r = await run("Adding to your library", (id) => api.libraryIndex(id, folder));
    if (r) {
      toast(`Found ${plural(r.found, "photo or video", "photos and videos")}. ${r.newOrChanged} new or changed.`);
      app.revision++;
    }
  }

  function pick(m: MediaItem, e: MouseEvent) {
    if (e.ctrlKey || e.shiftKey || selected.size) {
      if (selected.has(m.path)) selected.delete(m.path);
      else selected.add(m.path);
    } else {
      viewing = m;
      scene = "";
    }
  }

  function step(by: number) {
    const i = items.findIndex((m) => m.path === viewing?.path);
    const next = items[i + by];
    if (next) {
      viewing = next;
      scene = "";
    }
  }

  async function assign() {
    const paths = [...selected];
    const ok = await attempt(() => api.libraryAssign(paths, fileEvent, filePart).then(() => true));
    if (ok) {
      toast(fileEvent.trim() ? `Filed ${plural(paths.length, "item")} under ${fileEvent.trim()}. No file was moved.` : "Removed from its collection. No file was moved.");
      selected.clear();
      filing = false;
      app.revision++;
    }
  }

  async function compare() {
    const r = await run("Finding similar pictures", (id) => api.librarySimilar(id));
    if (r) similar = r;
  }

  async function describe() {
    const path = viewing!.path;
    const r = await run("Looking at the picture", (id) => api.aiScene(id, path));
    if (r && viewing?.path === path) scene = r;
  }

  const relation = { burst: "Burst", resized: "Different sizes", format: "Different formats", lookalike: "Look alike" };
</script>

<div class="page">
  <div class="inner">
    <div class="row between">
      <div>
        <h1>Libraries</h1>
        <p class="quiet">
          {#if overview}{plural(overview.photos, "photo")}, {plural(overview.videos, "video")}, {size(overview.bytes)}. Originals are never changed to make previews.{/if}
        </p>
      </div>
      <button class:primary={!overview?.photos && !overview?.videos} onclick={addFolder}>Add a folder</button>
    </div>

    <div class="tabs" role="tablist">
      {#each [["timeline", "Timeline"], ["events", "Events"], ["similar", "Similar"], ["organise", "Organise events"]] as const as [id, label]}
        <button role="tab" aria-selected={tab === id} onclick={() => { selected.clear(); go("libraries", id); }}>{label}</button>
      {/each}
    </div>

    {#if tab === "organise"}
      <EventOrganiser />
    {:else if tab === "similar"}
      <div class="row between">
        <p class="small quiet">Pictures that look alike are not treated as identical, and nothing here removes them.</p>
        <button class="primary" onclick={compare}>Compare pictures</button>
      </div>
      {#each similar ?? [] as g, n (n)}
        <div class="panel stack">
          <div class="row"><span class="tag">{relation[g.relation]}</span><span>{g.explanation}</span></div>
          <div class="versions">
            {#each g.versions as v (v.path)}
              <figure>
                <div class="big"><Thumb path={v.path} px={256} fit="contain" /></div>
                <figcaption class="small wrap">
                  <strong>{v.path.slice(v.path.lastIndexOf("\\") + 1)}</strong><br />
                  {v.width} × {v.height}, {size(v.size)}<br /><span class="quiet">{captured(v.taken)}<br />{folderOf(v.path)}</span><br />
                  <button class="link" onclick={() => attempt(() => api.reveal(v.path))}>Show in folder</button>
                </figcaption>
              </figure>
            {/each}
          </div>
        </div>
      {:else}
        {#if similar}<div class="empty"><h2>No similar pictures</h2><p>Nothing in your library looks like another picture.</p></div>{/if}
      {/each}
    {:else}
      {#if tab === "events"}
        {#if event === null}
          {#if events.length}
            <div class="collections">
              {#each events as [name, e] (name)}
                <button class="collection" onclick={() => { event = name; part = null; }}>
                  <span class="cover"><Thumb path={e.cover} /></span>
                  <strong class="path">{name}</strong>
                  <span class="small quiet">{plural(e.count, "item")}{e.parts.length ? `, ${e.parts.map((p) => p.name).join(", ")}` : ""}</span>
                </button>
              {/each}
            </div>
          {:else}
            <div class="empty">
              <h2>No event collections yet</h2>
              <p>Describe your events, then review which photos and videos belong to each.</p>
              <button class="primary" onclick={() => go("libraries", "organise")}>Organise events</button>
            </div>
          {/if}
        {:else}
          <div class="row">
            <button onclick={() => { event = null; part = null; }}>All events</button>
            <h2>{event}</h2>
            <div class="segmented" role="group" aria-label="Part of the event">
              <button aria-pressed={part === null} onclick={() => (part = null)}>Everything</button>
              {#each events.find(([n]) => n === event)?.[1].parts ?? [] as p}
                <button aria-pressed={part === p.name} onclick={() => (part = p.name)}>{p.name} ({p.count})</button>
              {/each}
            </div>
          </div>
        {/if}
      {/if}

      {#if showGrid}
        <div class="row">
          <input type="search" placeholder="Search names and folders" aria-label="Search names and folders" bind:value={search} />
          <select aria-label="Photos or videos" bind:value={kind}><option value="">Photos and videos</option><option value="photo">Photos</option><option value="video">Videos</option></select>
          <select aria-label="Year" bind:value={year} onchange={() => (month = 0)}><option value={0}>All years</option>{#each years as y}<option value={y}>{y}</option>{/each}</select>
          <select aria-label="Month" bind:value={month}><option value={0}>All months</option>{#each MONTHS as m, i}<option value={i + 1}>{m}</option>{/each}</select>
          {#if overview?.cameras.length}
            <select aria-label="Camera" bind:value={camera}><option value="">All cameras</option>{#each overview.cameras as c}<option value={c}>{c}</option>{/each}</select>
          {/if}
          <select aria-label="Order" bind:value={sort}><option value="newest">Newest first</option><option value="oldest">Oldest first</option><option value="added">Recently added</option><option value="largest">Largest</option></select>
          <label class="check"><input type="checkbox" bind:checked={unorganised} />Not in an event</label>
        </div>
        <div class="row between">
          <span class="small quiet">{plural(total, "item")}. Ctrl+click to select several.</span>
          {#if selected.size}
            <div class="row">
              <span>{plural(selected.size, "item")} selected</span>
              <button onclick={() => { fileEvent = event ?? ""; filePart = part ?? ""; filing = true; }}>File under an event</button>
              <button class="plain" onclick={() => selected.clear()}>Clear</button>
            </div>
          {/if}
        </div>
        {#if loaded && !items.length}
          <div class="empty">
            <h2>{overview?.photos || overview?.videos ? "Nothing matches" : "Your library is empty"}</h2>
            <p>{overview?.photos || overview?.videos ? "Change the filters." : "Add a folder to browse its photos and videos. Files stay where they are."}</p>
          </div>
        {:else}
          <div class="gallery" bind:clientWidth={width}>
            <VirtualList count={lines.length} rowHeight={(i) => (lines[i] && "head" in lines[i] ? 40 : 156)} label="Photos and videos" onend={more} resetKey={JSON.stringify(query)}>
              {#snippet row(n)}
                {@const line = lines[n]}
                {#if line && "head" in line}
                  <h3 class="day">{line.head}</h3>
                {:else if line}
                  <div class="tiles" style:grid-template-columns="repeat({columns}, minmax(0, 1fr))">
                    {#each line.tiles as m (m.path)}
                      <button class="shot" aria-pressed={selected.has(m.path)} aria-label="{m.name}, {captured(m.taken)}" title="{m.name}&#10;{captured(m.taken)}" onclick={(e) => pick(m, e)}>
                        <Thumb path={m.path} />
                        {#if m.kind === "video"}<span class="badge"><Play size={12} />{duration(m.durationMs)}</span>{/if}
                        {#if m.takenSource === "modified"}<span class="badge unsure" title="No capture date. Placed by the date the file was last changed.">Date unsure</span>{/if}
                      </button>
                    {/each}
                  </div>
                {/if}
              {/snippet}
            </VirtualList>
          </div>
        {/if}
      {/if}
    {/if}
  </div>
</div>

{#if viewing}
  <Dialog title={viewing.name} wide onclose={() => (viewing = null)}>
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div class="viewer" role="group" tabindex="-1" onkeydown={(e) => { if (e.key === "ArrowRight") step(1); if (e.key === "ArrowLeft") step(-1); }}>
      <Thumb path={viewing.path} px={1280} fit="contain" />
    </div>
    <table>
      <tbody>
        <tr><th>Taken</th><td>{captured(viewing.taken)} <span class="quiet small">{({ camera: "from the camera", container: "from the video file", fileName: "from the file name", modified: "only the file's modified date, which may be wrong", none: "" } as Record<string, string>)[viewing.takenSource]}</span></td></tr>
        <tr><th>Size</th><td>{size(viewing.size)}{viewing.width ? `, ${viewing.width} × ${viewing.height}` : ""}{viewing.durationMs ? `, ${duration(viewing.durationMs)}` : ""}</td></tr>
        {#if viewing.camera}<tr><th>Camera</th><td>{viewing.camera}</td></tr>{/if}
        {#if viewing.event}<tr><th>Collection</th><td>{viewing.event}{viewing.subEvent ? `, ${viewing.subEvent}` : ""}</td></tr>{/if}
        <tr><th>Folder</th><td class="wrap">{folderOf(viewing.path)}</td></tr>
        {#if scene}<tr><th>Scene</th><td>{scene} <span class="quiet small">a model's guess</span></td></tr>{/if}
      </tbody>
    </table>
    <div class="row between">
      <div class="row">
        <button onclick={() => step(-1)}>Previous</button>
        <button onclick={() => step(1)}>Next</button>
      </div>
      <div class="row">
        {#if app.boot?.settings.ai.enabled && viewing.kind === "photo"}<button onclick={describe}>Describe scene</button>{/if}
        <button onclick={() => attempt(() => api.reveal(viewing!.path))}>Show in folder</button>
        <button onclick={() => attempt(() => api.openFile(viewing!.path))}>Open</button>
        <button class="primary" onclick={() => (viewing = null)}>Close</button>
      </div>
    </div>
  </Dialog>
{/if}

{#if filing}
  <Dialog title="File {plural(selected.size, 'item')} under an event" onclose={() => (filing = false)}>
    <p class="small quiet">This changes the library only. Leave the event empty to remove items from their collection.</p>
    <label class="field"><span>Event</span><input type="text" bind:value={fileEvent} list="event-names" /></label>
    <datalist id="event-names">{#each events as [name]}<option value={name}></option>{/each}</datalist>
    <label class="field"><span>Part</span><input type="text" bind:value={filePart} /></label>
    <div class="row" style="justify-content: flex-end">
      <button onclick={() => (filing = false)}>Cancel</button>
      <button class="primary" onclick={assign}>Save</button>
    </div>
  </Dialog>
{/if}

<style>
  .gallery {
    height: max(240px, calc(100vh - 360px));
  }
  .tiles {
    display: grid;
    gap: 6px;
    height: 156px;
    padding-bottom: 6px;
  }
  .day {
    display: flex;
    align-items: flex-end;
    height: 40px;
    padding-bottom: 8px;
  }
  .shot {
    position: relative;
    height: 150px;
    padding: 0;
    border: 3px solid transparent;
    overflow: hidden;
  }
  .shot[aria-pressed="true"] {
    border-color: var(--accent);
  }
  .badge {
    position: absolute;
    right: 5px;
    bottom: 5px;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--panel);
    font-size: 12px;
  }
  .badge.unsure {
    left: 5px;
    right: auto;
    background: var(--warn-soft);
    color: var(--warn);
  }
  .collections {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(230px, 1fr));
    gap: 16px;
  }
  .collection {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    align-content: start;
    justify-items: start;
    gap: 3px;
    height: auto;
    padding: 8px;
    text-align: left;
  }
  .collection > * {
    max-width: 100%;
  }
  .cover {
    display: block;
    width: 100%;
    height: 160px;
    overflow: hidden;
    border-radius: var(--radius);
  }
  .collection .small {
    white-space: normal;
  }
  .versions {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    gap: 12px;
  }
  figure {
    margin: 0;
  }
  .big {
    height: 160px;
  }
  .viewer {
    height: min(52vh, 520px);
  }
</style>
