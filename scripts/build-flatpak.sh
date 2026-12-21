#!/usr/bin/env bash
# Builds the Vulkan Paint Flatpak repository in dist/flatpak.
#
#   scripts/build-flatpak.sh              # build the repo
#   scripts/build-flatpak.sh --help       # help
#
# Requirements (NOT installed or downloaded automatically):
#   flatpak-builder, flatpak, and the org.freedesktop.Platform/Sdk
#   24.08 runtimes plus the Rust SDK extension. Cargo downloads dependencies
#   during the build (flatpak-builder runs with --share=network for that).
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
DIST=${DIST:-"$REPO_ROOT/dist/flatpak"}
MANIFEST=${MANIFEST:-"$REPO_ROOT/packaging/flatpak/org.vpaint.VulkanPaint.json"}
FLATPAK_BUILDER=${FLATPAK_BUILDER:-flatpak-builder}
APP_ID=org.vpaint.VulkanPaint

usage() {
    cat <<USAGE
Usage: $0 [--help]

Builds the Flatpak repository into $DIST (manifest: $MANIFEST).

Environment:
  DIST              Zielverzeichnis (Default: dist/flatpak)
  MANIFEST          Flatpak-Manifest (Default: packaging/flatpak/$APP_ID.json)
  FLATPAK_BUILDER   flatpak-builder-Binary (Default: flatpak-builder)

No tools or runtimes are downloaded; missing
requirements produce a clear error.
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

trap 'echo "Error: build-flatpak.sh failed at line $LINENO." >&2' ERR

command -v "$FLATPAK_BUILDER" >/dev/null 2>&1 \
    || fail "flatpak-builder not found ($FLATPAK_BUILDER). Install flatpak-builder (no auto-download)."
command -v flatpak >/dev/null 2>&1 \
    || fail "flatpak not found. Install flatpak to check runtimes (no auto-download)."

for required in \
    "$MANIFEST" \
    "$REPO_ROOT/packaging/flatpak/$APP_ID.metainfo.xml" \
    "$REPO_ROOT/packaging/flatpak/$APP_ID.desktop" \
    "$REPO_ROOT/packaging/vpaint-mime.xml" \
    "$REPO_ROOT/packaging/vpaint.thumbnailer" \
    "$REPO_ROOT/assets/vpaint.svg"
do
    [ -f "$required" ] || fail "Package file missing: $required"
done

# Runtime/SDK/extension must already be present locally (this script does not
# download them).
flatpak info org.freedesktop.Platform//24.08 >/dev/null 2>&1 \
    || fail "Runtime org.freedesktop.Platform//24.08 is missing. Install it with flatpak (for example from Flathub); this script downloads nothing."
flatpak info org.freedesktop.Sdk//24.08 >/dev/null 2>&1 \
    || fail "SDK org.freedesktop.Sdk//24.08 is missing. Install it with flatpak; this script downloads nothing."
flatpak info org.freedesktop.Sdk.Extension.rust-stable//24.08 >/dev/null 2>&1 \
    || fail "Rust SDK extension org.freedesktop.Sdk.Extension.rust-stable//24.08 is missing. Install it with flatpak; this script downloads nothing."

echo "[build-flatpak] Building $APP_ID into $DIST (manifest: $MANIFEST)…"
install -d -m 0755 "$DIST"
flatpak-builder \
    --force-clean \
    --share=network \
    --repo="$DIST/repo" \
    --state-dir="$DIST/state" \
    "$DIST/build" \
    "$MANIFEST"

[ -d "$DIST/repo" ] || fail "Flatpak repository was not produced: $DIST/repo"

echo "[build-flatpak] Fertig: $DIST/repo"
echo "[build-flatpak] Install for example: flatpak install --user $DIST/repo $APP_ID"
