<#
.SYNOPSIS
    Updates Swan by running the latest official installer.
.DESCRIPTION
    Downloads the installer to a temporary file, executes it with any
    supplied installer arguments, and removes the temporary file.
#>
[CmdletBinding()]
param(
    [string]$Prefix = (Join-Path $HOME ".swanup"),
    [switch]$NoPath,
    [switch]$NoEditors,
    [switch]$Help
)

$ErrorActionPreference = "Stop"
if ($Help) {
    Write-Host "Usage: update.ps1 [-Prefix <dir>] [-NoPath] [-NoEditors]"
    Write-Host "Downloads and runs the latest official Swan installer."
    exit 0
}
$InstallerUrl = "https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/install.ps1"
$TempInstaller = Join-Path ([IO.Path]::GetTempPath()) ("swan-update-" + [guid]::NewGuid().ToString("N") + ".ps1")

try {
    Write-Host "Downloading the latest Swan installer..." -ForegroundColor Cyan
    Invoke-WebRequest -Uri $InstallerUrl -OutFile $TempInstaller
    $InstallerArgs = @{
        Prefix = $Prefix
    }
    if ($NoPath) { $InstallerArgs.NoPath = $true }
    if ($NoEditors) { $InstallerArgs.NoEditors = $true }
    & $TempInstaller @InstallerArgs
    if ($LASTEXITCODE -and $LASTEXITCODE -ne 0) {
        throw "Swan installer exited with code $LASTEXITCODE."
    }
} finally {
    Remove-Item -LiteralPath $TempInstaller -Force -ErrorAction SilentlyContinue
}
