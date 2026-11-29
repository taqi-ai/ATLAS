<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import {
    Activity, Brush, FolderTree, HardDrive, Images, LayoutGrid, Settings as Cog, X,
  } from "@lucide/svelte";
  import { onMount } from "svelte";
  import { api } from "./lib/api";
  import { app, dismiss, start, type Page } from "./lib/state.svelte";
  import Brand from "./lib/Brand.svelte";
  import Dialog from "./lib/Dialog.svelte";
  import Activities from "./pages/Activity.svelte";
  import CleanUp from "./pages/CleanUp.svelte";
  import Explore from "./pages/Explore.svelte";
  import Libraries from "./pages/Libraries.svelte";
  import Organise from "./pages/Organise.svelte";
  import Overview from "./pages/Overview.svelte";
  import SettingsPage from "./pages/Settings.svelte";

  const pages: { id: Page; label: string; icon: typeof Cog }[] = [
    { id: "overview", label: "Overview", icon: HardDrive },
    { id: "explore", label: "Explore Storage", icon: LayoutGrid },
    { id: "organise", label: "Organise", icon: FolderTree },
    { id: "cleanup", label: "Clean Up", icon: Brush },
    { id: "libraries", label: "Libraries", icon: Images },
    { id: "activity", label: "Activity", icon: Activity },
    { id: "settings", label: "Settings", icon: Cog },
  ];

  onMount(start);

  function keys(e: KeyboardEvent) {
    if (!e.ctrlKey || e.altKey) return;
    const n = Number(e.key);
    if (n >= 1 && n <= pages.length) {
      e.preventDefault();
      app.page = pages[n - 1].id;
    }
  }
</script>

<svelte:window onkeydown={keys} />

<div class="shell">
  <nav aria-label="Main">
    <div class="name" role="img" aria-label="ATLAS by KRNELL">
      <Brand art="atlas-wordmark" height={17} />
      <div class="parent">by <Brand art="krnell-wordmark" height={9} /></div>
    </div>
    <div class="mark" role="img" aria-label="ATLAS"><Brand art="atlas-mark" height={26} /></div>
    {#each pages as p, i (p.id)}
      <button
        class="plain"
        aria-current={app.page === p.id ? "page" : undefined}
        title="{p.label} (Ctrl+{i + 1})"
        onclick={() => (app.page = p.id)}
      >
        <p.icon size={18} aria-hidden="true" />
        <span>{p.label}</span>
      </button>
    {/each}
  </nav>

  <main>
    <div class="view">
    {#if app.failed}
      <div class="page">
        <div class="inner">
          <div class="notice danger">
            <h2>ATLAS could not start</h2>
            <p class="wrap">{app.failed}</p>
          </div>
        </div>
      </div>
    {:else if !app.boot}
      <div class="page"><p class="quiet" role="status">Reading your drives</p></div>
    {:else if app.page === "overview"}
      <Overview />
    {:else if app.page === "explore"}
      <Explore />
    {:else if app.page === "organise"}
      <Organise />
    {:else if app.page === "cleanup"}
      <CleanUp />
    {:else if app.page === "libraries"}
      <Libraries />
    {:else if app.page === "activity"}
      <Activities />
    {:else}
      <SettingsPage />
    {/if}
    </div>

    <!-- Takes its own space under the page, so it never covers a button. -->
    <div class="dock" class:busy={app.toasts.length || app.tasks.length} aria-live="polite">
      {#each app.toasts as t (t.id)}
        <div class="toast {t.tone}" role={t.tone === "danger" ? "alert" : "status"}>
          <span class="grow wrap">{t.text}</span>
          {#if t.action}
            <button class="link" onclick={() => { t.action!.run(); dismiss(t.id); }}>{t.action.label}</button>
          {/if}
          <button class="plain icon" aria-label="Dismiss" onclick={() => dismiss(t.id)}><X size={15} /></button>
        </div>
      {/each}
      {#each app.tasks as t (t.id)}
        <div class="task">
          <div class="row between">
            <strong>{t.label}</strong>
            {#if t.cancellable}
              <button onclick={() => api.cancel(t.id)}>Stop</button>
            {/if}
          </div>
          <div
            class="bar"
            class:unknown={t.fraction === null}
            role="progressbar"
            aria-label={t.label}
            aria-valuenow={t.fraction === null ? undefined : Math.round(t.fraction * 100)}
          >
            <i style:transform="scaleX({t.fraction ?? 0.3})"></i>
          </div>
          {#if t.note}<div class="small">{t.note}</div>{/if}
          {#if t.detail}<div class="small quiet path" title={t.detail}>{t.detail}</div>{/if}
        </div>
      {/each}
    </div>
  </main>
</div>

{#if app.question}
  <Dialog title={app.question.title} onclose={() => app.question?.resolve(false)}>
    {#each app.question.lines as line}<p class="wrap">{line}</p>{/each}
    {#if app.question.option}
      <label class="check">
        <input type="checkbox" bind:checked={app.question.option.value} />
        <span>{app.question.option.label}</span>
      </label>
    {/if}
    <div class="row" style="justify-content: flex-end">
      <button onclick={() => app.question?.resolve(false)}>Cancel</button>
      <button class="primary" class:destructive={app.question.danger} onclick={() => app.question?.resolve(true)}>
        {app.question.confirm}
      </button>
    </div>
  </Dialog>
{/if}

<style>
  .shell {
    display: grid;
    grid-template-columns: 212px minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr);
    height: 100%;
    min-width: 560px;
    min-height: 380px;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 14px 10px;
    background: var(--sunken);
    border-right: 1px solid var(--rule);
    overflow: auto;
  }
  .name {
    display: grid;
    justify-items: start;
    gap: 8px;
    padding: 6px 13px 16px;
  }
  .parent {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 12px;
    color: var(--quiet);
  }
  .mark {
    display: none;
    justify-content: center;
    padding: 2px 0 12px;
  }
  nav button {
    flex: none;
    justify-content: flex-start;
    gap: 11px;
    min-height: 40px;
  }
  nav button:hover:not(:disabled) {
    background: var(--panel);
  }
  nav button[aria-current="page"] {
    background: var(--panel);
    border-color: var(--rule);
    font-weight: 600;
    color: var(--accent);
  }
  nav button:last-child {
    margin-top: auto;
  }
  main {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr) auto;
    min-width: 0;
    min-height: 0;
  }
  .view {
    min-width: 0;
    min-height: 0;
  }
  .dock {
    display: flex;
    flex-wrap: wrap;
    justify-content: flex-end;
    align-items: flex-end;
    gap: 8px;
    max-height: 30vh;
    overflow: auto;
  }
  .dock.busy {
    padding: 8px 16px;
    border-top: 1px solid var(--rule);
    background: var(--sunken);
  }
  .toast,
  .task {
    width: min(420px, 100%);
    background: var(--panel);
    border: 1px solid var(--rule-strong);
    border-radius: var(--radius);
    padding: 6px 12px;
  }
  .toast {
    display: flex;
    gap: 10px;
    align-items: center;
    animation: rise var(--fast) ease-out;
  }
  .toast.warn {
    background: var(--warn-soft);
  }
  .toast.danger {
    background: var(--danger-soft);
  }
  .task {
    display: grid;
    gap: 4px;
  }
  .bar {
    height: 5px;
    background: var(--sunken);
    border-radius: 9px;
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--accent);
    transform-origin: left;
    transition: transform var(--fast) linear;
  }
  .bar.unknown i {
    animation: slide 1.4s ease-in-out infinite alternate;
  }
  @keyframes slide {
    from { transform: translateX(0) scaleX(0.3); }
    to { transform: translateX(70%) scaleX(0.3); }
  }
  @keyframes rise {
    from { opacity: 0; transform: translateY(6px); }
  }
  .destructive {
    background: var(--danger);
    border-color: var(--danger);
    color: var(--panel);
  }
  @media (max-width: 1020px) {
    .shell {
      grid-template-columns: 60px minmax(0, 1fr);
    }
    nav button span,
    .name {
      display: none;
    }
    .mark {
      display: flex;
    }
    nav button {
      justify-content: center;
      padding: 0;
    }
  }
</style>
