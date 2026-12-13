#!/usr/bin/env bash
# ---------------------------------------------------------------------------
# Headless Vulkan / wgpu check for Vulkan Paint
#
# Verifies, without an X11/Wayland display:
#   1. Vulkan loader + ICD availability
#   2. `vulkaninfo --summary` and the detected adapter/driver
#   3. `cargo test -p vpaint-gpu` (headless wgpu compute tests)
#
# The script is intentionally tolerant: a missing `vulkaninfo` binary or missing
# display is reported as a warning, not a hard failure. Only "no Vulkan device"
# or red `vpaint-gpu` tests fail the run.
#
# Usage:
#   scripts/headless-gpu-check.sh [options]
#
# Options:
#   --info-only          only probe Vulkan/adapters, skip cargo tests
#   --skip-vulkaninfo    do not invoke vulkaninfo (only loader/ICD checks)
#   --require-vulkaninfo fail when vulkaninfo is unavailable
#   -h, --help           show this help
#
# Exit codes:
#   0  all hard checks passed (warnings allowed)
#   1  a hard check failed (no Vulkan device, GPU tests red, required tool missing)
#   2  usage error
#
# Logs: $QA_LOG_DIR (default: <workspace>/target/qa)
#   vulkaninfo-summary.txt, gpu-tests.log
# ---------------------------------------------------------------------------
set -u -o pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
QA_LOG_DIR="${QA_LOG_DIR:-$ROOT/target/qa}"
VULKAN_LOG="$QA_LOG_DIR/vulkaninfo-summary.txt"
VULKAN_ERR="$QA_LOG_DIR/vulkaninfo-stderr.txt"
GPU_LOG="$QA_LOG_DIR/gpu-tests.log"

info_only=0
skip_vulkaninfo=0
require_vulkaninfo=0
FAILURES=0
WARNINGS=0
declare -a SUMMARY=()

usage() {
    cat <<'USAGE_EOF'
Headless Vulkan / wgpu check for Vulkan Paint.

Usage: scripts/headless-gpu-check.sh [options]

Options:
  --info-only          only probe Vulkan/adapters, skip cargo tests
  --skip-vulkaninfo    do not invoke vulkaninfo (only loader/ICD checks)
  --require-vulkaninfo fail when vulkaninfo is unavailable
  -h, --help           show this help

Exit codes: 0 = passed (warnings allowed), 1 = hard check failed, 2 = usage error
USAGE_EOF
}

for arg in "$@"; do
    case "$arg" in
        --info-only) info_only=1 ;;
        --skip-vulkaninfo) skip_vulkaninfo=1 ;;
        --require-vulkaninfo) require_vulkaninfo=1 ;;
        -h | --help)
            usage
            exit 0
            ;;
        *)
            printf 'unknown argument: %s\n\n' "$arg" >&2
            usage >&2
            exit 2
            ;;
    esac
done

mkdir -p "$QA_LOG_DIR"
: >"$VULKAN_LOG"
: >"$VULKAN_ERR"
: >"$GPU_LOG"

section() { printf '\n== %s ==\n' "$*"; }
ok() {
    printf '  [ OK ] %s\n' "$*"
    SUMMARY+=("OK   $*")
}
warn() {
    printf '  [WARN] %s\n' "$*"
    SUMMARY+=("WARN $*")
    WARNINGS=$((WARNINGS + 1))
}
fail() {
    printf '  [FAIL] %s\n' "$*"
    SUMMARY+=("FAIL $*")
    FAILURES=$((FAILURES + 1))
}

printf 'Vulkan Paint — headless GPU check\n'
printf 'workspace : %s\n' "$ROOT"
printf 'date      : %s\n' "$(date -Is)"
printf 'host      : %s (%s)\n' "$(uname -n)" "$(uname -m)"
if command -v cargo >/dev/null 2>&1; then
    printf 'cargo     : %s\n' "$(cargo --version 2>/dev/null)"
else
    fail 'cargo not found in PATH'
fi

# ---------------------------------------------------------------------------
# 1. Display state (informational only — headless is expected and supported)
# ---------------------------------------------------------------------------
section 'Display / session'
printf '  DISPLAY          = %s\n' "${DISPLAY:-<unset>}"
printf '  WAYLAND_DISPLAY  = %s\n' "${WAYLAND_DISPLAY:-<unset>}"
printf '  XDG_SESSION_TYPE = %s\n' "${XDG_SESSION_TYPE:-<unset>}"
if [[ -z "${DISPLAY:-}" && -z "${WAYLAND_DISPLAY:-}" ]]; then
    ok 'headless session: no display required for wgpu compute tests'
else
    ok 'graphical session detected (also fine for headless tests)'
fi

# ---------------------------------------------------------------------------
# 2. Vulkan loader + ICDs
# ---------------------------------------------------------------------------
section 'Vulkan loader / ICDs'
loader_found=0
if command -v ldconfig >/dev/null 2>&1 && ldconfig -p 2>/dev/null | grep -q 'libvulkan\.so'; then
    loader_found=1
    ok "loader: $(ldconfig -p 2>/dev/null | grep -m1 'libvulkan\.so' | sed -E 's/^[[:space:]]*//')"
elif [[ -e /usr/lib/libvulkan.so.1 || -e /usr/lib64/libvulkan.so.1 || -e /usr/lib/x86_64-linux-gnu/libvulkan.so.1 ]]; then
    loader_found=1
    ok 'loader: libvulkan.so.1 present (ldconfig unavailable)'
else
    fail 'Vulkan loader (libvulkan.so.1) not found — install vulkan-icd-loader / mesa-vulkan-drivers'
fi

icd_files=()
for dir in /usr/share/vulkan/icd.d "$HOME/.local/share/vulkan/icd.d" /etc/vulkan/icd.d; do
    shopt -s nullglob
    for f in "$dir"/*.json; do icd_files+=("$f"); done
    shopt -u nullglob
done
if ((${#icd_files[@]} > 0)); then
    ok "ICD manifests: ${#icd_files[@]} found"
    for f in "${icd_files[@]}"; do printf '         %s\n' "$f"; done
else
    fail 'no Vulkan ICD manifest (*.json) found — no driver can be loaded'
fi
printf '  VK_DRIVER_FILES  = %s\n' "${VK_DRIVER_FILES:-<unset>}"
printf '  VK_ICD_FILENAMES = %s\n' "${VK_ICD_FILENAMES:-<unset>}"

# ---------------------------------------------------------------------------
# 3. vulkaninfo --summary
# ---------------------------------------------------------------------------
section 'vulkaninfo --summary'
adapter=""
driver=""
if ((skip_vulkaninfo)); then
    warn 'vulkaninfo check skipped (--skip-vulkaninfo)'
elif command -v vulkaninfo >/dev/null 2>&1; then
    if vulkaninfo --summary >"$VULKAN_LOG" 2>"$VULKAN_ERR"; then
        adapter="$(grep -m1 'deviceName' "$VULKAN_LOG" | sed -E 's/^[[:space:]]*deviceName[[:space:]]*=[[:space:]]*//')"
        driver="$(grep -m1 'driverName' "$VULKAN_LOG" | sed -E 's/^[[:space:]]*driverName[[:space:]]*=[[:space:]]*//')"
        api="$(grep -m1 'apiVersion' "$VULKAN_LOG" | sed -E 's/^[[:space:]]*apiVersion[[:space:]]*=[[:space:]]*//')"
        drv_info="$(grep -m1 'driverInfo' "$VULKAN_LOG" | sed -E 's/^[[:space:]]*driverInfo[[:space:]]*=[[:space:]]*//')"
        dev_type="$(grep -m1 'deviceType' "$VULKAN_LOG" | sed -E 's/^[[:space:]]*deviceType[[:space:]]*=[[:space:]]*//')"
        driver_id="$(grep -m1 'driverID' "$VULKAN_LOG" | sed -E 's/^[[:space:]]*driverID[[:space:]]*=[[:space:]]*//')"
        if [[ -z "$adapter" ]]; then
            fail 'vulkaninfo reported no physical device (headless Vulkan unusable)'
        else
            ok "adapter: $adapter"
            printf '         driverID  = %s\n' "${driver_id:-<unknown>}"
            printf '         driver    = %s\n' "${driver:-<unknown>}"
            printf '         driverInfo= %s\n' "${drv_info:-<unknown>}"
            printf '         apiVersion= %s\n' "${api:-<unknown>}"
            printf '         deviceType= %s\n' "${dev_type:-<unknown>}"
            if grep -Eqi 'llvmpipe|lavapipe|swiftshader|software' "$VULKAN_LOG"; then
                warn "software Vulkan adapter detected — GPU tests may be slow: $adapter"
            fi
        fi
        if grep -qi "DISPLAY.*not set" "$VULKAN_ERR"; then
            ok 'vulkaninfo ran headless (surface info skipped, no display needed)'
        fi
    else
        if ((require_vulkaninfo)); then
            fail 'vulkaninfo --summary failed (see log)'
        else
            warn 'vulkaninfo --summary failed (see log; --require-vulkaninfo makes this fatal)'
        fi
        tail -n 5 "$VULKAN_ERR" 2>/dev/null | sed 's/^/         /'
    fi
else
    if ((require_vulkaninfo)); then
        fail 'vulkaninfo not installed (--require-vulkaninfo)'
    else
        warn 'vulkaninfo not installed (package: vulkan-tools); relying on cargo tests'
    fi
fi

# Report summary lines to the console in a compact form.
if grep -q 'deviceName' "$VULKAN_LOG" 2>/dev/null; then
    printf '\n  --- vulkaninfo device summary ---\n'
    sed -n '/Devices:/,$p' "$VULKAN_LOG" | sed 's/^/  /'
fi

# ---------------------------------------------------------------------------
# 4. `cargo test -p vpaint-gpu` (headless wgpu)
# ---------------------------------------------------------------------------
gpu_status=0
if ((info_only)); then
    warn 'cargo test -p vpaint-gpu skipped (--info-only)'
else
    section 'cargo test -p vpaint-gpu'
    if ! command -v cargo >/dev/null 2>&1; then
        fail 'cannot run GPU tests: cargo missing'
    else
        # Force the Vulkan backend unless the caller selected another one.
        export WGPU_BACKEND="${WGPU_BACKEND:-vulkan}"
        printf '  WGPU_BACKEND = %s\n' "$WGPU_BACKEND"
        printf '  log          = %s\n\n' "$GPU_LOG"
        (cd "$ROOT" && cargo test -p vpaint-gpu -- --nocapture 2>&1 | tee "$GPU_LOG")
        gpu_status=${PIPESTATUS[0]}
        if ((gpu_status != 0)); then
            fail "cargo test -p vpaint-gpu exited with status $gpu_status"
        else
            # Distinguish "tests ran and passed" from "no tests yet". Note that a
            # crate can emit an extra empty doc-test target ("running 0 tests"),
            # so count the aggregated passed total instead of sniffing one line.
            passed=$(grep -oE '[0-9]+ passed' "$GPU_LOG" | awk '{s+=$1} END {print s+0}')
            failed=$(grep -oE '[0-9]+ failed' "$GPU_LOG" | awk '{s+=$1} END {print s+0}')
            if ((failed > 0)); then
                fail "GPU tests: $passed passed, $failed failed"
            elif ((passed == 0)); then
                warn 'cargo test -p vpaint-gpu ran 0 tests (GPU crate may still be a stub)'
            else
                ok "GPU tests: $passed passed, 0 failed"
            fi
        fi

        # Adapter/backend evidence printed by the test itself (if any).
        backend_lines="$(grep -Ei 'adapter|backend|driver|vulkan|radv|lavapipe|wgpu' "$GPU_LOG" | grep -v '^   Compiling' | grep -v '^   Checking' | head -n 20 || true)"
        if [[ -n "$backend_lines" ]]; then
            printf '\n  --- adapter/backend info from wgpu test output ---\n'
            printf '%s\n' "$backend_lines" | sed 's/^/  /'
        else
            warn 'GPU test output contained no adapter/backend lines (gpu-dev may not log them yet)'
        fi
    fi
fi

# ---------------------------------------------------------------------------
# 5. Summary
# ---------------------------------------------------------------------------
section 'Summary'
printf '  workspace : %s\n' "$ROOT"
printf '  adapter   : %s\n' "${adapter:-<unknown>}"
printf '  driver    : %s\n' "${driver:-<unknown>}"
printf '  logs      : %s\n' "$QA_LOG_DIR"
if ((${#SUMMARY[@]} > 0)); then
    printf '\n'
    for line in "${SUMMARY[@]}"; do printf '  %s\n' "$line"; done
fi
printf '\n  failures=%d warnings=%d\n' "$FAILURES" "$WARNINGS"

if ((FAILURES > 0)); then
    printf 'RESULT: FAIL\n'
    exit 1
fi
printf 'RESULT: PASS\n'
exit 0
