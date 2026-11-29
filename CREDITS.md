# Credits

ATLAS is a KRNELL project, developed by Taqi.

It stands on the work of many open-source projects. Thank you to the people who build and maintain them.

## Inside the app

| Project | What ATLAS uses it for | Licence |
|---|---|---|
| [Rust](https://www.rust-lang.org) | The engine and its standard library | MIT or Apache-2.0 |
| [Tauri](https://tauri.app), with [wry and tao](https://github.com/tauri-apps) | The app window, the bridge to the engine, dialogs and single instance | MIT or Apache-2.0 |
| [Svelte](https://svelte.dev) | The interface | MIT |
| [d3-hierarchy](https://github.com/d3/d3-hierarchy) | Storage map and ring layouts | ISC |
| [Lucide](https://lucide.dev) | Icons | ISC |
| [SQLite](https://sqlite.org), through [rusqlite](https://github.com/rusqlite/rusqlite) | The change journal and media index | Public domain; rusqlite is MIT |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows features: thumbnails, media properties, picture and video decoding | MIT or Apache-2.0 |
| [webview2-rs](https://github.com/wravery/webview2-rs) | Talking to WebView2 | MIT |
| [BLAKE3](https://github.com/BLAKE3-team/BLAKE3) | Verifying copies and finding identical files | CC0-1.0 or Apache-2.0 |
| [RustCrypto sha2](https://github.com/RustCrypto/hashes) | Verifying downloads | MIT or Apache-2.0 |
| [image](https://github.com/image-rs/image) | Reading pictures | MIT or Apache-2.0 |
| [kamadak-exif](https://github.com/kamadak/exif-rs) | Photo capture dates | BSD-2-Clause |
| [infer](https://github.com/bojand/infer) | Recognising file types from their contents | MIT |
| [trash](https://github.com/ArturKovacs/trash) | The Recycle Bin | MIT |
| [ureq](https://github.com/algesten/ureq) | The optional model download | MIT or Apache-2.0 |
| [zip](https://github.com/zip-rs/zip2) | Unpacking the optional model runtime | MIT |
| [serde](https://serde.rs), [chrono](https://github.com/chronotope/chrono), [anyhow](https://github.com/dtolnay/anyhow) | Data, dates and errors | MIT or Apache-2.0 |

Every library, with its full licence text, is listed in `THIRD_PARTY_NOTICES.md`.

## Used by Windows, not included

* [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2) draws the interface. It is Microsoft's software under Microsoft's terms. Windows 11 includes it.

## Optional downloads, only when you ask

| Project | By | Licence |
|---|---|---|
| [llama.cpp](https://github.com/ggml-org/llama.cpp), the model runtime | ggml-org and contributors | MIT |
| [Qwen2.5 and Qwen3](https://huggingface.co/Qwen) | The Qwen team | Apache-2.0 |
| [SmolVLM](https://huggingface.co/ggml-org/SmolVLM-500M-Instruct-GGUF) | Hugging Face; GGUF files by ggml-org | Apache-2.0 |

## Used to build ATLAS

| Project | What for | Licence |
|---|---|---|
| [Vite](https://vite.dev) and [Vitest](https://vitest.dev) | Building and testing the interface | MIT |
| [TypeScript](https://www.typescriptlang.org) | Interface code | Apache-2.0 |
| [NSIS](https://nsis.sourceforge.io/License), with [nsis-tauri-utils](https://github.com/tauri-apps/nsis-tauri-utils) | The Windows installer | NSIS: zlib/libpng, with separate terms for its compression modules; utilities: MIT or Apache-2.0 |
| [Python](https://www.python.org) and [Pillow](https://python-pillow.org) | Brand files, installer artwork and test files | PSF; MIT-CMU |
| [FFmpeg](https://ffmpeg.org) | Test videos | LGPL or GPL, not distributed with ATLAS |
