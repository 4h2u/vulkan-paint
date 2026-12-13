# Layer-Gruppen (v0.4, eine Ebene)

## Modell

`Layer` hat `children: Vec<Layer>`; eine Gruppe wird über
`Layer::group(id, name, width, height, children)` erzeugt (transparente
Platzhalter-Surface). Kinder sind Bitmap-Layer; **eine** Gruppenebene
(verschachtelte Gruppen werden beim Erzeugen flachgezogen/abgelehnt).

`Document`:

- `active_path: Vec<usize>` (`[top]` oder `[top, child]`)
- `add_group(name)`, `group_layer(index,name)`, `ungroup(index)`,
  `move_layer_into_group(layer_index,group_index)`, `add_layer_to_group`
- `render_layers() -> Vec<Layer>`: flache GPU-Renderliste; Gruppe wird auf der
  CPU zu einer synthetischen Bitmap komponiert, Gruppen-Metadaten bleiben.

Komposition: Kinder von unten nach oben komponieren, dann Gruppen-
`visible`/`opacity`/`blend_mode` auf das Ergebnis. `Document::composite()` ist
die CPU-Referenz, `GpuEngine` nutzt `render_layers()`.

## UI

Ebenen-Panel als Baum:

- Gruppen als `[Gruppe · n Kinder]` mit Aufklapp-Pfeil, Kinder eingerückt
- Auswahl über Pfad (`set_active_path`)
- Sichtbarkeit/Opacity/Blend für Gruppe und Kind
- Aktionen: Neue Gruppe, + Kind, Gruppieren, Auflösen, In Gruppe verschieben,
  Löschen/Duplizieren/▲▼, Flatten — nicht erlaubte Aktionen disabled/Status
- Malen/Effekte/Formen/Text nur auf Bitmap-Kindern; Gruppen-Auswahl blockt diese
- Strukturedits sind Undo-fähig, GPU dirty

## Projektformat v2

Top-Level-Einträge `kind:"layer"` oder `kind:"group"` mit `children`;
Gruppen haben kein PNG (berechneter Platzhalter). Loader akzeptiert v1 flach
weiter; v2 wird geschrieben, sobald Gruppen vorhanden sind.
Verschachtelte Gruppen werden mit `IoError::NestedGroup` abgelehnt.

## Verifikation

- Core 234 Tests, GPU 27 (6 Gruppen-Headless-Tests), IO 45 Tests, App 55 Tests
- QA 269 Tests inkl. unabhängiger rekursiver Gruppenreferenz und v2-Roundtrip
- Gesamt: 362 Workspace + 269 QA, 27 Headless-Vulkan-Tests
