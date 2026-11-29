# SPDX-License-Identifier: GPL-3.0-only
# Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
# Resizes the real window and checks that the interface fills it and that
# nothing is cut off at any size. Nothing is emulated.
#   . .\env.ps1; .\scripts\layout-check.ps1 [-App <path to ATLAS.exe>] [-KeepShots]
param([string]$App, [switch]$KeepShots)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $App) { $App = Join-Path $env:CARGO_TARGET_DIR 'release\ATLAS.exe' }
if (-not (Test-Path -LiteralPath $App)) { throw "Build first: $App is missing" }
if (Get-Process ATLAS -ErrorAction SilentlyContinue) { throw 'Close ATLAS first' }

Add-Type -Namespace Win -Name Api -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool ShowWindow(System.IntPtr h, int cmd);
[DllImport("user32.dll")] public static extern bool MoveWindow(System.IntPtr h, int x, int y, int w, int hgt, bool repaint);
'@

$work = Join-Path $root '.cache\layout'
if (Test-Path -LiteralPath $work) { Remove-Item -Recurse -Force -LiteralPath $work }
$data = Join-Path $work 'data'; $shots = Join-Path $work 'shots'
New-Item -ItemType Directory -Force $data, $shots | Out-Null
python (Join-Path $PSScriptRoot 'make-fixtures.py') (Join-Path $work 'fx') | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Could not create fixtures' }
$utf8 = New-Object Text.UTF8Encoding $false
function Save-Text($path, $text) { [IO.File]::WriteAllText($path, $text, $utf8) }
Save-Text (Join-Path $data 'settings.json') (ConvertTo-Json @{ unlocked = @($work); theme = 'dark' })

$call = 'window.__TAURI_INTERNALS__.invoke'
$fx = ConvertTo-Json (Join-Path $work 'fx') -Compress
$lib = ConvertTo-Json (Join-Path $work 'fx\library') -Compress
function Invoke-Steps($steps) {
    $file = Join-Path $work 'steps.json'
    Save-Text $file (ConvertTo-Json @($steps) -Depth 6)
    node (Join-Path $PSScriptRoot 'ui-drive.mjs') $file $shots
    if ($LASTEXITCODE -ne 0) { $script:failed = $true }
}

# Run in the page: the layout must fill the window, nothing may stick out
# sideways, and no region that cannot scroll may hide part of its content.
$measure = @'
(() => {
  const W = innerWidth, H = innerHeight, bad = [];
  const shell = document.querySelector('.shell').getBoundingClientRect();
  // The layout stops shrinking at 560 by 380; smaller windows scroll to it.
  const wantW = Math.max(W, 560), wantH = Math.max(H, 380);
  const page = document.documentElement;
  const slack = (inner, outer) => Math.abs(inner - outer) > 18;
  if (slack(shell.width, wantW) || slack(shell.height, wantH)) bad.push(`fills ${Math.round(shell.width)}x${Math.round(shell.height)}, expected ${wantW}x${wantH}`);
  if (W < 560 && page.scrollWidth < 560) bad.push('cannot scroll sideways to the rest');
  if (H < 380 && page.scrollHeight < 380) bad.push('cannot scroll down to the rest');
  const scrolls = (e, axis) => {
    for (; e && e !== document.body; e = e.parentElement) { const o = getComputedStyle(e)['overflow' + axis]; if (o === 'auto' || o === 'scroll') return true; }
    return axis === 'X' ? W < 560 : H < 380;
  };
  for (const e of document.querySelectorAll('main button, main input, main select, main h1, main h2, canvas')) {
    const r = e.getBoundingClientRect();
    if (!r.width || !r.height || e.closest('[role=list]') || e.closest('.tabs')) continue;
    const name = (e.getAttribute('aria-label') || e.textContent || e.tagName).trim().slice(0, 30);
    if (r.right > W + 1 && !scrolls(e, 'X')) bad.push(`"${name}" runs off the right`);
    if (r.bottom > H + 1 && !scrolls(e, 'Y')) bad.push(`"${name}" is below the window`);
  }
  for (const e of document.querySelectorAll('.explore .content, .explore .canvas')) {
    const r = e.getBoundingClientRect();
    if (r.height < 150) bad.push(`the map area is only ${Math.round(r.height)} pixels tall`);
  }
  if (bad.length) throw new Error(`${location.hash} ${W}x${H}: ${[...new Set(bad)].join('; ')}`);
  return `ok ${W}x${H}`;
})()
'@

$pages = @(
    @{ name = 'overview'; steps = @(@{ click = 'Overview' }) },
    @{ name = 'explore'; steps = @(@{ click = 'Explore Storage' }, @{ click = 'Map' }, @{ until = "!!document.querySelector('canvas')" }) },
    @{ name = 'organise'; steps = @(@{ click = 'Organise' }) },
    @{ name = 'cleanup'; steps = @(@{ click = 'Clean Up' }, @{ click = 'Duplicates' }) },
    @{ name = 'libraries'; steps = @(@{ click = 'Libraries' }, @{ click = 'Timeline' }, @{ until = "document.querySelectorAll('.shot').length > 3" }) },
    @{ name = 'activity'; steps = @(@{ click = 'Activity' }) },
    @{ name = 'settings'; steps = @(@{ click = 'Settings' }) }
)

$script:failed = $false
$env:ATLAS_DATA = $data
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--remote-debugging-port=9333'
$process = Start-Process -FilePath $App -PassThru
try {
    Invoke-Steps @(
        @{ until = "!!document.querySelector('nav button')" },
        @{ eval = "$call('library_index', {taskId: 1, folder: $lib}).then(() => $call('scan', {taskId: 2, root: $fx})).then(() => 'ready')" },
        @{ eval = 'location.reload()' }, @{ wait = 1500 }, @{ until = "document.body.innerText.includes('Folder scanned')" }
    )
    $process.Refresh()
    $window = $process.MainWindowHandle
    if ($window -eq [IntPtr]::Zero) { throw 'The window was not found' }
    # 3 maximises, 9 restores. Windows scales these sizes with the display.
    # 'smallest' is the window's minimum; 'forced-tiny' is below it, which only
    # a script or an unusual display setup can reach.
    $sizes = @(
        @{ name = 'maximised'; show = 3 },
        @{ name = 'restored'; show = 9 },
        @{ name = 'smallest'; show = 9; w = 656; h = 459 },
        @{ name = 'forced-tiny'; show = 9; w = 400; h = 300 },
        @{ name = 'small-laptop'; show = 9; w = 910; h = 510 },
        @{ name = 'tall-narrow'; show = 9; w = 1100; h = 1100 },
        @{ name = 'wide-short'; show = 9; w = 1900; h = 700 },
        @{ name = 'maximised-again'; show = 3 }
    )
    foreach ($size in $sizes) {
        Write-Host "== $($size.name)"
        [Win.Api]::ShowWindow($window, $size.show) | Out-Null
        if ($size.w) { [Win.Api]::MoveWindow($window, 20, 20, $size.w, $size.h, $true) | Out-Null }
        Start-Sleep -Milliseconds 700
        foreach ($page in $pages) {
            Invoke-Steps (@($page.steps) + @(@{ wait = 500 }, @{ eval = $measure }, @{ shot = "$($size.name)-$($page.name)" }))
        }
    }
    # Far more pictures than one view may show. Loading must settle, not loop.
    Write-Host '== many pictures'
    [Win.Api]::ShowWindow($window, 3) | Out-Null
    $many = Join-Path $work 'many'
    New-Item -ItemType Directory $many | Out-Null
    $sample = Join-Path $work 'fx\library\Downloads\DSC_0103.jpg'
    # More files than one view may show, in boxes still large enough for pictures.
    1..330 | ForEach-Object { [IO.File]::Copy($sample, (Join-Path $many "p$_.jpg")) }
    $manyJs = ConvertTo-Json $many -Compress
    $asked = "performance.getEntriesByType('resource').filter((r) => r.name.includes('thumb.localhost') && r.name.includes('many')).length"
    Invoke-Steps @(
        @{ eval = "$call('scan', {taskId: 3, root: $manyJs}).then(() => 'ready')" },
        @{ eval = 'location.reload()' }, @{ wait = 1500 }, @{ until = "!!document.querySelector('nav button')" }
    )
    # This part needs a large map. Maximising does not always take effect, so
    # the size is set directly.
    [Win.Api]::ShowWindow($window, 9) | Out-Null
    Start-Sleep -Milliseconds 700
    [Win.Api]::MoveWindow($window, 0, 0, 1700, 1000, $true) | Out-Null
    Start-Sleep -Milliseconds 700
    Invoke-Steps @(
        @{ until = 'innerWidth >= 1400' },
        @{ eval = "performance.setResourceTimingBufferSize(20000); performance.clearResourceTimings()" },
        # The newest scan is selected after a restart.
        @{ click = 'Explore Storage' }, @{ click = 'Map' }, @{ until = "document.querySelector('select[aria-label=""Scanned location""]')?.value === $manyJs && !!document.querySelector('canvas')" },
        # Wait until no new picture has arrived for eight seconds. A loop that
        # keeps reloading never settles and times out.
        @{ until = "(() => { const n = $asked; if (n !== window.__last) { window.__last = n; window.__since = Date.now(); } return n > 0 && Date.now() - window.__since > 8000; })()"; timeout = 90000 },
        @{ eval = "(() => { const n = $asked; if (n > 300) throw new Error('more than one view allows: ' + n); if (n < 100) throw new Error('only ' + n + ' pictures for 330 files'); return 'settled at ' + n; })()" },
        @{ shot = 'many-pictures' }
    )

    Write-Host '== thumbnails switch'
    [Win.Api]::ShowWindow($window, 3) | Out-Null
    $switch = "document.querySelector('input[role=switch]')"
    Invoke-Steps @(
        @{ click = 'Explore Storage' }, @{ click = 'Map' }, @{ until = "!!document.querySelector('canvas')" }, @{ wait = 1500 },
        @{ shot = 'thumbnails-on-map' },
        @{ eval = "(() => { if (!$switch.checked) throw new Error('should start on'); $switch.click(); })()" },
        @{ until = "$call('bootstrap').then((b) => b.settings.showThumbnails === false)" }, @{ wait = 700 }, @{ shot = 'thumbnails-off-map' },
        @{ click = 'Grid' }, @{ until = "document.querySelectorAll('.tile .flat').length > 0 && document.querySelectorAll('.tile img').length === 0" }, @{ shot = 'thumbnails-off-grid' },
        @{ eval = "$switch.click()" }, @{ until = "document.querySelectorAll('.tile img').length > 0" }, @{ wait = 900 }, @{ shot = 'thumbnails-on-grid' },
        @{ click = 'List' }, @{ until = "document.querySelectorAll('.item').length > 0" }, @{ shot = 'thumbnails-on-list' },
        @{ click = 'Map' }
    )
}
finally {
    if (-not $process.HasExited) { Stop-Process -Id $process.Id -Confirm:$false }
    Remove-Item Env:ATLAS_DATA, Env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS -ErrorAction SilentlyContinue
}
if (-not $KeepShots -and -not $script:failed) {
    for ($i = 0; $i -lt 20; $i++) {
        try { Remove-Item -Recurse -Force -LiteralPath $work; break } catch { Start-Sleep -Milliseconds 500 }
    }
}
if ($script:failed) { Write-Host "Layout check FAILED. Screenshots: $shots"; exit 1 }
if ($KeepShots) { Write-Host "Screenshots: $shots" }
Write-Host 'Layout check passed'
