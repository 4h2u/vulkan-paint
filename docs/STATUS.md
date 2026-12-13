# Status (Integration 2026-12-13)

## Verifiziert

| Check | Ergebnis |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo check --workspace --all-targets` | PASS |
| `cargo test --workspace` | 328 passed, 0 failed |
| QA-Suite `tests/qa` | 240 passed, 0 failed |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS |
| `bash scripts/headless-gpu-check.sh` | PASS, 21/21 GPU-Tests |
| Vulkan-Adapter | AMD Radeon 780M Graphics (RADV PHOENIX), Mesa 26.3.1, Vulkan 1.4.363 |
| Release-Build | `target/release/vpaint` (17 MB), `--version` = 0.1.0, SHA256 `762fb94b9176b42677e9262c537de61e972111bf3f0e26f93eafd4613d2d12ea` |

## Nicht verifiziert

- Interaktiver GUI-Start: kein `DISPLAY`/`WAYLAND_DISPLAY` in der Agent-Shell;
  X-Displays `:0`/`:1` verlangen Authorization. Headless-Vulkan und CLI sind
  getestet, ein echter Fenster-Smoke-Test bleibt manuell.
- Kein Paint.NET-Paritätstest (bewusst; siehe `FEATURE-MATRIX.md`).

## Wichtige Artefakte

- `docs/ARCHITECTURE.md`, `docs/API-CONTRACT.md`, `docs/TESTING.md`
- `docs/FEATURE-MATRIX.md` (Paint.NET-Paritätsplan)
- `docs/EFFECTS.md` (GPU-/CPU-Effekte, Semantik, Grenzen)
- `docs/IMAGE-OPS.md` (Merge/Crop/Rotate/Flip/Resize)
- `docs/SELECTION-TOOLS.md` (Feather, Magic Wand, Combine)
- `docs/SHAPES-TEXT.md` (Shape-Tools, Text)
- `target/qa/*.log` (QA-Logs)
- Paint.NET-RE-Reports: `/home/fj/Schreibtisch/re tools/reports/paintnet-reverse/`
