#!/usr/bin/env sh
set -eu

SWANUP_HOME="${SWANUP_HOME:-$HOME/.swanup}"
NO_PATH=0
NO_EDITORS=0

while [ "$#" -gt 0 ]; do
    case "$1" in
        --prefix)
            [ "$#" -ge 2 ] || { echo "error: --prefix requires a directory" >&2; exit 2; }
            SWANUP_HOME="$2"
            shift 2
            ;;
        --no-path) NO_PATH=1; shift ;;
        --no-editors) NO_EDITORS=1; shift ;;
        -h|--help)
            cat <<'EOF'
Swan bootstrap installer (Linux / macOS)

Usage: install.sh [--prefix <dir>] [--no-path] [--no-editors]

Downloads the standalone swanup manager, then runs: swanup install latest.
Options:
  --prefix <dir>  swanup home directory (default: ~/.swanup)
  --no-path       Do not add swanup/bin to shell profiles
  --no-editors    Skip automatic VS Code extension installation
EOF
            exit 0
            ;;
        *) echo "Unknown option: $1" >&2; exit 2 ;;
    esac
done

command -v curl >/dev/null 2>&1 || { echo "error: curl is required" >&2; exit 1; }
OS_NAME="$(uname -s)"
ARCH_NAME="$(uname -m)"
case "$OS_NAME:$ARCH_NAME" in
    Linux:x86_64) ASSET="swanup-linux-x86_64" ;;
    Darwin:arm64|Darwin:aarch64) ASSET="swanup-macos-arm64" ;;
    Darwin:x86_64) ASSET="swanup-macos-x86_64" ;;
    *) echo "error: unsupported platform $OS_NAME/$ARCH_NAME" >&2; exit 1 ;;
esac

SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
TMP_CLONE=""
TMP_DL=""
INSTALLED_PREBUILT=0

REPO_ROOT=""
if [ -f "$SCRIPT_DIR/../../Cargo.toml" ] && [ -f "$SCRIPT_DIR/../../src/bin/swanc.rs" ]; then
    REPO_ROOT="$(CDPATH= cd -- "$SCRIPT_DIR/../.." && pwd)"
elif [ -f "./Cargo.toml" ] && [ -f "./src/bin/swanc.rs" ]; then
    REPO_ROOT="$(pwd)"
fi

SWAN_VERSION="0.1.2"
if [ -n "$REPO_ROOT" ] && [ -f "$REPO_ROOT/Cargo.toml" ]; then
    SWAN_VERSION="$(grep '^version' "$REPO_ROOT/Cargo.toml" | head -1 | sed 's/.*= *"\(.*\)".*/\1/' || echo "0.1.2")"
fi

echo "  Swan Programming Language Installer (v$SWAN_VERSION)"
echo "  Write at the level you think. Control at the level you need."
echo ""

BIN_DIR="$SWANUP_HOME/bin"
mkdir -p "$BIN_DIR"
TMP_FILE="$(mktemp)"
trap 'rm -f "$TMP_FILE"' EXIT HUP INT TERM
URL="https://github.com/danielzanthosh/Swan/releases/latest/download/$ASSET"

echo "==> Downloading swanup ($ASSET)..."
curl -fL --retry 3 "$URL" -o "$TMP_FILE"
install -m 755 "$TMP_FILE" "$BIN_DIR/swanup"

if [ "$NO_PATH" -eq 0 ]; then
    PATH_LINE="export PATH=\"$BIN_DIR:\$PATH\""
    for rc in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile"; do
        if [ -f "$rc" ] && ! grep -Fq "$BIN_DIR" "$rc"; then
            printf '\n%s\n' "$PATH_LINE" >> "$rc"
            echo "  [ok] Added $BIN_DIR to $rc"
        fi
    done
fi

export SWANUP_HOME
export PATH="$BIN_DIR:$PATH"
echo "==> Installing the latest Swan toolchain..."
if [ "$NO_EDITORS" -eq 1 ]; then
    "$BIN_DIR/swanup" install latest --no-editors
else
    "$BIN_DIR/swanup" install latest
fi

echo ""
echo "Swan installed. Open a new terminal, then run: swan --version"
