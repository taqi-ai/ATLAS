<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { Trash2 } from "@lucide/svelte";
  import { api, pickFolder } from "../lib/api";
  import { joinPath } from "../lib/format";
  import PlanReview from "../lib/PlanReview.svelte";
  import { app, go, run, save, toast } from "../lib/state.svelte";
  import FolderList from "../lib/FolderList.svelte";
  import type { Planned, Template } from "../lib/types";

  type Mode = "guided" | "manual" | "automatic";
  let mode = $state<Mode>((app.tab.organise as Mode) || app.boot!.settings.organiseMode);
  let presets = $state.raw<Template[]>([]);
  let sources = $state<string[]>([]);
  let exclude = $state<string[]>([]);
  let destination = $state(app.boot!.settings.destination);
  let chosen = $state("downloads");
  let includeSubfolders = $state(true);
  let keepOrganised = $state(true);
  let photoStyle = $state("month");
  let planned = $state.raw<Planned | null>(null);

  // The editable copy used in manual mode.
  let custom = $state<Template>({ id: "", name: "My template", description: "", rules: [], fileName: "" });

  const templates = $derived([...presets, ...app.boot!.settings.templates]);
  const base = $derived(templates.find((t) => t.id === chosen) ?? templates[0]);

  api.presets().then((p) => (presets = p));

  const contents = [
    ["photo", "Photos"], ["screenshot", "Screenshots"], ["video", "Home videos"], ["movie", "Films"],
    ["episode", "TV episodes"], ["music", "Songs"], ["audio", "Other audio"], ["document", "Documents"],
    ["archive", "Archives"], ["installer", "Installers"], ["diskImage", "Disk images"], ["other", "Everything else"],
  ];

  const questions: [string, string, string][] = [
    ["downloads", "My Downloads folder", "A folder for each type of file."],
    ["everything", "A mix of personal files", "Photos by date, documents by type, music by artist."],
    ["photos", "Photos", "By the date they were taken."],
    ["videos", "Home videos", "By year."],
    ["documents", "Documents", "By type and year."],
    ["movies", "Films and TV series", "By title, series and season."],
    ["music", "Music", "By artist and album."],
    ["installers", "Installers", "All in one place."],
  ];

  function setMode(m: Mode) {
    mode = m;
    app.tab.organise = m;
    if (m === "manual") loadCustom(base);
  }

  function loadCustom(t: Template | undefined) {
    if (t) custom = structuredClone({ ...$state.snapshot(t) }) as Template;
  }

  $effect(() => {
    if (mode === "manual" && !custom.rules.length && base) loadCustom(base);
  });

  function include(f: string) {
    if (sources.includes(f)) return;
    sources.push(f);
    if (!destination) destination = joinPath(f, "Organised");
  }

  async function addSource() {
    const f = await pickFolder("Choose a folder to organise");
    if (f) include(f);
  }

  async function chooseDestination() {
    const f = await pickFolder("Where should the organised folders go?");
    if (f) destination = f;
  }

  function effective(): Template {
    if (mode === "manual") return $state.snapshot(custom) as Template;
    const t = structuredClone($state.snapshot(base)) as Template;
    if (t.id === "photos") {
      const photo = t.rules.find((r) => r.content === "photo");
      if (photo) photo.folder = photoStyle === "year" ? "Photos/{year}" : photoStyle === "day" ? "Photos/{year}/{date}" : "Photos/{year}/{monthName}";
    }
    return t;
  }

  async function preview() {
    const request = {
      sources: $state.snapshot(sources),
      destination,
      template: effective(),
      includeSubfolders,
      keepOrganised,
      exclude: $state.snapshot(exclude),
    };
    const r = await run("Preparing a preview", (id) => api.organisePreview(id, request));
    if (r) planned = r;
  }

  async function saveTemplate() {
    const t = $state.snapshot(custom) as Template;
    if (presets.some((p) => p.id === t.id) || !t.id) t.id = `custom-${Date.now()}`;
    if (await save((s) => (s.templates = [...s.templates.filter((x) => x.id !== t.id), t]))) {
      custom = t;
      chosen = t.id;
      toast(`Saved the template "${t.name}".`);
    }
  }

  async function addWatch() {
    const folder = await pickFolder("Folder to keep tidy");
    if (!folder) return;
    await save((s) =>
      s.watched.push({ folder, template: "downloads", destination: joinPath(folder, "Organised"), automatic: false }),
    );
  }
</script>

<div class="page">
  <div class="inner">
    {#if planned}
      {#key planned.planId}
        <PlanReview {planned} onclose={() => (planned = null)} />
      {/key}
    {:else}
      <div class="row between">
        <div>
          <h1>Organise</h1>
          <p class="quiet">Organising moves and renames files. It never deletes them. You see every change first.</p>
        </div>
        <div class="segmented" role="group" aria-label="How to organise">
          {#each [["guided", "Guided"], ["manual", "Manual"], ["automatic", "Automatic"]] as const as [id, label]}
            <button aria-pressed={mode === id} onclick={() => setMode(id)}>{label}</button>
          {/each}
        </div>
      </div>

      <div class="notice row between">
        <span>Weddings, trips and other occasions are organised by event, with parts such as Mehndi or Walima.</span>
        <button onclick={() => go("libraries", "organise")}>Organise events</button>
      </div>

      {#if mode === "automatic"}
        <section class="stack">
          <p>
            Watched folders are checked every few minutes while ATLAS is open. Only confident matches move,
            loose files only, and every run can be undone. Originals are never removed across drives.
          </p>
          {#each app.boot!.settings.watched as w, i (w.folder)}
            <div class="panel stack">
              <div class="row between">
                <strong class="wrap">{w.folder}</strong>
                <button class="plain" aria-label="Stop watching {w.folder}" onclick={() => save((s) => s.watched.splice(i, 1))}><Trash2 size={15} />Stop watching</button>
              </div>
              <div class="row">
                <label class="field"><span>Template</span>
                  <select value={w.template} onchange={(e) => { const v = e.currentTarget.value; save((s) => (s.watched[i].template = v)); }}>
                    {#each templates as t}<option value={t.id}>{t.name}</option>{/each}
                  </select>
                </label>
                <div class="field grow">
                  <span class="small"><strong>Destination</strong></span>
                  <div class="row">
                    <span class="path grow" title={w.destination}>{w.destination}</span>
                    <button onclick={async () => { const d = await pickFolder("Destination"); if (d) save((s) => (s.watched[i].destination = d)); }}>Change</button>
                  </div>
                </div>
              </div>
              <label class="check">
                <input type="checkbox" checked={w.automatic} onchange={(e) => { const v = e.currentTarget.checked; save((s) => (s.watched[i].automatic = v)); }} />
                <span>Move confident matches without asking. When off, you are only told that files are waiting.</span>
              </label>
              <div><button onclick={() => { sources = [w.folder]; destination = w.destination; chosen = w.template; includeSubfolders = false; setMode("guided"); }}>Review waiting files</button></div>
            </div>
          {:else}
            <div class="empty">
              <h2>No folders are being watched</h2>
              <p>Add a folder such as Downloads to keep it tidy as new files arrive.</p>
            </div>
          {/each}
          <div><button class="primary" onclick={addWatch}>Watch a folder</button></div>
        </section>
      {:else}
        <section class="panel stack">
          <h2>Which folders?</h2>
          <FolderList folders={sources} empty="No folder chosen yet." onadd={include} onremove={(i) => sources.splice(i, 1)} />
          <div class="row">
            <button class:primary={!sources.length} onclick={addSource}>Add folder</button>
          </div>
        </section>

        {#if mode === "guided"}
          <section class="panel stack">
            <h2>What are you organising?</h2>
            <div class="choices" role="radiogroup" aria-label="What are you organising?">
              {#each questions as [id, title, text]}
                <label class="choice" class:on={chosen === id}>
                  <input type="radio" name="what" value={id} bind:group={chosen} />
                  <span><strong>{title}</strong><span class="small quiet">{text}</span></span>
                </label>
              {/each}
              {#each app.boot!.settings.templates as t}
                <label class="choice" class:on={chosen === t.id}>
                  <input type="radio" name="what" value={t.id} bind:group={chosen} />
                  <span><strong>{t.name}</strong><span class="small quiet">Your template</span></span>
                </label>
              {/each}
            </div>
            {#if chosen === "photos"}
              <label class="field"><span>Would you prefer folders by</span>
                <select bind:value={photoStyle}>
                  <option value="month">Year, then month</option>
                  <option value="year">Year only</option>
                  <option value="day">Year, then day</option>
                </select>
              </label>
            {/if}
          </section>
        {:else}
          <section class="panel stack">
            <div class="row between">
              <h2>Folder structure</h2>
              <label class="row">Start from
                <select bind:value={chosen} onchange={() => loadCustom(base)}>
                  {#each templates as t}<option value={t.id}>{t.name}</option>{/each}
                </select>
              </label>
            </div>
            <p class="small quiet">
              Placeholders: {"{year} {month} {monthName} {day} {date} {title} {series} {season} {artist} {album} {category} {kind} {extension} {name}"}.
              A file whose value is unknown goes to review.
            </p>
            <table>
              <thead><tr><th>Type of file</th><th>Folder inside the destination</th><th></th></tr></thead>
              <tbody>
                {#each custom.rules as r, i}
                  <tr>
                    <td><select aria-label="Type of file" bind:value={r.content}>{#each contents as [id, label]}<option value={id}>{label}</option>{/each}</select></td>
                    <td><input class="full" type="text" aria-label="Folder pattern" bind:value={r.folder} /></td>
                    <td class="num"><button class="plain icon" aria-label="Remove rule" onclick={() => custom.rules.splice(i, 1)}><Trash2 size={15} /></button></td>
                  </tr>
                {/each}
              </tbody>
            </table>
            <div><button onclick={() => custom.rules.push({ content: "other", folder: "Other" })}>Add rule</button></div>
            <label class="field"><span>New file name (leave empty to keep names)</span>
              <input type="text" placeholder={"{date} {name}"} bind:value={custom.fileName} />
            </label>
            <div class="row">
              <input type="text" aria-label="Template name" bind:value={custom.name} />
              <button onclick={saveTemplate}>Save template</button>
            </div>
          </section>
        {/if}

        <section class="panel stack">
          <h2>Where should they go?</h2>
          <div class="row">
            <input class="grow" type="text" aria-label="Destination folder" placeholder="Choose a destination folder" bind:value={destination} />
            <button onclick={chooseDestination}>Choose</button>
          </div>
          <label class="check"><input type="checkbox" bind:checked={includeSubfolders} /><span>Look inside sub-folders</span></label>
          <label class="check"><input type="checkbox" bind:checked={keepOrganised} /><span>Leave files that are already in a folder someone named (recommended)</span></label>
          <details>
            <summary>Folders and files to leave untouched ({exclude.length})</summary>
            <div class="stack" style="margin-top: 8px">
              <FolderList folders={exclude} empty="Nothing excluded." onremove={(i) => exclude.splice(i, 1)} />
              <div><button onclick={async () => { const f = await pickFolder("Leave this folder untouched"); if (f) exclude.push(f); }}>Add folder to leave</button></div>
            </div>
          </details>
        </section>

        <div class="row">
          <button class="primary" disabled={!sources.length || !destination || !base} onclick={preview}>Preview changes</button>
          <span class="quiet small">Windows, installed programs, game libraries, projects and cloud folders are left alone.</span>
        </div>
      {/if}
    {/if}
  </div>
</div>

<style>
  .choices {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(240px, 1fr));
    gap: 8px;
  }
  .choice {
    display: flex;
    gap: 10px;
    padding: 11px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    cursor: pointer;
  }
  .choice.on {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .choice span span {
    display: block;
  }
  .full {
    width: 100%;
  }
  summary {
    cursor: pointer;
  }
</style>
