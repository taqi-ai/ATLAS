# SPDX-License-Identifier: GPL-3.0-only
# Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
# Dot-source before building. Keeps package caches, temp files and build output on D:.
#   . .\env.ps1
# The installed Rust toolchain on C: is only read, never written to.
$root = $PSScriptRoot
$env:CARGO_HOME       = Join-Path $root '.cache\cargo'
$env:CARGO_TARGET_DIR = Join-Path $root 'target'
$env:npm_config_cache = Join-Path $root '.cache\npm'
$env:TEMP             = Join-Path $root '.cache\tmp'
$env:TMP              = $env:TEMP
New-Item -ItemType Directory -Force $env:TEMP, (Join-Path $env:CARGO_HOME 'bin') | Out-Null
# rustup expects its proxies inside CARGO_HOME\bin.
$bin = Join-Path $env:CARGO_HOME 'bin'
if (-not (Test-Path (Join-Path $bin 'cargo.exe'))) {
    $src = Join-Path $env:USERPROFILE '.cargo\bin\rustup.exe'
    foreach ($n in 'rustup','cargo','rustc','rustdoc','rustfmt','cargo-fmt','cargo-clippy','clippy-driver') {
        Copy-Item $src (Join-Path $bin "$n.exe")
    }
}
if (($env:Path -split ';')[0] -ne $bin) { $env:Path = "$bin;$env:Path" }
