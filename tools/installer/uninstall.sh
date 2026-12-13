#!/usr/bin/env sh
set -eu

PREFIX="${SWAN_HOME:-$HOME/.swan}"
rm -rf "$PREFIX"
echo "Removed $PREFIX"

if command -v code >/dev/null 2>&1; then
    code --uninstall-extension swan-lang.swan-language >/dev/null 2>&1 || true
fi
