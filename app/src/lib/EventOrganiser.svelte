<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { Trash2 } from "@lucide/svelte";
  import { api, pickFolder } from "./api";
  import { joinPath, plural } from "./format";
  import FolderList from "./FolderList.svelte";
  import PlanReview from "./PlanReview.svelte";
  import { app, attempt, go, run, toast } from "./state.svelte";
  import Thumb from "./Thumb.svelte";
  import type { EventSpec, Planned, Suggestion } from "./types";

  let events = $state<EventSpec[]>([]);
  let sources = $state<string[]>([]);
  let untouched = $state<string[]>([]);
  let destination = $state(app.boot!.settings.destination);
  let description = $state("");
  let warnings = $state<string[]>([]);
  let suggestions = $state.raw<Suggestion[]>([]);
  let planned = $state.raw<Planned | null>(null);

  attempt(api.eventsSaved).then((saved) => {
    if (saved?.length && !events.length) events = saved;
  });

  const aiOn = $derived(app.boot!.settings.ai.enabled && !!app.boot!.settings.ai.model);

  const blank = (name = ""): EventSpec => ({
    name, category: "", dateFrom: "", dateTo: "", keywords: [], subEvents: [], knownFolders: [],
  });

  const list = (text: string) => text.split(",").map((s) => s.trim()).filter(Boolean);

  async function remove(i: number) {
    const name = events[i].name;
    events.splice(i, 1);
    if (name) await attempt(() => api.eventsDelete(name));
  }

  async function understand() {
    const r = await run("Reading your description", (id) => api.aiPlanEvents(id, description));
    if (!r) return;
    warnings = r.warnings;
    for (const found of r.events) {
      const i = events.findIndex((e) => e.name.toLowerCase() === found.name.toLowerCase());
      if (i < 0) events.push(found);
      else {
        // Keep what the person already entered; fill the gaps.
        const mine = events[i];
        mine.dateFrom ||= found.dateFrom;
        mine.dateTo ||= found.dateTo;
        for (const s of found.subEvents) {
          if (!mine.subEvents.some((x) => x.name.toLowerCase() === s.name.toLowerCase())) mine.subEvents.push(s);
        }
      }
    }
    toast("Check the events below and correct anything that is wrong.");
  }

  function include(f: string) {
    if (sources.includes(f)) return;
    sources.push(f);
    if (!destination) destination = joinPath(f, "Events");
  }

  async function addSource() {
    const f = await pickFolder("Where are the photos and videos?");
    if (f) include(f);
  }

  async function suggest() {
    const r = await attempt(api.eventsSuggest);
    if (!r) return;
    suggestions = r;
    if (!r.length) toast("No groups found. Add folders to your library first.", "warn");
  }

  function use(s: Suggestion) {
    events.push({ ...blank(s.name), dateFrom: s.from, dateTo: s.to });
    suggestions = suggestions.filter((x) => x !== s);
  }

  const ready = $derived(events.length > 0 && events.every((e) => e.name.trim()) && sources.length > 0 && !!destination);

  async function preview() {
    const request = $state.snapshot({ events, sources, destination, untouched });
    const r = await run("Matching photos and videos", (id) => api.eventsPreview(id, request));
    if (r) planned = r;
  }
</script>

{#if planned}
  {#key planned.planId}
    <PlanReview {planned} onclose={() => (planned = null)} />
  {/key}
  {#if planned.unrelated}<p class="small quiet">{plural(planned.unrelated, "photo or video", "photos and videos")} showed no link to any of your events and are not in the plan.</p>{/if}
{:else}
  <p>
    Say what your events are. Files are matched by names, folders and capture dates. Weak or mixed evidence goes to
    review, and two events are never merged. No faces are recognised.
  </p>

  <section class="panel stack">
    <h2>Describe them in your own words</h2>
    {#if aiOn}
      <textarea rows="4" maxlength="4000" aria-label="Describe your events" placeholder="Two weddings. Sara's was in October 2023 with Mehndi, Baraat and Walima. Ali's was in April 2024. Keep them separate, and make a teaser folder for Sara's videos." bind:value={description}></textarea>
      <div class="row">
        <button class="primary" disabled={!description.trim()} onclick={understand}>Fill in the events</button>
        <span class="small quiet">The model runs on this computer. Names and dates it adds that you did not write are removed.</span>
      </div>
      {#each warnings as w}<div class="notice warn small">{w}</div>{/each}
    {:else}
      <p class="small quiet">This needs an optional local model. You can enter the events by hand below, which works without one.</p>
      <div><button onclick={() => go("settings")}>Set up local AI</button></div>
    {/if}
  </section>

  <section class="stack">
    <div class="row between">
      <h2>Events</h2>
      <div class="row">
        <button onclick={suggest}>Suggest from my library</button>
        <button class:primary={!events.length} onclick={() => events.push(blank())}>Add an event</button>
      </div>
    </div>
    {#if suggestions.length}
      <div class="panel stack">
        <p class="small quiet">Groups found from folder names and dates. Unnamed groups need a name from you.</p>
        {#each suggestions.slice(0, 12) as s}
          <div class="row">
            <div class="samples">{#each s.samples.slice(0, 4) as p}<div><Thumb path={p} px={96} /></div>{/each}</div>
            <span class="grow"><strong>{s.name || "Unnamed group"}</strong><br /><span class="small quiet">{plural(s.count, "item")}{s.from ? `, ${s.from} to ${s.to}` : ""}</span></span>
            <button onclick={() => use(s)}>Use</button>
          </div>
        {/each}
      </div>
    {/if}
    {#each events as e, i (i)}
      <fieldset class="panel stack">
        <legend class="visually-hidden">{e.name || `Event ${i + 1}`}</legend>
        <div class="row">
          <label class="field grow"><span>Event name</span><input type="text" placeholder="Sara Wedding" bind:value={e.name} /></label>
          <label class="field"><span>Category</span><input type="text" placeholder="Wedding" bind:value={e.category} /></label>
          <label class="field"><span>From</span><input type="date" bind:value={e.dateFrom} /></label>
          <label class="field"><span>To</span><input type="date" bind:value={e.dateTo} /></label>
          <button class="plain icon end" aria-label="Remove event" onclick={() => remove(i)}><Trash2 size={15} /></button>
        </div>
        <label class="field"><span>Other names used in file or folder names, separated by commas</span>
          <input type="text" value={e.keywords.join(", ")} onchange={(ev) => (e.keywords = list(ev.currentTarget.value))} />
        </label>
        <table>
          <thead><tr><th>Part</th><th>Date</th><th>Other spellings</th><th></th></tr></thead>
          <tbody>
            {#each e.subEvents as s, j (j)}
              <tr>
                <td><input class="full" type="text" aria-label="Part name" placeholder="Mehndi" bind:value={s.name} /></td>
                <td><input type="date" aria-label="Date of this part" bind:value={s.date} /></td>
                <td><input class="full" type="text" aria-label="Other spellings" value={s.keywords.join(", ")} onchange={(ev) => (s.keywords = list(ev.currentTarget.value))} /></td>
                <td class="num"><button class="plain icon" aria-label="Remove part" onclick={() => e.subEvents.splice(j, 1)}><Trash2 size={15} /></button></td>
              </tr>
            {/each}
          </tbody>
        </table>
        <div class="row">
          <button onclick={() => e.subEvents.push({ name: "", date: "", keywords: [] })}>Add a part</button>
          <button class="plain" onclick={async () => { const f = await pickFolder(`A folder that holds only ${e.name || "this event"}`); if (f) e.knownFolders.push(f); }}>Add a folder known to be this event</button>
        </div>
        {#if e.knownFolders.length}<FolderList folders={e.knownFolders} empty="" onremove={(k) => e.knownFolders.splice(k, 1)} />{/if}
      </fieldset>
    {/each}
  </section>

  <section class="panel stack">
    <h2>Files</h2>
    <h3>Where to look</h3>
    <FolderList folders={sources} empty="Add every folder that may hold these photos and videos." onadd={include} onremove={(i) => sources.splice(i, 1)} />
    <div><button onclick={addSource}>Add folder</button></div>
    <h3>Leave untouched</h3>
    <FolderList folders={untouched} empty="Nothing excluded." onremove={(i) => untouched.splice(i, 1)} />
    <div><button onclick={async () => { const f = await pickFolder("Leave this folder untouched"); if (f) untouched.push(f); }}>Add folder to leave</button></div>
    <label class="field"><span>Put event folders in</span>
      <span class="row">
        <input class="grow" type="text" bind:value={destination} />
        <button onclick={async () => { const f = await pickFolder("Destination"); if (f) destination = f; }}>Choose</button>
      </span>
    </label>
  </section>

  <div class="row">
    <button class="primary" disabled={!ready} onclick={preview}>Preview the grouping</button>
    <span class="small quiet">Structure: destination, event, part, file. File names are kept.</span>
  </div>
{/if}

<style>
  fieldset {
    margin: 0;
    min-width: 0;
  }
  .full {
    width: 100%;
  }
  .end {
    align-self: flex-end;
  }
  .samples {
    display: flex;
    gap: 3px;
  }
  .samples div {
    width: 44px;
    height: 44px;
    overflow: hidden;
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
</style>
