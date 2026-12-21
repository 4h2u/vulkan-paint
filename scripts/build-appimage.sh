#!/usr/bin/env bash
# Builds an AppImage distribution of Vulkan Paint.
#
#   scripts/build-appimage.sh                 # build release + AppImage
#   scripts/build-appimage.sh --help          # help
#
# Requirements: cargo, linuxdeploy and appimagetool on PATH (or via
# LINUXDEPLOY=/path/linuxdeploy APPIMAGETOOL=/path/appimagetool). No tools
# or libraries are downloaded; missing tools cause
# a clear error.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
DIST=${DIST:-"$REPO_ROOT/dist"}
APPDIR=${APPDIR:-"$REPO_ROOT/build/AppDir"}
ARCH=${ARCH:-x86_64}
CARGO=${CARGO:-cargo}

usage() {
    cat <<USAGE
Usage: $0 [--help]

Builds target/release/vpaint, creates $APPDIR and packages
$DIST/VulkanPaint-$ARCH.AppImage.

Environment:
  CARGO         cargo-Binary           (Default: cargo)
  LINUXDEPLOY   linuxdeploy binary     (default: from PATH)
  APPIMAGETOOL  appimagetool binary    (default: from PATH)
  DIST          Ausgabeverzeichnis     (Default: dist/)
  APPDIR        AppDir directory       (default: build/AppDir)
  ARCH          Zielarchitektur        (Default: x86_64)

No tools are downloaded.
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

trap 'echo "Error: build-appimage.sh failed at line $LINENO." >&2' ERR

command -v "$CARGO" >/dev/null 2>&1 || fail "cargo not found ($CARGO). Install the Rust toolchain."

LINUXDEPLOY=${LINUXDEPLOY:-$(command -v linuxdeploy 2>/dev/null || true)}
[ -n "$LINUXDEPLOY" ] || fail "linuxdeploy not found. Install linuxdeploy or set LINUXDEPLOY=/path/linuxdeploy (no auto-download)."
[ -x "$LINUXDEPLOY" ] || fail "LINUXDEPLOY is not executable: $LINUXDEPLOY"

APPIMAGETOOL=${APPIMAGETOOL:-$(command -v appimagetool 2>/dev/null || true)}
[ -n "$APPIMAGETOOL" ] || fail "appimagetool not found. Install appimagetool or set APPIMAGETOOL=/path/appimagetool (no auto-download)."
[ -x "$APPIMAGETOOL" ] || fail "APPIMAGETOOL is not executable: $APPIMAGETOOL"

for required in \
    "$REPO_ROOT/assets/vpaint.svg" \
    "$REPO_ROOT/packaging/appimage/vpaint.desktop" \
    "$REPO_ROOT/packaging/appimage/AppRun" \
    "$REPO_ROOT/packaging/vpaint.thumbnailer"
do
    [ -f "$required" ] || fail "Package file missing: $required"
done

echo "[build-appimage] Building release binary…"
( cd "$REPO_ROOT" && "$CARGO" build --release -p vpaint-app )
BIN="$REPO_ROOT/target/release/vpaint"
[ -x "$BIN" ] || fail "Release binary not found: $BIN"

echo "[build-appimage] Erzeuge AppDir: $APPDIR"
rm -rf "$APPDIR"
install -d -m 0755 \
    "$APPDIR/usr/bin" \
    "$APPDIR/usr/lib" \
    "$APPDIR/usr/share/applications" \
    "$APPDIR/usr/share/icons/hicolor/scalable/apps" \
    "$APPDIR/usr/share/thumbnailers"
install -m 0755 "$BIN" "$APPDIR/usr/bin/vpaint"
install -m 0644 "$REPO_ROOT/assets/vpaint.svg" \
    "$APPDIR/usr/share/icons/hicolor/scalable/apps/vpaint.svg"
install -m 0644 "$REPO_ROOT/packaging/appimage/vpaint.desktop" \
    "$APPDIR/usr/share/applications/vpaint.desktop"
install -m 0644 "$REPO_ROOT/packaging/vpaint.thumbnailer" \
    "$APPDIR/usr/share/thumbnailers/vpaint.thumbnailer"
install -m 0755 "$REPO_ROOT/packaging/appimage/AppRun" "$APPDIR/AppRun"

echo "[build-appimage] Bundling libraries with linuxdeploy…"
# Bundle only libraries that are already local; linuxdeploy does not download plugins.
"$LINUXDEPLOY" \
    --appdir "$APPDIR" \
    --executable "$APPDIR/usr/bin/vpaint" \
    --desktop-file "$APPDIR/usr/share/applications/vpaint.desktop" \
    --icon-file "$APPDIR/usr/share/icons/hicolor/scalable/apps/vpaint.svg" \
    --icon-filename vpaint

echo "[build-appimage] Paketiere AppImage…"
install -d -m 0755 "$DIST"
OUTPUT="$DIST/VulkanPaint-$ARCH.AppImage"
ARCH="$ARCH" "$APPIMAGETOOL" --no-appstream "$APPDIR" "$OUTPUT"
[ -x "$OUTPUT" ] || fail "AppImage was not produced: $OUTPUT"

echo "[build-appimage] Fertig: $OUTPUT"
