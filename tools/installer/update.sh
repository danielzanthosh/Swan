#!/usr/bin/env sh
set -eu

INSTALLER_URL="https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/install.sh"

if [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
    cat <<'EOF'
Swan Programming Language Updater (Linux / macOS)

Usage: update.sh [installer options]

Downloads and runs the latest official Swan installer.
Pass installer options such as --prefix, --no-path, or --no-editors.
EOF
    exit 0
fi

if ! command -v curl >/dev/null 2>&1; then
    echo "error: curl is required to update Swan." >&2
    exit 1
fi

TEMP_INSTALLER="$(mktemp)"
trap 'rm -f "$TEMP_INSTALLER"' EXIT HUP INT TERM

echo "Downloading the latest Swan installer..."
curl -fsSL "$INSTALLER_URL" -o "$TEMP_INSTALLER"

echo "Updating Swan to the latest available release..."
sh "$TEMP_INSTALLER" "$@"
