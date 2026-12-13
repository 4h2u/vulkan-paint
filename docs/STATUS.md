# Status (Integration 2026-12-13)

## Verifiziert

| Check | Ergebnis |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo check --workspace --all-targets` | PASS |
| `cargo test --workspace` | 440 passed, 0 failed |
| QA-Suite `tests/qa` | 336 passed, 0 failed |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS |
| `bash scripts/headless-gpu-check.sh` | PASS, 29/29 GPU-Tests |
| Vulkan-Adapter | AMD Radeon 780M Graphics (RADV PHOENIX), Mesa 26.3.1, Vulkan 1.4.363 |
| Release-Build | `target/release/vpaint` (20 MB), `--version` = 0.1.0, SHA256 `33a4d78e4b216188dc771dbf3e41b3b7e80929e968d62aa50564831fcf7221d5` |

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
- `docs/GRADIENT.md` (Gradient-Tool)
- `docs/LAYER-GROUPS.md` (Layer-Baum, Gruppen, Projekt v2)
- `docs/SETTINGS-CLIPBOARD.md` (Settings, MRU, Clipboard)
- `docs/FORMATS.md` (Bildformate Import/Export)
- `target/qa/*.log` (QA-Logs)
- Paint.NET-RE-Reports: `/home/fj/Schreibtisch/re tools/reports/paintnet-reverse/`
