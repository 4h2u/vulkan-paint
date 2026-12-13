# Verlauf / History (v1.8)

## Core

`History` speichert Snapshots mit Label:

```rust
record(before)                       // Default-Label "Änderung"
record_labeled(before, "Pinselstrich")
undo_label() / redo_label()
undo_labels() / redo_labels()        // neueste zuerst
```

- Label bleibt an der Aktion und wandert bei Undo/Redo zwischen den Stacks
- Limit trimmt die ältesten Undo-Einträge; neue Aufzeichnung leert Redo
- Pre-Mutation-Snapshot: Undo stellt den Zustand vor der Aktion wieder her

## UI

Rechtes Panel **„Verlauf“**:

- Undo/Redo-Buttons mit Hover-Label
- Undo-Liste (neueste zuerst) und Redo-Liste
- Klick auf Eintrag springt mehrere Schritte bis zu diesem Zustand
- Leere Stacks: „(kein Verlauf)“/„(leer)“
- Statusmeldung nennt das rückgängig gemachte Label

Labels u. a.: Pinselstrich, Radierer, Füllen, Form, Text, Farbverlauf,
Kopierstempel, Effekt: <Name>, Auswahl: <Aktion>, Ebene: <Aktion>,
Bild: <Aktion>, Einfügen, Import.

## Verifikation

- Core 299 Tests (10 Label-Tests)
- App 102 Tests (Labels + Navigation)
- QA 12 Tests (`tests/qa/tests/history_labels.rs`)
- Gesamt: 497 Workspace + 415 QA, 32 Headless-Vulkan-Tests
