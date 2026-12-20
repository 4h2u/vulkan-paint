#!/usr/bin/env bash
# Automatischer Vulkan-Paint-Installer: holt Build-Abhängigkeiten, baut das
# Release-Binary und installiert lokal.
#
#   ./install.sh                 # Abhängigkeiten holen, bauen, nach ~/.local installieren
#   ./install.sh --run           # bauen, installieren, danach starten
#   ./install.sh --no-build      # vorhandenes Release-Binary installieren
#   PREFIX=/tmp/vpaint ./install.sh
#   ./install.sh --uninstall     # installierte Dateien entfernen
#
# Kein Root nötig; Rust/Toolchain und Cargo-Crates werden user-local geholt.
# Systempakete (Vulkan-Loader, C-Linker) werden geprüft, aber nicht mit sudo
# installiert.
set -euo pipefail

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR" && pwd)
PREFIX=${PREFIX:-"$HOME/.local"}
CARGO_HOME=${CARGO_HOME:-"$HOME/.cargo"}
RUSTUP_HOME=${RUSTUP_HOME:-"$HOME/.rustup"}
export CARGO_HOME RUSTUP_HOME

# Gepinnte Rustup-Bootstrap-Version mit unabhängig im Repo hinterlegten
# SHA-256-Werten (x86_64/aarch64 Linux). So verlässt sich die Prüfung nicht
# allein auf eine Checksumme von derselben Download-Origin.
RUSTUP_VERSION=1.29.3
case "$(uname -m)" in
    x86_64)
        RUSTUP_TARGET=x86_64-unknown-linux-gnu
        RUSTUP_SHA256=b1c8cb14e30889e7e2999e6b69e62d9e9b9ffc0f4df8180564d306d9680e6c55
        ;;
    aarch64|arm64)
        RUSTUP_TARGET=aarch64-unknown-linux-gnu
        RUSTUP_SHA256=9f608c142e0e38a78957d0661ba1dfaf0b6fb37184cfaa4b9a0aa57af6184282
        ;;
    *)
        echo "Fehler: Nicht unterstützte Architektur: $(uname -m) (x86_64/aarch64)." >&2
        exit 1
        ;;
esac

usage() {
    cat <<USAGE
Nutzung: $0 [--run] [--no-build] [--uninstall] [--help]

  --run         Nach der Installation vpaint starten.
  --no-build    Keinen Release-Build ausführen (vorhandenes Binary installieren).
  --uninstall   Die installierten Dateien wieder entfernen.
  --help        Diese Hilfe anzeigen.

Umgebung:
  PREFIX        Installationspräfix (Default: \$HOME/.local)
USAGE
}

die() {
    echo "Fehler: $*" >&2
    exit 1
}

RUN=0
NO_BUILD=0
UNINSTALL=0

for arg in "$@"; do
    case "$arg" in
        --help|-h) usage; exit 0 ;;
        --run) RUN=1 ;;
        --no-build) NO_BUILD=1 ;;
        --uninstall) UNINSTALL=1 ;;
        *)
            echo "Fehler: unbekanntes Argument: $arg" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if ! command -v realpath >/dev/null 2>&1; then
    die "realpath (GNU coreutils) wird benötigt, um PREFIX sicher zu prüfen."
fi
PREFIX=$(realpath -m -- "$PREFIX") || die "Ungültiges Installationspräfix."
case "$PREFIX" in
    ""|"/") die "Ungültiges Installationspräfix (Wurzelverzeichnis): '$PREFIX'." ;;
esac

if [ "$UNINSTALL" -eq 1 ]; then
    exec "$REPO_ROOT/scripts/install-local.sh" --uninstall
fi

# Architektur/System prüfen; die Rustup-Downloads sind pro Plattform getrennt.
case "$(uname -s)" in
    Linux) ;;
    *) die "Dieser Installer unterstützt nur Linux." ;;
esac

# Die gepinnte Toolchain ist Pflicht; ein fehlendes Feld darf nicht zu einem
# stillen Wechsel auf eine andere Rust-Version führen.
[ -f "$REPO_ROOT/rust-toolchain.toml" ] \
    || die "rust-toolchain.toml fehlt; gepinnte Rust-Version nicht bestimmbar."
CHANNEL=$(sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' \
    "$REPO_ROOT/rust-toolchain.toml" | head -n 1 || true)
[ -n "$CHANNEL" ] || die "Kein channel in rust-toolchain.toml gefunden."
case "$CHANNEL" in
    ""|*[!A-Za-z0-9._-]*) die "Ungültiger Toolchain-Name in rust-toolchain.toml." ;;
esac


# Cargo aus einer user-local-Installation bevorzugen, falls vorhanden.
if [ -d "$CARGO_HOME/bin" ]; then
    PATH="$CARGO_HOME/bin:$PATH"
    export PATH
fi

download_file() {
    url=$1
    destination=$2
    command -v curl >/dev/null 2>&1 \
        || die "curl wird für den sicheren Rustup-Download benötigt (wget wird dafür nicht akzeptiert: kein erzwungener HTTPS-Redirect-Schutz)."
    curl --proto '=https' --proto-redir '=https' --tlsv1.2 \
        --connect-timeout 15 --max-time 300 --retry 2 --retry-delay 1 \
        -fsSL "$url" -o "$destination"
}

install_rustup() {
    echo "[install] Rustup nicht gefunden; hole gepinntes rustup-init $RUSTUP_VERSION (user-local, SHA-256-geprüft)…"
    command -v curl >/dev/null 2>&1 \
        || die "curl wird für den sicheren Rustup-Download benötigt."

    command -v sha256sum >/dev/null 2>&1 || die "sha256sum wird zur Prüfsummenverifikation benötigt."
    command -v awk >/dev/null 2>&1 || die "awk wird zur Prüfsummenverifikation benötigt."

    temp_dir=$(mktemp -d "${TMPDIR:-/tmp}/vpaint-rustup.XXXXXX")
    cleanup_rustup() {
        if [ -n "${temp_dir:-}" ]; then
            rm -rf -- "$temp_dir"
        fi
    }
    trap cleanup_rustup EXIT

    # Versionierte Archiv-URL; der Hash ist im Repo gepinnt und wird nicht von
    # derselben Origin nachgeladen.
    base="https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$RUSTUP_TARGET"
    download_file "$base/rustup-init" "$temp_dir/rustup-init"

    actual=$(sha256sum "$temp_dir/rustup-init" | awk '{ print tolower($1); exit }')
    if [ "$actual" != "$RUSTUP_SHA256" ]; then
        die "rustup-init-Prüfsumme stimmt nicht überein (erwartet $RUSTUP_SHA256, erhalten $actual)."
    fi

    chmod 700 "$temp_dir/rustup-init"
    "$temp_dir/rustup-init" -y --no-modify-path --profile minimal \
        --default-toolchain "$CHANNEL"
    rm -rf -- "$temp_dir"
    temp_dir=""
    trap - EXIT

    PATH="$CARGO_HOME/bin:$PATH"
    export PATH
}

ensure_rust() {
    if ! command -v rustup >/dev/null 2>&1 \
        && [ ! -x "$CARGO_HOME/bin/rustup" ]; then
        install_rustup
    fi
    if [ -d "$CARGO_HOME/bin" ]; then
        PATH="$CARGO_HOME/bin:$PATH"
        export PATH
    fi

    # Die gepinnte Toolchain wird über rustup aufgelöst; System-Cargo ohne
    # Rustup wird nicht stillschweigend akzeptiert.
    if ! rustup run "$CHANNEL" cargo --version >/dev/null 2>&1; then
        echo "[install] Hole Rust-Toolchain $CHANNEL…"
        rustup toolchain install "$CHANNEL" --profile minimal
    fi
    rustup run "$CHANNEL" cargo --version >/dev/null 2>&1 \
        || die "Cargo für Toolchain $CHANNEL ist nicht verfügbar."
    [ -f "$REPO_ROOT/Cargo.lock" ] \
        || die "Cargo.lock fehlt; Release-Build mit --locked nicht möglich."
}

ensure_build_deps() {
    # Der C-Linker wird von Rust zum Verlinken des Binärs benötigt.
    if ! command -v cc >/dev/null 2>&1 \
        && ! command -v gcc >/dev/null 2>&1 \
        && ! command -v clang >/dev/null 2>&1; then
        die "Kein C-Linker (cc/gcc/clang) gefunden. Installiere z. B. build-essential/gcc."
    fi
}

check_runtime_deps() {
    # Vulkan kann zur Build-Zeit fehlen (z. B. CI), ist zur Laufzeit aber
    # Pflicht. Wir installieren keine Systempakete und nutzen kein sudo.
    if command -v ldconfig >/dev/null 2>&1; then
        local vulkan_cache
        vulkan_cache=$(ldconfig -p 2>/dev/null || true)
        if [[ "$vulkan_cache" == *"libvulkan.so.1"* ]]; then
            return 0
        fi
    fi
    vulkan_path=$(find /usr/lib /lib /usr/lib64 -maxdepth 4 -name 'libvulkan.so.1' \
        -print -quit 2>/dev/null || true)
    if [ -n "$vulkan_path" ]; then
        return 0
    fi
    echo "Hinweis: Vulkan-Loader (libvulkan.so.1) wurde nicht gefunden." >&2
    echo "  Geprüft wird nur der Loader; ein funktionierender ICD/GPU-Treiber wird erst beim App-Start verwendet." >&2
    echo "  Debian/Ubuntu: sudo apt install libvulkan1 mesa-vulkan-drivers" >&2
    echo "  Arch:          sudo pacman -S vulkan-icd-loader (plus GPU-Treiber)" >&2
    echo "  Fedora:        sudo dnf install vulkan-loader" >&2
    return 1
}

if [ "$NO_BUILD" -eq 0 ]; then
    ensure_rust
    ensure_build_deps
    echo "[install] Hole Cargo-Abhängigkeiten (--locked)…"
    (cd "$REPO_ROOT" && rustup run "$CHANNEL" cargo fetch --locked)
    echo "[install] Baue Release-Binary (cargo build --release --locked -p vpaint-app)…"
    (cd "$REPO_ROOT" && rustup run "$CHANNEL" cargo build --release --locked -p vpaint-app)
else
    [ -x "$REPO_ROOT/target/release/vpaint" ] \
        || die "Kein Release-Binary unter target/release/vpaint; starte ohne --no-build."
fi

if ! check_runtime_deps && [ "$RUN" -eq 1 ]; then
    die "vpaint kann ohne Vulkan-Loader nicht gestartet werden."
fi

PREFIX="$PREFIX" "$REPO_ROOT/scripts/install-local.sh"

if [ "$RUN" -eq 1 ]; then
    exec "$PREFIX/bin/vpaint"
fi
