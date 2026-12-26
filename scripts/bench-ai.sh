#!/usr/bin/env bash
# Release AI benchmark runner. No root, no network, no weights.
#
#   scripts/bench-ai.sh --quick
#   scripts/bench-ai.sh --full --out /tmp/vpaint-ai-bench
#
# Quote only the release CSV/Markdown. cpu_fallback=true is an honest result,
# not a failure. Exit 0 on a completed report, 2 on bad arguments, 1 on build
# or write errors.
set -euo pipefail

mode=(--quick)
out="target/ai-bench"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --quick) mode=(--quick); shift ;;
    --full) mode=(--full); shift ;;
    --out)
      [[ $# -ge 2 ]] || { echo "--out needs a directory" >&2; exit 2; }
      out="$2"
      shift 2
      ;;
    -h|--help)
      echo "usage: scripts/bench-ai.sh [--quick|--full] [--out DIR]"
      exit 0
      ;;
    *) echo "unknown argument $1" >&2; exit 2 ;;
  esac
done

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root"
mkdir -p "$out"

echo "building vpaint-ai-bench (release)"
cargo build -p vpaint-ai-bench --release --offline
bin="$root/target/release/vpaint-ai-bench"
if [[ ! -x "$bin" ]]; then
  echo "missing $bin" >&2
  exit 1
fi

echo "running ${mode[*]} -> $out"
"$bin" "${mode[@]}" --out "$out"
echo "summary: $out/ai-bench.md"
exit 0
