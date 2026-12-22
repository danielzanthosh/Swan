#!/usr/bin/env sh
set -eu

PREFIX="${SWAN_HOME:-$HOME/.swan}"
NO_PATH=0
NO_EDITORS=0
REPO_ROOT=""

while [ "$#" -gt 0 ]; do
    case "$1" in
        --prefix)
            PREFIX="$2"
            shift 2
            ;;
        --no-path)
            NO_PATH=1
            shift
            ;;
        --no-editors)
            NO_EDITORS=1
            shift
            ;;
        -h|--help)
            cat <<'EOF'
Swan Programming Language Installer (Linux / macOS)

Usage:
  ./install.sh [--prefix <dir>] [--no-path] [--no-editors] [-h|--help]

Options:
  --prefix <dir>   Install directory (default: ~/.swan)
  --no-path        Do not update shell profile PATH
  --no-editors     Skip VS Code / Zed extension setup
EOF
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 1
            ;;
    esac
done

echo ""

SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
TMP_CLONE=""
TMP_DL=""
INSTALLED_PREBUILT=0
VSIX_PATH=""

if [ -f "$SCRIPT_DIR/../../Cargo.toml" ] && [ -f "$SCRIPT_DIR/../../src/bin/swanc.rs" ]; then
    REPO_ROOT="$(CDPATH= cd -- "$SCRIPT_DIR/../.." && pwd)"
elif [ -f "./Cargo.toml" ] && [ -f "./src/bin/swanc.rs" ]; then
    REPO_ROOT="$(pwd)"
fi

SWAN_VERSION="0.1.1"
if [ -n "$REPO_ROOT" ] && [ -f "$REPO_ROOT/Cargo.toml" ]; then
    SWAN_VERSION="$(grep '^version' "$REPO_ROOT/Cargo.toml" | head -1 | sed 's/.*= *"\(.*\)".*/\1/' || echo "0.1.1")"
fi

echo "  Swan Programming Language Installer (v$SWAN_VERSION)"
echo "  Write at the level you think. Control at the level you need."
echo ""

BIN_DIR="$PREFIX/bin"
mkdir -p "$BIN_DIR"

if [ -z "$REPO_ROOT" ] && command -v curl >/dev/null 2>&1; then
    OS_NAME="$(uname -s)"
    ARCH_NAME="$(uname -m)"
    ARCHIVE=""
    case "$OS_NAME:$ARCH_NAME" in
        Linux:x86_64) ARCHIVE="swan-linux-x86_64.tar.gz" ;;
        Darwin:arm64) ARCHIVE="swan-macos-arm64.tar.gz" ;;
        Darwin:x86_64) ARCHIVE="swan-macos-x86_64.tar.gz" ;;
    esac
    if [ -n "$ARCHIVE" ]; then
        TMP_DL="$(mktemp -d)"
        URL="https://github.com/danielzanthosh/Swan/releases/latest/download/$ARCHIVE"
        echo "==> Downloading prebuilt Swan release ($ARCHIVE)..."
        if curl -fsSL "$URL" -o "$TMP_DL/$ARCHIVE"; then
            tar -xzf "$TMP_DL/$ARCHIVE" -C "$TMP_DL"
            cp "$TMP_DL/swan/bin/swan" "$BIN_DIR/swan"
            cp "$TMP_DL/swan/bin/swanc" "$BIN_DIR/swanc"
            chmod +x "$BIN_DIR/swan" "$BIN_DIR/swanc"
            INSTALLED_PREBUILT=1
            VSIX_PATH="$TMP_DL/swan/swan-language-0.1.0.vsix"
            echo "  [ok] Downloaded prebuilt swan and swanc"
        else
            echo "  [!]  Prebuilt release not available yet; falling back to building from source."
        fi
    fi
fi

if [ "$INSTALLED_PREBUILT" -eq 0 ]; then
    if ! command -v cargo >/dev/null 2>&1; then
        echo "error: Rust/Cargo is required to build Swan from source." >&2
        echo "Install Rust from https://rustup.rs/ and re-run this installer." >&2
        exit 1
    fi
    if [ -z "$REPO_ROOT" ]; then
        if ! command -v git >/dev/null 2>&1; then
            echo "error: git is required when running outside a local Swan checkout." >&2
            exit 1
        fi
        TMP_CLONE="$(mktemp -d)"
        echo "==> Cloning Swan repository..."
        git clone --depth 1 https://github.com/danielzanthosh/Swan.git "$TMP_CLONE" >/dev/null
        REPO_ROOT="$TMP_CLONE"
    fi
fi

cleanup() {
    if [ -n "$TMP_CLONE" ] && [ -d "$TMP_CLONE" ]; then
        rm -rf "$TMP_CLONE"
    fi
    if [ -n "$TMP_DL" ] && [ -d "$TMP_DL" ]; then
        rm -rf "$TMP_DL"
    fi
}
trap cleanup EXIT

if [ "$INSTALLED_PREBUILT" -eq 0 ]; then
    echo "==> Building and installing swan and swanc to $BIN_DIR..."
    cargo install --path "$REPO_ROOT" --root "$PREFIX" --force
    echo "  [ok] Installed swan and swanc"
    VSIX_PATH="$REPO_ROOT/editors/vscode/swan-language-0.1.0.vsix"
fi

if [ "$NO_PATH" -eq 0 ]; then
    PATH_LINE="export PATH=\"$BIN_DIR:\$PATH\""
    for rc in "$HOME/.bashrc" "$HOME/.zshrc" "$HOME/.profile"; do
        if [ -f "$rc" ]; then
            if ! grep -Fq "$BIN_DIR" "$rc"; then
                printf '\n%s\n' "$PATH_LINE" >> "$rc"
                echo "  [ok] Added $BIN_DIR to $rc"
            fi
        fi
    done
fi

echo "==> Checking native C11 toolchain..."
if command -v cc >/dev/null 2>&1 || command -v gcc >/dev/null 2>&1 || command -v clang >/dev/null 2>&1; then
    echo "  [ok] Found native C compiler"
else
    echo "  [!]  No C compiler (cc/gcc/clang) found; install one for native \`swan build\`."
fi

if [ "$NO_EDITORS" -eq 0 ]; then
    if [ -z "$VSIX_PATH" ] && [ -n "$REPO_ROOT" ]; then
        VSIX_PATH="$REPO_ROOT/editors/vscode/swan-language-0.1.0.vsix"
    fi
    if command -v code >/dev/null 2>&1 && [ -f "$VSIX_PATH" ]; then
        code --install-extension "$VSIX_PATH" --force >/dev/null 2>&1 || true
        echo "  [ok] Installed VS Code Swan extension"
    fi

    ZED_SRC="$REPO_ROOT/editors/zed"
    if [ -d "$ZED_SRC" ]; then
        for zed_root in \
            "$HOME/.local/share/zed/extensions/installed" \
            "$HOME/Library/Application Support/Zed/extensions/installed"
        do
            if [ -d "$zed_root" ]; then
                zed_dst="$zed_root/swan"
                if [ ! -e "$zed_dst" ]; then
                    ln -s "$ZED_SRC" "$zed_dst" 2>/dev/null || true
                    echo "  [ok] Linked Zed Swan extension ($zed_dst)"
                else
                    echo "  [ok] Zed Swan extension already present at $zed_dst"
                fi
            fi
        done
    fi
fi

echo ""
echo "  Swan installed successfully!"
echo "  Restart your shell (or run: export PATH=\"$BIN_DIR:\$PATH\") and verify with: swan --version"
echo ""
