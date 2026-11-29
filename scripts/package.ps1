# SPDX-License-Identifier: GPL-3.0-only
# Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
# Build the Windows installer and the portable zip into releases\v<version>.
#   . .\env.ps1; .\scripts\package.ps1
# The first run downloads NSIS, the installer builder, into target\.tauri.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
if (-not $env:CARGO_TARGET_DIR) { throw 'Run . .\env.ps1 first' }

function Invoke-Step($name, [scriptblock]$step) {
    Write-Host "== $name"
    # Native tools write progress to stderr, which is not a failure.
    $ErrorActionPreference = 'Continue'
    & $step
    if ($LASTEXITCODE -ne 0) { throw "$name failed" }
}

# Keep this PC's folder names, including the Windows user name, out of the
# programs. This variable replaces the flags in .cargo\config.toml, so the
# static C runtime is repeated. Where two prefixes match, the later one wins.
$sysroot = (rustc --print sysroot).Trim()
$flags = @(
    '-C', 'target-feature=+crt-static'
    "--remap-path-prefix=$env:USERPROFILE=user"
    "--remap-path-prefix=$sysroot\lib\rustlib\src\rust=rust"
    "--remap-path-prefix=$root=atlas"
)
$flagsBefore = $env:CARGO_ENCODED_RUSTFLAGS
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f

Push-Location $root
try {
    $version = (Get-Content -Raw app\src-tauri\tauri.conf.json | ConvertFrom-Json).version
    $release = Join-Path $env:CARGO_TARGET_DIR 'release'
    $documents = 'LICENSE', 'NOTICE.md', 'CREDITS.md', 'THIRD_PARTY_NOTICES.md', 'docs\CONNECTORS.md'

    Invoke-Step 'Licences' { node scripts/licenses.mjs }
    Invoke-Step 'Command line tool' { cargo build --release --locked -p atlas-cli }

    # What the installer places beside the program, and the text it shows.
    $stage = Join-Path $env:CARGO_TARGET_DIR 'installer'
    if (Test-Path -LiteralPath $stage) { Remove-Item -Recurse -Force -LiteralPath $stage }
    New-Item -ItemType Directory -Force (Join-Path $stage 'files') | Out-Null
    Copy-Item (@(Join-Path $release 'atlas-cli.exe') + $documents) (Join-Path $stage 'files')
    $notice = (Get-Content -LiteralPath NOTICE.md) -replace '^#+ ', '' -replace '^> ', '    ' -replace '`', ''
    $licence = @($notice) + @('', ('-' * 60), '') + @(Get-Content -LiteralPath LICENSE)
    Set-Content -LiteralPath (Join-Path $stage 'licence.txt') -Encoding ascii -Value $licence

    $bundles = Join-Path $release 'bundle\nsis'
    if (Test-Path -LiteralPath $bundles) { Remove-Item -Recurse -Force -LiteralPath $bundles }
    Push-Location app
    try { Invoke-Step 'App and installer' { npx tauri build --config src-tauri/tauri.installer.conf.json } }
    finally { Pop-Location }
    $setup = Join-Path $bundles "ATLAS_${version}_x64-setup.exe"
    if (-not (Test-Path -LiteralPath $setup)) { throw "The installer was not made: $setup" }

    # Stop if the user's folder still appears in a program.
    $bytes = [Text.Encoding]::GetEncoding(28591)
    foreach ($program in 'ATLAS.exe', 'atlas-cli.exe') {
        $content = $bytes.GetString([IO.File]::ReadAllBytes((Join-Path $release $program)))
        foreach ($private in $env:USERPROFILE, $env:USERPROFILE.Replace('\', '/')) {
            if ($content.IndexOf($private, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                throw "$program contains $private. It must not be published."
            }
        }
    }

    $out = Join-Path $root "releases\v$version"
    $folder = Join-Path $out "ATLAS-$version-portable-x64"
    # Only the folder this script makes is replaced. A data folder someone
    # created by running the app from there is never deleted.
    if (Test-Path -LiteralPath (Join-Path $folder 'data')) {
        throw "$folder holds app data. Move or delete it before packaging."
    }
    if (Test-Path -LiteralPath $folder) { Remove-Item -Recurse -Force -LiteralPath $folder }
    New-Item -ItemType Directory -Force $folder | Out-Null
    Copy-Item (Join-Path $release 'ATLAS.exe'), (Join-Path $release 'atlas-cli.exe') $folder
    Copy-Item (@('README.md') + $documents) $folder
    # The pictures the README shows.
    New-Item -ItemType Directory -Force (Join-Path $folder 'brand\atlas') | Out-Null
    Copy-Item brand\atlas\atlas-banner.png (Join-Path $folder 'brand\atlas')
    Copy-Item brand\README.md, brand\krnell-lockup-white.svg, brand\krnell-lockup-black.svg (Join-Path $folder 'brand')
    Set-Content -LiteralPath (Join-Path $folder 'portable.txt') -Encoding ascii -Value 'Keeps data in a "data" folder beside the program. Delete this file to use %LOCALAPPDATA%\app.krnell.atlas instead.'

    # Names without a version, so a link to the latest release stays the same.
    $zip = Join-Path $out 'ATLAS-Portable-x64.zip'
    Compress-Archive -Path $folder -DestinationPath $zip -Force
    $installer = Join-Path $out 'ATLAS-Setup-x64.exe'
    Copy-Item -LiteralPath $setup $installer -Force

    $sums = foreach ($file in $installer, $zip) {
        $item = Get-Item -LiteralPath $file
        Write-Host ('{0}  ({1:N1} MB)' -f $file, ($item.Length / 1MB))
        '{0}  {1}' -f (Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash.ToLower(), $item.Name
    }
    Set-Content -LiteralPath (Join-Path $out 'SHA256SUMS.txt') -Encoding ascii -Value $sums
    $sums
}
finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $flagsBefore
    Pop-Location
}
