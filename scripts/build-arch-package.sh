#!/usr/bin/env bash
# Builds an Arch Linux package (.pkg.tar.zst) from packaging/arch/PKGBUILD.
#
#   scripts/build-arch-package.sh             # build the package
#   scripts/build-arch-package.sh --help      # help
#   DRY_RUN=1 scripts/build-arch-package.sh   # only check the source tarball
#
# Requirements: cargo, makepkg, tar (and fakeroot for makepkg). No files
# are downloaded: makepkg uses the locally created source tarball, cargo
# runs with --offline.
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)
DIST=${DIST:-"$REPO_ROOT/dist"}
PKGREL=${PKGREL:-1}
DRY_RUN=${DRY_RUN:-0}
CARGO=${CARGO:-cargo}

usage() {
    cat <<USAGE
Usage: $0 [--help]

Creates a source tarball without target/.git, builds it with makepkg in a
temporary directory and writes the package under
$DIST/vpaint-<version>-$PKGREL-x86_64.pkg.tar.zst ab.

Environment:
  DIST       Zielverzeichnis (Default: dist/)
  PKGREL     Paket-Release (Default: 1)
  DRY_RUN    1 = only create/check the source tarball, no makepkg
  CARGO      cargo-Binary (Default: cargo)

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

trap 'echo "Error: build-arch-package.sh failed at line $LINENO." >&2' ERR

command -v "$CARGO" >/dev/null 2>&1 || fail "cargo not found ($CARGO)."
command -v makepkg >/dev/null 2>&1 || fail "makepkg not found (package: pacman)."
command -v tar >/dev/null 2>&1 || fail "tar not found."

VERSION=${VERSION:-$(awk -F'"' '/^version = / { print $2; exit }' "$REPO_ROOT/Cargo.toml")}
[ -n "$VERSION" ] || fail "Version could not be read from Cargo.toml."
case "$VERSION" in
    *[!0-9A-Za-z.+_-]*) fail "Invalid version: $VERSION." ;;
esac
case "$PKGREL" in
    ''|*[!0-9]*) fail "Invalid PKGREL: $PKGREL (digits only)." ;;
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
    [ -f "$required" ] || fail "Package file missing: $required"
done

TMP=$(mktemp -d "${TMPDIR:-/tmp}/vpaint-arch.XXXXXX")
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT

STAGE="$TMP/vpaint-$VERSION"
install -d -m 0755 "$STAGE"
echo "[arch] Collecting sources (excluding target/, .git, dist/, build/)…"
tar -C "$REPO_ROOT" \
    --exclude='target' \
    --exclude='.git' \
    --exclude='dist' \
    --exclude='build' \
    -cf - . | tar -C "$STAGE" -xf -
rm -rf "$STAGE/target" "$STAGE/.git"

SOURCE_TARBALL="$TMP/vpaint-$VERSION.tar.gz"
tar -C "$TMP" -czf "$SOURCE_TARBALL" "vpaint-$VERSION"

# Safety net: neither target/ nor .git may end up in the tarball.
if tar -tzf "$SOURCE_TARBALL" | grep -Eq '(^|/)\.git(/|$)|(^|/)target(/|$)'; then
    fail "Source tarball contains target/ or .git."
fi

if [ "$DRY_RUN" = "1" ]; then
    echo "[arch] DRY_RUN: Source-Tarball ok ($SOURCE_TARBALL)."
    echo "[arch] Erwartetes Paket: $DIST/vpaint-$VERSION-$PKGREL-x86_64.pkg.tar.zst"
    exit 0
fi

command -v fakeroot >/dev/null 2>&1 \
    || fail "fakeroot not found (required by makepkg)."

BUILD="$TMP/build"
install -d -m 0755 "$BUILD" "$DIST"
cp "$REPO_ROOT/packaging/arch/PKGBUILD" "$BUILD/PKGBUILD"
cp "$SOURCE_TARBALL" "$BUILD/"

echo "[arch] Building package with makepkg (temp: $BUILD)…"
(
    cd "$BUILD"
    # No network: local tarball, SKIP checksum, --offline in build().
    PKGDEST="$DIST" makepkg --noconfirm --skipinteg --nodeps --cleanbuild --force
)

PACKAGE="$DIST/vpaint-$VERSION-$PKGREL-x86_64.pkg.tar.zst"
[ -f "$PACKAGE" ] || fail "Package was not produced: $PACKAGE"
echo "[arch] Fertig: $PACKAGE"
