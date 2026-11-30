[CmdletBinding()]
param(
    [string]$Version = "",
    [switch]$SkipBuild,
    [switch]$RequireInstaller
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Set-Location $RepoRoot

if ([string]::IsNullOrWhiteSpace($Version)) {
    $desktopToml = Get-Content (Join-Path $RepoRoot "apps\rdm-desktop\Cargo.toml") -Raw
    if ($desktopToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        throw "Failed to read version from apps/rdm-desktop/Cargo.toml"
    }
}
$Version = $Version.TrimStart("v")
Write-Host "==> Packaging RDM v$Version (Windows x64)" -ForegroundColor Cyan

if (-not $SkipBuild) {
    Write-Host "==> Building release binary (rdm-desktop)..." -ForegroundColor Cyan
    Push-Location (Join-Path $RepoRoot "apps\rdm-desktop")
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

$DesktopExe = Join-Path $RepoRoot "apps\rdm-desktop\target\release\rdm-desktop.exe"
if (-not (Test-Path $DesktopExe)) {
    throw "Missing binary: $DesktopExe"
}

$DistDir = Join-Path $RepoRoot "dist"
$StageDir = Join-Path $DistDir "stage"
if (Test-Path $StageDir) {
    Remove-Item -Recurse -Force $StageDir
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null

Copy-Item $DesktopExe $StageDir
if (Test-Path (Join-Path $RepoRoot "README.md")) {
    Copy-Item (Join-Path $RepoRoot "README.md") $StageDir
}

# 1. 便携压缩包（Portable ZIP）
$ZipName = "rdm-v$Version-windows-x64-portable.zip"
$ZipPath = Join-Path $DistDir $ZipName
if (Test-Path $ZipPath) {
    Remove-Item -Force $ZipPath
}
Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $ZipPath -CompressionLevel Optimal
Write-Host "==> Created portable archive: $ZipPath" -ForegroundColor Green

# 2. Windows 安装程序（Inno Setup）
$IsccCandidates = @(
    @(
        (Get-Command "ISCC.exe" -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source -ErrorAction SilentlyContinue),
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles}\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    ) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) -and (Test-Path $_) }
)

$SetupBaseName = "rdm-v$Version-windows-x64-setup"
$SetupPath = Join-Path $DistDir "$SetupBaseName.exe"
if (Test-Path $SetupPath) {
    Remove-Item -Force $SetupPath
}

if ($IsccCandidates.Count -gt 0) {
    $Iscc = $IsccCandidates[0]
    $IssFile = Join-Path $RepoRoot "packaging\windows\installer.iss"
    Write-Host "==> Building Inno Setup installer via $Iscc..." -ForegroundColor Cyan
    & $Iscc `
        "/DAppVersion=$Version" `
        "/DSourceDir=$StageDir" `
        "/DOutputDir=$DistDir" `
        "/DOutputBaseName=$SetupBaseName" `
        $IssFile
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC.exe failed with exit code $LASTEXITCODE"
    }
    Write-Host "==> Created installer: $SetupPath" -ForegroundColor Green
} elseif ($RequireInstaller) {
    throw "Inno Setup (ISCC.exe) not found, cannot build required installer."
} else {
    Write-Host "==> Inno Setup (ISCC.exe) not found; skipping installer build (portable zip is ready)." -ForegroundColor Yellow
}

# 3. SHA256SUMS.txt
$Artifacts = @($ZipPath)
if (Test-Path $SetupPath) {
    $Artifacts = @($SetupPath, $ZipPath)
}
$SumsPath = Join-Path $DistDir "SHA256SUMS.txt"
$Lines = foreach ($file in $Artifacts) {
    $hash = (Get-FileHash -Path $file -Algorithm SHA256).Hash.ToLowerInvariant()
    $name = Split-Path -Leaf $file
    "$hash  $name"
}
$Lines | Set-Content -Path $SumsPath -Encoding ascii
Write-Host "==> Wrote checksums: $SumsPath" -ForegroundColor Green
Get-Content $SumsPath
