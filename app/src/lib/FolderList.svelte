<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { Folder, X } from "@lucide/svelte";

  let {
    folders,
    empty,
    onremove,
    onadd,
  }: {
    folders: string[];
    empty: string;
    onremove: (index: number) => void;
    /** When given, a path can also be typed or pasted. */
    onadd?: (path: string) => void;
  } = $props();

  let typed = $state("");

  function add(e: Event) {
    e.preventDefault();
    // Explorer's "Copy as path" wraps the path in quotes.
    const path = typed.trim().replace(/^"|"$/g, "");
    if (!/^([a-z]:\\|\\\\)/i.test(path)) return;
    onadd?.(path);
    typed = "";
  }
</script>

{#if folders.length}
  <ul>
    {#each folders as f, i (f)}
      <li>
        <Folder size={15} aria-hidden="true" />
        <span class="path grow" title={f}>{f}</span>
        <button type="button" class="plain icon" aria-label="Remove {f}" onclick={() => onremove(i)}><X size={15} /></button>
      </li>
    {/each}
  </ul>
{:else}
  <p class="quiet small">{empty}</p>
{/if}
{#if onadd}
  <form class="row" onsubmit={add}>
    <input class="grow" type="text" aria-label="Folder path" placeholder="Or paste a folder path, such as D:\Photos" bind:value={typed} />
    <button type="submit" disabled={!typed.trim()}>Add path</button>
  </form>
{/if}

<style>
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
    border: 1px solid var(--rule);
    border-radius: var(--radius);
  }
  li {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 2px 4px 2px 11px;
    border-bottom: 1px solid var(--rule);
  }
  li:last-child {
    border-bottom: 0;
  }
</style>
