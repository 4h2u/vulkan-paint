# Shapes und Text (v0.3)

## Tools

| Tool | Shortcut | Verhalten |
|---|---|---|
| Rectangle | U | Drag erzeugt Rechteck, Filled/Outline |
| Ellipse | O | Drag erzeugt Ellipse, 4×4-Supersampling-AA |
| Line | L | Drag erzeugt Linie mit Breite/AA |
| Text | T | Klick setzt Position, Dialog für Text/Größe/Farbe |

## Shape-Helfer (Core)

```rust
ShapeStyle { Filled, Outline }
ShapeOptions { style, stroke_width }
paint_rect(surface, selection, rect, color, options)
paint_ellipse(surface, selection, rect, color, options)
paint_line_shape(surface, selection, from, to, color, width)
```

- straight-alpha, `BlendMode::Normal`, Selection-Coverage, Surface-Clipping
- Rect-Outline: äußeres Rect minus eingerücktes Rect (fraktionale AA-Kante)
- Ellipse: 4×4-Supersampling, Outline = Außenellipse minus Innenellipse
- Linie: Distanz-Coverage mit 1px-Feather; `from == to` malt einen Dot
- Stroke-Width clamp 1..16384, NaN→1, keine Panik bei Extremkoordinaten

## Text (App)

- `fontdue` + eingebettete **DejaVu Sans** (`assets/DejaVuSans.ttf`)
- Layout: harte `\n`, Wortumbruch an Canvas-Breite, zeichenweiser Umbruch
  überlanger Wörter
- Rasterisierung: Glyph-Coverage × Selection-Coverage × Alpha, `blend_over`,
  Clipping; keine Änderung bei leerem Text/Alpha 0
- Position per Klick auf Canvas; Text/Größe (4–512)/Farbe im Dialog
- Undo/History nur bei sichtbaren Pixeln

## UI

- Toolbar enthält alle 13 `Tool`-Varianten
- Panel „Formen“: Filled/Outline-Radio + Konturbreite 1–64
- Live-Vorschau beim Ziehen; Commit bei Release
- Text-Dialog: mehrzeilig, Größe, Farbe+Alpha, Zurücksetzen/Stempeln/Abbrechen,
  Esc schließt

## Verifikation

- Core: `shapes.rs` + Tool (220 Tests)
- UI: `text.rs`, Canvas/Actions/Panels (52 Tests)
- QA: `tests/shapes_tools.rs` (22 Tests) + Workspace-Lauf
- Gesamt: 328 Workspace + 240 QA, 21 Headless-Vulkan-Tests

## Text-Formatierung (v1.16)

- Eingebettete DejaVu-Varianten: Regular, **Bold**, **Oblique**, **BoldOblique**
- `TextStyle { bold, italic }` mit Fallback auf Regular
- `TextAlign { Left, Center, Right }`: jede Zeile wird an der Textposition
  ausgerichtet; Zeilenabstand aus Font-Metriken
- Dialog: Checkboxen Fett/Kursiv + Ausrichtung; Wort-/Zeichenumbruch bleibt
- Rendering: Glyph-Coverage × Selection × Alpha, `blend_over`, Clipping
- Tests: App 17 Text-Tests; QA prüft sfnt-Struktur/Hashes der Font-Assets

## Pencil + Freeform Shape (v1.50)

- **Pencil (P)**: 1-px-Bresenham-Linie in Primärfarbe, keine Brush-/AA-
  Einstellungen; Selection-Coverage multipliziert Alpha; Offscreen-Clipping.
- **Freeform Shape (K)**: Klicks setzen Polygonpunkte, Doppelklick/Enter
  schließt, Esc verwirft; Füllung über Polygonmaske oder Kontur mit
  Strichbreite; Selection/Undo/GPU-Dirty.
- `Tool::COUNT = 18`.

## Curve-Werkzeug (v1.57)

- `Tool::CurveShape`, O-Gruppe: Line → Curve → Rectangle → Ellipse → Freeform
  (Shift rückwärts), `Tool::COUNT = 22`
- Quadratische Bézierkurve: Kontrollpunkt = Mitte + Normale·`bend·|d|/2`
- Krümmung −2…2 im Formen-Panel, 0 = gerade Linie (byte-exakt LineShape)
- Sample-Polyline 16…256 Segmente, Strichbreite/Farbe/Selection wie Shapes
- Drag-Vorschau, Release malt, ein Undo-Schritt; Esc verwirft

## Schriftfamilien (v1.64)

- Text-Dialog hat eine **Familien-ComboBox** aus allen installierten
  Systemschriften (fontdb/fontconfig), dedupliziert/sortiert.
- Eingebettete **DejaVu Sans** ist immer verfügbar und dient als Fallback
  für unbekannte/leere Familien.
- Fett/Kursiv werden über Weight/Style der Familie gesucht, sonst Regular.
- Fonts werden pro (Familie, Stil) gecacht; Layout/Umbruch/Ausrichtung,
  Alpha und Selection-Maskierung bleiben unverändert.
