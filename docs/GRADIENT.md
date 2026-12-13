# Gradient-Tool (v0.6)

## Core

```rust
GradientKind { Linear, Radial }
GradientOptions { kind, start: Rgba8, end: Rgba8 }
paint_gradient(surface, selection, from, to, options)
```

- **Linear:** `t = clamp(dot(p−from, to−from) / |to−from|², 0, 1)`
- **Radial:** `t = clamp(|p−from| / |to−from|, 0, 1)`
- RGBA straight-Lerp start→end (inkl. Alpha)
- `from == to` → Füllung mit Startfarbe
- Selection-Coverage multipliziert Alpha, Source-over auf Bestand, Clipping
- extreme Koordinaten sicher (Cast vor Subtraktion, Regressionstest)

`Tool::Gradient`, Shortcut **G**, `Tool::COUNT = 14`.

## UI

- Toolbar/Taste **G**
- Panel **Farbverlauf (G)**: Linear/Radial, zweite Farbe + Alpha
  (Start = Primärfarbe, Ende = Sekundärfarbe)
- Drag auf Canvas mit Live-Vorschau (Linie + Farbpunkte), Release malt
- Klick ohne Ziehen = Punkt-Füllung mit Startfarbe
- Selection maskiert; Gruppen-Auswahl blockt; Undo/GPU dirty/Status
- `secondary_color` und Gradient-Typ werden in den Settings persistiert

## Verifikation

- Core: `gradient.rs`, 254 Tests
- App: 74 Tests (Shortcut/Parameter/Degenerate/Settings)
- QA: `tests/gradient_tool.rs` 14 Tests (unabhängige Linear-/Radial-Referenz,
  Extremkoordinaten-Regression)
- Gesamt: 401 Workspace + 296 QA, 27 Headless-Vulkan-Tests

## 7 Gradiententypen (v1.59)

`GradientKind::COUNT = 7`:

- **Linear** — Projektion entlang from→to
- **Linear Reflected** — `|Projektion|` (symmetrisch um from)
- **Diamond** — `(|dx|+|dy|)/|v|`
- **Radial** — `|d|/|v|`
- **Conical** — Winkel um from relativ zu from→to
- **Spiral Clockwise / Anticlockwise** — Conical ± Radial, mod 1

Alle: t clamp 0..1, straight-Alpha-Lerp, Selection-Coverage, `from==to` =
Startfarbe. UI-ComboBox mit deutschen Labels; Settings-Roundtrip.
