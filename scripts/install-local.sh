#!/usr/bin/env bash
# Installiert Vulkan Paint in ein lokales Präfix (Default: ~/.local).
#
#   scripts/install-local.sh                 # baut (falls nötig) und installiert
#   PREFIX=/tmp/vpaint scripts/install-local.sh
#   scripts/install-local.sh --uninstall     # entfernt die eigenen Dateien
#
# Kein Root nötig; alle Installationsschritte sind best effort und brechen bei
# fehlenden Systemwerkzeugen (update-desktop-database etc.) nicht ab.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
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
CARGO_PACKAGE=vpaint-app

usage() {
    cat <<EOF
Nutzung: $0 [--uninstall] [--help]

  --uninstall   Entfernt die von diesem Skript installierten Dateien.
  --help        Diese Hilfe.

Umgebung:
  PREFIX        Installationspräfix (Default: \$HOME/.local)
EOF
}

if [ "${1:-}" = "--help" ] || [ "${1:-}" = "-h" ]; then
    usage
    exit 0
fi
if [ "${1:-}" = "--uninstall" ]; then
    exec "$SCRIPT_DIR/uninstall-local.sh"
fi
if [ "$#" -gt 0 ]; then
    echo "Fehler: unbekanntes Argument: $1" >&2
    usage >&2
    exit 2
fi

if ! command -v cargo >/dev/null 2>&1; then
    echo "Fehler: cargo ist nicht im PATH (Rust-Toolchain installieren)." >&2
    exit 1
fi

BIN_SRC="$REPO_ROOT/target/release/$BIN_NAME"
# Bei fehlendem oder veraltetem Binary kommt derselbe gelockte Cargo-Pfad wie
# im Root-Installer zum Einsatz.
NEEDS_BUILD=0
if [ ! -x "$BIN_SRC" ]; then
    NEEDS_BUILD=1
else
    NEWER=$(find "$REPO_ROOT/crates" "$REPO_ROOT/assets" "$REPO_ROOT/packaging" \
        "$REPO_ROOT/Cargo.toml" "$REPO_ROOT/Cargo.lock" "$REPO_ROOT/rust-toolchain.toml" \
        -newer "$BIN_SRC" -print -quit 2>/dev/null || true)
    if [ -n "$NEWER" ]; then
        NEEDS_BUILD=1
    fi
fi
if [ "$NEEDS_BUILD" -eq 1 ]; then
    [ -f "$REPO_ROOT/Cargo.lock" ] \
        || { echo "Fehler: Cargo.lock fehlt; Release-Build mit --locked nicht möglich." >&2; exit 1; }
    echo "[install] Baue Release-Binary ($CARGO_PACKAGE, --locked)…"
    ( cd "$REPO_ROOT" && cargo fetch --locked && cargo build --release --locked -p "$CARGO_PACKAGE" )
fi
if [ ! -x "$BIN_SRC" ]; then
    echo "Fehler: Release-Binary nicht gefunden: $BIN_SRC" >&2
    exit 1
fi
for required in \
    "$REPO_ROOT/assets/vpaint.svg" \
    "$REPO_ROOT/assets/vpaint.png" \
    "$REPO_ROOT/packaging/vpaint.desktop" \
    "$REPO_ROOT/packaging/vpaint-context.desktop" \
    "$REPO_ROOT/packaging/vpaint-mime.xml" \
    "$REPO_ROOT/packaging/vpaint.thumbnailer"
do
    if [ ! -f "$required" ]; then
        echo "Fehler: Paketdatei fehlt: $required" >&2
        exit 1
    fi
done

install -d -m 0755 "$PREFIX/bin"
install -d -m 0755 "$PREFIX/lib/$APP_ID"
install -d -m 0755 "$PREFIX/share/applications"
install -d -m 0755 "$PREFIX/share/icons/hicolor/scalable/apps"
install -d -m 0755 "$PREFIX/share/icons/hicolor/512x512/apps"
install -d -m 0755 "$PREFIX/share/mime/packages"
install -d -m 0755 "$PREFIX/share/thumbnailers"
install -d -m 0755 "$PREFIX/share/kio/servicemenus"

echo "[install] Binary -> $PREFIX/lib/$APP_ID/$BIN_NAME"
install -m 0755 "$BIN_SRC" "$PREFIX/lib/$APP_ID/$BIN_NAME"
ln -sfn "../lib/$APP_ID/$BIN_NAME" "$PREFIX/bin/$BIN_NAME"

echo "[install] Icon -> $PREFIX/share/icons/hicolor/scalable/apps/vpaint.svg"
install -m 0644 "$REPO_ROOT/assets/vpaint.svg" \
    "$PREFIX/share/icons/hicolor/scalable/apps/vpaint.svg"
install -m 0644 "$REPO_ROOT/assets/vpaint.png" \
    "$PREFIX/share/icons/hicolor/512x512/apps/vpaint.png"

echo "[install] Desktop-Datei -> $PREFIX/share/applications/vpaint.desktop"
install -m 0644 "$REPO_ROOT/packaging/vpaint.desktop" \
    "$PREFIX/share/applications/vpaint.desktop"

echo "[install] KDE-Kontextmenü -> $PREFIX/share/kio/servicemenus/vpaint-context.desktop"
install -m 0644 "$REPO_ROOT/packaging/vpaint-context.desktop" \
    "$PREFIX/share/kio/servicemenus/vpaint-context.desktop"

echo "[install] MIME-Datenbank -> $PREFIX/share/mime/packages/vpaint.xml"
install -m 0644 "$REPO_ROOT/packaging/vpaint-mime.xml" \
    "$PREFIX/share/mime/packages/vpaint.xml"

echo "[install] Thumbnailer -> $PREFIX/share/thumbnailers/vpaint.thumbnailer"
install -m 0644 "$REPO_ROOT/packaging/vpaint.thumbnailer" \
    "$PREFIX/share/thumbnailers/vpaint.thumbnailer"

# Caches/Registrierungen: best effort, nie fatal.
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi
if command -v update-mime-database >/dev/null 2>&1; then
    update-mime-database "$PREFIX/share/mime" >/dev/null 2>&1 || true
fi
# Thumbnailer-Caches: best effort (gdk-pixbuf-Thumbnailer lesen MIME-Cache neu).
if command -v gdk-pixbuf-thumbnailer >/dev/null 2>&1; then
    : # kein eigener Cache-Befehl nötig; MIME-Update oben genügt
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi
# KDE-Service-Menüs erst nach Installation/Cache-Neuaufbau sichtbar.
if command -v kbuildsycoca6 >/dev/null 2>&1; then
    kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
elif command -v kbuildsycoca5 >/dev/null 2>&1; then
    kbuildsycoca5 --noincremental >/dev/null 2>&1 || true
fi
if command -v xdg-mime >/dev/null 2>&1; then
    xdg-mime default vpaint.desktop application/x-vpaint >/dev/null 2>&1 || true
fi

echo
echo "Vulkan Paint installiert unter: $PREFIX"
echo "  Start:    $PREFIX/bin/$BIN_NAME [DATEI]"
case ":$PATH:" in
    *":$PREFIX/bin:"*) ;;
    *)
        echo "  Hinweis:  $PREFIX/bin ist nicht im PATH — ggf. ergänzen:"
        echo "            export PATH=\"$PREFIX/bin:\$PATH\""
        ;;
esac
echo "  Dateien:  Desktop/MIME/Thumbnailer unter $PREFIX/share, Binary unter $PREFIX/lib/$APP_ID"
echo "  Entfernen: PREFIX=\"$PREFIX\" $SCRIPT_DIR/install-local.sh --uninstall"
