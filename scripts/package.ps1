# Build the portable zip.
#   . .\env.ps1; .\scripts\package.ps1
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

Push-Location $root
try {
    Invoke-Step 'Licences' { node scripts/licenses.mjs }
    Invoke-Step 'Command line tool' { cargo build --release --locked -p atlas-cli }
    Push-Location app
    try { Invoke-Step 'App' { npx tauri build --no-bundle } } finally { Pop-Location }

    $version = (Get-Content -Raw app\src-tauri\tauri.conf.json | ConvertFrom-Json).version
    $name = "ATLAS-$version-portable-x64"
    $out = Join-Path $root 'dist-portable'
    $folder = Join-Path $out $name
    # Only the folder this script makes is replaced. A data folder someone
    # created by running the app from there is never deleted.
    if (Test-Path -LiteralPath (Join-Path $folder 'data')) {
        throw "$folder holds app data. Move or delete it before packaging."
    }
    if (Test-Path -LiteralPath $folder) { Remove-Item -Recurse -Force -LiteralPath $folder }
    New-Item -ItemType Directory -Force $folder | Out-Null
    $release = Join-Path $env:CARGO_TARGET_DIR 'release'
    Copy-Item (Join-Path $release 'ATLAS.exe'), (Join-Path $release 'atlas-cli.exe') $folder
    Copy-Item LICENSE, README.md, THIRD_PARTY_NOTICES.md, docs\CONNECTORS.md $folder
    # The pictures the README shows.
    New-Item -ItemType Directory -Force (Join-Path $folder 'brand\atlas') | Out-Null
    Copy-Item brand\atlas\atlas-banner.png (Join-Path $folder 'brand\atlas')
    Copy-Item brand\README.md, brand\krnell-lockup-white.svg, brand\krnell-lockup-black.svg (Join-Path $folder 'brand')
    Set-Content -LiteralPath (Join-Path $folder 'portable.txt') -Encoding ascii -Value 'Keeps data in a "data" folder beside the program. Delete this file to use %LOCALAPPDATA%\ATLAS instead.'

    $zip = Join-Path $out "$name.zip"
    Compress-Archive -Path $folder -DestinationPath $zip -Force
    $hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLower()
    Set-Content -LiteralPath "$zip.sha256" -Encoding ascii -Value "$hash  $name.zip"
    '{0}  ({1:N1} MB)' -f $zip, ((Get-Item -LiteralPath $zip).Length / 1MB)
    "SHA-256 $hash"
}
finally { Pop-Location }
