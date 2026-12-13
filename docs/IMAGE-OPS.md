# Layer- und Bildoperationen

## Merge Down

`Document::merge_down(index)` führt die Ebene `index` (oben) mit `index - 1`
(unten) zusammen:

- obere BlendMode/Opacity werden eingerechnet, Opacity der unteren in Alpha gebacken,
- Ergebnis ist eine `Normal`-Ebene mit Opacity 1, Name/ID der unteren Ebene,
- aktiver Index folgt der gemergten Ebene,
- `false` am Boden/out-of-range sowie bei **gemischter Sichtbarkeit** der beiden
  Ebenen (WYSIWYG: eine ausgeblendete Ebene darf nicht plötzlich sichtbar werden),
- beide unsichtbar ist erlaubt; das Ergebnis bleibt unsichtbar.

Bekannte Grenze: der BlendMode der unteren Ebene wird nicht in die resultierende
Normal-Ebene eingebacken; das ist dokumentiert und durch Tests abgedeckt.

## Crop / Crop to Selection

`Document::crop(rect)` schneidet alle Layer auf `rect ∩ Dokument`, aktualisiert
die Dokumentmaße, leert die Auswahl und liefert `false` ohne Überlappung.
`crop_to_selection()` nutzt `Selection::bounds()`, ist ohne bzw. bei leerer
Auswahl `false`.

## Rotation / Flip

- `rotate_90_cw`/`rotate_90_ccw`: alle Layer, Dimensionen werden getauscht,
  Auswahl geleert.
- `flip_horizontal`/`flip_vertical`: alle Layer, Dimensionen bleiben.
- 4× Rotation und 2× Flip sind Identität (Pixel + Maße).

## Resize Image

`Document::resize_image(w, h, filter)` mit `ResampleFilter::{Nearest, Bilinear}`:

- Zielmaße `[1, 16384]`, Seitenverhältnis frei,
- alle Layer werden resampled, Auswahl geleert, gleiche Größe = `false`,
- Nearest: Pixelzentren `floor((x+0.5)·src/dst)`, clamped,
- Bilinear: `(x+0.5)·src/dst−0.5`, clamped, **premultiplied** interpoliert
  (keine dunklen Transparenzränder).

## UI

Menü **Ebene → Mit darunterliegender zusammenführen** (disabled am Boden oder bei
gemischter Sichtbarkeit, mit Hover-Grund).

Menü **Bild**:

- **Auf Auswahl zuschneiden** (nur mit Auswahl aktiv)
- **Bild skalieren…** — Breite/Höhe, Seitenverhältnis-Lock, Nearest/Bilinear,
  Originalgröße/Zurücksetzen, Skalieren/Abbrechen (Esc)
- **90° im/gegen den Uhrzeigersinn drehen**
- **Horizontal/Vertikal spiegeln**

Alle Aktionen schreiben vorher einen History-Snapshot; Größenänderungen lösen
einen Canvas-Refit und GPU-Recomposite aus. Undo/Redo stellt Maße und Layer wieder
her.

## Verifikation

- Core: `crates/vpaint-core/src/document.rs`, `surface.rs` (152 Tests)
- QA: `tests/qa/tests/layer_canvas_ops.rs` (26 Tests)
- UI: `crates/vpaint-app/src/app.rs`/`actions.rs`/`panels.rs` (28 Tests)
- Gesamt: 232 Workspace + 146 QA, 17 Headless-Vulkan-Tests

## Canvas-Größe mit Anchor (v0.3)

`CanvasAnchor` (9 Varianten: TopLeft, Top, …, BottomRight) positioniert den
bestehenden Bildinhalt im neuen Canvas. `Document::resize_canvas_anchored(w,h,anchor)`:

- Zielgröße clamp 1..16384,
- Wachsen → transparente Fläche auf der Gegenseite,
- Schrumpfen → Crop passend zum Anker,
- alle Layer, Layer-Metadaten bleiben, Selection wird geleert,
- `false` bei gleicher (geclamter) Größe.

UI: **Bild → Canvas-Größe…** mit 3×3-Anker-Grid, Größenfeldern und Info, ob
aufgefüllt/beschnitten wird.

## Freie Rotation

`Document::rotate(degrees)` (clockwise, −180..180 in der UI, 0.1°-Schritte):

- NaN/±Inf → 0, Normalisierung auf [0,360),
- 90/180/270 exakt über Pixel-Permutation,
- sonst inverse bilineare Rotation um das Zentrum, premultiplied Alpha,
  Sampling außerhalb → transparent,
- Canvas expandiert auf die Bounding-Box (`rotated_canvas_size`),
- alle Layer, Selection wird geleert, 0/360 = No-op.

UI: **Bild → Drehen…** mit Winkel-Slider, Schnellbuttons ±90/0/180,
Größenvorschau, Undo/Refit. Die bestehenden 90°-Menüpunkte bleiben.

## Canvas-Füllfarbe (v0.5)

`resize_canvas_anchored_with_fill(w,h,anchor,fill: Rgba8)` wie
`resize_canvas_anchored`, aber die neu exponierte Fläche wird mit `fill`
inklusive Alpha vorbelegt; alte Pixel (auch transparente) liegen darüber.
Rekursiv über Gruppen, Selection wird geleert, Clamp 1..16384,
Same-Size = `false`.

UI: **Bild → Canvas-Größe…** mit Color-Picker + Alpha und Schnellwahl
Transparent/Weiß/Aktuelle Farbe.

## Aktive-Ebene-Transformationen (v0.5)

- `rotate_active_layer(degrees)`: nur aktive Bitmap-Ebene (auch Kind einer
  Gruppe), **Dokumentgröße bleibt**; 90/180/270 exakt und zentriert, sonst
  bilineare Rotation um das Zentrum, außerhalb transparent; 0/360/NaN = No-op;
  Gruppe -> `false`; Selection bleibt erhalten.
- `flip_active_layer_horizontal/vertical`: nur aktive Bitmap, Involution,
  Dokumentgröße/Selection/andere Layer unverändert.

UI: **Ebene → Ebene transformieren** (90° CW/CCW, 180°, H/V spiegeln), aktiv
nur für Bitmap-Ebenen/-Kinder; Gruppen-Auswahl deaktiviert das Untermenü.

## Bild als Ebene importieren (v1.4)

- **Datei → Als Ebene importieren…** (Pfad-Dialog)
- **Drag&Drop mit Ctrl/Cmd** = als Ebene importieren; ohne Modifier Dokument öffnen
- Ablauf: `vpaint_io::load_image` → Composite → auf Dokumentgröße **zentriert**
  und außen **geclippt** → neue Top-Level-Bitmap-Ebene über der aktiven Ebene
  (bzw. über der aktiven Gruppe), Name = Dateistamm
- Neue Ebene wird aktiv; Undo/History, `gpu_dirty`, Status mit Originalmaßen
- Fehler (fehlende/korrupte Datei) als Status, Dokument bleibt unverändert

## Ebene drehen/skalieren (v1.11)

`Document::transform_active_layer(angle_degrees, scale)`:

- nur aktive Bitmap-Ebene (auch Gruppen-Kind), Dokumentgröße bleibt
- Winkel clockwise, NaN→0; Scale 0.01–16, NaN→1; Identity 0°/1 → `false`
- 90/180/270 bei Scale 1 exakt (zentrierte Permutation), sonst inverse
  Rotation/Skalierung ums Zentrum mit bilinearer premultiplied Abtastung,
  außerhalb transparent
- Alpha/Selection/andere Layer unverändert; Gruppen → `false`
- UI: **Ebene → Ebene drehen/skalieren…** (Winkel −180..180, Scale 0.1–4,
  Reset/Anwenden/Abbrechen/Esc), genau ein Undo-Schritt
