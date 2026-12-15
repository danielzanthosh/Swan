#!/usr/bin/env sh
set -eu

PREFIX="${SWAN_HOME:-$HOME/.swan}"

while [ "$#" -gt 0 ]; do
    case "$1" in
        --prefix)
            [ "$#" -ge 2 ] || { echo "error: --prefix requires a directory" >&2; exit 2; }
            PREFIX="$2"
            shift 2
            ;;
        -h|--help)
            cat <<'EOF'
Swan Programming Language Uninstaller (Linux / macOS)

Usage:
  ./uninstall.sh [--prefix <dir>] [-h|--help]

Options:
  --prefix <dir>   Installation directory (default: ~/.swan)
EOF
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
done

BIN_DIR="$PREFIX/bin"
if [ -d "$PREFIX" ]; then
    rm -rf "$PREFIX"
    echo "Removed Swan installation: $PREFIX"
else
    echo "No Swan installation found at $PREFIX"
fi

# Remove only the PATH line this installer adds; leave unrelated profile edits intact.
for rc in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile"; do
    if [ -f "$rc" ]; then
        tmp="$rc.swan-tmp"
        if awk -v bin="$BIN_DIR" 'index($0, "export PATH=\"" bin ":\\$PATH\"") == 0 { print }' "$rc" > "$tmp"; then
            if ! cmp -s "$rc" "$tmp"; then
                cat "$tmp" > "$rc"
                echo "Removed Swan PATH entry from $rc"
            fi
        fi
        rm -f "$tmp"
    fi
done

if command -v code >/dev/null 2>&1; then
    code --uninstall-extension swan-lang.swan-language >/dev/null 2>&1 || true
fi

for zed_dst in \
    "$HOME/.local/share/zed/extensions/installed/swan" \
    "$HOME/Library/Application Support/Zed/extensions/installed/swan"
do
    if [ -L "$zed_dst" ]; then
        rm -f "$zed_dst"
        echo "Removed Swan Zed extension link: $zed_dst"
    fi
done

echo "Swan uninstall complete."
