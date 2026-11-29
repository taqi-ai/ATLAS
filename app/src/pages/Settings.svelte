<!-- SPDX-License-Identifier: GPL-3.0-only -->
<!-- Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md. -->
<script lang="ts">
  import { api, pickFile, pickFolder, pickSave } from "../lib/api";
  import AiSettings from "../lib/AiSettings.svelte";
  import Brand from "../lib/Brand.svelte";
  import FolderList from "../lib/FolderList.svelte";
  import { app, ask, attempt, save, toast } from "../lib/state.svelte";
  import type { Settings } from "../lib/types";

  const s = $derived(app.boot!.settings);

  const rules: [string, string][] = [
    ["user-temp", "Your temporary files"],
    ["windows-temp", "Windows temporary files"],
    ["thumbnail-cache", "Explorer thumbnail cache"],
    ["crash-dumps", "Old crash dumps"],
    ["error-reports", "Old error reports"],
    ["shader-cache", "Graphics shader cache"],
    ["browser-cache", "Web browser caches"],
  ];

  // The main projects; CREDITS.md and THIRD_PARTY_NOTICES.md list the rest.
  const credits: [string, string, string][] = [
    ["Rust", "engine", "MIT or Apache-2.0"],
    ["Tauri", "app window and installer packaging", "MIT or Apache-2.0"],
    ["Svelte", "interface", "MIT"],
    ["d3-hierarchy", "storage map layout", "ISC"],
    ["Lucide", "icons", "ISC"],
    ["SQLite and rusqlite", "journal and media index", "public domain and MIT"],
    ["windows-rs", "Windows features", "MIT or Apache-2.0"],
    ["BLAKE3", "file verification", "CC0 or Apache-2.0"],
    ["kamadak-exif and image", "photos", "BSD-2-Clause, MIT or Apache-2.0"],
    ["llama.cpp", "optional local AI, downloaded on request", "MIT"],
    ["Qwen and SmolVLM", "optional models, downloaded on request", "Apache-2.0"],
    ["NSIS", "installer", "zlib/libpng"],
  ];

  type ListKey = "protected" | "unlocked" | "excludedFolders";

  async function addTo(key: ListKey, title: string) {
    const f = await pickFolder(title);
    if (!f) return;
    if (key === "unlocked") {
      const yes = await ask({
        title: "Allow changes in this folder?",
        lines: [f, "It may belong to a game, an app, a project or a cloud service. Moving files there can break that software. Windows and program folders stay protected."],
        confirm: "Allow changes",
        danger: true,
      });
      if (!yes) return;
    }
    await save((x) => {
      if (!x[key].includes(f)) x[key].push(f);
    });
  }

  const removeFrom = (key: ListKey) => (i: number) => save((x) => x[key].splice(i, 1));

  async function setPermanent(box: HTMLInputElement) {
    if (box.checked) {
      const yes = await ask({
        title: "Delete temporary files permanently?",
        lines: ["Temporary files and caches matched by the safe rules will not go to the Recycle Bin and cannot be restored. Your own files always use the Recycle Bin."],
        confirm: "Delete permanently",
        danger: true,
      });
      if (!yes) {
        box.checked = false;
        return;
      }
    }
    const on = box.checked;
    await save((x) => (x.cleanPermanently = on));
  }

  async function exportManifest() {
    const file = await pickSave("Export the media manifest", "media-manifest.json");
    if (!file) return;
    const n = await attempt(() => api.manifestExport(file));
    if (n !== undefined) toast(`Wrote ${n} items to the manifest.`);
  }

  async function importManifest() {
    const file = await pickFile("Import a media manifest", "json");
    if (!file) return;
    const n = await attempt(() => api.manifestImport(file));
    if (n !== undefined) {
      toast(`Added collection labels to ${n} items.`);
      app.revision++;
    }
  }

  const set = <K extends keyof Settings>(key: K, value: Settings[K]) => save((x) => (x[key] = value));
</script>

<div class="page">
  <div class="inner">
    <h1>Settings</h1>

    <section class="panel stack">
      <h2>Appearance</h2>
      <label class="field"><span>Theme</span>
        <select value={s.theme} onchange={(e) => set("theme", e.currentTarget.value as Settings["theme"])}>
          <option value="system">Match Windows</option><option value="light">Light</option><option value="dark">Dark</option>
        </select>
      </label>
    </section>

    <section class="panel stack">
      <h2>Scanning</h2>
      <label class="field"><span>Speed</span>
        <select value={s.performance} onchange={(e) => set("performance", e.currentTarget.value as Settings["performance"])}>
          <option value="battery">Battery friendly: one thread at low priority</option>
          <option value="balanced">Balanced</option>
          <option value="fast">Faster: more threads, more heat and power</option>
        </select>
      </label>
      <h3>Drives to offer for scanning</h3>
      <div class="row">
        {#each app.boot!.drives as d (d.root)}
          <label class="check">
            <input type="checkbox" checked={!s.excludedDrives.includes(d.root)} onchange={(e) => { const on = e.currentTarget.checked; save((x) => (x.excludedDrives = on ? x.excludedDrives.filter((r) => r !== d.root) : [...x.excludedDrives, d.root])); }} />
            {d.letter} {d.label}
          </label>
        {/each}
      </div>
      <h3>Folders left out of scans</h3>
      <FolderList folders={s.excludedFolders} empty="None." onremove={removeFrom("excludedFolders")} />
      <div><button onclick={() => addTo("excludedFolders", "Leave this folder out of scans")}>Add folder</button></div>
    </section>

    <section class="panel stack">
      <h2>Protection</h2>
      <p class="small quiet">Windows, installed programs and app data are always protected. Games, projects and cloud folders are left alone unless you allow them.</p>
      <h3>Never change anything in</h3>
      <FolderList folders={s.protected} empty="Add folders you want locked, such as family archives." onremove={removeFrom("protected")} />
      <div><button onclick={() => addTo("protected", "Protect this folder")}>Protect a folder</button></div>
      <h3>Allowed although they look sensitive</h3>
      <FolderList folders={s.unlocked} empty="None." onremove={removeFrom("unlocked")} />
      <div><button onclick={() => addTo("unlocked", "Allow changes in this folder")}>Allow a folder</button></div>
    </section>

    <section class="panel stack">
      <h2>Organising</h2>
      <label class="field"><span>Start in</span>
        <select value={s.organiseMode} onchange={(e) => set("organiseMode", e.currentTarget.value as Settings["organiseMode"])}>
          <option value="guided">Guided</option><option value="manual">Manual</option><option value="automatic">Automatic</option>
        </select>
      </label>
      <div class="field"><span>Default destination</span>
        <div class="row">
          <span class="path grow">{s.destination || "Not set"}</span>
          <button onclick={async () => { const f = await pickFolder("Default destination"); if (f) set("destination", f); }}>Choose</button>
          {#if s.destination}<button class="plain" onclick={() => set("destination", "")}>Clear</button>{/if}
        </div>
      </div>
      <h3>Your templates</h3>
      {#each s.templates as t (t.id)}
        <div class="row between"><span>{t.name}</span><button class="plain" onclick={() => save((x) => { x.templates = x.templates.filter((y) => y.id !== t.id); x.watched = x.watched.filter((w) => w.template !== t.id); })}>Delete</button></div>
      {:else}
        <p class="small quiet">Create templates in Organise, Manual mode, where you set folder and file name patterns. Event folders always follow destination, event, part.</p>
      {/each}
    </section>

    <section class="panel stack">
      <h2>Cleaning and duplicates</h2>
      <h3>Rules Smart Clean may tick for you</h3>
      {#each rules as [id, label]}
        <label class="check"><input type="checkbox" checked={s.smartCleanRules.includes(id)} onchange={(e) => { const on = e.currentTarget.checked; save((x) => (x.smartCleanRules = on ? [...x.smartCleanRules, id] : x.smartCleanRules.filter((r) => r !== id))); }} />{label}</label>
      {/each}
      <label class="check"><input type="checkbox" checked={s.cleanPermanently} onchange={(e) => setPermanent(e.currentTarget)} /><span>Delete temporary files and caches permanently, which frees space at once</span></label>
      <label class="field"><span>Look for duplicates larger than</span>
        <select value={s.duplicateMinBytes} onchange={(e) => set("duplicateMinBytes", Number(e.currentTarget.value))}>
          <option value={1}>Any size</option><option value={102400}>100 KB</option><option value={1048576}>1 MB</option><option value={10485760}>10 MB</option><option value={104857600}>100 MB</option>
        </select>
      </label>
    </section>

    <section class="panel stack">
      <h2>Library</h2>
      <label class="field"><span>Space for preview pictures</span>
        <select value={s.thumbnailCacheMb} onchange={(e) => set("thumbnailCacheMb", Number(e.currentTarget.value))}>
          <option value={128}>128 MB</option><option value={512}>512 MB</option><option value={2048}>2 GB</option>
        </select>
      </label>
      <p class="small quiet">The oldest previews are removed when the app next starts.</p>
    </section>

    <AiSettings />

    <section class="panel stack">
      <h2>Connect with other tools</h2>
      <p class="small quiet">A versioned JSON file lists your media and collections. Other apps need no access to this app's database.</p>
      <div class="row"><button onclick={exportManifest}>Export media manifest</button><button onclick={importManifest}>Import collection labels</button></div>
    </section>

    <section class="panel stack">
      <h2>About</h2>
      <div><Brand art="atlas-banner" height={110} /></div>
      <div class="maker">
        <div>
          <p class="title">ATLAS {app.boot!.version}</p>
          <p class="small quiet">Developed by Taqi</p>
        </div>
        <Brand art="krnell-lockup" height={30} />
      </div>
      <div class="row">
        <button onclick={() => attempt(() => api.openWindows("source"))}>Source code and updates</button>
        <button onclick={() => attempt(() => api.openWindows("notices"))}>Show licence files</button>
      </div>
      {#if app.boot!.portable}<p>Running as a portable app.</p>{/if}
      <p class="small">Copyright 2026 KRNELL. ATLAS is free software with no warranty. You may share and change it under the GNU General Public License, version 3, keeping the credit described in NOTICE.md. The LICENSE and NOTICE.md files beside the program hold the full text.</p>
      <details>
        <summary>Built with open source</summary>
        <ul class="small credits">
          {#each credits as [name, use, licence]}
            <li><strong>{name}</strong> <span class="quiet">{use} ({licence})</span></li>
          {/each}
        </ul>
        <p class="small quiet">The interface is drawn by Microsoft Edge WebView2. Full licence texts are in THIRD_PARTY_NOTICES.md beside the program.</p>
      </details>
      <p class="small wrap">Data folder: {app.boot!.dataFolder}</p>
      <p class="small quiet">No account, no telemetry. The app uses the network only when you download a model or its runtime.</p>
    </section>
  </div>
</div>

<style>
  .inner > section {
    max-width: 820px;
  }
  .maker {
    display: flex;
    flex-wrap: wrap;
    gap: 16px;
    align-items: center;
    justify-content: space-between;
  }
  .maker p {
    margin: 0;
  }
  .title {
    font-size: 1.2rem;
    font-weight: 600;
  }
  summary {
    cursor: pointer;
  }
  .credits {
    padding-left: 18px;
    line-height: 1.7;
  }
</style>
