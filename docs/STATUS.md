# Status (Integration 2026-12-13)

## Verifiziert

| Check | Ergebnis |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo check --workspace --all-targets` | PASS |
| `cargo test --workspace` | 588 passed, 0 failed |
| QA-Suite `tests/qa` | 518 passed, 0 failed |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS |
| `bash scripts/headless-gpu-check.sh` | PASS, 45/45 GPU-Tests |
| Vulkan-Adapter | AMD Radeon 780M Graphics (RADV PHOENIX), Mesa 26.3.1, Vulkan 1.4.363 |
| Release-Build | `target/release/vpaint` (22 MB), `--version` = 0.1.0, SHA256 `a29865c6fe0050a1b144fdb77d38617bcf2bae34596964bf60f1d15cd904969b` |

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
- `docs/CLONE-STAMP.md` (Kopierstempel)
- `docs/HISTORY.md` (Verlauf, Labels, Panel)
- `docs/PDF-EXPORT.md` (PDF-Struktur, Seiten, Pixel)
- `docs/LAYER-THUMBNAILS.md` (Ebenen-Vorschauen)
- `docs/MOVE-SELECTION.md` (Move Selected Pixels)
- `docs/COLOR-PICKER.md` (HSV/Hex/Palette)
- `docs/PERFORMANCE.md` (GPU-Layer-Cache)
- `target/qa/*.log` (QA-Logs)
- Paint.NET-RE-Reports: `/home/fj/Schreibtisch/re tools/reports/paintnet-reverse/`
