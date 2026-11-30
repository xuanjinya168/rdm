$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

cargo build --release -p rdm-desktop
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$bundle = Join-Path $root "target\release\bundle\portable"
New-Item -ItemType Directory -Force -Path $bundle | Out-Null
Copy-Item (Join-Path $root "target\release\rdm-desktop.exe") (Join-Path $bundle "rdm-desktop.exe") -Force

$ffmpeg = Join-Path $root "apps\rdm-desktop\binaries\ffmpeg.exe"
if (Test-Path $ffmpeg) {
    Copy-Item $ffmpeg (Join-Path $bundle "ffmpeg.exe") -Force
}

if (Get-Command cargo-packager -ErrorAction SilentlyContinue) {
    cargo packager --release -p rdm-desktop
}

Write-Host "Portable bundle: $bundle"
