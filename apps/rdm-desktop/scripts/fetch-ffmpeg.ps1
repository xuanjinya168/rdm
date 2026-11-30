<#
.SYNOPSIS
    Download the ffmpeg.exe that is bundled with the app (incl. NVENC/QSV/AMF
    hardware encoders).
#>
param(
    [string]$Url = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-gpl.zip"
)

$ErrorActionPreference = "Stop"

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$binDir = [System.IO.Path]::GetFullPath((Join-Path $scriptDir "..\binaries"))
$target = Join-Path $binDir "ffmpeg.exe"

New-Item -ItemType Directory -Force -Path $binDir | Out-Null

if (Test-Path $target) {
    Write-Host "ffmpeg.exe already present: $target (delete it and rerun to update)"
    & $target -hide_banner -version | Select-Object -First 1
    exit 0
}

$tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("ffmpeg-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
$zip = Join-Path $tmp "ffmpeg.zip"

Write-Host "Downloading ffmpeg: $Url"
Invoke-WebRequest -Uri $Url -OutFile $zip
Expand-Archive -Path $zip -DestinationPath $tmp
$found = Get-ChildItem -Path $tmp -Recurse -Filter ffmpeg.exe | Select-Object -First 1
if (-not $found) { throw "ffmpeg.exe not found in archive" }
Copy-Item $found.FullName $target -Force
Remove-Item $tmp -Recurse -Force
Write-Host "Installed $target"
& $target -hide_banner -version | Select-Object -First 1
