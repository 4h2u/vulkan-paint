#!/usr/bin/env bash
# Automatic Vulkan Paint installer: fetches build dependencies, builds the
# release binary and installs it locally.
#
#   ./install.sh                 # fetch dependencies, build, install to ~/.local
#   ./install.sh --run           # build, install, then start
#   ./install.sh --no-build      # install an existing release binary
#   PREFIX=/tmp/vpaint ./install.sh
#   ./install.sh --uninstall     # remove the installed files
#
# No root required; Rust/toolchain and Cargo crates are fetched user-local.
# System packages (Vulkan loader, C linker) are checked, but not installed with sudo.
set -euo pipefail

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR" && pwd -P)
PREFIX=${PREFIX:-"$HOME/.local"}
CARGO_HOME=${CARGO_HOME:-"$HOME/.cargo"}
RUSTUP_HOME=${RUSTUP_HOME:-"$HOME/.rustup"}
export CARGO_HOME RUSTUP_HOME

# Pinned rustup bootstrap version with SHA-256 values stored independently
# in the repo (x86_64/aarch64 Linux). The check therefore does not rely
# only on a checksum from the same download origin.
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
        echo "Error: unsupported architecture: $(uname -m) (x86_64/aarch64)." >&2
        exit 1
        ;;
esac

usage() {
    cat <<USAGE
Usage: $0 [--run] [--no-build] [--uninstall] [--help]

  --run         Start vpaint after installation.
  --no-build    Do not run a release build (install an existing binary).
  --uninstall   Remove the installed files.
  --help        Show this help.

Environment:
  PREFIX        Installation prefix (default: \$HOME/.local)
USAGE
}

fail() {
    echo "Error: $*" >&2
    exit 1
}

settings_dir() {
    if [ -n "${XDG_CONFIG_HOME:-}" ]; then
        printf '%s\n' "${XDG_CONFIG_HOME%/}/vpaint"
    elif [ -n "${HOME:-}" ]; then
        printf '%s\n' "$HOME/.config/vpaint"
    fi
}

path_is_inside() {
    local child=$1 parent=$2 parent_len
    [ -n "$child" ] && [ -n "$parent" ] || return 1
    parent_len=${#parent}
    [ "${#child}" -ge "$parent_len" ] || return 1
    [ "${child:0:parent_len}" = "$parent" ] || return 1
    [ "$child" = "$parent" ] && return 0
    [ "${child:parent_len:1}" = "/" ]
}

reject_unsafe_prefix() {
    local settings
    if [ "${EUID:-1}" -eq 0 ]; then
        fail "Refusing to run as root. Vulkan Paint installs user-local; do not use sudo."
    fi
    case "$PREFIX" in
        ""|*$'\n'*|*$'\r'*|*settings.json*) fail "Refusing unsafe installation prefix." ;;
    esac
    settings=$(settings_dir || true)
    if [ -n "$settings" ] && path_is_inside "$PREFIX" "$settings"; then
        fail "Refusing to install inside the settings directory ($settings)."
    fi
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
            echo "Error: unknown argument: $arg" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if ! command -v realpath >/dev/null 2>&1; then
    fail "realpath (GNU coreutils) is required to validate PREFIX safely."
fi
if [ -L "$PREFIX" ]; then
    fail "Refusing symlinked installation prefix: $PREFIX"
fi
PREFIX=$(realpath -m -- "$PREFIX") || fail "Invalid installation prefix."
case "$PREFIX" in
    ""|"/") fail "Invalid installation prefix (root directory): '$PREFIX'." ;;
esac
reject_unsafe_prefix

if [ "$UNINSTALL" -eq 1 ]; then
    exec env PREFIX="$PREFIX" "$REPO_ROOT/scripts/install-local.sh" --uninstall
fi

# Catch a symlinked share/lib/bin before Cargo runs. install-local.sh repeats
# the check at each destination; this avoids a long build that then refuses.
refuse_symlink_components() {
    local path=$1 cursor part rest
    [ -n "$path" ] || fail "Refusing an empty path."
    case "$path" in
        "$PREFIX"|"$PREFIX"/*) ;;
        *) fail "Refusing path outside prefix: $path" ;;
    esac
    if [ "$path" = "$PREFIX" ]; then
        return 0
    fi
    rest=${path#"$PREFIX"/}
    cursor=$PREFIX
    while [ -n "$rest" ]; do
        part=${rest%%/*}
        [ -n "$part" ] || fail "Refusing an empty path component in $path"
        cursor="$cursor/$part"
        if [ -L "$cursor" ]; then
            fail "Refusing symlinked path component: $cursor"
        fi
        case "$rest" in
            */*) rest=${rest#*/} ;;
            *) rest="" ;;
        esac
    done
}
refuse_symlink_components "$PREFIX/bin"
refuse_symlink_components "$PREFIX/lib"
refuse_symlink_components "$PREFIX/share"

# Check architecture/OS; the rustup downloads are split per platform.
case "$(uname -s)" in
    Linux) ;;
    *) fail "This installer supports Linux only." ;;
esac

# The pinned toolchain is required; a missing field must not silently
# switch to a different Rust version.
[ -f "$REPO_ROOT/rust-toolchain.toml" ] \
    || fail "rust-toolchain.toml is missing; pinned Rust version cannot be determined."
CHANNEL=$(sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' \
    "$REPO_ROOT/rust-toolchain.toml" | head -n 1 || true)
[ -n "$CHANNEL" ] || fail "No channel found in rust-toolchain.toml."
case "$CHANNEL" in
    ""|*[!A-Za-z0-9._-]*) fail "Invalid toolchain name in rust-toolchain.toml." ;;
esac


# Prefer Cargo from a user-local install when it is present.
if [ -d "$CARGO_HOME/bin" ]; then
    PATH="$CARGO_HOME/bin:$PATH"
    export PATH
fi

download_file() {
    url=$1
    destination=$2
    command -v curl >/dev/null 2>&1 \
        || fail "curl is required for the secure rustup download (wget is not accepted: no enforced HTTPS redirect protection)."
    curl --proto '=https' --proto-redir '=https' --tlsv1.2 \
        --connect-timeout 15 --max-time 300 --retry 2 --retry-delay 1 \
        -fsSL "$url" -o "$destination"
}

install_rustup() {
    echo "[install] rustup not found; fetching pinned rustup-init $RUSTUP_VERSION (user-local, SHA-256 checked)…"
    command -v curl >/dev/null 2>&1 \
        || fail "curl is required for the secure rustup download."

    command -v sha256sum >/dev/null 2>&1 || fail "sha256sum is required for checksum verification."
    command -v awk >/dev/null 2>&1 || fail "awk is required for checksum verification."

    temp_dir=$(mktemp -d "${TMPDIR:-/tmp}/vpaint-rustup.XXXXXX")
    cleanup_rustup() {
        if [ -n "${temp_dir:-}" ]; then
            rm -rf -- "$temp_dir"
        fi
    }
    trap cleanup_rustup EXIT

    # Versioned archive URL; the hash is pinned in the repo and is not taken from
    # the same origin.
    base="https://static.rust-lang.org/rustup/archive/$RUSTUP_VERSION/$RUSTUP_TARGET"
    download_file "$base/rustup-init" "$temp_dir/rustup-init"

    actual=$(sha256sum "$temp_dir/rustup-init" | awk '{ print tolower($1); exit }')
    if [ "$actual" != "$RUSTUP_SHA256" ]; then
        fail "rustup-init checksum does not match (expected $RUSTUP_SHA256, got $actual)."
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

    # The pinned toolchain is resolved through rustup; system Cargo without
    # rustup is not accepted silently.
    if ! rustup run "$CHANNEL" cargo --version >/dev/null 2>&1; then
        echo "[install] Fetching Rust toolchain $CHANNEL…"
        rustup toolchain install "$CHANNEL" --profile minimal
    fi
    rustup run "$CHANNEL" cargo --version >/dev/null 2>&1 \
        || fail "Cargo for toolchain $CHANNEL is not available."
    [ -f "$REPO_ROOT/Cargo.lock" ] \
        || fail "Cargo.lock is missing; a --locked release build is not possible."
}

ensure_build_deps() {
    # Rust needs the C linker to link the binary.
    if ! command -v cc >/dev/null 2>&1 \
        && ! command -v gcc >/dev/null 2>&1 \
        && ! command -v clang >/dev/null 2>&1; then
        fail "No C linker (cc/gcc/clang) found. Install build-essential/gcc, for example."
    fi
}

check_runtime_deps() {
    # Vulkan may be missing at build time (for example in CI) but is required
    # at runtime. We do not install system packages and do not use sudo.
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
    echo "Note: Vulkan loader (libvulkan.so.1) was not found." >&2
    echo "  Only the loader is checked; a working ICD/GPU driver is used only when the app starts." >&2
    echo "  Debian/Ubuntu: sudo apt install libvulkan1 mesa-vulkan-drivers" >&2
    echo "  Arch:          sudo pacman -S vulkan-icd-loader (plus a GPU driver)" >&2
    echo "  Fedora:        sudo dnf install vulkan-loader" >&2
    return 1
}

if [ "$NO_BUILD" -eq 0 ]; then
    ensure_rust
    ensure_build_deps
    echo "[install] Fetching Cargo dependencies (--locked)…"
    (cd "$REPO_ROOT" && rustup run "$CHANNEL" cargo fetch --locked)
    echo "[install] Building release binary and ASCII Wake plugin…"
    (cd "$REPO_ROOT" && rustup run "$CHANNEL" cargo build --release --locked -p vpaint-app -p vpaint-plugin-ascii-wake)
else
    [ -x "$REPO_ROOT/target/release/vpaint" ] \
        || fail "No release binary at target/release/vpaint; run without --no-build."
    [ -f "$REPO_ROOT/target/release/libvpaint_plugin_ascii_wake.so" ] \
        || fail "No ASCII Wake plugin at target/release; run without --no-build."
fi

if ! check_runtime_deps && [ "$RUN" -eq 1 ]; then
    fail "vpaint cannot be started without the Vulkan loader."
fi

PREFIX="$PREFIX" "$REPO_ROOT/scripts/install-local.sh"

if [ "$RUN" -eq 1 ]; then
    exec "$PREFIX/bin/vpaint"
fi
