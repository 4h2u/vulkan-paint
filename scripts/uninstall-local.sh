#!/usr/bin/env bash
# Entfernt die von scripts/install-local.sh installierten Dateien.
#
#   PREFIX=/tmp/vpaint scripts/uninstall-local.sh
#   scripts/install-local.sh --uninstall        # gleicher Effekt
#
# Entfernt ausschließlich die eigenen Dateien; fremde Inhalte in den
# Zielverzeichnissen bleiben unangetastet (geleerte Verzeichnisse werden nur
# entfernt, wenn sie leer sind). Cache-Aktualisierungen sind best effort.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
PREFIX=${PREFIX:-"$HOME/.local"}
APP_ID=vpaint
if ! command -v realpath >/dev/null 2>&1; then
    echo "Fehler: realpath (GNU coreutils) wird zur PREFIX-Prüfung benötigt." >&2
    exit 1
fi
PREFIX=$(realpath -m -- "$PREFIX") || { echo "Fehler: Ungültiges Installationspräfix." >&2; exit 2; }
case "$PREFIX" in
    ""|"/")
        echo "Fehler: Ungültiges Installationspräfix (Wurzelverzeichnis): '$PREFIX'." >&2
        exit 2
        ;;
esac
BIN_NAME=vpaint

if [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
    cat <<EOF
Nutzung: $0 [--help]
Entfernt Vulkan Paint aus PREFIX (Default: \$HOME/.local).
EOF
    exit 0
fi
if [ "$#" -gt 0 ]; then
    echo "Fehler: unbekanntes Argument: $1" >&2
    exit 2
fi

remove_file() {
    path=$1
    if [ -e "$path" ] || [ -L "$path" ]; then
        rm -f -- "$path"
        echo "[uninstall] entfernt: $path"
    fi
}

remove_file "$PREFIX/bin/$BIN_NAME"
remove_file "$PREFIX/lib/$APP_ID/$BIN_NAME"
rmdir "$PREFIX/lib/$APP_ID" 2>/dev/null || true
remove_file "$PREFIX/share/icons/hicolor/scalable/apps/vpaint.svg"
remove_file "$PREFIX/share/icons/hicolor/512x512/apps/vpaint.png"
remove_file "$PREFIX/share/applications/vpaint.desktop"
remove_file "$PREFIX/share/kio/servicemenus/vpaint-context.desktop"
remove_file "$PREFIX/share/mime/packages/vpaint.xml"
remove_file "$PREFIX/share/thumbnailers/vpaint.thumbnailer"

# Nur leere, selbst angelegte Verzeichnisse aufräumen.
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
echo "Vulkan Paint aus $PREFIX entfernt (eigene Dateien)."
