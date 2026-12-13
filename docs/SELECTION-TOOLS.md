# Auswahlwerkzeuge (v0.2)

## Formen und Combine

Rechteck, Ellipse und Lasso erzeugen weiche 8-Bit-Coverage-Masken
(2×2-Supersampling bei Ellipse, Even-Odd-Scanline beim Lasso).

`SelectionCombineMode`:

| Modus | Formel |
|---|---|
| Replace | `b` |
| Add | `max(a,b)` |
| Subtract | `a·(255−b)/255` |
| Intersect | `a·b/255` |
| Xor | `a+b−2·(a·b/255)` |

UI: ComboBox im Auswahl-Panel; Modifier **Shift=Add, Alt=Subtract,
Shift+Alt=Intersect, Ctrl/Cmd=Xor**. Jede echte Änderung ist ein Undo-Schritt.

## Feather

`Selection::feather(radius)` (0–64): separabler Gauß auf der Maske,
Edge-Repeat, f32-Zwischenpass, Ergebnis u8; Radius 0/NaN = exakte Kopie.
UI: *Auswahl weichzeichnen…* mit Radius-Dialog.

## Magic Wand

`magic_wand(surface, seed, tolerance: u8, options)`:

- Referenzfarbe = Seed-Pixel; Treffer bei **max. Per-Kanal-Distanz inkl. Alpha**
  ≤ Toleranz
- `Contiguous`: 4-Nachbar-Floodfill; `Global`: alle Treffer der Surface
- Seed außerhalb/leere Surface → leere Auswahl
- UI: Tool **W**, Toleranz-Slider 0–255, Checkbox „Zusammenhängend“;
  Klick erzeugt Auswahl (aktive Ebene) und kombiniert sie mit dem aktuellen
  Combine-Modus/Modifiern; Rechtsklick hebt die Auswahl auf.

## Verifikation

- Core: `selection.rs`, `effects.rs` (169 Tests)
- QA: `tests/feather_magic_wand.rs` (15 Tests), `blur_combine_cpu.rs`
- GPU-Effekt-Maskierung: 19 Headless-Vulkan-Tests
- Gesamtstand: 258 Workspace + 164 QA

## Select All / Invert / Deselect (v1.6)

- **Ctrl+A**: alles auswählen; bei bereits voller Auswahl kein Undo-Eintrag
- **Ctrl+I**: Auswahl invertieren (`Selection::inverted`, `255 - coverage`,
  weiche Kanten bleiben weich; ohne Auswahl → alles auswählen)
- **Esc**: Auswahl aufheben
- History/Undo nur bei echter Änderung; Statusmeldungen

## Echte Auswahlkontur (v1.49)

- Canvas zeichnet nicht mehr `Selection::bounds()`, sondern die echte Kontur aus
  `Selection::boundary_segments(128)` (Pixel-Ecken -> Screen).
- Lasso, Ellipse, Magic Wand und weiche Masken zeigen damit ihre tatsächliche
  Form; rechteckige Auswahlen bleiben rechteckig.
- Segment-Semantik: Einheitskanten zwischen coverage>=threshold und
  nicht-ausgewählt/Außenrand, jede Kante genau einmal.

## Auswahl-Transformation (v1.69)

**Bearbeiten → Auswahl transformieren…**

- Skalierung X/Y 10–400 %
- Rotation −180…180°
- Transformation um das Dokumentzentrum
- inverse Abbildung, nearest, Coverage exakt kopiert (weiche Kanten)
- außerhalb → 0
- **ein** History-Schritt „Auswahl transformieren“
- Identity 100 %/100 %/0° oder leere Auswahl = No-op
- Abbrechen/Esc ohne Änderung
