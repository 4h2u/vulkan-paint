#!/usr/bin/env bash
# Baut das Flatpak-Repository von Vulkan Paint in dist/flatpak.
#
#   scripts/build-flatpak.sh              # Repo bauen
#   scripts/build-flatpak.sh --help       # Hilfe
#
# Voraussetzungen (werden NICHT automatisch installiert/heruntergeladen):
#   flatpak-builder, flatpak sowie die Runtimes org.freedesktop.Platform/Sdk
#   24.08 und die Rust-SDK-Extension. Cargo-Abhängigkeiten lädt cargo während
#   des Builds (flatpak-builder läuft dafür mit --share=network).
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
DIST=${DIST:-"$REPO_ROOT/dist/flatpak"}
MANIFEST=${MANIFEST:-"$REPO_ROOT/packaging/flatpak/org.vpaint.VulkanPaint.json"}
FLATPAK_BUILDER=${FLATPAK_BUILDER:-flatpak-builder}
APP_ID=org.vpaint.VulkanPaint

usage() {
    cat <<USAGE
Nutzung: $0 [--help]

Baut das Flatpak-Repository nach $DIST (Manifest: $MANIFEST).

Umgebung:
  DIST              Zielverzeichnis (Default: dist/flatpak)
  MANIFEST          Flatpak-Manifest (Default: packaging/flatpak/$APP_ID.json)
  FLATPAK_BUILDER   flatpak-builder-Binary (Default: flatpak-builder)

Es werden keine Werkzeuge oder Runtimes heruntergeladen; fehlende
Voraussetzungen führen zu einer klaren Fehlermeldung.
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

trap 'echo "Fehler: build-flatpak.sh in Zeile $LINENO fehlgeschlagen." >&2' ERR

command -v "$FLATPAK_BUILDER" >/dev/null 2>&1 \
    || fail "flatpak-builder nicht gefunden ($FLATPAK_BUILDER). Installiere flatpak-builder (kein Auto-Download)."
command -v flatpak >/dev/null 2>&1 \
    || fail "flatpak nicht gefunden. Installiere flatpak, um Runtimes zu prüfen (kein Auto-Download)."

for required in \
    "$MANIFEST" \
    "$REPO_ROOT/packaging/flatpak/$APP_ID.metainfo.xml" \
    "$REPO_ROOT/packaging/flatpak/$APP_ID.desktop" \
    "$REPO_ROOT/packaging/vpaint-mime.xml" \
    "$REPO_ROOT/packaging/vpaint.thumbnailer" \
    "$REPO_ROOT/assets/vpaint.svg"
do
    [ -f "$required" ] || fail "Paketdatei fehlt: $required"
done

# Runtime/SDK/Extension müssen lokal vorhanden sein (kein automatisches
# Herunterladen durch dieses Skript).
flatpak info org.freedesktop.Platform//24.08 >/dev/null 2>&1 \
    || fail "Runtime org.freedesktop.Platform//24.08 fehlt. Installiere sie mit flatpak (z. B. aus Flathub); dieses Skript lädt nichts herunter."
flatpak info org.freedesktop.Sdk//24.08 >/dev/null 2>&1 \
    || fail "SDK org.freedesktop.Sdk//24.08 fehlt. Installiere es mit flatpak; dieses Skript lädt nichts herunter."
flatpak info org.freedesktop.Sdk.Extension.rust-stable//24.08 >/dev/null 2>&1 \
    || fail "Rust-SDK-Extension org.freedesktop.Sdk.Extension.rust-stable//24.08 fehlt. Installiere sie mit flatpak; dieses Skript lädt nichts herunter."

echo "[build-flatpak] Baue $APP_ID nach $DIST (Manifest: $MANIFEST)…"
install -d -m 0755 "$DIST"
flatpak-builder \
    --force-clean \
    --share=network \
    --repo="$DIST/repo" \
    --state-dir="$DIST/state" \
    "$DIST/build" \
    "$MANIFEST"

[ -d "$DIST/repo" ] || fail "Flatpak-Repository wurde nicht erzeugt: $DIST/repo"

echo "[build-flatpak] Fertig: $DIST/repo"
echo "[build-flatpak] Installation z. B.: flatpak install --user $DIST/repo $APP_ID"
