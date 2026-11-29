# SPDX-License-Identifier: GPL-3.0-only
# Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
# Clicks through the real application on generated files and checks the results.
#   . .\env.ps1; .\scripts\ui-test.ps1 [-App <path to ATLAS.exe>] [-Watch]
# -Watch also waits for automatic tidying, which takes about four minutes.
# A window opens while it runs. Do not click in it.
param(
    [string]$App,
    [switch]$Watch,
    [switch]$KeepShots
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $App) { $App = Join-Path $env:CARGO_TARGET_DIR 'release\ATLAS.exe' }
$cli = Join-Path $env:CARGO_TARGET_DIR 'release\atlas-cli.exe'
foreach ($p in $App, $cli) { if (-not (Test-Path -LiteralPath $p)) { throw "Build first: $p is missing" } }
if (Get-Process ATLAS -ErrorAction SilentlyContinue) { throw 'Close ATLAS first' }

$ui = Join-Path $root '.cache\ui-test'
if (Test-Path -LiteralPath $ui) { Remove-Item -Recurse -Force -LiteralPath $ui }
$data = Join-Path $ui 'data'
$shots = Join-Path $ui 'shots'
New-Item -ItemType Directory -Force $data, $shots | Out-Null
python (Join-Path $PSScriptRoot 'make-fixtures.py') (Join-Path $ui 'fx') | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Could not create fixtures' }

$utf8 = New-Object Text.UTF8Encoding $false
function Save-Text($path, $text) { [IO.File]::WriteAllText($path, $text, $utf8) }
$lib = Join-Path $ui 'fx\library'
$messy = Join-Path $ui 'fx\messy\Downloads'
$watched = Join-Path $ui 'fx\watched'
New-Item -ItemType Directory $watched | Out-Null
foreach ($n in 'one.pdf', 'two.zip') {
    Save-Text (Join-Path $watched $n) $n
    [IO.File]::SetLastWriteTime((Join-Path $watched $n), [datetime]'2025-06-01')
}
$settings = @{ unlocked = @($ui); theme = 'light'; duplicateMinBytes = 1 }
if ($Watch) {
    $settings.watched = @(@{ folder = $watched; template = 'downloads'; destination = "$watched\Organised"; automatic = $true })
}
Save-Text (Join-Path $data 'settings.json') (ConvertTo-Json $settings -Depth 5)

function ConvertTo-Js($value) { ConvertTo-Json $value -Compress -Depth 8 }
$events = Get-Content -Raw -Encoding UTF8 (Join-Path $ui 'fx\events.json') | ConvertFrom-Json
$eventList = @(foreach ($e in $events) {
    [ordered]@{
        name = $e.name; category = $e.category; dateFrom = $e.dateFrom; dateTo = $e.dateTo
        keywords = @(); knownFolders = @()
        subEvents = @(foreach ($s in $e.subEvents) { [ordered]@{ name = $s.name; date = [string]$s.date; keywords = @() } })
    }
})
$call = 'window.__TAURI_INTERNALS__.invoke'
$idle = "document.querySelectorAll('.dock .task').length === 0"
$yes = "[...document.querySelectorAll('dialog[open] button')].at(-1).click()"
function Wait-Text($text) { @{ until = "$idle && document.body.innerText.includes($(ConvertTo-Js $text))"; timeout = 90000 } }
function Wait-Dialog { @{ until = "!!document.querySelector('dialog[open]')" } }
function Wait-For($js) { @{ until = $js; timeout = 90000 } }
$check = { param($js, $message) @{ eval = "(() => { if (!($js)) throw new Error($(ConvertTo-Js $message)); return 'ok: ' + $(ConvertTo-Js $message); })()" } }

$steps = @(
    (Wait-For "!!document.querySelector('nav button') && document.querySelectorAll('article').length > 0"),
    @{ eval = "$call('events_save', {list: $(ConvertTo-Json $eventList -Compress -Depth 8)}).then(() => $call('library_index', {taskId: 900001, folder: $(ConvertTo-Js $lib)})).then(() => $call('scan', {taskId: 900002, root: $(ConvertTo-Js (Join-Path $ui 'fx'))})).then((r) => 'scanned ' + r.files + ' files')" },
    @{ eval = 'location.reload()' }, @{ wait = 1500 },
    (Wait-For "document.body.innerText.includes('Folder scanned')"), @{ shot = '01-overview' },

    @{ click = 'Explore Storage' }, (Wait-For "!!document.querySelector('.legend li')"), @{ wait = 700 }, @{ shot = '02-map' },
    @{ eval = "(() => { const c = document.querySelector('canvas'); const r = c.getBoundingClientRect(); const o = {clientX: r.left + r.width * 0.2, clientY: r.top + r.height * 0.35, bubbles: true}; c.dispatchEvent(new MouseEvent('click', o)); })()" },
    (Wait-For "!!document.querySelector('.inspect h2')"),
    @{ click = 'Rings' }, @{ wait = 700 }, @{ shot = '03-rings' },
    @{ click = 'List' }, (Wait-For "document.querySelectorAll('.item').length > 0"),
    @{ click = 'Grid' }, (Wait-For "document.querySelectorAll('.tile').length > 0"), @{ shot = '04-grid' },

    @{ click = 'Libraries' }, (Wait-For "document.querySelectorAll('.shot img').length > 8"), @{ wait = 900 }, @{ shot = '05-timeline' },
    (& $check "document.querySelectorAll('.badge.unsure').length > 0" 'pictures without a capture date are marked'),
    @{ eval = "document.querySelector('.shot').click()" }, (Wait-For "!!document.querySelector('dialog[open] .viewer')"), @{ click = 'Close' },
    @{ click = 'Similar' }, @{ click = 'Compare pictures' }, (Wait-For "$idle && (document.querySelectorAll('.versions').length > 0 || document.body.innerText.includes('No similar'))"),

    # Review, undecided, editing, refiling and name conflicts.
    @{ click = 'Organise events' }, (Wait-For "document.querySelectorAll('fieldset').length === 2"),
    @{ type = @('Folder path', $lib) }, @{ click = 'Add path' }, @{ click = 'Preview the grouping' },
    (Wait-Text 'Preview: Organise events'), @{ shot = '06-ready' },
    @{ click = 'Needs review' }, @{ wait = 500 }, @{ shot = '07-review' },
    (& $check "document.body.innerText.includes('scan_old.jpg') && document.body.innerText.includes('Saira portrait.jpg')" 'doubtful files wait for review'),
    (& $check "[...document.querySelectorAll('.change input[type=checkbox]')].every((b) => !b.checked)" 'nothing doubtful is ticked'),
    @{ click = 'Undecided' }, @{ wait = 500 }, @{ shot = '08-undecided' },
    (& $check "document.body.innerText.includes('wedding.jpg')" 'a bare occasion name is undecided'),
    @{ click = 'Name conflicts' }, @{ click = 'Keep both with numbered names' },
    (Wait-For "![...document.querySelectorAll('[role=tab]')].some((t) => t.textContent.includes('Name conflicts')) && [...document.querySelectorAll('[role=tab]')].some((t) => /^Ready\s*17/.test(t.textContent.trim()))"), @{ shot = '09-keep-both' },
    @{ click = 'Needs review' }, @{ wait = 400 },
    @{ click = 'Edit' }, @{ type = @('New full path', "$lib\Events\Chosen\by hand.jpg") }, @{ click = 'Use this path' },
    # The edited file leaves review and is ticked.
    (Wait-For "[...document.querySelectorAll('[role=tab]')].some((t) => /^Ready\s*18/.test(t.textContent.trim())) && [...document.querySelectorAll('[role=tab]')].some((t) => /^Needs review\s*1/.test(t.textContent.trim()))"),
    @{ click = 'Discard preview' },
    (Wait-For "document.querySelectorAll('fieldset').length === 2"), @{ type = @('Folder path', $lib) }, @{ click = 'Add path' }, @{ click = 'Preview the grouping' },
    (Wait-Text 'Preview: Organise events'),
    @{ type = @('Event', 'Refiled Event') }, @{ click = 'Change' }, (Wait-For "document.body.innerText.includes('Refiled Event')"), @{ shot = '10-refiled' },
    @{ click = 'Discard preview' },

    # Move for real, browse the collections, undo.
    (Wait-For "document.querySelectorAll('fieldset').length === 2"), @{ type = @('Folder path', $lib) }, @{ click = 'Add path' }, @{ click = 'Preview the grouping' },
    (Wait-Text 'Preview: Organise events'),
    @{ click = 'Before and after' }, @{ shot = '11-structure' },
    @{ click = 'Move ' }, (Wait-Dialog), @{ eval = $yes }, (Wait-Text 'View in Activity'),
    @{ click = 'Events' }, (Wait-For "document.querySelectorAll('.collection').length === 2"), @{ wait = 900 }, @{ shot = '12-collections' },
    @{ eval = "document.querySelector('.collection').click()" }, (Wait-For "document.querySelectorAll('.shot').length > 3"),
    @{ click = 'Activity' }, @{ click = 'Undo' }, (Wait-Dialog), @{ eval = $yes }, (Wait-Text 'put back'),

    @{ click = 'Organise' }, @{ click = 'Guided' }, @{ type = @('Folder path', $messy) }, @{ click = 'Add path' }, @{ click = 'Preview changes' },
    (Wait-Text 'Preview: Tidy Downloads'), @{ shot = '13-tidy' },
    @{ click = 'Move ' }, (Wait-Dialog), @{ eval = $yes }, (Wait-Text 'View in Activity'),
    @{ click = 'Activity' }, @{ click = 'Undo' }, (Wait-Dialog), @{ eval = $yes }, (Wait-Text 'Restored 7 items'),

    @{ click = 'Clean Up' }, @{ click = 'Duplicates' }, @{ click = 'Find identical files' }, (Wait-Text 'in extra copies'),
    @{ click = 'Tick all but the kept copy' }, @{ shot = '14-duplicates' },
    @{ click = 'Move to Recycle Bin' }, (Wait-Dialog), @{ eval = $yes }, (Wait-Text 'Removed 1 item'),
    @{ click = 'Activity' }, @{ click = 'Undo' }, (Wait-Dialog), @{ eval = $yes }, (Wait-Text 'Restored 1 item'),
    @{ click = 'Clean Up' }, @{ click = 'Odd files' }, @{ click = 'Unexpected file types' }, @{ click = 'Show' }, (Wait-Text 'it is a program'),
    @{ click = 'Empty folders' }, @{ click = 'Show' }, (Wait-For "$idle && document.querySelectorAll('.line').length > 0"),
    @{ click = 'Large and old' }, @{ click = 'Show' }, (Wait-For "$idle && document.querySelectorAll('.line').length > 0"),
    # Looking only: nothing on the real PC is ticked or removed.
    @{ click = 'Cleanup' }, @{ click = 'Look now' }, (Wait-Text 'Safe to clean'),

    @{ eval = "$call('bootstrap').then((b) => $call('save_settings', {settings: {...b.settings, theme: 'dark', ai: {...b.settings.ai, enabled: true}}})).then(() => 'dark theme saved')" },
    @{ eval = 'location.reload()' }, @{ wait = 1500 }, (Wait-For "!!document.querySelector('nav button')"),
    @{ click = 'Settings' }, (Wait-Text 'Model runtime'), @{ shot = '15-settings-dark' },
    @{ click = 'Explore Storage' }, @{ click = 'Map' }, (Wait-For "!!document.querySelector('.legend li')"),
    @{ size = @(900, 620) }, @{ wait = 600 }, @{ shot = '16-narrow-dark' }, @{ fit = $true }
)
if ($Watch) {
    $steps += @(
        @{ until = "document.body.innerText.includes('Tidied 2 files')"; timeout = 300000 },
        @{ shot = '17-watch-toast' },
        @{ click = 'Activity' }, @{ wait = 800 }, @{ click = 'Undo' }, (Wait-Dialog), @{ eval = $yes }, (Wait-Text 'Restored 2 items')
    )
}

$failed = $false
$env:ATLAS_DATA = $data
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333'
$stepsFile = Join-Path $ui 'steps.json'
Save-Text $stepsFile (ConvertTo-Json $steps -Depth 8)
$process = Start-Process -FilePath $App -PassThru
try {
    node (Join-Path $PSScriptRoot 'ui-drive.mjs') $stepsFile $shots
    if ($LASTEXITCODE -ne 0) { $failed = $true }
}
finally {
    if (-not $process.HasExited) { Stop-Process -Id $process.Id -Confirm:$false }
    Remove-Item Env:ATLAS_DATA, Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue
}
if ($Watch -and -not $failed) {
    $left = @(Get-ChildItem -LiteralPath $watched -File).Count
    if ($left -ne 2 -or (Test-Path "$watched\Organised")) { Write-Host "FAIL: undo left the watched folder changed ($left files)"; $failed = $true }
    else { Write-Host 'ok: automatically tidied files were put back' }
}
if ($failed) { Write-Host "UI test FAILED. Screenshots: $shots"; exit 1 }
if ($KeepShots) { Write-Host "Screenshots: $shots" }
else {
    # The browser processes may take a moment to let go of their files.
    for ($i = 0; $i -lt 20; $i++) {
        try { Remove-Item -Recurse -Force -LiteralPath $ui; break } catch { Start-Sleep -Milliseconds 500 }
    }
}
Write-Host 'UI test passed'
