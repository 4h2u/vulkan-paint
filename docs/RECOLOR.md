# Recolor-Werkzeug (v1.33)

## Tool

`Tool::Recolor` — Shortcut **R**, `Tool::COUNT = 16`.

- **Klick** auf die aktive Bitmap-Ebene sampelt die Ziel-Farbe (RGBA inkl. Alpha)
- **Ziehen** ersetzt alle Pixel mit max. Per-Kanal-Distanz ≤ Toleranz
- Toleranz-Slider 0–255 im Panel (0 = nur exakte Farbe)
- Brush-Radius/Härte/Opacity, Selection-Coverage
- **Alpha bleibt unverändert**
- ein Strich = ein Undo-Schritt „Farbe ersetzen“ (nur bei Änderung)
- GPU dirty über den Dirty-Rect
- Gruppen blocken

## Core

```rust
recolor_stamp(..., target, color, tolerance, settings, center)
recolor_line(..., target, color, tolerance, settings, from, to)
recolor_matches(pixel, target, tolerance)
```

- Match: max. Distanz über R,G,B,A
- Treffer: RGB-Lerp Richtung `color` mit Coverage; Alpha unverändert
- Dirty Rect nur tatsächlich geänderte Pixel, Clipping, 0-Größen
- Target ist Parameter → kein Feedback-Loop

## Verifikation

- Core 352 Tests (9 Recolor)
- App 155 Tests (2 Recolor)
- QA `tests/recolor_tool.rs` 7 Tests
- Gesamt: 688 Workspace + 599 QA, 49 Headless-Vulkan-Tests
