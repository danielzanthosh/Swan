[CmdletBinding()]
param(
    [string]$Prefix = (Join-Path $HOME ".swanup"),
    [switch]$NoPath,
    [switch]$NoEditors,
    [switch]$Help
)

$ErrorActionPreference = "Stop"
if ($Help) {
    Write-Host @"
Swan bootstrap installer (Windows)

Usage: install.ps1 [-Prefix <dir>] [-NoPath] [-NoEditors] [-Help]

Downloads the standalone swanup manager, then runs: swanup install latest.
  -Prefix <dir>  swanup home directory (default: ~/.swanup)
  -NoPath        Do not add swanup/bin to user PATH
  -NoEditors     Skip automatic VS Code extension installation
"@
    exit 0
}

$BinDir = Join-Path $Prefix "bin"
New-Item -ItemType Directory -Force -Path $BinDir | Out-Null
$SwanupPath = Join-Path $BinDir "swanup.exe"
$AssetUrl = "https://github.com/danielzanthosh/Swan/releases/latest/download/swanup-windows-x86_64.exe"

Write-Host "==> Downloading swanup..." -ForegroundColor Cyan
Invoke-WebRequest -Uri $AssetUrl -OutFile $SwanupPath

if (-not $NoPath) {
    $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
    $Entries = if ($UserPath) { @($UserPath -split ";" | Where-Object { $_ }) } else { @() }
    if ($Entries -notcontains $BinDir) {
        [Environment]::SetEnvironmentVariable("Path", (@($Entries) + @($BinDir)) -join ";", "User")
        Write-Host "  [ok] Added $BinDir to user PATH" -ForegroundColor Green
    }
    $env:Path = "$BinDir;$env:Path"
}

$env:SWANUP_HOME = $Prefix
Write-Host "==> Installing the latest Swan toolchain..." -ForegroundColor Cyan
if ($NoEditors) {
    & $SwanupPath install latest --no-editors
} else {
    & $SwanupPath install latest
}
if ($LASTEXITCODE -ne 0) {
    throw "swanup install failed with exit code $LASTEXITCODE"
}

Write-Host ""
Write-Host "Swan installed. Open a new terminal, then run: swan --version" -ForegroundColor Green
