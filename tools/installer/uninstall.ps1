[CmdletBinding()]
param([string]$Prefix = (Join-Path $HOME ".swanup"), [switch]$Help)

$ErrorActionPreference = "Stop"
if ($Help) {
    Write-Host "Usage: uninstall.ps1 [-Prefix <dir>] [-Help]"
    Write-Host "Removes swanup, all installed Swan toolchains, and its PATH entry."
    exit 0
}

$BinDir = Join-Path $Prefix "bin"
if (Test-Path -LiteralPath $Prefix) {
    Remove-Item -LiteralPath $Prefix -Recurse -Force
    Write-Host "Removed Swan toolchains and swanup: $Prefix" -ForegroundColor Green
} else {
    Write-Host "No Swan installation found at $Prefix"
}

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath) {
    $Entries = @($UserPath -split ";" | Where-Object {
        $_.TrimEnd("\") -ine $BinDir.TrimEnd("\")
    })
    [Environment]::SetEnvironmentVariable("Path", ($Entries -join ";"), "User")
    Write-Host "Removed $BinDir from user PATH"
}

if (Get-Command code -ErrorAction SilentlyContinue) {
    code --uninstall-extension swan-lang.swan-language 2>$null | Out-Null
}
Write-Host "Swan uninstall complete." -ForegroundColor Green
