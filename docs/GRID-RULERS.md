# Grid und Lineale (v1.21)

## Einstellungen

- `show_grid` (Default false)
- `grid_size` (Default 32, 4–256 Dokumentpixel)
- `show_rulers` (Default true)
- Dialog **Bearbeiten → Einstellungen…**, Reset auf Defaults, Autosave

## Canvas

- **Grid**: halbtransparente Linien im Dokumentraster, zoom-skaliert, an der
  Dokument-Origin verankert, auf die Bildfläche geclippt; bei <3 px
  Bildschirmabstand ausgeblendet
- **Lineale**: 18-px-Bänder oben/links, Ticks und Labels in Dokumentpixeln,
  „schöne“ Schrittweiten 1/2/5/10/… mit `step·zoom ≥ 50 px`,
  gelber Mauspositions-Marker
- Interaktion/Außenbereich unverändert

## Verifikation

- App 137 Tests (Grid-/Ruler-Helfer, Settings-Clamp/Roundtrip)
- QA `tests/grid_ruler_contract.rs` 7 Tests (Rasterformel, 4096-Cap,
  Ruler-Step/Ticks/Labels, Defaults/Clamps)
- Gesamt: 590 Workspace + 525 QA, 45 Headless-Vulkan-Tests
