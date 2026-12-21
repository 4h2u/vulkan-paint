#!/usr/bin/env bash
# Removes the files installed by scripts/install-local.sh.
#
#   PREFIX=/tmp/vpaint scripts/uninstall-local.sh
#   scripts/install-local.sh --uninstall        # same effect
#
# Removes only this installer's own files; foreign contents in the
# destination directories are left untouched (emptied directories are removed
# only when they are empty). Cache updates are best effort.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PREFIX=${PREFIX:-"$HOME/.local"}
APP_ID=vpaint
if ! command -v realpath >/dev/null 2>&1; then
    echo "Error: realpath (GNU coreutils) is required to validate PREFIX." >&2
    exit 1
fi
PREFIX=$(realpath -m -- "$PREFIX") || { echo "Error: invalid installation prefix." >&2; exit 2; }
case "$PREFIX" in
    ""|"/")
        echo "Error: invalid installation prefix (root directory): '$PREFIX'." >&2
        exit 2
        ;;
esac
BIN_NAME=vpaint

if [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
    cat <<EOF
Usage: $0 [--help]
Removes Vulkan Paint from PREFIX (default: \$HOME/.local).
EOF
    exit 0
fi
if [ "$#" -gt 0 ]; then
    echo "Error: unknown argument: $1" >&2
    exit 2
fi

remove_file() {
    path=$1
    if [ -e "$path" ] || [ -L "$path" ]; then
        rm -f -- "$path"
        echo "[uninstall] removed: $path"
    fi
}

remove_file "$PREFIX/bin/$BIN_NAME"
remove_file "$PREFIX/lib/$APP_ID/$BIN_NAME"
remove_file "$PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so"
rmdir "$PREFIX/share/vpaint/plugins" 2>/dev/null || true
rmdir "$PREFIX/share/vpaint" 2>/dev/null || true
# Files owned by update.sh. Removed only when they are the path itself
# (a symlink is unlinked, not followed).
remove_file "$PREFIX/lib/$APP_ID/$BIN_NAME.prev"
remove_file "$PREFIX/lib/$APP_ID/installed.marker"
remove_file "$PREFIX/lib/$APP_ID/installed.marker.prev"
remove_file "$PREFIX/lib/$APP_ID/source-checkout"
remove_file "$PREFIX/lib/$APP_ID/update.sh"
if [ -d "$PREFIX/lib/$APP_ID/.update.lockdir" ] && [ ! -L "$PREFIX/lib/$APP_ID/.update.lockdir" ]; then
    rmdir "$PREFIX/lib/$APP_ID/.update.lockdir" 2>/dev/null || true
fi
rmdir "$PREFIX/lib/$APP_ID" 2>/dev/null || true
remove_file "$PREFIX/share/icons/hicolor/scalable/apps/vpaint.svg"
remove_file "$PREFIX/share/icons/hicolor/512x512/apps/vpaint.png"
remove_file "$PREFIX/share/applications/vpaint.desktop"
remove_file "$PREFIX/share/kio/servicemenus/vpaint-context.desktop"
remove_file "$PREFIX/share/mime/packages/vpaint.xml"
remove_file "$PREFIX/share/thumbnailers/vpaint.thumbnailer"

# Clean up only empty directories that this installer created.
rmdir "$PREFIX/share/icons/hicolor/scalable/apps" 2>/dev/null || true
rmdir "$PREFIX/share/icons/hicolor/scalable" 2>/dev/null || true
rmdir "$PREFIX/share/icons/hicolor/512x512/apps" 2>/dev/null || true
rmdir "$PREFIX/share/icons/hicolor/512x512" 2>/dev/null || true
rmdir "$PREFIX/share/applications" 2>/dev/null || true
rmdir "$PREFIX/share/kio/servicemenus" 2>/dev/null || true
rmdir "$PREFIX/share/kio" 2>/dev/null || true
rmdir "$PREFIX/share/thumbnailers" 2>/dev/null || true

# Caches/Registrierungen: best effort, nie fatal.
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi
if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database "$PREFIX/share/mime" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v kbuildsycoca6 >/dev/null 2>&1; then
    kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
elif command -v kbuildsycoca5 >/dev/null 2>&1; then
    kbuildsycoca5 --noincremental >/dev/null 2>&1 || true
fi

echo
echo "Removed Vulkan Paint from $PREFIX (own files only)."
