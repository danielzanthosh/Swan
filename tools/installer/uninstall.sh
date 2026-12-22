#!/usr/bin/env sh
set -eu

SWANUP_HOME="${SWANUP_HOME:-$HOME/.swanup}"
BIN_DIR="$SWANUP_HOME/bin"

case "${1:-}" in
    -h|--help)
        echo "Usage: uninstall.sh [--prefix <dir>]"
        echo "Removes swanup, all installed Swan toolchains, and its PATH entry."
        exit 0
        ;;
    --prefix)
        [ "$#" -ge 2 ] || { echo "error: --prefix requires a directory" >&2; exit 2; }
        SWANUP_HOME="$2"
        BIN_DIR="$SWANUP_HOME/bin"
        shift 2
        ;;
    "") ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
esac

if [ -d "$SWANUP_HOME" ]; then
    rm -rf "$SWANUP_HOME"
    echo "Removed Swan toolchains and swanup: $SWANUP_HOME"
else
    echo "No Swan installation found at $SWANUP_HOME"
fi

for rc in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile"; do
    if [ -f "$rc" ]; then
        tmp="$rc.swan-tmp"
        awk -v bin="$BIN_DIR" 'index($0, "export PATH=\"" bin ":$PATH\"") == 0 { print }' "$rc" > "$tmp"
        if ! cmp -s "$rc" "$tmp"; then
            cat "$tmp" > "$rc"
            echo "Removed Swan PATH entry from $rc"
        fi
        rm -f "$tmp"
    fi
done

if command -v code >/dev/null 2>&1; then
    code --uninstall-extension swan-lang.swan-language >/dev/null 2>&1 || true
fi

echo "Swan uninstall complete."
