#!/usr/bin/env bash
# Installs Vulkan Paint into a local prefix (default: ~/.local).
#
#   scripts/install-local.sh                 # build (if needed) and install
#   PREFIX=/tmp/vpaint scripts/install-local.sh
#   scripts/install-local.sh --uninstall     # remove this installer's files
#
# No root required; every install step is best effort and does not abort when
# system tools (update-desktop-database and so on) are missing.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd -P)
PREFIX=${PREFIX:-"$HOME/.local"}
APP_ID=vpaint
if ! command -v realpath >/dev/null 2>&1; then
    echo "Error: realpath (GNU coreutils) is required to validate PREFIX." >&2
    exit 1
fi
# Reject a symlinked prefix before realpath resolves it away. Otherwise
# PREFIX=/tmp/link installs into the link target and reports that target.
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
CARGO_PACKAGE=vpaint-app
PLUGIN_PACKAGE=vpaint-plugin-ascii-wake

settings_dir() {
    if [ -n "${XDG_CONFIG_HOME:-}" ]; then
        printf '%s\n' "${XDG_CONFIG_HOME%/}/vpaint"
    elif [ -n "${HOME:-}" ]; then
        printf '%s\n' "$HOME/.config/vpaint"
    fi
}

path_is_inside() {
    local child=$1 parent=$2 parent_len
    [ -n "$child" ] && [ -n "$parent" ] || return 1
    parent_len=${#parent}
    [ "${#child}" -ge "$parent_len" ] || return 1
    [ "${child:0:parent_len}" = "$parent" ] || return 1
    [ "$child" = "$parent" ] && return 0
    [ "${child:parent_len:1}" = "/" ]
}

reject_unsafe_prefix() {
    local settings
    if [ "${EUID:-1}" -eq 0 ]; then
        echo "Error: Refusing to run as root. Vulkan Paint installs user-local; do not use sudo." >&2
        exit 1
    fi
    case "$PREFIX" in
        ""|*$'\n'*|*$'\r'*|*settings.json*)
            echo "Error: Refusing unsafe installation prefix." >&2
            exit 2
            ;;
    esac
    settings=$(settings_dir || true)
    if [ -n "$settings" ] && path_is_inside "$PREFIX" "$settings"; then
        echo "Error: Refusing to install inside the settings directory ($settings)." >&2
        exit 2
    fi
}

# install(1) follows a symlinked parent. A prefix/share -> elsewhere link
# would write desktop files outside PREFIX and still print success.
refuse_symlink_components() {
    local path=$1
    local cursor part rest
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
    cursor=$PREFIX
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

ensure_dir() {
    local dir=$1
    local resolved
    refuse_symlink_components "$dir"
    install -d -m 0755 -- "$dir"
    if [ -L "$dir" ] || [ ! -d "$dir" ]; then
        echo "Error: installation directory is missing or is a symlink: $dir" >&2
        exit 1
    fi
    resolved=$(realpath -e -- "$dir") || { echo "Error: cannot resolve $dir" >&2; exit 1; }
    if [ "$resolved" != "$dir" ]; then
        echo "Error: directory escaped the prefix: $dir -> $resolved" >&2
        exit 1
    fi
}

install_regular() {
    local mode=$1
    local src=$2
    local dest=$3
    local resolved
    refuse_symlink_components "$dest"
    if [ -L "$dest" ]; then
        echo "Error: refusing to replace a symlink: $dest" >&2
        exit 1
    fi
    install -m "$mode" -- "$src" "$dest"
    if [ -L "$dest" ] || [ ! -f "$dest" ]; then
        echo "Error: installed path is not a regular file: $dest" >&2
        exit 1
    fi
    resolved=$(realpath -e -- "$dest") || { echo "Error: cannot resolve $dest" >&2; exit 1; }
    if [ "$resolved" != "$dest" ]; then
        echo "Error: installed file escaped the prefix: $dest -> $resolved" >&2
        exit 1
    fi
}

prefix_is_user_data() {
    local data share
    if [ -n "${XDG_DATA_HOME:-}" ]; then
        data=$(realpath -m -- "${XDG_DATA_HOME%/}")
    elif [ -n "${HOME:-}" ]; then
        data=$(realpath -m -- "$HOME/.local/share")
    else
        return 1
    fi
    share=$(realpath -m -- "$PREFIX/share")
    [ "$share" = "$data" ]
}

# Record the installed commit and checkout path for update.sh --check and
# vpaint's startup update notice. Best effort: tarball installs without git
# still work, but have no update check.
write_install_metadata() {
    command -v git >/dev/null 2>&1 || return 0
    git -C "$REPO_ROOT" rev-parse --is-inside-work-tree >/dev/null 2>&1 || return 0
    command -v sha256sum >/dev/null 2>&1 || return 0
    case "$REPO_ROOT" in *$'\n'*|*$'\r'*) return 0 ;; esac
    source_recorded=$(realpath -e -- "$REPO_ROOT" 2>/dev/null || true)
    case "$source_recorded" in ""|*$'\n'*|*$'\r'*) return 0 ;; esac
    commit=$(git -C "$REPO_ROOT" rev-parse HEAD 2>/dev/null || true)
    case "$commit" in ""|*[!0-9a-f]*) return 0 ;; esac
    [ "${#commit}" -eq 40 ] || return 0
    version=$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "$REPO_ROOT/Cargo.toml" | head -n 1)
    case "$version" in ""|*[!0-9A-Za-z.+_-]*) return 0 ;; esac
    branch=$(git -C "$REPO_ROOT" symbolic-ref --quiet --short HEAD 2>/dev/null || true)
    case "$branch" in ""|*[!0-9A-Za-z._/-]*) branch=unknown ;; esac
    sha=$(sha256sum "$PREFIX/lib/$APP_ID/$BIN_NAME" 2>/dev/null | awk '{ print $1; exit }')
    case "$sha" in *[!0-9a-f]*) return 0 ;; esac
    [ "${#sha}" -eq 64 ] || return 0
    now=$(date -u +%Y-%m-%dT%H:%M:%SZ 2>/dev/null || printf 'unknown')
    case "$now" in *[!0-9A-Za-z:._TZ-]*) now=unknown ;; esac
    dir="$PREFIX/lib/$APP_ID"
    refuse_symlink_components "$dir/installed.marker"
    refuse_symlink_components "$dir/source-checkout"
    if [ -L "$dir/installed.marker" ] || [ -L "$dir/source-checkout" ]; then
        echo "Error: refusing to write install metadata through a symlink." >&2
        exit 1
    fi
    marker_tmp=$(mktemp "$dir/.vpaint-marker.XXXXXX" 2>/dev/null) || return 0
    if cat > "$marker_tmp" <<EOF
marker_version=1
version=$version
commit=$commit
branch=$branch
binary_sha256=$sha
installed_at=$now
EOF
    then
        chmod 0644 -- "$marker_tmp" 2>/dev/null || true
        if ! mv -T -- "$marker_tmp" "$dir/installed.marker" 2>/dev/null; then
            rm -f -- "$marker_tmp"
            return 0
        fi
    else
        rm -f -- "$marker_tmp"
        return 0
    fi
    source_tmp=$(mktemp "$dir/.vpaint-source.XXXXXX" 2>/dev/null) || return 0
    if printf '%s\n' "$source_recorded" > "$source_tmp" 2>/dev/null; then
        chmod 0644 -- "$source_tmp" 2>/dev/null || true
        mv -T -- "$source_tmp" "$dir/source-checkout" 2>/dev/null || rm -f -- "$source_tmp"
    else
        rm -f -- "$source_tmp"
    fi
}

usage() {
    cat <<EOF
Usage: $0 [--uninstall] [--help]

  --uninstall   Removes the files installed by this script.
  --help        This help.

Environment:
  PREFIX        Installation prefix (default: \$HOME/.local)
EOF
}

if [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
    usage
    exit 0
fi
if [ "$#" -gt 0 ] && [ "${1:-}" != "--uninstall" ]; then
    echo "Error: unknown argument: $1" >&2
    usage >&2
    exit 2
fi
reject_unsafe_prefix
if [ "${1:-}" = "--uninstall" ]; then
    exec env PREFIX="$PREFIX" "$SCRIPT_DIR/uninstall-local.sh"
fi

if ! command -v cargo >/dev/null 2>&1; then
    echo "Error: cargo is not on PATH (install the Rust toolchain)." >&2
    exit 1
fi

BIN_SRC="$REPO_ROOT/target/release/$BIN_NAME"
PLUGIN_SRC="$REPO_ROOT/target/release/libvpaint_plugin_ascii_wake.so"
# A missing or stale binary uses the same locked Cargo path as the
# root installer.
NEEDS_BUILD=0
if [ ! -x "$BIN_SRC" ]; then
    NEEDS_BUILD=1
else
    NEWER=$(find "$REPO_ROOT/crates" "$REPO_ROOT/plugins" "$REPO_ROOT/assets" "$REPO_ROOT/packaging" \
        "$REPO_ROOT/Cargo.toml" "$REPO_ROOT/Cargo.lock" "$REPO_ROOT/rust-toolchain.toml" \
        -newer "$BIN_SRC" -print -quit 2>/dev/null || true)
    if [ -n "$NEWER" ]; then
        NEEDS_BUILD=1
    fi
fi
# The binary can be newer than plugin sources while the plugin artifact is
# still the previous build. Compare the artifact itself, not only the app binary.
if [ -f "$PLUGIN_SRC" ] && [ -d "$REPO_ROOT/plugins/vpaint-plugin-ascii-wake" ]; then
    PLUGIN_NEWER=$(find "$REPO_ROOT/plugins/vpaint-plugin-ascii-wake" \
        -newer "$PLUGIN_SRC" -print -quit 2>/dev/null || true)
    if [ -n "$PLUGIN_NEWER" ]; then
        NEEDS_BUILD=1
    fi
fi
if [ "$NEEDS_BUILD" -eq 1 ]; then
    [ -f "$REPO_ROOT/Cargo.lock" ] \
        || { echo "Error: Cargo.lock is missing; a --locked release build is not possible." >&2; exit 1; }
    echo "[install] Building release binary ($CARGO_PACKAGE, --locked)…"
    ( cd "$REPO_ROOT" && cargo fetch --locked && cargo build --release --locked -p "$CARGO_PACKAGE" -p "$PLUGIN_PACKAGE" )
fi
if [ ! -f "$PLUGIN_SRC" ]; then
    ( cd "$REPO_ROOT" && cargo fetch --locked && cargo build --release --locked -p "$PLUGIN_PACKAGE" )
fi
if [ ! -x "$BIN_SRC" ]; then
    echo "Error: release binary not found: $BIN_SRC" >&2
    exit 1
fi
for required in \
    "$PLUGIN_SRC" \
    "$REPO_ROOT/assets/vpaint.svg" \
    "$REPO_ROOT/assets/vpaint.png" \
    "$REPO_ROOT/packaging/vpaint.desktop" \
    "$REPO_ROOT/packaging/vpaint-context.desktop" \
    "$REPO_ROOT/packaging/vpaint-mime.xml" \
    "$REPO_ROOT/packaging/vpaint.thumbnailer"
do
    if [ ! -f "$required" ]; then
        echo "Error: package file missing: $required" >&2
        exit 1
    fi
done

ensure_dir "$PREFIX/bin"
ensure_dir "$PREFIX/lib/$APP_ID"
ensure_dir "$PREFIX/share/applications"
ensure_dir "$PREFIX/share/icons/hicolor/scalable/apps"
ensure_dir "$PREFIX/share/icons/hicolor/512x512/apps"
ensure_dir "$PREFIX/share/mime/packages"
ensure_dir "$PREFIX/share/thumbnailers"
ensure_dir "$PREFIX/share/kio/servicemenus"
ensure_dir "$PREFIX/share/vpaint/plugins"

echo "[install] Binary -> $PREFIX/lib/$APP_ID/$BIN_NAME"
install_regular 0755 "$BIN_SRC" "$PREFIX/lib/$APP_ID/$BIN_NAME"
ln -sfn "../lib/$APP_ID/$BIN_NAME" "$PREFIX/bin/$BIN_NAME"
echo "[install] ASCII Wake plugin -> $PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so"
install_regular 0755 "$PLUGIN_SRC" "$PREFIX/share/vpaint/plugins/libvpaint_plugin_ascii_wake.so"
if [ -f "$REPO_ROOT/update.sh" ] && [ ! -L "$REPO_ROOT/update.sh" ]; then
    echo "[install] Updater -> $PREFIX/lib/$APP_ID/update.sh"
    install_regular 0755 "$REPO_ROOT/update.sh" "$PREFIX/lib/$APP_ID/update.sh"
fi

echo "[install] Icon -> $PREFIX/share/icons/hicolor/scalable/apps/vpaint.svg"
install_regular 0644 "$REPO_ROOT/assets/vpaint.svg" \
    "$PREFIX/share/icons/hicolor/scalable/apps/vpaint.svg"
install_regular 0644 "$REPO_ROOT/assets/vpaint.png" \
    "$PREFIX/share/icons/hicolor/512x512/apps/vpaint.png"

echo "[install] Desktop file -> $PREFIX/share/applications/vpaint.desktop"
install_regular 0644 "$REPO_ROOT/packaging/vpaint.desktop" \
    "$PREFIX/share/applications/vpaint.desktop"

echo "[install] KDE context menu -> $PREFIX/share/kio/servicemenus/vpaint-context.desktop"
# KDE refuses user-owned service-menu files without the executable flag
# ("not owned by root and executable flag not set").
install_regular 0755 "$REPO_ROOT/packaging/vpaint-context.desktop" \
    "$PREFIX/share/kio/servicemenus/vpaint-context.desktop"

echo "[install] MIME database -> $PREFIX/share/mime/packages/vpaint.xml"
install_regular 0644 "$REPO_ROOT/packaging/vpaint-mime.xml" \
    "$PREFIX/share/mime/packages/vpaint.xml"

echo "[install] Thumbnailer -> $PREFIX/share/thumbnailers/vpaint.thumbnailer"
install_regular 0644 "$REPO_ROOT/packaging/vpaint.thumbnailer" \
    "$PREFIX/share/thumbnailers/vpaint.thumbnailer"

# Caches/Registrierungen: best effort, nie fatal.
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi
if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database "$PREFIX/share/mime" >/dev/null 2>&1 || true
fi
# Thumbnailer caches: best effort (gdk-pixbuf thumbnailers reread the MIME cache).
if command -v gdk-pixbuf-thumbnailer >/dev/null 2>&1; then
    : # no separate cache command needed; the MIME update above is enough
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi
# User-session tools write outside PREFIX (KSyCoCa cache, mimeapps.list).
# Run them only when this prefix is the user data dir the desktop will see.
# A PREFIX=/tmp install must not change the host session or the default handler.
if prefix_is_user_data; then
    if command -v kbuildsycoca6 >/dev/null 2>&1; then
        kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
    elif command -v kbuildsycoca5 >/dev/null 2>&1; then
        kbuildsycoca5 --noincremental >/dev/null 2>&1 || true
    fi
    if command -v xdg-mime >/dev/null 2>&1; then
        xdg-mime default vpaint.desktop application/x-vpaint >/dev/null 2>&1 || true
    fi
fi
# Only record metadata after every owned file copy has succeeded. A failed
# install must not leave an "installed" marker for a partial installation.
write_install_metadata

echo
echo "Vulkan Paint installed at: $PREFIX"
echo "  Start:    $PREFIX/bin/$BIN_NAME [FILE]"
case ":$PATH:" in
    *":$PREFIX/bin:"*) ;;
    *)
        echo "  Note:  $PREFIX/bin is not on PATH — add it if needed:"
        echo "            export PATH=\"$PREFIX/bin:\$PATH\""
        ;;
esac
echo "  Files:  desktop/MIME/thumbnailer under $PREFIX/share, binary under $PREFIX/lib/$APP_ID"
echo "  Remove: PREFIX=\"$PREFIX\" $SCRIPT_DIR/install-local.sh --uninstall"
