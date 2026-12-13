#!/usr/bin/env bash
# Baut ein Release-Tarball von Vulkan Paint.
#
#   scripts/package-release.sh            # Release bauen + Tarball + SHA256
#   scripts/package-release.sh --help     # Hilfe
#   SKIP_BUILD=1 scripts/package-release.sh   # vorhandene Release-Binary nutzen
#
# Erzeugt:
#   dist/vpaint-<version>-x86_64-linux/          (entpacktes Layout)
#   dist/vpaint-<version>-x86_64-linux.tar.gz
#   dist/vpaint-<version>-x86_64-linux.tar.gz.sha256
#
# Es werden keine Dateien heruntergeladen; fehlende Werkzeuge/Dateien führen zu
# klaren Fehlermeldungen. Alle Pfade werden gequotet (keine Shell-Injection).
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
Nutzung: $0 [--help]

Baut die Release-Binary (cargo build --release -p vpaint-app) und packt
dist/$APP_NAME-<version>-$TARGET_TRIPLE/ sowie .tar.gz und .sha256.

Umgebung:
  DIST         Zielverzeichnis (Default: dist/)
  CARGO        cargo-Binary (Default: cargo)
  SKIP_BUILD   1 = vorhandene target/release/$APP_NAME nutzen
  VERSION      Version überschreiben (Default: aus Cargo.toml)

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

trap 'echo "Fehler: package-release.sh in Zeile $LINENO fehlgeschlagen." >&2' ERR

command -v "$CARGO" >/dev/null 2>&1 || fail "cargo nicht gefunden ($CARGO)."
command -v tar >/dev/null 2>&1 || fail "tar nicht gefunden."
command -v sha256sum >/dev/null 2>&1 || fail "sha256sum nicht gefunden."

VERSION=${VERSION:-$(awk -F'"' '/^version = / { print $2; exit }' "$REPO_ROOT/Cargo.toml")}
[ -n "$VERSION" ] || fail "Version konnte nicht aus Cargo.toml gelesen werden."
case "$VERSION" in
    *[!0-9A-Za-z.+_-]*)
        fail "Ungültige Version: $VERSION (nur Buchstaben, Ziffern, . + _ - erlaubt)."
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
    [ -f "$required" ] || fail "Paketdatei fehlt: $required"
done

if [ "$SKIP_BUILD" = "1" ]; then
    BIN="$REPO_ROOT/target/release/$APP_NAME"
    [ -x "$BIN" ] || fail "SKIP_BUILD=1, aber Release-Binary fehlt: $BIN"
else
    echo "[release] Baue Release-Binary ($CARGO build --release -p vpaint-app)…"
    ( cd "$REPO_ROOT" && "$CARGO" build --release -p vpaint-app )
    BIN="$REPO_ROOT/target/release/$APP_NAME"
    [ -x "$BIN" ] || fail "Release-Binary nicht gefunden: $BIN"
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

# Projekt-Lizenz: MIT- und Apache-Texte sowie THIRD-PARTY.md übernehmen.
LICENSE_COPIED=0
for license in LICENSE-MIT LICENSE-APACHE; do
    if [ -f "$REPO_ROOT/$license" ]; then
        install -m 0644 "$REPO_ROOT/$license" "$STAGE/$license"
        LICENSE_COPIED=1
    fi
done
if [ -f "$REPO_ROOT/THIRD-PARTY.md" ]; then
    install -m 0644 "$REPO_ROOT/THIRD-PARTY.md" "$STAGE/THIRD-PARTY.md"
fi
if [ "$LICENSE_COPIED" = "0" ]; then
    cat > "$STAGE/LICENSE" <<'LICENSE_TEXT'
Vulkan Paint is dual-licensed under the terms of the MIT License OR the
Apache License, Version 2.0 (SPDX: MIT OR Apache-2.0), at your option.

The MIT and Apache-2.0 license texts are not bundled in this source tree yet.
Third-party components (DejaVu fonts, Rust crates) are listed with their
licenses in LICENSES-thirdparty.txt.
LICENSE_TEXT
    chmod 0644 "$STAGE/LICENSE"
fi

SELECTED_DOCS="HOTKEYS PACKAGING PORTABLE PLUGINS THUMBNAILER TABS EFFECTS API-CONTRACT"
for doc in $SELECTED_DOCS; do
    source_doc="$REPO_ROOT/docs/$doc.md"
    [ -f "$source_doc" ] || fail "Dokumentation fehlt: $source_doc"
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
