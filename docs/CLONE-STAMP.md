# Clone Stamp (v1.2)

## Core

```rust
Tool::CloneStamp  // Shortcut S, Tool::COUNT = 15
clone_stamp(surface, selection, source, offset, settings, center) -> Option<Rect>
clone_line(surface, selection, source, offset, settings, from, to) -> Option<Rect>
```

- Sample: `source[center + offset]` (i64-Mapping, out-of-bounds → skip)
- `offset = source_anchor − destination_anchor`
- Coverage: Brush-Falloff (Radius/Härte/Opacity) × Selection-Coverage
- Normal-Blending, Quell-Alpha respektiert, Alpha 0 überspringt
- Source ist separater Snapshot → **kein Feedback/Smearing**
- Dirty Rect nur tatsächlich geänderte Pixel; nichts geändert → `None`

## UI

- Tool **Kopierstempel (S)**
- **Alt+Klick** setzt den Source-Anker (grüner Ring, malt nicht)
- Drag malt mit festem Offset; Source-Crosshair zeigt aktuelle Quellposition
- Klick = einzelner Tupfer
- Pinsel-Settings, Selection, Undo, GPU dirty
- Gruppen-Auswahl blockt; ohne Quelle nur Statusmeldung
- History erst bei tatsächlicher Pixeländerung (kein leerer Undo-Schritt)

## Verifikation

- Core 275 Tests (9 Clone-Tests, gemeinsame `DabGeometry` mit Brush)
- App 88 Tests (Offset-/Enabled-/State-Logik)
- QA 13 Tests (`tests/qa/tests/clone_stamp_tool.rs`) inkl. 180-Kombinationen-Referenz
- Gesamt: 450 Workspace + 349 QA, 29 Headless-Vulkan-Tests
