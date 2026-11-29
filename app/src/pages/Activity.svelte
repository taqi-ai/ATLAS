<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { api } from "../lib/api";
  import { plural, size, whenExact } from "../lib/format";
  import { app, ask, attempt, reportOutcome, run } from "../lib/state.svelte";
  import VirtualList from "../lib/VirtualList.svelte";
  import type { Batch, JournalEntry } from "../lib/types";

  let batches = $state.raw<Batch[] | null>(null);
  let openId = $state(0);
  let entries = $state.raw<JournalEntry[]>([]);

  $effect(() => {
    app.revision;
    attempt(api.batches).then((b) => (batches = b ?? []));
    openId = 0;
  });

  async function toggle(b: Batch) {
    if (openId === b.id) {
      openId = 0;
      return;
    }
    openId = b.id;
    entries = [];
    const r = await attempt(() => api.batchEntries(b.id));
    if (openId === b.id) entries = r ?? [];
  }

  async function undo(b: Batch) {
    const recycled = b.kind === "clean" || b.kind === "duplicates";
    const yes = await ask({
      title: "Undo this change?",
      lines: [
        recycled
          ? `Up to ${plural(b.undoable, "item")} will be restored from the Recycle Bin. Items no longer there, or deleted permanently, cannot come back.`
          : `Up to ${plural(b.undoable, "file")} will move back to where they were.`,
        "A file you changed since, or whose old place is now taken, is left where it is and listed.",
      ],
      confirm: "Undo",
    });
    if (!yes) return;
    const out = await run("Undoing", (id) => api.undo(id, b.id));
    if (out) reportOutcome(out, "Restored");
  }

  const status: Record<Batch["status"], [string, string]> = {
    running: ["Running", ""],
    done: ["Done", "good"],
    interrupted: ["Interrupted", "warn"],
    undone: ["Undone", ""],
    partlyUndone: ["Partly undone", "warn"],
  };
  const stateName: Record<string, string> = {
    planned: "Not started", started: "Interrupted", done: "Done", copied: "Copied, original kept",
    failed: "Not done", undoing: "Undoing", undone: "Undone",
  };
  const actionName: Record<string, string> = { move: "Move", mkdir: "New folder", recycle: "To Recycle Bin", delete: "Deleted" };
</script>

<div class="page">
  <div class="inner">
    <div>
      <h1>Activity</h1>
      <p class="quiet">Every change is written down before it happens, so it can be checked and undone.</p>
    </div>

    {#if app.boot?.recovery.resolved}
      <div class="notice warn stack">
        <h2>Checked after an interruption</h2>
        <p>ATLAS stopped during a change. {plural(app.boot.recovery.resolved, "item")} were checked against your drive.</p>
        {#each app.boot.recovery.needsAttention.slice(0, 20) as p}<p class="small wrap"><strong>{p.path}</strong>: {p.reason}</p>{/each}
      </div>
    {/if}

    {#if batches === null}
      <p class="quiet" role="status">Reading the history</p>
    {:else if !batches.length}
      <div class="empty"><h2>No changes yet</h2><p>When you organise or clean files, each run appears here.</p></div>
    {:else}
      <div class="panel flush">
        {#each batches as b (b.id)}
          <article>
            <div class="row between">
              <div class="grow">
                <h3 class="wrap">{b.title}</h3>
                <p class="small quiet">
                  {whenExact(b.created)}. {b.done || !b.undone ? `${plural(b.done, "item")} done` : ""}{b.bytes ? `, ${size(b.bytes)}` : ""}{b.undone ? `${b.done ? ", " : ""}${plural(b.undone, "item")} put back` : ""}{b.failed ? `, ${b.failed} not done` : ""}{b.pending ? `, ${b.pending} never started` : ""}.
                </p>
              </div>
              <span class="tag {status[b.status]?.[1]}">{status[b.status]?.[0] ?? b.status}</span>
              <button class="plain" aria-expanded={openId === b.id} onclick={() => toggle(b)}>{openId === b.id ? "Hide" : "Details"}</button>
              <button disabled={!b.undoable} onclick={() => undo(b)}>Undo</button>
            </div>
            {#if openId === b.id}
              <div class="list">
                <VirtualList count={entries.length} rowHeight={54} label="Changes in this run">
                  {#snippet row(n)}
                    {@const e = entries[n]}
                    {#if e}
                      <div class="entry">
                        <span class="small">{actionName[e.action] ?? e.action}</span>
                        <span class="grow small">
                          {#if e.src}<span class="path block" title={e.src}>{e.src}</span>{/if}
                          {#if e.dst}<span class="path block" title={e.dst}><span class="quiet">{e.src ? "to " : ""}</span>{e.dst}</span>{/if}
                        </span>
                        <span class="small wrap" title={e.error}>{stateName[e.state] ?? e.state}{#if e.error}<span class="quiet path block">{e.error}</span>{/if}</span>
                      </div>
                    {/if}
                  {/snippet}
                </VirtualList>
              </div>
            {/if}
          </article>
        {/each}
      </div>
    {/if}
  </div>
</div>

<style>
  article {
    display: grid;
    gap: 10px;
    padding: 14px 16px;
    border-bottom: 1px solid var(--rule);
  }
  article:last-child {
    border-bottom: 0;
  }
  .list {
    height: 340px;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }
  .entry {
    display: grid;
    grid-template-columns: 96px minmax(0, 1fr) 190px;
    gap: 10px;
    align-items: center;
    height: 54px;
    padding: 0 10px;
    border-bottom: 1px solid var(--rule);
  }
  .block {
    display: block;
  }
</style>
