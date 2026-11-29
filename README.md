<img src="brand/atlas/atlas-banner.png" alt="ATLAS" width="720">

# ATLAS

By **KRNELL**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="brand/krnell-lockup-white.svg">
  <img src="brand/krnell-lockup-black.svg" alt="KRNELL" height="40">
</picture>

A Windows app that shows what fills your drives, tidies scattered files into folders you approve, sorts photos and videos into events, and removes clutter without guessing. Free, local and usable with no account or internet connection.

Free and open source under [GPL-3.0](LICENSE). Developed by Taqi.

## Download

| | For | Link |
|---|---|---|
| **Installer** | Most people. Start menu entry, optional desktop shortcut, clean uninstall. No administrator rights. | [ATLAS-Setup-x64.exe](https://github.com/taqi-ai/ATLAS/releases/latest/download/ATLAS-Setup-x64.exe) |
| **Portable** | Running from a folder or a USB stick without installing. | [ATLAS-Portable-x64.zip](https://github.com/taqi-ai/ATLAS/releases/latest/download/ATLAS-Portable-x64.zip) |

[All releases and checksums](https://github.com/taqi-ai/ATLAS/releases)

The files are not code-signed. Windows SmartScreen may say the publisher is unknown: choose **More info**, then **Run anyway**. To check a download, compare it with `SHA256SUMS.txt` from the same release:

```powershell
Get-FileHash .\ATLAS-Setup-x64.exe -Algorithm SHA256
```

## What it does

| Screen | What you can do |
|---|---|
| Overview | See every drive, what each scanned one holds, the largest consumers and recent changes. |
| Explore Storage | Storage map, rings, list and grid, with a switch for picture thumbnails. Drill into folders, search, filter, and read a plain-language explanation of any item. |
| Organise | Guided, manual or automatic. Preview every move, see before and after, then run it. |
| Clean Up | Rule-based cleanup, identical duplicates, large and old files, empty folders, broken shortcuts, mislabelled files. |
| Libraries | Timeline, event collections with parts, similar pictures, and event organising from your description. |
| Activity | Every change, with undo. |
| Settings | Protected folders, performance, cleanup permissions, optional local AI, import and export. |

## Safety

* Scanning only reads.
* Nothing moves without a preview. Nothing is overwritten.
* Every change is journalled before it happens and can be undone while the files are unchanged. Permanent deletion, which you must switch on for temporary files, cannot be undone.
* Moving to another drive copies, compares a BLAKE3 hash, and removes the original only if you tick that option.
* Windows, installed programs and app data are never reorganised. Games, projects and cloud folders are left alone unless you unlock them.
* The AI model cannot move or delete anything.

## Requirements

* 64-bit Windows 10 or 11.
* Microsoft Edge WebView2 Runtime. Windows 11 includes it and most Windows 10 PCs have it. The installer downloads it from Microsoft if it is missing; the portable app tells you.
* No administrator rights, .NET, Python or Visual C++ redistributable.

## Installed and portable

The installer puts the program in `%LOCALAPPDATA%\ATLAS` and keeps your data (settings, change history, previews, downloaded models) in `%LOCALAPPDATA%\app.krnell.atlas`. Uninstalling keeps that data unless you tick the box to delete the application data. Deleting it also removes the history used to undo changes.

For the portable app, unzip anywhere and run `ATLAS.exe`. The `portable.txt` file beside it keeps all data in a `data` folder next to the program. Delete that file to use `%LOCALAPPDATA%\app.krnell.atlas` instead.

## Optional local AI

Off by default. In Settings you can download the llama.cpp runtime (MIT) and a model (Apache-2.0), each verified by SHA-256, or point to a GGUF file you already have. It runs on the CPU and listens only on your own computer. It turns your description of events into event entries, labels the scene in a picture (vision model only) and offers its own guess about a file. Everything else works without it.

## Build from source

Needs Rust (MSVC toolchain), Visual Studio C++ build tools, Node 22 and, for the test fixtures, Python 3 and ffmpeg. `env.ps1` keeps package caches and build output inside the project folder.

```powershell
. .\env.ps1; cd app; npm ci; npx tauri build --no-bundle; cd ..
```

To make the installer and the portable zip in `releases\` (the first run downloads the NSIS installer builder):

```powershell
. .\env.ps1; .\scripts\package.ps1
```

## Tests

| Command | Covers |
|---|---|
| `cargo test --workspace` | Engine: scanning, protection, move and undo, crash recovery, events, duplicates, cleanup, AI validation |
| `cd app; npm test; npm run check` | Map geometry, folder trees, types |
| `.\scripts\e2e.ps1` | Two-wedding scenario, tidy and undo, duplicates, manifest, on generated files |
| `.\scripts\stress.ps1` | A pretend drive: links, denied folders, long and non-Latin names, locked files, a killed process, 60,000 files |
| `.\scripts\ui-test.ps1 -Watch` | Clicks through the real app on generated files: review, edit, name conflicts, move and undo, duplicates, automatic tidying |
| `.\scripts\layout-check.ps1` | Resizes the real window from tiny to maximised, a folder of many pictures, and the thumbnail switch |
| `node scripts/licenses.mjs` | Every dependency's licence, and `THIRD_PARTY_NOTICES.md` |

The PowerShell test scripts need a release build of the command line tool (`cargo build --release -p atlas-cli`), and `ui-test.ps1` also needs the app. Some tests put their own files in the Recycle Bin and restore or remove them.

## Measured

On an i9-14900HX with 16 GB of memory and an NVMe drive, Windows 11, scanning a drive with about one million files (475 GB):

| Measure | Result |
|---|---|
| Scan, files already in the Windows cache | 3 to 9 seconds |
| Peak memory, engine alone | about 240 MB |
| App process afterwards, without the WebView2 processes | about 170 MB, peak 260 MB |
| WebView2 processes | about 220 MB private memory |
| Drawing the map data after a scan | a few milliseconds |
| Processor time while idle for 20 seconds | none measured |

A slower PC or a first scan after restarting will take longer.

## Known limits

* Tested on Windows 11 on a fast PC. **Not tested on Windows 10, on a low-memory PC, or on battery.**
* Moving between two physical drives is covered by a test that forces the copy-and-verify path on one drive. It has not run between two real volumes.
* The local AI is experimental. Download, pause and resume, loading, event planning and unloading were tested with Qwen2.5 0.5B only. That model misread a description of two weddings (it shared one event's parts and dates with the other, and missed a folder). ATLAS corrects this from your sentences where they are plain, and tests cover that case, but other wordings may slip through. Its file explanations can be wrong. The larger models and the picture model have not been run.
* A very large drive uses a few hundred megabytes of memory while its index is loaded.
* Event folders always follow destination, event, part. Custom event layouts, event file naming and free-text instructions without a model are not implemented.
* No drag and drop. Scan history shows only the change since the previous scan. An interrupted batch can be undone but not resumed.
* Videos are not compared for similarity.
* Files stored only in the cloud get no preview, because making one would download them.
* HEIC photos and HEVC videos need Microsoft's HEIF and HEVC extensions. Without them there is no preview.
* The storage map shows at most 300 thumbnails at a time, on boxes at least 28 pixels across.
* Network and removable drives have not been tested.
* Some map colours are hard to tell apart; see the [design notes](docs/DESIGN.md).
* Very fast scanning from the NTFS file table needs administrator rights and is not implemented.
* Automatic folder tidying runs only while the app is open.
* Event grouping uses names, folders and dates. It does not look at picture content, and it never recognises faces.
* Similar-picture detection compares brightness patterns, so it can group pictures that differ in colour. It never removes them.
* The interface is in English. Text is not yet separated for translation.
* The sidebar order, keyboard map and screen-reader behaviour have not had an accessibility audit. The storage map has a list view as its accessible equivalent.

## Credits

ATLAS is built with open-source work from many people, including Rust, Tauri, Svelte, d3-hierarchy, Lucide, SQLite, windows-rs and BLAKE3, with llama.cpp and the Qwen and SmolVLM models for the optional AI, and NSIS for the installer. See [the full credits](CREDITS.md) and [every library's licence](THIRD_PARTY_NOTICES.md).

## Documentation

* [Architecture and safety model](docs/ARCHITECTURE.md)
* [Interface design](docs/DESIGN.md)
* [Connectors](docs/CONNECTORS.md)
* [Credits](CREDITS.md)
* [Third-party notices](THIRD_PARTY_NOTICES.md)

## Licence

Copyright 2026 Taqi (KRNELL).

ATLAS is free software: you can redistribute it and change it under the terms of the [GNU General Public License, version 3](LICENSE). It comes with no warranty.

**If you share ATLAS or build on it, you must keep the credit.** Using it needs no permission and no credit. When you pass it on, changed or not, keep this line in your program's legal or About screen and in its documentation:

> Based on ATLAS by Taqi (KRNELL), https://github.com/taqi-ai/ATLAS

A changed version must be marked as changed and use its own name and logo. The exact terms are in [NOTICE.md](NOTICE.md), added under section 7 of the licence. Libraries used by ATLAS keep their own licences.
