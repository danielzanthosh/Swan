<#
.SYNOPSIS
    Official Swan Programming Language Installer for Windows.
.DESCRIPTION
    Builds/installs `swan.exe` and `swanc.exe`, configures user PATH,
    checks for a C11 compiler for native builds, and optionally installs
    the VS Code and Zed editor extensions.
#>
[CmdletBinding()]
param(
    [string]$Prefix = "$env:LOCALAPPDATA\swan",
    [switch]$NoPath,
    [switch]$NoEditors,
    [switch]$Help
)

$ErrorActionPreference = "Stop"

if ($Help) {
    Write-Host @"
Swan Programming Language Installer (Windows)

Usage:
  .\install.ps1 [-Prefix <dir>] [-NoPath] [-NoEditors] [-Help]

Options:
  -Prefix <dir>   Install directory (default: %LOCALAPPDATA%\swan)
  -NoPath         Do not modify user PATH
  -NoEditors      Skip VS Code and Zed extension setup
  -Help           Show this help message
"@
    exit 0
}

function Write-Step($msg) { Write-Host "==> " -ForegroundColor Cyan -NoNewline; Write-Host $msg }
function Write-Ok($msg)   { Write-Host "  [ok] " -ForegroundColor Green -NoNewline; Write-Host $msg }
function Write-Warn($msg) { Write-Host "  [!]  " -ForegroundColor Yellow -NoNewline; Write-Host $msg }

Write-Host ""
Write-Host "  Swan Programming Language Installer (v0.1.0)" -ForegroundColor White
Write-Host "  Write at the level you think. Control at the level you need." -ForegroundColor DarkGray
Write-Host ""

# 1. Check Rust/Cargo prerequisite for building from source
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "error: Rust/Cargo is required to build Swan from source." -ForegroundColor Red
    Write-Host "Install Rust from https://rustup.rs/ and re-run this installer."
    exit 1
}

# 2. Locate or clone Swan repository
$RepoRoot = $null
$ScriptDir = if ($PSScriptRoot) { $PSScriptRoot } else { (Get-Location).Path }
$Candidate = (Resolve-Path (Join-Path $ScriptDir "..\..") -ErrorAction SilentlyContinue)
if ($Candidate -and (Test-Path (Join-Path $Candidate.Path "Cargo.toml")) -and (Test-Path (Join-Path $Candidate.Path "src\bin\swanc.rs"))) {
    $RepoRoot = $Candidate.Path
} elseif ((Test-Path "Cargo.toml") -and (Test-Path "src\bin\swanc.rs")) {
    $RepoRoot = (Get-Location).Path
}

$TempClone = $null
if (-not $RepoRoot) {
    if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
        Write-Host "error: git is required when running outside a local Swan checkout." -ForegroundColor Red
        exit 1
    }
    $TempClone = Join-Path $env:TEMP ("swan-install-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
    Write-Step "Cloning Swan repository..."
    git clone --depth 1 https://github.com/danielzanthosh/Swan.git $TempClone | Out-Null
    $RepoRoot = $TempClone
}

try {
    # 3. Build and install swan.exe and swanc.exe
    $BinDir = Join-Path $Prefix "bin"
    New-Item -ItemType Directory -Force -Path $BinDir | Out-Null

    Write-Step "Building and installing swan.exe and swanc.exe to $BinDir..."
    cargo install --path $RepoRoot --root $Prefix --force
    if ($LASTEXITCODE -ne 0) {
        throw "cargo install failed (if swan.exe is locked by an editor LSP, close the editor and retry)."
    }
    Write-Ok "Installed swan.exe and swanc.exe"

    # 4. Configure user PATH
    if (-not $NoPath) {
        Write-Step "Checking user PATH..."
        $UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
        $Entries = if ($UserPath) { $UserPath -split ";" | Where-Object { $_ -ne "" } } else { @() }
        if ($Entries -notcontains $BinDir) {
            $NewPath = (@($Entries) + @($BinDir)) -join ";"
            [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
            $env:Path = "$BinDir;$env:Path"
            Write-Ok "Added $BinDir to user PATH"
        } else {
            Write-Ok "$BinDir is already on user PATH"
        }
    }

    # 5. Check C compiler for native `swan build` / `swanc`
    Write-Step "Checking native C11 toolchain..."
    $CC = @("gcc", "clang", "cc") | Where-Object { Get-Command $_ -ErrorAction SilentlyContinue } | Select-Object -First 1
    if ($CC) {
        Write-Ok "Found native C compiler: $CC"
    } else {
        Write-Warn "No C compiler (gcc/clang/cc) found on PATH."
        Write-Warn "`swan run` works immediately, and for native `swan build` install MSYS2/MinGW-w64 or LLVM (e.g. `winget install LLVM.LLVM`)."
    }

    # 6. Editor extensions
    if (-not $NoEditors) {
        Write-Step "Checking editor integrations..."
        $VsixPath = Join-Path $RepoRoot "editors\vscode\swan-language-0.1.0.vsix"
        if ((Get-Command code -ErrorAction SilentlyContinue) -and (Test-Path $VsixPath)) {
            code --install-extension $VsixPath --force | Out-Null
            if ($LASTEXITCODE -eq 0) {
                Write-Ok "Installed VS Code Swan extension"
            } else {
                Write-Warn "Could not install VS Code extension automatically"
            }
        }

        $ZedExtRoot = Join-Path $env:LOCALAPPDATA "Zed\extensions\installed"
        $ZedSource = Join-Path $RepoRoot "editors\zed"
        if ((Test-Path $ZedExtRoot) -and (Test-Path $ZedSource)) {
            $ZedTarget = Join-Path $ZedExtRoot "swan"
            if (-not (Test-Path $ZedTarget)) {
                try {
                    New-Item -ItemType Junction -Path $ZedTarget -Target $ZedSource | Out-Null
                    Write-Ok "Linked Zed Swan extension ($ZedTarget)"
                } catch {
                    Write-Warn "Could not link Zed extension automatically; use 'Install Dev Extension' in Zed pointing to $ZedSource"
                }
            } else {
                Write-Ok "Zed Swan extension already present at $ZedTarget"
            }
        }
    }

    Write-Host ""
    Write-Host "  Swan installed successfully!" -ForegroundColor Green
    Write-Host "  Verify with: swan --version" -ForegroundColor Gray
    Write-Host "  Create a project: swan new hello_swan" -ForegroundColor Gray
    Write-Host ""
} finally {
    if ($TempClone -and (Test-Path $TempClone)) {
        Remove-Item -Recurse -Force $TempClone -ErrorAction SilentlyContinue
    }
}
