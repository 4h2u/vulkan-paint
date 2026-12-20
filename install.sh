#!/usr/bin/env bash
# Automatischer Vulkan-Paint-Installer: baut Release-Binary und installiert lokal.
#
#   ./install.sh                 # bauen + nach ~/.local installieren
#   ./install.sh --run           # bauen, installieren, danach starten
#   ./install.sh --no-build      # vorhandenes Release-Binary installieren
#   PREFIX=/tmp/vpaint ./install.sh
#   ./install.sh --uninstall     # installierte Dateien entfernen
#
# Kein Root nötig. Benötigt Rust/Cargo (pinned in rust-toolchain.toml).
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR" && pwd)
PREFIX=${PREFIX:-"$HOME/.local"}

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

RUN=0
NO_BUILD=0
INSTALL_ARGS=""

for arg in "$@"; do
    case "$arg" in
        --help|-h) usage; exit 0 ;;
        --run) RUN=1 ;;
        --no-build) NO_BUILD=1 ;;
        --uninstall) INSTALL_ARGS="$INSTALL_ARGS --uninstall" ;;
        *)
            echo "Fehler: unbekanntes Argument: $arg" >&2
            usage >&2
            exit 2
            ;;
    esac
done

# Cargo installiert sich üblicherweise in ~/.cargo/bin.
if ! command -v cargo >/dev/null 2>&1; then
    if [ -x "$HOME/.cargo/bin/cargo" ]; then
        PATH="$HOME/.cargo/bin:$PATH"
        export PATH
    fi
fi

if ! command -v cargo >/dev/null 2>&1; then
    echo "Fehler: Rust/Cargo nicht gefunden." >&2
    echo "Installiere Rust (https://rustup.rs) und starte das Skript erneut." >&2
    exit 1
fi

if [ -n "$INSTALL_ARGS" ]; then
    # shellcheck disable=SC2086
    exec "$REPO_ROOT/scripts/install-local.sh" $INSTALL_ARGS
fi

if [ "$NO_BUILD" -eq 0 ]; then
    echo "[install] Baue Release-Binary (cargo build --release -p vpaint-app)…"
    (cd "$REPO_ROOT" && cargo build --release -p vpaint-app)
fi

PREFIX="$PREFIX" "$REPO_ROOT/scripts/install-local.sh"

if [ "$RUN" -eq 1 ]; then
    exec "$PREFIX/bin/vpaint"
fi
