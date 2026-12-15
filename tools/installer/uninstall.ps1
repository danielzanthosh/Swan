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

if (Test-Path -LiteralPath $Prefix) {
    Remove-Item -LiteralPath $Prefix -Recurse -Force
    Write-Host "Removed Swan installation: $Prefix" -ForegroundColor Green
} else {
    Write-Host "No Swan installation found at $Prefix"
}

# Remove only the Swan install directory from the user's PATH.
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

# Remove the Zed extension only when it is a junction/symlink created by the installer.
$ZedLink = Join-Path $env:LOCALAPPDATA "Zed\extensions\installed\swan"
if (Test-Path -LiteralPath $ZedLink) {
    $Item = Get-Item -LiteralPath $ZedLink -Force
    if (($Item.Attributes -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        Remove-Item -LiteralPath $ZedLink -Force
        Write-Host "Removed Swan Zed extension link"
    }
}

Write-Host "Swan uninstall complete." -ForegroundColor Green
