#!/usr/bin/env sh
set -eu

INSTALLER_URL="https://raw.githubusercontent.com/danielzanthosh/Swan/main/tools/installer/install.sh"

if ! command -v curl >/dev/null 2>&1; then
    echo "error: curl is required to update Swan." >&2
    exit 1
fi

echo "Updating Swan to the latest available release..."
curl -fsSL "$INSTALLER_URL" | sh -s -- "$@"
