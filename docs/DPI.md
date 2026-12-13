# DPI / Auflösung (v1.23)

## Core

```rust
Document::new_with_dpi(w, h, dpi_x, dpi_y)
Document::dpi(), dpi_x(), dpi_y(), set_dpi(x, y)
```

- Default 96×96; Clamp 1–1000, NaN→96, ±Inf saturiert
- `DocumentSnapshot`/Undo inkl. DPI; Restore repariert ungültige Werte
- alle Bild-/Layer-Operationen erhalten DPI

## Projektformat

- `.vpaint` v2: optionale `dpi_x`/`dpi_y` (Default 96)
- v1: 96; eingeschmuggelte DPI-Felder in v1 werden ignoriert
- Custom-DPI erzwingt v2 (auch nur eine Achse)
- Out-of-Range beim Laden geklemmt; Nicht-Float = Schemafehler

## UI

- **Datei → Neu…**: DPI X/Y
- **Bild → Bild skalieren…**: DPI X/Y, Größe+DPI als ein Undo-Schritt
- Statusbar: „96×96 DPI“ (Dezimalstellen bei Bedarf)
- No-Op bei unveränderter Größe und DPI

## Verifikation

- Core 322 Tests (7 DPI)
- IO 98 Tests (Projekt-DPI)
- App 141 Tests (4 DPI)
- QA `tests/dpi_contract.rs` 8 Tests
- Gesamt: 607 Workspace + 540 QA, 45 Headless-Vulkan-Tests
