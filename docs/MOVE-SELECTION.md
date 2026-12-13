# Move Selected Pixels (v1.17)

Move-Werkzeug (**M**) mit aktiver Bitmap-Ebene und nicht-leerer Auswahl:

1. **Lift:** ausgewählte Pixel werden in eine Floating-Surface kopiert
   (`Alpha × Coverage`); die Quelle wird um `Coverage` reduziert.
2. **Drag:** Base (bereinigte Ebene) + Floating am Offset werden neu komponiert;
   die Selection wandert mit.
3. **Release:** commit als **ein** Undo-Schritt „Auswahl verschieben“;
   ohne Bewegung bleibt das Original exakt erhalten (kein History-Eintrag).

Ohne Auswahl oder bei leerer Auswahl verschiebt das Werkzeug wie bisher die
ganze Ebene („Ebene: Verschieben“). Gruppen-Auswahl blockt.

## Formeln

- floating α = `floor(α · cov / 255)`
- base α = `floor(α · (255 − cov) / 255)`
- Alpha-Split verliert ≤1 LSB
- Offset 0 ⇒ byte-exaktes Original
- Selection-Shift mit Canvas-Clipping

## Verifikation

- App 127 Tests (7 Lift/Move-Tests, Gruppen-Guard, No-op-Historie)
- QA `tests/move_selected_contract.rs` 8 Tests
- Gesamt: 568 Workspace + 492 QA, 33 Headless-Vulkan-Tests
