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
if [ -L "$PREFIX" ]; then
    echo "Error: refusing symlinked installation prefix: $PREFIX" >&2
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

# rm follows a symlinked parent. Refuse before deleting so a prefix/share
# link cannot remove a same-named file outside PREFIX.
refuse_symlink_components() {
    path=$1
    cursor=$PREFIX
    [ -n "$path" ] || { echo "Error: refusing an empty path." >&2; exit 1; }
    if [ -L "$PREFIX" ]; then
        echo "Error: refusing symlinked installation prefix: $PREFIX" >&2
        exit 1
    fi
    case "$path" in
        "$PREFIX"|"$PREFIX"/*) ;;
        *)
            echo "Error: refusing path outside prefix: $path" >&2
            exit 1
            ;;
    esac
    if [ "$path" = "$PREFIX" ]; then
        return 0
    fi
    rest=${path#"$PREFIX"/}
    while [ -n "$rest" ]; do
        part=${rest%%/*}
        [ -n "$part" ] || { echo "Error: refusing an empty path component in $path" >&2; exit 1; }
        cursor="$cursor/$part"
        if [ -L "$cursor" ]; then
            echo "Error: refusing symlinked path component: $cursor" >&2
            exit 1
        fi
        case "$rest" in
            */*) rest=${rest#*/} ;;
            *) rest="" ;;
        esac
    done
}

remove_file() {
    path=$1
    if [ -L "$path" ]; then
        # The path itself is a symlink. Unlink it; do not follow.
        rm -f -- "$path"
        echo "[uninstall] removed symlink: $path"
        return 0
    fi
    if [ -e "$path" ]; then
        refuse_symlink_components "$path"
        resolved=$(realpath -e -- "$path") || { echo "Error: cannot resolve $path" >&2; exit 1; }
        case "$resolved" in
            "$PREFIX"|"$PREFIX"/*) ;;
            *)
                echo "Error: refusing to remove a file outside prefix: $path -> $resolved" >&2
                exit 1
                ;;
        esac
        rm -f -- "$path"
        echo "[uninstall] removed: $path"
    fi
}

# Refuse escaped paths before deleting anything, so a later symlink cannot
# leave a half-removed prefix after an earlier file was already unlinked.
for uninstall_path in \
    "$PREFIX/bin/$BIN_NAME" \
    "$PREFIX/lib/$APP_ID/$BIN_NAME" \
    "$PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so" \
    "$PREFIX/lib/$APP_ID/$BIN_NAME.prev" \
    "$PREFIX/lib/$APP_ID/installed.marker" \
    "$PREFIX/lib/$APP_ID/installed.marker.prev" \
    "$PREFIX/lib/$APP_ID/source-checkout" \
    "$PREFIX/lib/$APP_ID/update.sh" \
    "$PREFIX/share/icons/hicolor/scalable/apps/vpaint.svg" \
    "$PREFIX/share/icons/hicolor/512x512/apps/vpaint.png" \
    "$PREFIX/share/applications/vpaint.desktop" \
    "$PREFIX/share/kio/servicemenus/vpaint-context.desktop" \
    "$PREFIX/share/mime/packages/vpaint.xml" \
    "$PREFIX/share/thumbnailers/vpaint.thumbnailer"
do
    # A symlink at the final path is unlinked, not followed. Every other
    # existing or missing owned path must still have no symlinked parent.
    if [ -L "$uninstall_path" ]; then
        continue
    fi
    refuse_symlink_components "$uninstall_path"
done
unset uninstall_path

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

# Caches under PREFIX are best effort. KSyCoCa is the user session cache;
# only rebuild it when this prefix is the user data dir.
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi
if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database "$PREFIX/share/mime" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi
user_data=""
if [ -n "${XDG_DATA_HOME:-}" ]; then
    user_data=$(realpath -m -- "${XDG_DATA_HOME%/}")
elif [ -n "${HOME:-}" ]; then
    user_data=$(realpath -m -- "$HOME/.local/share")
fi
if [ -n "$user_data" ] && [ "$(realpath -m -- "$PREFIX/share")" = "$user_data" ]; then
    if command -v kbuildsycoca6 >/dev/null 2>&1; then
        kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
    elif command -v kbuildsycoca5 >/dev/null 2>&1; then
        kbuildsycoca5 --noincremental >/dev/null 2>&1 || true
    fi
fi

echo
echo "Removed Vulkan Paint from $PREFIX (own files only)."
