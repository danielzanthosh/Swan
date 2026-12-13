#!/usr/bin/env sh
set -eu

PREFIX="${SWAN_HOME:-$HOME/.swan}"
rm -rf "$PREFIX"
echo "Removed $PREFIX"

if command -v code >/dev/null 2>&1; then
    code --uninstall-extension swan-lang.swan-language >/dev/null 2>&1 || true
fi

for zed_dst in \
    "$HOME/.local/share/zed/extensions/installed/swan" \
    "$HOME/Library/Application Support/Zed/extensions/installed/swan"
do
    if [ -L "$zed_dst" ]; then
        rm -f "$zed_dst"
        echo "Removed Zed symlink $zed_dst"
    fi
done
