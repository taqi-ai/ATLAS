# Architecture

## Stack

| Part | Choice | Reason |
|---|---|---|
| Shell | Tauri 2 | One small `.exe` that uses the Windows WebView2 runtime. No bundled browser, no .NET, no Python. |
| Engine | Rust (`crates/atlas-core`) | Direct Win32 access, predictable memory, safe concurrency. No UI dependency. |
| Interface | Svelte 5, TypeScript, Vite | Small runtime, which matters on low-end laptops. |
| Treemap and sunburst | `d3-hierarchy` layout, drawn on canvas | Handles thousands of rectangles without DOM cost. |
| Index | In-memory arena tree, saved as a compact binary snapshot | A drive with a million files is written and read in one pass. |
| Journal, media index, hashes | SQLite (bundled) | Durable, transactional, queryable. |
| Thumbnails and media metadata | Windows Shell and Property System, plus `kamadak-exif` | Uses the codecs already on the PC. When the Shell returns nothing, which happens in cloud-synced folders, the Windows Imaging Component or Media Foundation reads the picture or a single video frame. Cloud-only files are never opened. |
| Optional AI | `llama.cpp` server, downloaded on request | CPU only. Not bundled. The app is complete without it. |

## Layout

```
crates/atlas-core   engine: scan, index, classify, plan, journal, media, events, cleanup, AI
crates/atlas-cli    command line over the engine (also the optional connector interface)
app/             Svelte interface
app/src-tauri    thin command layer between the interface and the engine
docs/            design notes, connector contract
scripts/         fixtures, licence check, installer and portable packaging
```

## Safety model

1. Scanning opens directories for listing only. It never writes to a scanned location.
2. Every change is a **plan** first. A plan is data: a list of operations with reasons and confidence.
3. The executor re-checks each operation when it runs: the source still matches what was previewed, the destination does not exist, and the path is not protected.
4. The journal records the intent **before** the file system changes and the result after. A crash leaves a `started` row that recovery resolves by looking at which paths exist.
5. Moves never overwrite. Across drives the engine copies to a temporary name, verifies a BLAKE3 hash, renames into place, and only then removes the source.
6. Undo replays a batch backwards and refuses a step if the file changed since the move.
7. Cleanup deletes only through rules defined in code. The AI layer has no access to any delete or move function.

## AI boundary

The model turns a user's description into an **event specification** (names, date ranges, keywords). The engine validates that JSON, and the deterministic matcher assigns files. The model never sees a file operation API and never chooses what happens to a file.

## Data location

If a `data` folder exists next to the executable, or the executable's folder is writable and contains `portable.txt`, everything is stored there. Otherwise it goes to `%LOCALAPPDATA%\app.krnell.atlas`, apart from the installed program in `%LOCALAPPDATA%\ATLAS`, so the uninstaller can keep or remove it as the user chooses. Models live under the same root in `models/`.

## Dependency rule

ATLAS is licensed under GPL-3.0-only. Dependencies are limited to permissive licences (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, CC0) and MPL-2.0 for unmodified libraries, and `scripts/licenses.mjs` fails on anything else. So far no code has been copied from another project. GPL-3.0 code, such as WinDirStat or BleachBit, may be adapted with its notices kept. AGPL code is not used.

## Deferred

* Reading the NTFS Master File Table directly (the technique behind very fast analysers) needs administrator rights. The default scanner is a parallel directory walk. An elevated fast path using `ntfs-reader` can be added behind the same `Tree` output.
