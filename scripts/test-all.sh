#!/usr/bin/env bash
# ---------------------------------------------------------------------------
# Full QA run for Vulkan Paint
#
# Runs, in order:
#   1. cargo fmt --check        (workspace + QA integration package)
#   2. cargo check --workspace  (all targets)
#   3. cargo build -p vpaint-plugin-sepia (native sample plugin for the ABI test)
#   4. cargo test --workspace --no-fail-fast (crate unit + integration tests)
#   5. cargo test --manifest-path tests/qa/Cargo.toml --no-fail-fast (QA suite)
#   6. optional: clippy (--clippy)
#   7. optional: scripts/headless-gpu-check.sh (--with-gpu)
#
# Usage:
#   scripts/test-all.sh [--with-gpu] [--clippy] [-h|--help]
#
# Every step is logged to $QA_LOG_DIR (default: <workspace>/target/qa).
# Exit code 0 only if every executed step passed.
# ---------------------------------------------------------------------------
set -u -o pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
QA_LOG_DIR="${QA_LOG_DIR:-$ROOT/target/qa}"
with_gpu=0
with_clippy=0

usage() {
    cat <<'USAGE_EOF'
Full QA run for Vulkan Paint.

Usage: scripts/test-all.sh [options]

Options:
  --with-gpu   additionally run scripts/headless-gpu-check.sh
  --clippy     additionally run clippy with -D warnings
  -h, --help   show this help
USAGE_EOF
}

for arg in "$@"; do
    case "$arg" in
        --with-gpu) with_gpu=1 ;;
        --clippy) with_clippy=1 ;;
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
declare -a NAMES=()
declare -a RESULTS=()
declare -a DURATIONS=()
declare -a LOGFILES=()

section() { printf '\n== %s ==\n' "$*"; }

# Aggregated `cargo test` numbers from a log file, e.g. "64 passed, 0 failed".
# Only real `test result:` lines are counted; summary/wrapper output otherwise
# double-counts the same numbers.
test_totals() {
    local log="$1"
    local passed failed
    passed=$(grep -E '^test result:' "$log" | grep -oE '[0-9]+ passed' | awk '{s+=$1} END {print s+0}')
    failed=$(grep -E '^test result:' "$log" | grep -oE '[0-9]+ failed' | awk '{s+=$1} END {print s+0}')
    printf '%s passed, %s failed' "$passed" "$failed"
}

# run_step NAME -- command...
run_step() {
    local name="$1"
    shift
    [ "$1" = "--" ] && shift
    local log="$QA_LOG_DIR/$name.log"
    local start=$SECONDS
    section "$name"
    printf '  $ %s\n' "$*"
    printf '  log: %s\n' "$log"
    if "$@" >"$log" 2>&1; then
        local status=OK
    else
        local status=FAIL
    fi
    local duration=$((SECONDS - start))
    NAMES+=("$name")
    RESULTS+=("$status")
    DURATIONS+=("${duration}s")
    LOGFILES+=("$log")

    if [ "$status" = OK ]; then
        if grep -q 'test result:' "$log"; then
            printf '  [ OK ] %s (%s) in %ss\n' "$name" "$(test_totals "$log")" "$duration"
        else
            printf '  [ OK ] %s in %ss\n' "$name" "$duration"
        fi
    else
        printf '  [FAIL] %s (exit != 0) in %ss\n' "$name" "$duration"
        printf '  --- last 30 log lines ---\n'
        tail -n 30 "$log" | sed 's/^/  /'
    fi
}

cd "$ROOT" || exit 1

printf 'Vulkan Paint — QA run\n'
printf 'workspace: %s\n' "$ROOT"
printf 'date     : %s\n' "$(date -Is)"
printf 'cargo    : %s\n' "$(cargo --version 2>/dev/null || echo '<missing>')"

run_step fmt-workspace -- cargo fmt --all -- --check
run_step fmt-qa -- cargo fmt --manifest-path tests/qa/Cargo.toml -- --check
run_step check-workspace -- cargo check --workspace --all-targets
# The QA plugin_abi test loads the real sample plugin from target/debug.
run_step build-sepia-plugin -- cargo build -p vpaint-plugin-sepia
run_step build-v2-preview-plugin -- cargo build -p vpaint-plugin-v2-preview
run_step build-ascii-wake-plugin -- cargo build -p vpaint-plugin-ascii-wake
run_step test-workspace -- cargo test --workspace --no-fail-fast
run_step test-qa -- cargo test --manifest-path tests/qa/Cargo.toml --target-dir target --no-fail-fast

if ((with_clippy)); then
    run_step clippy-workspace -- cargo clippy --workspace --all-targets -- -D warnings
    run_step clippy-qa -- cargo clippy --manifest-path tests/qa/Cargo.toml --all-targets --target-dir target -- -D warnings
fi

if ((with_gpu)); then
    run_step gpu-headless -- "$ROOT/scripts/headless-gpu-check.sh"
fi

section 'Summary'
failures=0
for i in "${!NAMES[@]}"; do
    printf '  [%-4s] %-18s %-6s %s\n' "${RESULTS[$i]}" "${NAMES[$i]}" "${DURATIONS[$i]}" "${LOGFILES[$i]}"
    if [ "${RESULTS[$i]}" = FAIL ]; then failures=$((failures + 1)); fi
done
printf '\n  %d step(s) failed, %d step(s) total\n' "$failures" "${#NAMES[@]}"

if ((failures > 0)); then
    printf 'RESULT: FAIL\n'
    exit 1
fi
printf 'RESULT: PASS\n'
exit 0
