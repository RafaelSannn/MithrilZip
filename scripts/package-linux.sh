#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
cd "$PROJECT_ROOT"

APPIMAGETOOL_VERSION="1.9.1"
APPIMAGETOOL_NAME="appimagetool-x86_64.AppImage"
APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/${APPIMAGETOOL_VERSION}/${APPIMAGETOOL_NAME}"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"

SKIP_BUILD=0
for arg in "$@"; do
    case "$arg" in
        --skip-build) SKIP_BUILD=1 ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 2
            ;;
    esac
done

VERSION="$(grep -m1 '^version' "$PROJECT_ROOT/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
if [[ -z "$VERSION" ]]; then
    echo "ERROR: Could not determine version from Cargo.toml." >&2
    exit 1
fi

if [[ "$SKIP_BUILD" -eq 0 ]]; then
    cargo build --release --locked
fi

BINARY="$PROJECT_ROOT/target/release/mithrilzip"
if [[ ! -x "$BINARY" ]]; then
    echo "ERROR: Release binary not found at $BINARY." >&2
    exit 1
fi

echo "=== Dynamic library dependencies (ldd) ==="
ldd "$BINARY"

if command -v objdump >/dev/null 2>&1; then
    echo "=== Highest GLIBC symbol versions ==="
    objdump -T "$BINARY" | grep -oE 'GLIBC_[0-9]+\.[0-9]+' | sort -uV | tail -n 10 || true
fi

"$SCRIPT_DIR/prepare-7zip-linux.sh" "$PROJECT_ROOT/.tools/7zip-linux"
SEVENZIP_BIN="$PROJECT_ROOT/.tools/7zip-linux/engine/7zz"
SEVENZIP_LICENSE="$PROJECT_ROOT/.tools/7zip-linux/engine/License.txt"

DIST_DIR="$PROJECT_ROOT/dist"
mkdir -p "$DIST_DIR"

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

ICONS_DIR="$WORK_DIR/icons"
ASSETS_SRC="$PROJECT_ROOT/assets"
PRODUCT_NAME="MithrilZip"
if [[ -n "${MITHRILZIP_OVERLAY_DIR:-}" ]]; then
    if [[ -f "$MITHRILZIP_OVERLAY_DIR/edition.toml" ]]; then
        overlay_name="$(grep -m1 '^product_name[[:space:]]*=' "$MITHRILZIP_OVERLAY_DIR/edition.toml" | sed -E 's/^[^=]*=[[:space:]]*"([^"]+)".*/\1/' || true)"
        if [[ -n "$overlay_name" ]]; then
            PRODUCT_NAME="$(printf '%s' "$overlay_name" | tr ' ' '-' | tr -cd 'A-Za-z0-9._-')"
            PRODUCT_NAME="${PRODUCT_NAME:-MithrilZip}"
        fi
    fi
    if [[ -d "$MITHRILZIP_OVERLAY_DIR/assets" ]]; then
        ASSETS_SRC="$WORK_DIR/merged-assets"
        mkdir -p "$ASSETS_SRC"
        cp -R "$PROJECT_ROOT/assets/." "$ASSETS_SRC/"
        cp -R "$MITHRILZIP_OVERLAY_DIR/assets/." "$ASSETS_SRC/"
    fi
fi
python3 "$SCRIPT_DIR/generate-archive-icons-linux.py" "$ASSETS_SRC" "$ICONS_DIR"

# ------------------------------------------------------------------------------
# 1. Portable tarball (<ProductName>-<version>-linux-x64.tar.gz)
# ------------------------------------------------------------------------------
PKG_NAME="${PRODUCT_NAME}-${VERSION}-linux-x64"
STAGE_DIR="$WORK_DIR/$PKG_NAME"
mkdir -p "$STAGE_DIR/engine"

install -m 0755 "$BINARY" "$STAGE_DIR/mithrilzip"
install -m 0755 "$SEVENZIP_BIN" "$STAGE_DIR/engine/7zz"
install -m 0644 "$SEVENZIP_LICENSE" "$STAGE_DIR/engine/License.txt"
install -m 0644 "$PROJECT_ROOT/integration/linux/mithrilzip.desktop" "$STAGE_DIR/mithrilzip.desktop"
install -m 0644 "$PROJECT_ROOT/integration/linux/mithrilzip-dolphin.desktop" "$STAGE_DIR/mithrilzip-dolphin.desktop"
install -m 0644 "$PROJECT_ROOT/integration/linux/mithrilzip-dolphin-compress.desktop" "$STAGE_DIR/mithrilzip-dolphin-compress.desktop"
install -m 0644 "$ASSETS_SRC/mithrilzip.png" "$STAGE_DIR/mithrilzip.png"
install -m 0644 "$ICONS_DIR/mithrilzip-mime.xml" "$STAGE_DIR/mithrilzip-mime.xml"
cp -R "$ICONS_DIR/apps" "$ICONS_DIR/mimetypes" "$STAGE_DIR/"
install -m 0644 "$PROJECT_ROOT/LICENSE" "$STAGE_DIR/LICENSE"
install -m 0644 "$PROJECT_ROOT/TRADEMARKS.md" "$STAGE_DIR/TRADEMARKS.md"
install -m 0644 "$PROJECT_ROOT/THIRD_PARTY_LICENSES.md" "$STAGE_DIR/THIRD_PARTY_LICENSES.md"
install -m 0644 "$PROJECT_ROOT/README.md" "$STAGE_DIR/README.md"

cat > "$STAGE_DIR/install.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

FORCE_DOLPHIN=0
INSTALL_MIME_ICONS=1
for arg in "$@"; do
    case "$arg" in
        --dolphin) FORCE_DOLPHIN=1 ;;
        --no-mime-icons) INSTALL_MIME_ICONS=0 ;;
        -h|--help)
            echo "Usage: ./install.sh [--dolphin] [--no-mime-icons]"
            echo "Installs MithrilZip for the current user (no sudo required)."
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 2
            ;;
    esac
done

SRC_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
XDG_DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
LIB_DIR="$HOME/.local/lib/mithrilzip"
BIN_DIR="$HOME/.local/bin"
APPS_DIR="$XDG_DATA_HOME/applications"
HICOLOR_DIR="$XDG_DATA_HOME/icons/hicolor"
MIME_DIR="$XDG_DATA_HOME/mime"
MIME_PKG_DIR="$MIME_DIR/packages"
KIO_DIR="$XDG_DATA_HOME/kio"
DOLPHIN_DIR="$KIO_DIR/servicemenus"

escape_desktop_exec() {
    local path="$1"
    local unsafe_re='[^A-Za-z0-9/._+-]'
    if [[ -z "$path" || "$path" =~ $unsafe_re ]]; then
        local esc="${path//\\/\\\\}"
        esc="${esc//\"/\\\"}"
        esc="${esc//\`/\\\`}"
        esc="${esc//\$/\\\$}"
        printf '"%s"' "$esc"
    else
        printf '%s' "$path"
    fi
}

rewrite_exec() {
    local src="$1"
    local dst="$2"
    local exec_esc="$3"
    : > "$dst"
    while IFS= read -r line || [[ -n "$line" ]]; do
        if [[ "$line" == "Exec=mithrilzip "* ]]; then
            printf 'Exec=%s %s\n' "$exec_esc" "${line#Exec=mithrilzip }" >> "$dst"
        else
            printf '%s\n' "$line" >> "$dst"
        fi
    done < "$src"
}

refresh_desktop_caches() {
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -f -t "$HICOLOR_DIR" >/dev/null 2>&1 || true
    fi
    if command -v kbuildsycoca6 >/dev/null 2>&1; then
        kbuildsycoca6 >/dev/null 2>&1 || true
    elif command -v kbuildsycoca5 >/dev/null 2>&1; then
        kbuildsycoca5 >/dev/null 2>&1 || true
    fi
    if [[ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]] && command -v dbus-send >/dev/null 2>&1; then
        dbus-send --session --type=signal /KIconLoader org.kde.KIconLoader.iconChanged int32:0 >/dev/null 2>&1 || true
    fi
}

mkdir -p "$LIB_DIR/engine" "$BIN_DIR" "$APPS_DIR"

install -m 0755 "$SRC_DIR/mithrilzip" "$LIB_DIR/mithrilzip"
install -m 0755 "$SRC_DIR/engine/7zz" "$LIB_DIR/engine/7zz"
if [[ -f "$SRC_DIR/engine/License.txt" ]]; then
    install -m 0644 "$SRC_DIR/engine/License.txt" "$LIB_DIR/engine/License.txt"
fi
for legal in LICENSE TRADEMARKS.md THIRD_PARTY_LICENSES.md; do
    if [[ -f "$SRC_DIR/$legal" ]]; then
        install -m 0644 "$SRC_DIR/$legal" "$LIB_DIR/$legal"
    fi
done
ln -sfn "$LIB_DIR/mithrilzip" "$BIN_DIR/mithrilzip"

# Install icons BEFORE .desktop files so desktop watchers (e.g. KDE Plasma KDirWatch)
# never cache a missing icon lookup on first detection.
for size in 48x48 128x128 256x256; do
    if [[ -d "$SRC_DIR/apps/$size" ]]; then
        mkdir -p "$HICOLOR_DIR/$size/apps"
        for icon in "$SRC_DIR/apps/$size"/mithrilzip*.png; do
            [[ -f "$icon" ]] || continue
            install -m 0644 "$icon" "$HICOLOR_DIR/$size/apps/$(basename "$icon")"
        done
    fi
done
if [[ ! -f "$HICOLOR_DIR/256x256/apps/mithrilzip.png" ]]; then
    mkdir -p "$HICOLOR_DIR/256x256/apps"
    install -m 0644 "$SRC_DIR/mithrilzip.png" "$HICOLOR_DIR/256x256/apps/mithrilzip.png"
fi

if [[ "$INSTALL_MIME_ICONS" -eq 1 && -d "$SRC_DIR/mimetypes" ]]; then
    for size in 48x48 256x256; do
        if [[ -d "$SRC_DIR/mimetypes/$size" ]]; then
            mkdir -p "$HICOLOR_DIR/$size/mimetypes"
            for icon in "$SRC_DIR/mimetypes/$size"/mithrilzip-*.png; do
                [[ -f "$icon" ]] || continue
                install -m 0644 "$icon" "$HICOLOR_DIR/$size/mimetypes/$(basename "$icon")"
            done
        fi
    done
    if [[ -f "$SRC_DIR/mithrilzip-mime.xml" ]]; then
        mkdir -p "$MIME_PKG_DIR"
        install -m 0644 "$SRC_DIR/mithrilzip-mime.xml" "$MIME_PKG_DIR/mithrilzip.xml"
        if command -v update-mime-database >/dev/null 2>&1; then
            update-mime-database "$MIME_DIR" >/dev/null 2>&1 || true
        fi
    fi
fi

if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$HICOLOR_DIR" >/dev/null 2>&1 || true
fi

EXEC_ESC="$(escape_desktop_exec "$LIB_DIR/mithrilzip")"
rewrite_exec "$SRC_DIR/mithrilzip.desktop" "$APPS_DIR/mithrilzip.desktop" "$EXEC_ESC"
chmod 0644 "$APPS_DIR/mithrilzip.desktop"

HAS_KDE_DOLPHIN=0
if [[ "$FORCE_DOLPHIN" -eq 1 || -d "$KIO_DIR" ]] || command -v dolphin >/dev/null 2>&1; then
    HAS_KDE_DOLPHIN=1
else
    case ":${XDG_CURRENT_DESKTOP:-}:${XDG_SESSION_DESKTOP:-}:" in
        *KDE*|*kde*|*Plasma*|*plasma*) HAS_KDE_DOLPHIN=1 ;;
    esac
fi

if [[ "$HAS_KDE_DOLPHIN" -eq 1 ]]; then
    mkdir -p "$DOLPHIN_DIR"
    for menu in mithrilzip-dolphin.desktop mithrilzip-dolphin-compress.desktop; do
        rewrite_exec "$SRC_DIR/$menu" "$DOLPHIN_DIR/$menu" "$EXEC_ESC"
        chmod 0755 "$DOLPHIN_DIR/$menu"
    done
    echo "Installed KDE Dolphin service menus in $DOLPHIN_DIR"
fi

refresh_desktop_caches

echo "MithrilZip installed for user ${USER:-$(id -un)}:"
echo "  Binary:   $LIB_DIR/mithrilzip"
echo "  Symlink:  $BIN_DIR/mithrilzip"
echo "  Launcher: $APPS_DIR/mithrilzip.desktop"
if [[ ":$PATH:" != *":$BIN_DIR:"* ]]; then
    echo "Note: $BIN_DIR is not currently in your PATH."
fi
EOF
chmod 0755 "$STAGE_DIR/install.sh"

cat > "$STAGE_DIR/uninstall.sh" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail

XDG_DATA_HOME="${XDG_DATA_HOME:-$HOME/.local/share}"
LIB_DIR="$HOME/.local/lib/mithrilzip"
BIN_LINK="$HOME/.local/bin/mithrilzip"
APPS_DIR="$XDG_DATA_HOME/applications"
HICOLOR_DIR="$XDG_DATA_HOME/icons/hicolor"
MIME_DIR="$XDG_DATA_HOME/mime"
DESKTOP_FILE="$APPS_DIR/mithrilzip.desktop"
DOLPHIN_FILE="$XDG_DATA_HOME/kio/servicemenus/mithrilzip-dolphin.desktop"
DOLPHIN_COMPRESS_FILE="$XDG_DATA_HOME/kio/servicemenus/mithrilzip-dolphin-compress.desktop"
MIME_XML="$MIME_DIR/packages/mithrilzip.xml"

if [[ -L "$BIN_LINK" || -f "$BIN_LINK" ]]; then
    rm -f "$BIN_LINK"
fi
if [[ -d "$LIB_DIR" ]]; then
    rm -rf "$LIB_DIR"
fi
rm -f "$DESKTOP_FILE" "$DOLPHIN_FILE" "$DOLPHIN_COMPRESS_FILE" "$MIME_XML"
for size in 48x48 128x128 256x256; do
    rm -f "$HICOLOR_DIR/$size/apps"/mithrilzip*.png
done
for size in 48x48 256x256; do
    rm -f "$HICOLOR_DIR/$size/mimetypes"/mithrilzip-*.png
done

if [[ -d "$MIME_DIR" ]] && command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database "$MIME_DIR" >/dev/null 2>&1 || true
fi
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APPS_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$HICOLOR_DIR" >/dev/null 2>&1 || true
fi
if command -v kbuildsycoca6 >/dev/null 2>&1; then
    kbuildsycoca6 >/dev/null 2>&1 || true
elif command -v kbuildsycoca5 >/dev/null 2>&1; then
    kbuildsycoca5 >/dev/null 2>&1 || true
fi
if [[ -n "${DBUS_SESSION_BUS_ADDRESS:-}" ]] && command -v dbus-send >/dev/null 2>&1; then
    dbus-send --session --type=signal /KIconLoader org.kde.KIconLoader.iconChanged int32:0 >/dev/null 2>&1 || true
fi

echo "MithrilZip has been removed from user directories. User configuration was not deleted."
EOF
chmod 0755 "$STAGE_DIR/uninstall.sh"

TARBALL_OUT="$DIST_DIR/${PKG_NAME}.tar.gz"
tar -C "$WORK_DIR" -czf "$TARBALL_OUT" "$PKG_NAME"
echo "Created portable tarball: $TARBALL_OUT"

# ------------------------------------------------------------------------------
# 2. Universal AppImage (MithrilZip-<version>-linux-x64.AppImage)
# ------------------------------------------------------------------------------
TOOLS_CACHE="$PROJECT_ROOT/.tools/appimagetool"
APPIMAGETOOL_PATH="$TOOLS_CACHE/$APPIMAGETOOL_NAME"
mkdir -p "$TOOLS_CACHE"

verify_sha256() {
    local file="$1"
    local expected="$2"
    printf '%s  %s\n' "$expected" "$file" | sha256sum -c --status -
}

if [[ ! -f "$APPIMAGETOOL_PATH" ]] || ! verify_sha256 "$APPIMAGETOOL_PATH" "$APPIMAGETOOL_SHA256"; then
    tmp_tool="$(mktemp "$TOOLS_CACHE/.${APPIMAGETOOL_NAME}.XXXXXX")"
    curl --proto '=https' --tlsv1.2 --fail --silent --show-error --location \
        -o "$tmp_tool" "$APPIMAGETOOL_URL"
    if ! verify_sha256 "$tmp_tool" "$APPIMAGETOOL_SHA256"; then
        rm -f "$tmp_tool"
        echo "ERROR: SHA-256 mismatch for ${APPIMAGETOOL_NAME}." >&2
        exit 1
    fi
    chmod 0755 "$tmp_tool"
    mv -f "$tmp_tool" "$APPIMAGETOOL_PATH"
fi
verify_sha256 "$APPIMAGETOOL_PATH" "$APPIMAGETOOL_SHA256"
chmod 0755 "$APPIMAGETOOL_PATH"

APPDIR="$WORK_DIR/MithrilZip.AppDir"
mkdir -p \
    "$APPDIR/usr/bin/engine" \
    "$APPDIR/usr/share/applications" \
    "$APPDIR/usr/share/licenses/mithrilzip" \
    "$APPDIR/usr/share/icons/hicolor/48x48/apps" \
    "$APPDIR/usr/share/icons/hicolor/128x128/apps" \
    "$APPDIR/usr/share/icons/hicolor/256x256/apps"

install -m 0755 "$BINARY" "$APPDIR/usr/bin/mithrilzip"
install -m 0755 "$SEVENZIP_BIN" "$APPDIR/usr/bin/engine/7zz"
install -m 0644 "$SEVENZIP_LICENSE" "$APPDIR/usr/bin/engine/License.txt"
install -m 0644 "$PROJECT_ROOT/LICENSE" "$APPDIR/usr/share/licenses/mithrilzip/LICENSE"
install -m 0644 "$PROJECT_ROOT/TRADEMARKS.md" "$APPDIR/usr/share/licenses/mithrilzip/TRADEMARKS.md"
install -m 0644 "$PROJECT_ROOT/THIRD_PARTY_LICENSES.md" "$APPDIR/usr/share/licenses/mithrilzip/THIRD_PARTY_LICENSES.md"
install -m 0644 "$PROJECT_ROOT/integration/linux/mithrilzip.desktop" "$APPDIR/usr/share/applications/mithrilzip.desktop"
install -m 0644 "$PROJECT_ROOT/integration/linux/mithrilzip.desktop" "$APPDIR/mithrilzip.desktop"
install -m 0644 "$ICONS_DIR/apps/48x48/mithrilzip.png" "$APPDIR/usr/share/icons/hicolor/48x48/apps/mithrilzip.png"
install -m 0644 "$ICONS_DIR/apps/128x128/mithrilzip.png" "$APPDIR/usr/share/icons/hicolor/128x128/apps/mithrilzip.png"
install -m 0644 "$ICONS_DIR/apps/256x256/mithrilzip.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/mithrilzip.png"
install -m 0644 "$ASSETS_SRC/mithrilzip.png" "$APPDIR/mithrilzip.png"
install -m 0644 "$ASSETS_SRC/mithrilzip.png" "$APPDIR/.DirIcon"

cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/mithrilzip" "$@"
EOF
chmod 0755 "$APPDIR/AppRun"

APPIMAGE_OUT="$DIST_DIR/${PKG_NAME}.AppImage"
rm -f "$APPIMAGE_OUT"
if ! ARCH=x86_64 "$APPIMAGETOOL_PATH" --appimage-extract-and-run --no-appstream --comp zstd "$APPDIR" "$APPIMAGE_OUT"; then
    echo "WARNING: appimagetool --comp zstd failed; retrying with default compression." >&2
    rm -f "$APPIMAGE_OUT"
    ARCH=x86_64 "$APPIMAGETOOL_PATH" --appimage-extract-and-run --no-appstream "$APPDIR" "$APPIMAGE_OUT"
fi
chmod 0755 "$APPIMAGE_OUT"
echo "Created AppImage: $APPIMAGE_OUT"

(
    cd "$DIST_DIR"
    sha256sum "${PKG_NAME}.tar.gz" "${PKG_NAME}.AppImage" > SHA256SUMS-linux.txt
)
cat "$DIST_DIR/SHA256SUMS-linux.txt"
