# Makes Release\GlowcropSetup.exe. You need Rust: https://rustup.rs
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

# Without this, the names of folders on your PC end up inside the program.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$HOME\.cargo" }
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$PSScriptRoot=glowcrop$([char]0x1f)--remap-path-prefix=$cargo=cargo"

cargo build --release
if ($LASTEXITCODE) { exit $LASTEXITCODE }
New-Item -ItemType Directory -Force Release | Out-Null
Copy-Item target\release\glowcrop.exe Release\GlowcropSetup.exe -Force
Get-Item Release\GlowcropSetup.exe | Select-Object Name, @{ Name = 'MB'; Expression = { [math]::Round($_.Length / 1MB, 1) } }
