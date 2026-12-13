# Ebenen-Eigenschaften und Bild-Informationen (v1.27)

## Ebenen-Eigenschaften

**Ebene → Eigenschaften…** oder **Doppelklick auf den Ebenennamen**:

- Name: getrimmt, nicht leer, **max. 128 Zeichen** (Zeichen, nicht Bytes),
  Live-Zähler/Validierung
- Sichtbarkeit, Deckkraft 0–1 (NaN→1), Blend-Modus (alle 14)
- **ein** History-Schritt „Ebene: Eigenschaften“; No-Op ohne Änderung
- Abbrechen/Esc ohne Änderung
- Gruppen: Metadaten am Gruppenknoten; Kind über Pfad editierbar

## Bild-Informationen

**Bild → Informationen…** (read-only):

- Breite × Höhe
- DPI (Dezimale nur bei Bedarf)
- Top-Level- und Gesamt-Ebenen (rekursiv)
- aktiver Pfad („Ebene 2 / Kind 1“)
- Auswahlstatus (`keine`, `leer`, `W×H bei (x,y)`)
- GPU-Backend bzw. CPU-Fallback
- mutiert das Dokument nicht

## Verifikation

- App 143 Tests
- QA `tests/layer_properties_info.rs` 8 Tests
- Gesamt: 651 Workspace + 574 QA, 46 Headless-Vulkan-Tests
