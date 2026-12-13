#!/usr/bin/env bash
# Baut ein Arch-Linux-Paket (.pkg.tar.zst) aus packaging/arch/PKGBUILD.
#
#   scripts/build-arch-package.sh             # Paket bauen
#   scripts/build-arch-package.sh --help      # Hilfe
#   DRY_RUN=1 scripts/build-arch-package.sh   # nur Source-Tarball prüfen
#
# Voraussetzungen: cargo, makepkg, tar (und fakeroot für makepkg). Es werden
# keine Dateien heruntergeladen: makepkg arbeitet mit dem lokal erzeugten
# Source-Tarball, cargo mit --offline.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
DIST=${DIST:-"$REPO_ROOT/dist"}
PKGREL=${PKGREL:-1}
DRY_RUN=${DRY_RUN:-0}
CARGO=${CARGO:-cargo}

usage() {
    cat <<USAGE
Nutzung: $0 [--help]

Erzeugt einen Source-Tarball ohne target/.git, baut ihn mit makepkg in einem
temporären Verzeichnis und legt das Paket unter
$DIST/vpaint-<version>-$PKGREL-x86_64.pkg.tar.zst ab.

Umgebung:
  DIST       Zielverzeichnis (Default: dist/)
  PKGREL     Paket-Release (Default: 1)
  DRY_RUN    1 = nur Source-Tarball erzeugen/prüfen, kein makepkg
  CARGO      cargo-Binary (Default: cargo)

Es werden keine Dateien heruntergeladen.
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

trap 'echo "Fehler: build-arch-package.sh in Zeile $LINENO fehlgeschlagen." >&2' ERR

command -v "$CARGO" >/dev/null 2>&1 || fail "cargo nicht gefunden ($CARGO)."
command -v makepkg >/dev/null 2>&1 || fail "makepkg nicht gefunden (paket: pacman)."
command -v tar >/dev/null 2>&1 || fail "tar nicht gefunden."

VERSION=${VERSION:-$(awk -F'"' '/^version = / { print $2; exit }' "$REPO_ROOT/Cargo.toml")}
[ -n "$VERSION" ] || fail "Version konnte nicht aus Cargo.toml gelesen werden."
case "$VERSION" in
    *[!0-9A-Za-z.+_-]*) fail "Ungültige Version: $VERSION." ;;
esac
case "$PKGREL" in
    ''|*[!0-9]*) fail "Ungültiges PKGREL: $PKGREL (nur Ziffern)." ;;
esac

for required in \
    "$REPO_ROOT/packaging/arch/PKGBUILD" \
    "$REPO_ROOT/README.md" \
    "$REPO_ROOT/assets/vpaint.svg" \
    "$REPO_ROOT/assets/LICENSES.txt" \
    "$REPO_ROOT/packaging/appimage/vpaint.desktop" \
    "$REPO_ROOT/packaging/vpaint-mime.xml" \
    "$REPO_ROOT/packaging/vpaint.thumbnailer" \
    "$REPO_ROOT/packaging/flatpak/org.vpaint.VulkanPaint.metainfo.xml"
do
    [ -f "$required" ] || fail "Paketdatei fehlt: $required"
done

TMP=$(mktemp -d "${TMPDIR:-/tmp}/vpaint-arch.XXXXXX")
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT

STAGE="$TMP/vpaint-$VERSION"
install -d -m 0755 "$STAGE"
echo "[arch] Sammle Quellen (ohne target/, .git, dist/, build/)…"
tar -C "$REPO_ROOT" \
    --exclude='target' \
    --exclude='.git' \
    --exclude='dist' \
    --exclude='build' \
    -cf - . | tar -C "$STAGE" -xf -
rm -rf "$STAGE/target" "$STAGE/.git"

SOURCE_TARBALL="$TMP/vpaint-$VERSION.tar.gz"
tar -C "$TMP" -czf "$SOURCE_TARBALL" "vpaint-$VERSION"

# Sicherheitsnetz: weder target/ noch .git dürfen im Tarball landen.
if tar -tzf "$SOURCE_TARBALL" | grep -Eq '(^|/)\.git(/|$)|(^|/)target(/|$)'; then
    fail "Source-Tarball enthält target/ oder .git."
fi

if [ "$DRY_RUN" = "1" ]; then
    echo "[arch] DRY_RUN: Source-Tarball ok ($SOURCE_TARBALL)."
    echo "[arch] Erwartetes Paket: $DIST/vpaint-$VERSION-$PKGREL-x86_64.pkg.tar.zst"
    exit 0
fi

command -v fakeroot >/dev/null 2>&1 \
    || fail "fakeroot nicht gefunden (wird von makepkg benötigt)."

BUILD="$TMP/build"
install -d -m 0755 "$BUILD" "$DIST"
cp "$REPO_ROOT/packaging/arch/PKGBUILD" "$BUILD/PKGBUILD"
cp "$SOURCE_TARBALL" "$BUILD/"

echo "[arch] Baue Paket mit makepkg (Temp: $BUILD)…"
(
    cd "$BUILD"
    # Kein Netzwerk: lokaler Tarball, SKIP-Prüfsumme, --offline in build().
    PKGDEST="$DIST" makepkg --noconfirm --skipinteg --nodeps --cleanbuild --force
)

PACKAGE="$DIST/vpaint-$VERSION-$PKGREL-x86_64.pkg.tar.zst"
[ -f "$PACKAGE" ] || fail "Paket wurde nicht erzeugt: $PACKAGE"
echo "[arch] Fertig: $PACKAGE"
