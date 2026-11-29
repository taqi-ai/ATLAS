<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import { api, pickFolder } from "./api";
  import { count, fileName, folderOf, joinPath, plural, shorten, size, within } from "./format";
  import { structure } from "./planTree";
  import { app, ask, attempt, reportOutcome, run, toast } from "./state.svelte";
  import Thumb from "./Thumb.svelte";
  import VirtualList from "./VirtualList.svelte";
  import type { Bucket, Plan, PlanItem, Planned } from "./types";

  let { planned, onclose }: { planned: Planned; onclose: () => void } = $props();

  // The parent re-creates this component for each new preview.
  // svelte-ignore state_referenced_locally
  let plan = $state.raw<Plan>(planned.plan);
  // svelte-ignore state_referenced_locally
  const selected = new SvelteSet<number>(planned.plan.items.filter((i) => i.selected).map((i) => i.id));
  const collapsed = new SvelteMap<string, boolean>();

  type Tab = Bucket | "left" | "undecided";
  // svelte-ignore state_referenced_locally
  let tab = $state<Tab>(planned.plan.items.some((i) => i.bucket === "ready") ? "ready" : "review");
  let view = $state<"changes" | "structure">("changes");
  let editing = $state<number | null>(null);
  let groupName = $state("");
  let partName = $state("");

  const isEvents = $derived(plan.kind === "events");
  const byBucket = (b: Bucket) => plan.items.filter((i) => i.bucket === b);
  const tabs = $derived(
    (
      [
        ["ready", "Ready", byBucket("ready").length],
        ["review", "Needs review", byBucket("review").length],
        ["conflict", "Name conflicts", byBucket("conflict").length],
        ["blocked", "Cannot move", byBucket("blocked").length],
        ["inPlace", "Already in place", byBucket("inPlace").length],
        ["undecided", "Undecided", planned.undecidedTotal],
        ["left", "Left alone", plan.leftAloneTotal],
      ] as [Tab, string, number][]
    ).filter(([id, , n]) => n > 0 || id === "ready" || id === "review"),
  );

  type Line = { head: string; ids: number[] } | { item: PlanItem };
  const lines = $derived.by(() => {
    if (tab === "left" || tab === "undecided") return [] as Line[];
    const groups = new Map<string, PlanItem[]>();
    for (const i of byBucket(tab)) {
      const list = groups.get(i.group);
      if (list) list.push(i);
      else groups.set(i.group, [i]);
    }
    const out: Line[] = [];
    for (const [head, items] of [...groups].sort((a, b) => a[0].localeCompare(b[0]))) {
      out.push({ head, ids: items.map((i) => i.id) });
      if (!collapsed.get(head)) out.push(...items.map((item) => ({ item })));
    }
    return out;
  });

  /** The folder everything shares, left out of rows to keep them readable. */
  const shared = $derived(folderOf(plan.destination));
  const others = $derived(tab === "left" ? plan.leftAlone : tab === "undecided" ? planned.undecided : []);
  const chosen = $derived(plan.items.filter((i) => selected.has(i.id)));
  const chosenBytes = $derived(chosen.reduce((a, i) => a + i.size, 0));
  const drive = (p: string) => p.slice(0, 2).toUpperCase();
  const crossing = $derived(chosen.filter((i) => drive(i.source) !== drive(i.dest)).length);
  const selectable = (i: PlanItem) => i.bucket === "ready" || i.bucket === "review";

  function setAll(ids: number[], on: boolean) {
    const allowed = new Set(plan.items.filter(selectable).map((i) => i.id));
    for (const id of ids) {
      if (on && allowed.has(id)) selected.add(id);
      else selected.delete(id);
    }
  }

  function adopt(next: Plan) {
    plan = next;
    selected.clear();
    for (const i of next.items) if (i.selected) selected.add(i.id);
  }

  async function edit(edits: { id: number; dest: string; group: string }[]) {
    const next = await attempt(() => api.planEdit(planned.planId, edits, [...selected]));
    if (next) adopt(next);
    editing = null;
  }

  async function chooseFolder(i: PlanItem) {
    const folder = await pickFolder(`Move ${fileName(i.source)} to`);
    if (folder) {
      const dest = joinPath(folder, fileName(i.dest));
      edit([{ id: i.id, dest, group: groupFor(dest, fileName(folder)) }]);
    }
  }

  /**
   * The heading for a destination chosen by hand. For events it names the
   * collection, so it has to follow the new folder.
   */
  function groupFor(dest: string, otherwise: string): string {
    const folder = folderOf(dest);
    if (!within(folder, plan.destination)) return otherwise;
    const parts = folder.slice(plan.destination.replace(/\\+$/, "").length).split("\\").filter(Boolean);
    if (!parts.length) return otherwise;
    return isEvents ? parts.slice(0, 2).join(" / ") : parts.join("\\");
  }

  async function keepBoth() {
    const next = await attempt(() => api.planKeepBoth(planned.planId));
    if (next) {
      adopt(next);
      tab = next.items.some((i) => i.bucket === "ready") ? "ready" : "review";
      toast("Files with a taken name now have a numbered one. Confident matches are ticked; others are under Needs review.");
    }
  }

  /** Correct the event or part for every ticked file. */
  async function refile() {
    const event = groupName.trim();
    if (!event || !chosen.length) return;
    const part = partName.trim();
    const clean = (s: string) => s.replace(/[<>:"/\\|?*]/g, " ").replace(/\s+/g, " ").trim();
    let dir = joinPath(plan.destination, clean(event));
    if (part) dir = joinPath(dir, clean(part));
    await edit(chosen.map((i) => ({ id: i.id, dest: joinPath(dir, fileName(i.dest)), group: part ? `${event} / ${part}` : event })));
  }

  async function execute() {
    const option = { label: "After verifying each copy on the other drive, remove the original", value: false };
    const lines = [
      `${plural(chosen.length, "file")} (${size(chosenBytes)}) will move to their new folders. Nothing is overwritten.`,
    ];
    if (crossing) {
      lines.push(
        `${plural(crossing, "file")} go to a different drive. Each is copied and compared byte for byte. Originals stay unless you tick the box.`,
      );
    }
    lines.push("You can undo this from Activity as long as the files are not changed afterwards.");
    const question = $state({
      title: `Move ${plural(chosen.length, "file")}?`,
      lines,
      confirm: `Move ${plural(chosen.length, "file")}`,
      option: crossing ? option : undefined,
    });
    if (!(await ask(question))) return;
    const remove = app.question?.option?.value ?? question.option?.value ?? false;
    const out = await run("Moving files", (id) => api.executePlan(id, planned.planId, [...selected], remove));
    if (out) {
      reportOutcome(out, "Moved");
      onclose();
    }
  }

  async function collect() {
    const n = await run("Adding to your library", (id) => api.collectPlan(id, planned.planId, [...selected]));
    if (n !== undefined) {
      toast(`Filed ${plural(n, "file")} into collections. No file was moved.`);
      app.revision++;
    }
  }

  const before = $derived(view === "structure" ? structure(chosen, "source") : []);
  const after = $derived(view === "structure" ? structure(chosen, "dest") : []);
  const existing = $derived(new Set(plan.items.flatMap((i) => [folderOf(i.source).toLowerCase()])));
</script>

<div class="review">
  <div class="row between">
    <div class="grow">
      <h2>Preview: {plan.title}</h2>
      <p class="small quiet wrap">Into {plan.destination}. Nothing has been moved yet.</p>
    </div>
    <div class="segmented" role="group" aria-label="Preview style">
      <button aria-pressed={view === "changes"} onclick={() => (view = "changes")}>Every change</button>
      <button aria-pressed={view === "structure"} onclick={() => (view = "structure")}>Before and after</button>
    </div>
  </div>

  {#if view === "changes"}
    <div class="tabs" role="tablist">
      {#each tabs as [id, label, n] (id)}
        <button role="tab" aria-selected={tab === id} onclick={() => (tab = id)}>{label} <span class="tag">{count(n)}</span></button>
      {/each}
    </div>
    {#if tab === "review" && byBucket("review").length}
      <p class="small">These are guesses with weak or mixed evidence. They stay where they are unless you tick them.</p>
    {:else if tab === "conflict"}
      <div class="row"><p class="small">Something already has the destination name.</p><button onclick={keepBoth}>Keep both with numbered names</button></div>
    {:else if tab === "undecided"}
      <p class="small">These fit more than one event, so no destination is proposed.</p>
    {/if}
    <div class="list">
      {#if tab === "left" || tab === "undecided"}
        <VirtualList count={others.length} rowHeight={50} label="Files not in the plan" resetKey={tab}>
          {#snippet row(i)}
            {@const o = others[i]}
            <div class="other">
              <span class="path" title={o.path}>{o.path}</span>
              <span class="path small quiet" title={o.reason}>{o.reason}</span>
            </div>
          {/snippet}
        </VirtualList>
      {:else if !lines.length}
        <p class="quiet pad">{tab === "ready" ? "Nothing is certain enough to move automatically. Check Needs review." : "Nothing here."}</p>
      {:else}
        <VirtualList count={lines.length} rowHeight={(n) => (lines[n] && "head" in lines[n] ? 42 : 66)} label="Proposed changes" resetKey={tab}>
          {#snippet row(n)}
            {@const line = lines[n]}
            {#if line && "head" in line}
              {@const on = line.ids.filter((id) => selected.has(id)).length}
              <div class="group">
                {#if tab === "ready" || tab === "review"}
                  <input type="checkbox" aria-label="Select all in {line.head}" checked={on === line.ids.length} indeterminate={on > 0 && on < line.ids.length} onchange={(e) => setAll(line.ids, e.currentTarget.checked)} />
                {/if}
                <button class="plain" aria-expanded={!collapsed.get(line.head)} onclick={() => collapsed.set(line.head, !collapsed.get(line.head))}>
                  <strong>{line.head || "Other"}</strong><span class="tag">{plural(line.ids.length, "file")}</span>
                </button>
              </div>
            {:else if line}
              {@const i = line.item}
              <div class="change">
                <input type="checkbox" aria-label="Move {fileName(i.source)}" disabled={!selectable(i)} checked={selected.has(i.id)} onchange={(e) => setAll([i.id], e.currentTarget.checked)} />
                <div class="pic"><Thumb path={i.source} px={96} /></div>
                <div class="what">
                  <div class="path" title={i.source}><strong>{fileName(i.source)}</strong>{#if fileName(i.source) !== fileName(i.dest)} <span class="quiet">renamed to</span> <strong>{fileName(i.dest)}</strong>{/if}</div>
                  {#if editing === i.id}
                    <form class="row" onsubmit={(e) => { e.preventDefault(); const v = new FormData(e.currentTarget).get("dest") as string; edit([{ id: i.id, dest: v, group: groupFor(v, i.group) }]); }}>
                      <input class="grow" type="text" name="dest" value={i.dest} aria-label="New full path" />
                      <button type="submit">Use this path</button>
                      <button type="button" onclick={() => (editing = null)}>Cancel</button>
                    </form>
                  {:else}
                    <div class="path small" title="From {folderOf(i.source)}&#10;To {folderOf(i.dest)}"><span class="quiet">From</span> {shorten(folderOf(i.source), shared)} <span class="quiet">to</span> {shorten(folderOf(i.dest), shared)}</div>
                    <div class="path small quiet" title={i.note || i.reason}>{i.note ? `${i.note}. ` : ""}{i.reason}</div>
                  {/if}
                </div>
                <span class="num small">{size(i.size)}</span>
                <span class="tag {i.confidence >= 0.9 ? 'good' : i.confidence >= 0.7 ? '' : 'warn'}">{i.confidence >= 0.9 ? "Sure" : i.confidence >= 0.7 ? "Likely" : "Unsure"}</span>
                <div class="row actions">
                  <button class="plain" onclick={() => chooseFolder(i)}>Folder</button>
                  <button class="plain" onclick={() => (editing = i.id)}>Edit</button>
                </div>
              </div>
            {/if}
          {/snippet}
        </VirtualList>
      {/if}
    </div>
    {#if isEvents && chosen.length}
      <form class="row" onsubmit={(e) => { e.preventDefault(); refile(); }}>
        <span>File the {plural(chosen.length, "ticked item")} under</span>
        <input type="text" placeholder="Event" aria-label="Event" bind:value={groupName} />
        <input type="text" placeholder="Part (optional)" aria-label="Part" bind:value={partName} />
        <button type="submit" disabled={!groupName.trim()}>Change</button>
      </form>
    {/if}
  {:else}
    <div class="sides">
      {#each [["Where the ticked files are now", before], ["Where they will be", after]] as const as [title, rows], side}
        <section>
          <h3>{title}</h3>
          <div class="list">
            <VirtualList count={rows.length} rowHeight={28} label={title}>
              {#snippet row(n)}
                {@const r = rows[n]}
                {#if r}
                  <div class="folder" style:padding-left="{r.depth * 16 + 10}px" title={r.path}>
                    <span class="path">{r.name}</span>
                    {#if side === 1 && !existing.has(r.path.toLowerCase())}<span class="tag good">New or added to</span>{/if}
                    {#if r.files}<span class="num small quiet">{plural(r.files, "file")}</span>{/if}
                  </div>
                {/if}
              {/snippet}
            </VirtualList>
          </div>
        </section>
      {/each}
    </div>
  {/if}

  <div class="row between">
    <button onclick={onclose}>Discard preview</button>
    <div class="row">
      <span class="quiet">{plural(chosen.length, "file")} ticked, {size(chosenBytes)}</span>
      {#if isEvents}<button disabled={!chosen.length} onclick={collect}>Add to library without moving</button>{/if}
      <button class="primary" disabled={!chosen.length} onclick={execute}>Move {plural(chosen.length, "file")}</button>
    </div>
  </div>
</div>

<style>
  .review {
    display: grid;
    gap: 10px;
  }
  .list {
    height: clamp(260px, 52vh, 620px);
    border: 1px solid var(--rule);
    border-radius: var(--radius);
    background: var(--panel);
    overflow: hidden;
  }
  .pad {
    padding: 16px;
  }
  .group {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 42px;
    padding: 0 12px;
    background: var(--sunken);
    border-bottom: 1px solid var(--rule-strong);
  }
  .change {
    display: grid;
    grid-template-columns: 16px 46px minmax(0, 1fr) 70px 62px auto;
    gap: 10px;
    align-items: center;
    height: 66px;
    padding: 0 12px;
    border-bottom: 1px solid var(--rule);
  }
  .pic {
    height: 46px;
    overflow: hidden;
    border-radius: 4px;
  }
  .what {
    min-width: 0;
  }
  .actions {
    gap: 0;
    flex-wrap: nowrap;
  }
  .other {
    display: grid;
    height: 50px;
    padding: 5px 12px;
    border-bottom: 1px solid var(--rule);
  }
  .sides {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }
  .sides section {
    display: grid;
    gap: 6px;
  }
  .folder {
    display: flex;
    gap: 8px;
    align-items: center;
    height: 28px;
    padding-right: 10px;
  }
  .folder .path {
    flex: 1;
  }
</style>
