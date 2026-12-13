#!/usr/bin/env bash
# Baut eine AppImage-Distribution von Vulkan Paint.
#
#   scripts/build-appimage.sh                 # Release bauen + AppImage
#   scripts/build-appimage.sh --help          # Hilfe
#
# Voraussetzungen: cargo, linuxdeploy und appimagetool im PATH (oder über
# LINUXDEPLOY=/pfad/linuxdeploy APPIMAGETOOL=/pfad/appimagetool). Es werden
# KEINE Werkzeuge oder Bibliotheken heruntergeladen; fehlende Werkzeuge führen
# zu einer klaren Fehlermeldung.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
DIST=${DIST:-"$REPO_ROOT/dist"}
APPDIR=${APPDIR:-"$REPO_ROOT/build/AppDir"}
ARCH=${ARCH:-x86_64}
CARGO=${CARGO:-cargo}

usage() {
    cat <<USAGE
Nutzung: $0 [--help]

Baut target/release/vpaint, erzeugt $APPDIR und paketiert
$DIST/VulkanPaint-$ARCH.AppImage.

Umgebung:
  CARGO         cargo-Binary           (Default: cargo)
  LINUXDEPLOY   linuxdeploy-Binary     (Default: aus PATH)
  APPIMAGETOOL  appimagetool-Binary    (Default: aus PATH)
  DIST          Ausgabeverzeichnis     (Default: dist/)
  APPDIR        AppDir-Verzeichnis     (Default: build/AppDir)
  ARCH          Zielarchitektur        (Default: x86_64)

Es werden keine Werkzeuge heruntergeladen.
USAGE
}

if [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
    usage
    exit 0
fi
if [ "$#" -gt 0 ]; then
    echo "Fehler: unbekanntes Argument: $1" >&2
    usage >&2
    exit 2
fi

fail() {
    echo "Fehler: $*" >&2
    exit 1
}

trap 'echo "Fehler: build-appimage.sh in Zeile $LINENO fehlgeschlagen." >&2' ERR

command -v "$CARGO" >/dev/null 2>&1 || fail "cargo nicht gefunden ($CARGO). Rust-Toolchain installieren."

LINUXDEPLOY=${LINUXDEPLOY:-$(command -v linuxdeploy 2>/dev/null || true)}
[ -n "$LINUXDEPLOY" ] || fail "linuxdeploy nicht gefunden. Installiere linuxdeploy oder setze LINUXDEPLOY=/pfad/linuxdeploy (kein Auto-Download)."
[ -x "$LINUXDEPLOY" ] || fail "LINUXDEPLOY ist nicht ausführbar: $LINUXDEPLOY"

APPIMAGETOOL=${APPIMAGETOOL:-$(command -v appimagetool 2>/dev/null || true)}
[ -n "$APPIMAGETOOL" ] || fail "appimagetool nicht gefunden. Installiere appimagetool oder setze APPIMAGETOOL=/pfad/appimagetool (kein Auto-Download)."
[ -x "$APPIMAGETOOL" ] || fail "APPIMAGETOOL ist nicht ausführbar: $APPIMAGETOOL"

for required in \
    "$REPO_ROOT/assets/vpaint.svg" \
    "$REPO_ROOT/packaging/appimage/vpaint.desktop" \
    "$REPO_ROOT/packaging/appimage/AppRun" \
    "$REPO_ROOT/packaging/vpaint.thumbnailer"
do
    [ -f "$required" ] || fail "Paketdatei fehlt: $required"
done

echo "[build-appimage] Baue Release-Binary…"
( cd "$REPO_ROOT" && "$CARGO" build --release -p vpaint-app )
BIN="$REPO_ROOT/target/release/vpaint"
[ -x "$BIN" ] || fail "Release-Binary nicht gefunden: $BIN"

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

echo "[build-appimage] Bündele Bibliotheken mit linuxdeploy…"
# Nur lokal vorhandene Bibliotheken bündeln; linuxdeploy lädt keine Plugins.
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
[ -x "$OUTPUT" ] || fail "AppImage wurde nicht erzeugt: $OUTPUT"

echo "[build-appimage] Fertig: $OUTPUT"
