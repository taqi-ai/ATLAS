# SPDX-License-Identifier: GPL-3.0-only
# Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
# End-to-end check of the two-wedding scenario, organise, undo and duplicates
# against synthetic files only.
#   . .\env.ps1; .\scripts\e2e.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$work = Join-Path $root '.cache\e2e'
$cli  = Join-Path $env:CARGO_TARGET_DIR 'release\atlas-cli.exe'
if (-not (Test-Path $cli)) { throw 'Build first: cargo build --release -p atlas-cli' }

# Only ever clear our own scratch folder.
if (Test-Path $work) { Remove-Item -Recurse -Force -LiteralPath $work }
New-Item -ItemType Directory -Force $work | Out-Null
$fx = Join-Path $work 'fixtures'
python (Join-Path $PSScriptRoot 'make-fixtures.py') $fx
if ($LASTEXITCODE -ne 0) { throw 'Could not create fixtures' }

# The fixtures live inside a code project, so they must be unlocked explicitly.
$env:ATLAS_DATA = Join-Path $work 'data'
New-Item -ItemType Directory -Force $env:ATLAS_DATA | Out-Null
$utf8 = New-Object System.Text.UTF8Encoding $false
function Save-Text($path, $text) { [IO.File]::WriteAllText($path, $text, $utf8) }
Save-Text (Join-Path $env:ATLAS_DATA 'settings.json') (@{ unlocked = @($work) } | ConvertTo-Json)

function Get-Fingerprint($dir) {
    Get-ChildItem -LiteralPath $dir -Recurse -File | ForEach-Object {
        '{0}|{1}|{2}' -f $_.FullName.Substring($dir.Length), (Get-FileHash -LiteralPath $_.FullName).Hash, $_.LastWriteTimeUtc.Ticks
    } | Sort-Object
}

$failures = 0
function Assert($condition, $message) {
    if ($condition) { Write-Host "  ok    $message" } else { Write-Host "  FAIL  $message"; $script:failures++ }
}

$lib = Join-Path $fx 'library'
$dest = Join-Path $work 'Events'
$before = Get-Fingerprint $lib

Write-Host 'Preview'
$json = & $cli events (Join-Path $fx 'events.json') $dest $lib | Out-String
$preview = $json | ConvertFrom-Json
Assert (-not (Test-Path $dest)) 'preview creates nothing'
Assert ((Compare-Object $before (Get-Fingerprint $lib)) -eq $null) 'preview changes nothing'

$expected = Get-Content -Raw -Encoding UTF8 (Join-Path $fx 'expected.json') | ConvertFrom-Json
$right = 0; $total = 0; $review = 0
foreach ($p in $expected.PSObject.Properties) {
    $source = Join-Path $lib ($p.Name -replace '/', '\')
    $item = $preview.plan.items | Where-Object { $_.source -eq $source } | Select-Object -First 1
    if ($null -eq $p.Value) {
        Assert (($null -eq $item) -or (-not $item.selected)) "left for review or alone: $($p.Name)"
        continue
    }
    $total++
    $want = Join-Path (Join-Path $dest ($p.Value -replace '/', '\')) (Split-Path $source -Leaf)
    if ($item -and $item.dest -eq $want -and $item.selected) { $right++ }
    elseif ($item -and -not $item.selected) { $review++; Write-Host "  review $($p.Name): $($item.reason)" }
    else {
        Write-Host "  FAIL  $($p.Name) -> $($item.dest) [selected=$($item.selected)] $($item.reason)"; $failures++
    }
}
Write-Host "  $right of $total proposed correctly, $review sent to review"
$crossed = $preview.plan.items | Where-Object {
    $_.selected -and (($_.source -like '*Saira*' -and $_.dest -like '*\Bilal Wedding\*') -or ($_.source -like '*Bilal*' -and $_.dest -like '*\Saira Wedding\*'))
}
Assert ($null -eq $crossed) 'the two weddings are never mixed'

Write-Host 'Apply'
$planFile = Join-Path $work 'plan.json'
Save-Text $planFile $json
$result = & $cli apply $planFile | Out-String | ConvertFrom-Json
Assert ($result.failed -eq 0) "moved $($result.moved) files with no failures"
Assert (Test-Path (Join-Path $dest 'Saira Wedding\Baraat')) 'Saira Baraat folder exists'
Assert (Test-Path (Join-Path $dest 'Bilal Wedding\Walima')) 'Bilal Walima folder exists'

Write-Host 'Undo'
$undo = & $cli undo $result.batch | Out-String | ConvertFrom-Json
Assert ($undo.failed -eq 0) "restored $($undo.moved) files"
Assert ((Compare-Object $before (Get-Fingerprint $lib)) -eq $null) 'content, names and modified times are as before'
Assert (-not (Test-Path $dest)) 'folders that were created are gone'

Write-Host 'Downloads tidy and undo'
$messy = Join-Path $fx 'messy\Downloads'
$before = Get-Fingerprint $messy
$sorted = Join-Path $work 'Sorted'
$json = & $cli organise downloads $messy $sorted | Out-String
Save-Text $planFile $json
$result = & $cli apply $planFile | Out-String | ConvertFrom-Json
Assert ($result.failed -eq 0 -and $result.moved -gt 5) "moved $($result.moved) files"
Assert (Test-Path (Join-Path $messy 'Tax 2024\form16.pdf')) 'an organised folder was left alone'
$undo = & $cli undo $result.batch | Out-String | ConvertFrom-Json
Assert ((Compare-Object $before (Get-Fingerprint $messy)) -eq $null) 'Downloads is as before'

Write-Host 'Duplicates'
$dup = & $cli duplicates $lib --min-mb 0 | Out-String | ConvertFrom-Json
Assert ($dup.totalGroups -eq 1) 'finds exactly the one true copy, not the resized picture'

Write-Host 'Manifest'
$manifest = Join-Path $work 'manifest.json'
& $cli manifest export $manifest | Out-Null
Assert ((Get-Content -Raw $manifest | ConvertFrom-Json).schemaVersion -eq 1) 'writes a versioned manifest'

if ($failures) { Write-Host "$failures check(s) failed"; exit 1 }
Write-Host 'All end-to-end checks passed'
