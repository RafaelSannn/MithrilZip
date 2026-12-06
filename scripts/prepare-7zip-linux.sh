#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
OUT_BASE="${1:-$PROJECT_ROOT/.tools/7zip-linux}"

SEVENZIP_VERSION="26.06"
TARBALL_NAME="7z2606-linux-x64.tar.xz"
TARBALL_URL="https://github.com/ip7z/7zip/releases/download/${SEVENZIP_VERSION}/${TARBALL_NAME}"
TARBALL_SHA256="2b539cf067b2ad48e1baa5093dbaa8818b73542d1222a0ffde9dc5f2922ea62e"

CACHE_DIR="$PROJECT_ROOT/.tools/7zip-linux"
TARBALL_PATH="$CACHE_DIR/$TARBALL_NAME"
ENGINE_DIR="$OUT_BASE/engine"

mkdir -p "$CACHE_DIR" "$ENGINE_DIR"

verify_sha256() {
    local file="$1"
    local expected="$2"
    printf '%s  %s\n' "$expected" "$file" | sha256sum -c --status -
}

if [[ ! -f "$TARBALL_PATH" ]] || ! verify_sha256 "$TARBALL_PATH" "$TARBALL_SHA256"; then
    tmp_dl="$(mktemp "$CACHE_DIR/.${TARBALL_NAME}.XXXXXX")"
    trap 'rm -f "$tmp_dl"' EXIT
    curl --proto '=https' --tlsv1.2 --fail --silent --show-error --location \
        -o "$tmp_dl" "$TARBALL_URL"
    if ! verify_sha256 "$tmp_dl" "$TARBALL_SHA256"; then
        echo "ERROR: SHA-256 mismatch for ${TARBALL_NAME}." >&2
        exit 1
    fi
    mv -f "$tmp_dl" "$TARBALL_PATH"
    trap - EXIT
fi

verify_sha256 "$TARBALL_PATH" "$TARBALL_SHA256"

TMP_EXTRACT="$(mktemp -d)"
trap 'rm -rf "$TMP_EXTRACT"' EXIT

tar -xJf "$TARBALL_PATH" -C "$TMP_EXTRACT" 7zzs License.txt
install -m 0755 "$TMP_EXTRACT/7zzs" "$ENGINE_DIR/7zz"
install -m 0644 "$TMP_EXTRACT/License.txt" "$ENGINE_DIR/License.txt"

"$ENGINE_DIR/7zz" i >/dev/null
echo "7-Zip ${SEVENZIP_VERSION} (static 7zzs) ready at $ENGINE_DIR/7zz"
