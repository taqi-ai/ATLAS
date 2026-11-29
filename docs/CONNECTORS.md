# Connecting other tools

ATLAS works on its own. Other tools may connect in two optional ways. Neither requires them to open its database, whose layout can change at any time.

## 1. Media manifest, schema version 1

A UTF-8 JSON file written from Settings, or with `atlas-cli manifest export <file.json>`.

```json
{
  "schema": "atlas.media-manifest",
  "schemaVersion": 1,
  "generator": "ATLAS 0.1.0",
  "generatedAt": "2026-11-29T10:00:00+00:00",
  "assets": [
    {
      "assetId": "atlas1-0f3a…",
      "mediaType": "photo",
      "path": "D:\\Events\\Sara Wedding\\Mehndi\\IMG_0001.jpg",
      "title": "IMG_0001",
      "creator": "",
      "source": "",
      "durationMs": 0,
      "capturedAt": "2023-10-12T19:30:00",
      "format": "jpg",
      "artworkPath": "",
      "tags": [],
      "collections": ["Sara Wedding/Mehndi"],
      "size": 3145728,
      "checksum": ""
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `assetId` | Derived from the file name, size and modified time. It survives a move and changes when the file is renamed or edited. |
| `mediaType` | `photo` or `video`. |
| `capturedAt` | Local wall-clock time at capture with no time zone. Empty when only the file's modified date is known. |
| `collections` | `Event` or `Event/Part`. |
| `creator`, `source`, `artworkPath`, `tags`, `checksum` | Reserved for producers such as a downloader. ATLAS writes them empty. `checksum` is `blake3:<hex>` when present. |

### Compatibility rules

* Readers must ignore fields they do not know.
* Readers must refuse a `schemaVersion` higher than they support.
* New optional fields do not raise the version. Changing or removing a field does.

### Import

Importing applies the first collection of each asset to a file **already in the library** that has no collection. It adds no files, changes no files and overwrites no collection. Matching is by path.

## 2. Command line

`atlas-cli.exe` ships beside the app. Run it with no arguments for the list. Output of `scan --json`, `organise`, `events`, `duplicates`, `apply`, `undo` and `recover` is JSON on standard output. Errors go to standard error with exit code 1.

`apply` runs a plan produced by `organise` or `events`. The same protection checks, journal and undo as the app apply, and only one process can change files at a time.

Set `ATLAS_DATA` to choose the data folder.
