# SPDX-License-Identifier: GPL-3.0-only
# Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
# Hard cases on a pretend drive: an ordinary folder laid out like a messy disk.
# Everything it creates is deleted at the end, pass or fail.
#   . .\env.ps1; .\scripts\stress.ps1 [-ManyFiles 60000] [-Keep]
param([int]$ManyFiles = 60000, [switch]$Keep)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
$cli  = Join-Path $env:CARGO_TARGET_DIR 'release\atlas-cli.exe'
if (-not (Test-Path $cli)) { throw 'Build first: cargo build --release -p atlas-cli' }
$work    = Join-Path $root '.cache\simdrive'
$drive   = Join-Path $work 'drive'
$outside = Join-Path $work 'outside'
$data    = Join-Path $work 'data'
$utf8    = New-Object System.Text.UTF8Encoding $false

$script:failures = 0
function Assert($condition, $message) {
    if ($condition) { Write-Host "  ok    $message" } else { Write-Host "  FAIL  $message"; $script:failures++ }
}
function Save-Text($path, $text) { [IO.File]::WriteAllText($path, $text, $utf8) }
function New-File($rel, $text) {
    $p = Join-Path $drive $rel
    [IO.Directory]::CreateDirectory((Split-Path $p)) | Out-Null
    Save-Text $p $text
}
function Invoke-Cli {
    $out = & $cli @args | Out-String
    if ($LASTEXITCODE -ne 0) { throw "CLI failed: $args" }
    $out
}
function Set-Old($dir) {
    $old = [datetime]'2025-06-01T12:00:00'
    foreach ($f in [IO.Directory]::EnumerateFiles($dir, '*', 'AllDirectories')) { [IO.File]::SetLastWriteTime($f, $old) }
}
function Get-Fingerprint($dir) {
    $sha = [Security.Cryptography.SHA256]::Create()
    $list = foreach ($f in [IO.Directory]::EnumerateFiles($dir, '*', 'AllDirectories')) {
        $s = [IO.File]::OpenRead($f)
        try { $h = [BitConverter]::ToString($sha.ComputeHash($s)) } finally { $s.Dispose() }
        '{0}|{1}|{2}' -f $f.Substring($dir.Length), $h, [IO.File]::GetLastWriteTimeUtc($f).Ticks
    }
    ($list | Sort-Object) -join "`n"
}
function Remove-Work {
    if (-not (Test-Path -LiteralPath $work)) { return }
    if ($work -notlike '*\.cache\simdrive') { throw "Refusing to delete $work" }
    $denied = Join-Path $drive 'Locked Down'
    if (Test-Path -LiteralPath $denied) { & icacls.exe $denied /remove:d $env:USERNAME /Q | Out-Null }
    # rd removes junctions themselves without following them, and the \\?\ form
    # handles very long names.
    cmd /c "rd /s /q `"\\?\$work`""
}

Remove-Work
New-Item -ItemType Directory -Force $drive, $outside, $data | Out-Null
$env:ATLAS_DATA = $data
Save-Text (Join-Path $data 'settings.json') (@{ unlocked = @($work); protected = @((Join-Path $drive 'Private')) } | ConvertTo-Json)

try {
    Write-Host "Building the pretend drive"
    Save-Text (Join-Path $outside 'sentinel.txt') 'must never change'
    New-File 'Program Files\Editor\editor.exe' 'MZ'
    New-File 'Program Files\Editor\a.dll' 'MZ'
    New-File 'PortableTool\tool.exe' 'MZ'
    New-File 'PortableTool\one.dll' 'MZ'
    New-File 'PortableTool\two.dll' 'MZ'
    New-File 'PortableTool\manual.pdf' '%PDF manual'
    New-File 'SteamLibrary\steamapps\common\Game\movie.mp4' 'game movie'
    New-File 'dev\webapp\package.json' '{}'
    New-File 'dev\webapp\assets\logo.png' 'png'
    New-File 'dev\webapp\node_modules\x\index.js' 'x'
    New-File 'OneDrive\report.docx' 'synced'
    New-File 'Private\diary.txt' 'secret'
    New-File 'Mess\notes.txt' 'plain notes'
    New-File 'Mess\Unsorted\invoice.pdf' '%PDF first'
    New-File 'Mess\New folder\invoice.pdf' '%PDF second, different'
    New-File 'Mess\New folder (2)\invoice.pdf' '%PDF third one'
    New-File 'Mess\open-right-now.pdf' '%PDF locked'
    New-File 'Mess\readonly.zip' 'PK'
    New-File 'Mess\Bilal Mehndi list\guests.pdf' '%PDF a folder someone named'
    New-File 'Mess\hidden.pdf' '%PDF hidden'
    [IO.File]::SetAttributes((Join-Path $drive 'Mess\hidden.pdf'), 'Hidden')
    $hindi = -join [char[]](0x0936,0x093E,0x0926,0x0940)
    $urdu  = -join [char[]](0x0634,0x0627,0x062F,0x06CC)
    New-File "Mess\$hindi $urdu.pdf" '%PDF unicode'
    New-File "Mess\party $([char]::ConvertFromUtf32(0x1F389)).pdf" '%PDF emoji'
    # A path far beyond 260 characters, and a name Explorer cannot create.
    $deep = "\\?\$drive\Mess\" + ((1..9 | ForEach-Object { "New folder ($_) " + ('-' * 25) }) -join '\')
    [IO.Directory]::CreateDirectory($deep) | Out-Null
    [IO.File]::WriteAllText("$deep\deep-file.pdf", '%PDF deep', $utf8)
    [IO.File]::WriteAllText("\\?\$drive\Mess\trailing-dot.pdf.", 'odd name', $utf8)
    New-File 'Big\original.bin' ('A' * 2000000)
    New-File 'Big\copy.bin' ('A' * 2000000)
    New-File 'Big\same-size.bin' (('A' * 1000000) + 'B' + ('A' * 999999))
    cmd /c mklink /H "$drive\Big\hardlink.bin" "$drive\Big\original.bin" | Out-Null
    fsutil file createnew "$drive\Big\sparse.img" 0 | Out-Null
    fsutil sparse setflag "$drive\Big\sparse.img" | Out-Null
    $s = [IO.File]::OpenWrite("$drive\Big\sparse.img"); $s.SetLength(5GB); $s.Dispose()
    New-File 'Big\compressible.log' ('log line ' * 200000)
    compact /c "$drive\Big\compressible.log" | Out-Null
    New-File 'Locked Down\cannot-see.txt' 'x'
    & icacls.exe (Join-Path $drive 'Locked Down') /deny "$($env:USERNAME):(RD)" /Q | Out-Null
    $many = Join-Path $drive 'Many'
    for ($d = 0; $d -lt [math]::Ceiling($ManyFiles / 500); $d++) {
        $dir = Join-Path $many "batch$d"
        [IO.Directory]::CreateDirectory($dir) | Out-Null
        for ($i = 0; $i -lt 500 -and ($d * 500 + $i) -lt $ManyFiles; $i++) { [IO.File]::WriteAllBytes("$dir\f$i.txt", [byte[]](65, 66, 67)) }
    }
    # Age the files before adding links: this walk would follow a junction.
    Set-Old "\\?\$drive\Mess"
    [IO.File]::SetAttributes((Join-Path $drive 'Mess\readonly.zip'), 'ReadOnly')
    cmd /c mklink /J "$drive\Mess\back-to-root" "$drive" | Out-Null
    cmd /c mklink /J "$drive\Mess\elsewhere" "$outside" | Out-Null

    Write-Host 'Scan'
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $scan = Invoke-Cli scan $drive --json | ConvertFrom-Json
    $sw.Stop()
    Write-Host ("        {0} files in {1} ms" -f $scan.files, $sw.ElapsedMilliseconds)
    $cov = $scan.meta.coverage
    Assert ($scan.files -ge $ManyFiles + 25) 'every file is counted, and loops end'
    Assert ($cov.linksNotFollowed -eq 2) 'both junctions are reported and not followed'
    Assert ($cov.denied -eq 1) 'the denied folder is reported, so coverage is not claimed complete'
    Assert ($cov.hardLinkDuplicates -ge 1) 'the hard link is counted once'
    Assert ($scan.bytesOnDisk -lt 1GB) 'a 5 GB sparse file is not counted as 5 GB on disk'

    Write-Host 'Organise a messy folder'
    $mess = Join-Path $drive 'Mess'
    $sorted = Join-Path $drive 'Sorted'
    $before = Get-Fingerprint $outside
    $lock = [IO.File]::Open((Join-Path $mess 'open-right-now.pdf'), 'Open', 'Read', 'None')
    try {
        $json = Invoke-Cli organise downloads $mess $sorted --keep-both
        $plan = $json | ConvertFrom-Json
        $dests = $plan.items | Where-Object selected | ForEach-Object dest
        Assert (($dests | Sort-Object -Unique).Count -eq $dests.Count) 'no two files share a destination'
        Assert (@($plan.items | Where-Object { $_.dest -like '*invoice (*).pdf' }).Count -eq 2) 'same names are numbered, not overwritten'
        Assert (-not ($plan.items | Where-Object { $_.source -like '*hidden.pdf' })) 'hidden files stay'
        Assert (-not ($plan.items | Where-Object { $_.source -like '*guests.pdf' })) 'a folder someone named is left as it is'
        Assert (-not ($plan.items | Where-Object { $_.source -like '*back-to-root*' -or $_.source -like '*elsewhere*' })) 'junction targets are not planned'
        $planFile = Join-Path $work 'plan.json'
        Save-Text $planFile $json
        $result = Invoke-Cli apply $planFile | ConvertFrom-Json
        Assert ($result.moved -ge 8) "moved $($result.moved) files"
        Assert ($result.failed -eq 1 -and $result.problems[0].reason -like '*using*') 'the file in use is reported and left'
    } finally { $lock.Dispose() }
    Assert (Test-Path -LiteralPath (Join-Path $sorted "Documents\PDFs\$hindi $urdu.pdf")) 'Hindi and Urdu names survive'
    Assert ([IO.File]::Exists("\\?\$sorted\Documents\PDFs\deep-file.pdf")) 'a file from a very long path was moved'
    $undo = Invoke-Cli undo $result.batch | ConvertFrom-Json
    Assert ($undo.failed -eq 0) "undid $($undo.moved) moves"
    Assert ([IO.File]::Exists("$deep\deep-file.pdf")) 'the deep file is back in place'
    Assert (-not (Test-Path -LiteralPath $sorted)) 'created folders are removed'
    Assert ((Get-Fingerprint $outside) -eq $before) 'nothing outside the drive changed'

    Write-Host 'Protection'
    foreach ($case in @('Program Files', 'PortableTool', 'SteamLibrary', 'dev', 'OneDrive', 'Private')) {
        $p = Invoke-Cli organise downloads (Join-Path $drive $case) $sorted | ConvertFrom-Json
        Assert (@($p.items | Where-Object selected).Count -eq 0) "nothing is proposed out of $case"
    }

    Write-Host 'Duplicates and the Recycle Bin'
    $big = Join-Path $drive 'Big'
    $dup = Invoke-Cli duplicates $big --min-mb 1 | ConvertFrom-Json
    Assert ($dup.totalGroups -eq 1 -and $dup.groups[0].copies.Count -eq 2) 'one real pair; hard link and near-copy excluded'
    $removals = Join-Path $work 'removals.json'
    Save-Text $removals (ConvertTo-Json -Depth 4 @(@{ keep = "$big\original.bin"; remove = @("$big\copy.bin", "$big\same-size.bin", "$big\hardlink.bin") }))
    $r = Invoke-Cli dedupe $removals | ConvertFrom-Json
    Assert ($r.moved -eq 1 -and $r.skipped -eq 2) 'only the identical separate copy is recycled'
    $u = Invoke-Cli undo $r.batch | ConvertFrom-Json
    Assert ($u.failed -eq 0 -and (Test-Path -LiteralPath "$big\copy.bin")) 'it comes back from the Recycle Bin'

    Write-Host 'Crash in the middle of a large move'
    $crash = Join-Path $drive 'Crash\Downloads'
    [IO.Directory]::CreateDirectory($crash) | Out-Null
    1..4000 | ForEach-Object { [IO.File]::WriteAllText("$crash\doc$_.pdf", "%PDF $_", $utf8) }
    Set-Old $crash
    $before = Get-Fingerprint $crash
    $target = Join-Path $drive 'Crash\Sorted'
    $planFile = Join-Path $work 'crash-plan.json'
    Save-Text $planFile (Invoke-Cli organise downloads $crash $target)
    $proc = Start-Process -FilePath $cli -ArgumentList 'apply', "`"$planFile`"" -PassThru -WindowStyle Hidden -RedirectStandardOutput (Join-Path $work 'apply.out')
    $pdfs = Join-Path $target 'Documents\PDFs'
    $deadline = (Get-Date).AddSeconds(60)
    while ((Get-Date) -lt $deadline -and -not $proc.HasExited) {
        if ((Test-Path $pdfs) -and @([IO.Directory]::EnumerateFiles($pdfs)).Count -ge 200) { break }
    }
    $killed = -not $proc.HasExited
    if ($killed) { $proc.Kill(); $proc.WaitForExit() }
    $movedNow = @([IO.Directory]::EnumerateFiles($pdfs)).Count
    Assert ($killed -and $movedNow -lt 4000) "killed the process after $movedNow of 4000 files"
    $rec = Invoke-Cli recover | ConvertFrom-Json
    Assert ($rec.batches -eq 1) 'recovery finds the interrupted batch'
    $history = Invoke-Cli history
    Assert ($history -match 'interrupted') 'history shows it as interrupted'
    $batch = [int](($history -split "`n" | Where-Object { $_ -match 'interrupted' } | Select-Object -First 1).Trim() -split '\s+')[0]
    $u = Invoke-Cli undo $batch | ConvertFrom-Json
    Assert ($u.failed -eq 0) "undid $($u.moved) completed moves"
    Assert ((Get-Fingerprint $crash) -eq $before) 'all 4000 files are exactly as before'

    Write-Host 'Two weddings spread over three pretend drives'
    $fx = Join-Path $work 'fixtures'
    python (Join-Path $PSScriptRoot 'make-fixtures.py') $fx | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'Could not create fixtures' }
    $c = Join-Path $drive 'pretend-C'; $e = Join-Path $drive 'pretend-E'; $f = Join-Path $drive 'pretend-F'
    New-Item -ItemType Directory $c, $e, $f | Out-Null
    $lib = Join-Path $fx 'library'
    Move-Item -LiteralPath "$lib\Downloads" $c
    Move-Item -LiteralPath "$lib\Phone Backup" $e
    Get-ChildItem -LiteralPath $lib | Move-Item -Destination $f
    $events = Join-Path $drive 'Events'
    $json = Invoke-Cli events (Join-Path $fx 'events.json') $events $c $e $f
    $preview = $json | ConvertFrom-Json
    $sel = @($preview.plan.items | Where-Object selected)
    Assert ($sel.Count -ge 15) "proposes $($sel.Count) files across the three sources"
    Assert (-not ($sel | Where-Object { ($_.source -like '*Saira*' -and $_.dest -like '*Bilal Wedding*') -or ($_.source -like '*Bilal*' -and $_.dest -like '*Saira Wedding*') })) 'weddings stay separate'
}
finally {
    if (-not $Keep) {
        Remove-Work
        Assert (-not (Test-Path -LiteralPath $work)) 'the pretend drive has been deleted'
    }
}
if ($script:failures) { Write-Host "$script:failures check(s) failed"; exit 1 }
Write-Host 'All stress checks passed'
