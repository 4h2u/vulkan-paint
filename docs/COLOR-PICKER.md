# Farbwahl HSV/Hex/Palette (v1.18)

## Panel

- Zielumschalter **Primär / Sekundär**
- RGB-Color-Button + **HSV-Slider** (H 0–360°, S/V 0–100 %)
- **Hex-Feld** (`#RRGGBB`, `RRGGBB`, `#RGB`/`RGB`, case-insensitiv)
  - gültig → sofortige Anwendung, Alpha bleibt
  - ungültig → rote Meldung, Farbe unverändert
- separater Alpha-Slider je Ziel
- **24-Farben-Palette**: Linksklick Primär, Rechtsklick/Strg/Shift Sekundär
- Fußzeile mit Hex + RGBA

## Helfer

- `rgb_to_hsv` / `hsv_to_rgb` (H 0–360 Wrap, S/V clamp, NaN-sicher, Grau H=0)
- `parse_hex` / `format_hex`
- Palette deckend und eindeutig, inkl. Graurampe

## Verifikation

- App 133 Tests (7 Farbwahl-Tests)
- QA `tests/color_picker_contract.rs` 6 Tests (unabhängige Referenz, >400 RGB-Gitter)
- Gesamt: 574 Workspace + 498 QA, 33 Headless-Vulkan-Tests
