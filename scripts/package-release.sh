#!/usr/bin/env bash
# Builds a Vulkan Paint release tarball.
#
#   scripts/package-release.sh            # build release + tarball + SHA256
#   scripts/package-release.sh --help     # help
#   SKIP_BUILD=1 scripts/package-release.sh   # use the existing release binary
#
# Creates:
#   dist/vpaint-<version>-x86_64-linux/          (unpacked layout)
#   dist/vpaint-<version>-x86_64-linux.tar.gz
#   dist/vpaint-<version>-x86_64-linux.tar.gz.sha256
#
# No files are downloaded; missing tools/files produce
# clear errors. All paths are quoted (no shell injection).
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
DIST=${DIST:-"$REPO_ROOT/dist"}
APP_NAME=vpaint
TARGET_TRIPLE=x86_64-linux
CARGO=${CARGO:-cargo}
SKIP_BUILD=${SKIP_BUILD:-0}

usage() {
    cat <<USAGE
Usage: $0 [--help]

Builds the release binary (cargo build --release -p vpaint-app) and packs
dist/$APP_NAME-<version>-$TARGET_TRIPLE/ plus .tar.gz and .sha256.

Environment:
  DIST         Zielverzeichnis (Default: dist/)
  CARGO        cargo-Binary (Default: cargo)
  SKIP_BUILD   1 = use the existing target/release/$APP_NAME
  VERSION      Override the version (default: from Cargo.toml)

No files are downloaded.
USAGE
}

if [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
    usage
    exit 0
fi
if [ "$#" -gt 0 ]; then
    echo "Error: unknown argument: $1" >&2
    usage >&2
    exit 2
fi

fail() {
    echo "Error: $*" >&2
    exit 1
}

trap 'echo "Error: package-release.sh failed at line $LINENO." >&2' ERR

command -v "$CARGO" >/dev/null 2>&1 || fail "cargo not found ($CARGO)."
command -v tar >/dev/null 2>&1 || fail "tar not found."
command -v sha256sum >/dev/null 2>&1 || fail "sha256sum not found."

VERSION=${VERSION:-$(awk -F'"' '/^version = / { print $2; exit }' "$REPO_ROOT/Cargo.toml")}
[ -n "$VERSION" ] || fail "Version could not be read from Cargo.toml."
case "$VERSION" in
    *[!0-9A-Za-z.+_-]*)
        fail "Invalid version: $VERSION (only letters, digits, . + _ - are allowed)."
        ;;
esac

for required in \
    "$REPO_ROOT/README.md" \
    "$REPO_ROOT/assets/vpaint.svg" \
    "$REPO_ROOT/assets/LICENSES.txt" \
    "$REPO_ROOT/packaging/appimage/vpaint.desktop" \
    "$REPO_ROOT/packaging/vpaint-mime.xml" \
    "$REPO_ROOT/packaging/vpaint.thumbnailer" \
    "$REPO_ROOT/packaging/flatpak/org.vpaint.VulkanPaint.metainfo.xml"
do
    [ -f "$required" ] || fail "Package file missing: $required"
done

if [ "$SKIP_BUILD" = "1" ]; then
    BIN="$REPO_ROOT/target/release/$APP_NAME"
    [ -x "$BIN" ] || fail "SKIP_BUILD=1, but the release binary is missing: $BIN"
else
    echo "[release] Building release binary ($CARGO build --release -p vpaint-app)…"
    ( cd "$REPO_ROOT" && "$CARGO" build --release -p vpaint-app )
    BIN="$REPO_ROOT/target/release/$APP_NAME"
    [ -x "$BIN" ] || fail "Release binary not found: $BIN"
fi

STAGE="$DIST/$APP_NAME-$VERSION-$TARGET_TRIPLE"
echo "[release] Erzeuge Layout: $STAGE"
rm -rf "$STAGE"
install -d -m 0755 \
    "$STAGE/bin" \
    "$STAGE/share/applications" \
    "$STAGE/share/icons/hicolor/scalable/apps" \
    "$STAGE/share/mime/packages" \
    "$STAGE/share/metainfo" \
    "$STAGE/share/thumbnailers" \
    "$STAGE/share/doc/$APP_NAME"

install -m 0755 "$BIN" "$STAGE/bin/$APP_NAME"
install -m 0644 "$REPO_ROOT/README.md" "$STAGE/README.md"
install -m 0644 "$REPO_ROOT/assets/LICENSES.txt" "$STAGE/LICENSES-thirdparty.txt"
install -m 0644 "$REPO_ROOT/assets/vpaint.svg" \
    "$STAGE/share/icons/hicolor/scalable/apps/$APP_NAME.svg"
install -m 0644 "$REPO_ROOT/packaging/appimage/vpaint.desktop" \
    "$STAGE/share/applications/$APP_NAME.desktop"
install -m 0644 "$REPO_ROOT/packaging/vpaint-mime.xml" \
    "$STAGE/share/mime/packages/$APP_NAME.xml"
install -m 0644 "$REPO_ROOT/packaging/vpaint.thumbnailer" \
    "$STAGE/share/thumbnailers/$APP_NAME.thumbnailer"
install -m 0644 "$REPO_ROOT/packaging/flatpak/org.vpaint.VulkanPaint.metainfo.xml" \
    "$STAGE/share/metainfo/org.vpaint.VulkanPaint.metainfo.xml"

# Project license: carry over GPL-2.0-or-later and THIRD-PARTY.md.
if [ -f "$REPO_ROOT/LICENSE" ]; then
    install -m 0644 "$REPO_ROOT/LICENSE" "$STAGE/LICENSE"
else
    fail "LICENSE is missing from the repository"
fi
if [ -f "$REPO_ROOT/THIRD-PARTY.md" ]; then
    install -m 0644 "$REPO_ROOT/THIRD-PARTY.md" "$STAGE/THIRD-PARTY.md"
fi

SELECTED_DOCS="HOTKEYS PACKAGING PORTABLE PLUGINS THUMBNAILER TABS EFFECTS"
for doc in $SELECTED_DOCS; do
    source_doc="$REPO_ROOT/docs/$doc.md"
    [ -f "$source_doc" ] || fail "Documentation is missing: $source_doc"
    install -m 0644 "$source_doc" "$STAGE/share/doc/$APP_NAME/$doc.md"
done

{
    printf 'name=%s\n' "$APP_NAME"
    printf 'version=%s\n' "$VERSION"
    printf 'target=%s\n' "$TARGET_TRIPLE"
    printf 'built=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
    if git -C "$REPO_ROOT" rev-parse --short HEAD >/dev/null 2>&1; then
        printf 'commit=%s\n' "$(git -C "$REPO_ROOT" rev-parse --short HEAD)"
    else
        printf 'commit=unknown\n'
    fi
} > "$STAGE/VERSION"
chmod 0644 "$STAGE/VERSION"

install -d -m 0755 "$DIST"
ARCHIVE="$DIST/$APP_NAME-$VERSION-$TARGET_TRIPLE.tar.gz"
echo "[release] Erzeuge Tarball: $ARCHIVE"
tar -C "$DIST" -czf "$ARCHIVE" "$APP_NAME-$VERSION-$TARGET_TRIPLE"
sha256sum "$ARCHIVE" | sed "s|$DIST/||" > "$ARCHIVE.sha256"

echo "[release] Fertig:"
echo "  $STAGE"
echo "  $ARCHIVE"
echo "  $ARCHIVE.sha256"
