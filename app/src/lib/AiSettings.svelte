<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { api, pickFile } from "./api";
  import { size } from "./format";
  import { app, ask, attempt, run, save, toast } from "./state.svelte";
  import type { AiModel, AiStatus } from "./types";

  let status = $state.raw<AiStatus | null>(null);
  let speed = $state("");
  const ai = $derived(app.boot!.settings.ai);

  async function load() {
    status = (await attempt(api.aiStatus)) ?? null;
  }
  load();

  async function download(id: string, name: string, bytes: number, source: string) {
    const yes = await ask({
      title: `Download ${name}?`,
      lines: [`${size(bytes)} from ${new URL(source).host}.`, "The file is checked against a known checksum. Stop at any time and continue later."],
      confirm: "Download",
    });
    if (!yes) return;
    await run(`Downloading ${name}`, (t) => api.aiDownload(t, id));
    await load();
  }

  async function remove(m: AiModel) {
    const yes = await ask({
      title: `Remove ${m.name}?`,
      lines: [m.imported ? "Only the reference is removed. Your file stays where it is." : "The downloaded model is deleted. You can download it again."],
      confirm: "Remove",
      danger: !m.imported,
    });
    if (!yes) return;
    await attempt(() => api.aiRemove(m.id));
    const boot = await attempt(api.bootstrap);
    if (boot) app.boot!.settings = boot.settings;
    await load();
  }

  async function add() {
    const file = await pickFile("Choose a GGUF model file", "gguf");
    if (!file) return;
    await attempt(() => api.aiImport(file));
    const boot = await attempt(api.bootstrap);
    if (boot) app.boot!.settings = boot.settings;
    await load();
  }

  async function test() {
    speed = "";
    const r = await run("Testing the model", api.aiTest);
    if (r) speed = `${r.tokensPerSecond.toFixed(1)} tokens per second. ${r.tokens} tokens in ${r.seconds.toFixed(1)} s, including loading. Sample: "${r.text.slice(0, 220)}"`;
    await load();
  }
</script>

<section class="panel stack">
  <h2>Local AI (optional)</h2>
  <p>Everything except the description box, scene labels and "Ask the local model" works without it. Models run on this computer and receive nothing over the internet.</p>
  <div class="notice warn small">
    Experimental. Only the smallest model has been tested, and it often misreads descriptions. Check every event it fills in. The picture model has not been tested.
  </div>
  <label class="check">
    <input type="checkbox" checked={ai.enabled} onchange={(e) => { const on = e.currentTarget.checked; save((s) => (s.ai.enabled = on)); }} />
    <span>Use a local model</span>
  </label>

  {#if status && ai.enabled}
    <p class="small quiet">
      This PC has {size(status.memoryTotal)} of memory, {size(status.memoryAvailable)} free now.
      {status.avx2 ? "" : "Its processor lacks AVX2, so models will be slow."}
    </p>

    <div class="row between">
      <span><strong>Model runtime</strong> <span class="small quiet">llama.cpp {status.runtimeVersion}, MIT licence</span></span>
      {#if status.runtimeInstalled}
        <span class="tag good">Installed</span>
      {:else}
        <button class="primary" onclick={() => download("runtime", "the model runtime", status!.runtimeBytes, status!.runtimeSource)}>Download {size(status.runtimeBytes)}</button>
      {/if}
    </div>

    {#each status.models as m (m.id)}
      <article>
        <div class="row between">
          <div class="grow">
            <h3 class="wrap">{m.name}</h3>
            <p class="small quiet">{m.publisher}. Licence: {m.license}.{m.downloadBytes ? ` Download ${size(m.downloadBytes)}.` : ""} Memory about {size(m.ramBytes)}.</p>
          </div>
          {#if m.installed}
            <label class="check"><input type="radio" name="model" checked={ai.model === m.id} onchange={() => save((s) => (s.ai.model = m.id))} />Use</label>
          {/if}
        </div>
        <p class="small">{m.summary}</p>
        <div class="row">
          <span class="tag">{m.images ? "Sees pictures" : "Text only"}</span>
          {#if m.planning}<span class="tag">Plans events</span>{/if}
          <span class="tag {m.fit.verdict === 'good' ? 'good' : m.fit.verdict === 'tight' ? 'warn' : 'danger'}" title={m.fit.explanation}>{m.fit.verdict === "good" ? "Fits this PC" : m.fit.verdict === "tight" ? "Tight right now" : "Too large"}</span>
          <span class="small quiet">{m.fit.explanation}</span>
        </div>
        <div class="row">
          {#if !m.installed}
            <button disabled={m.fit.verdict === "no"} onclick={() => download(m.id, m.name, m.downloadBytes - m.partialBytes, m.page)}>
              {m.partialBytes ? `Continue download, ${size(m.partialBytes)} so far` : "Download"}
            </button>
          {/if}
          {#if m.installed || m.partialBytes}<button class="plain" onclick={() => remove(m)}>Remove</button>{/if}
          {#if m.page}<span class="small quiet wrap">{m.page}</span>{/if}
        </div>
      </article>
    {/each}

    <div class="row">
      <button onclick={add}>Add a GGUF file I already have</button>
      <button disabled={!ai.model || !status.runtimeInstalled} onclick={test}>Test the selected model</button>
      <button class="plain" disabled={!status.loaded} onclick={async () => { await attempt(api.aiUnload); toast("The model was unloaded."); load(); }}>Unload now</button>
    </div>
    {#if speed}<div class="notice small wrap">{speed}</div>{/if}

    <div class="row">
      <label class="field"><span>Processor threads</span>
        <select value={ai.threads} onchange={(e) => { const v = Number(e.currentTarget.value); save((s) => (s.ai.threads = v)); }}>
          <option value={0}>Automatic</option><option value={2}>2</option><option value={4}>4</option><option value={8}>8</option>
        </select>
      </label>
      <label class="field"><span>Unload after idle</span>
        <select value={ai.idleUnloadSeconds} onchange={(e) => { const v = Number(e.currentTarget.value); save((s) => (s.ai.idleUnloadSeconds = v)); }}>
          {#if ![60, 180, 600].includes(ai.idleUnloadSeconds)}<option value={ai.idleUnloadSeconds}>{ai.idleUnloadSeconds} seconds</option>{/if}
          <option value={60}>1 minute</option><option value={180}>3 minutes</option><option value={600}>10 minutes</option>
        </select>
      </label>
    </div>
  {/if}
</section>

<style>
  article {
    display: grid;
    gap: 7px;
    padding-top: 12px;
    border-top: 1px solid var(--rule);
  }
</style>
