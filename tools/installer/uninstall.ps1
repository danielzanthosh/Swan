<#
.SYNOPSIS
    Uninstaller for the Swan Programming Language on Windows.
#>
[CmdletBinding()]
param(
    [string]$Prefix = "$env:LOCALAPPDATA\swan"
)

$ErrorActionPreference = "Stop"

$BinDir = Join-Path $Prefix "bin"
if (Test-Path $Prefix) {
    Remove-Item -Recurse -Force $Prefix
    Write-Host "Removed $Prefix" -ForegroundColor Green
} else {
    Write-Host "Nothing to remove at $Prefix"
}

$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath) {
    $Filtered = ($UserPath -split ";" | Where-Object { $_ -ne "" -and $_ -ne $BinDir }) -join ";"
    [Environment]::SetEnvironmentVariable("Path", $Filtered, "User")
    Write-Host "Removed $BinDir from user PATH" -ForegroundColor Green
}

if (Get-Command code -ErrorAction SilentlyContinue) {
    code --uninstall-extension swan-lang.swan-language 2>$null | Out-Null
}
