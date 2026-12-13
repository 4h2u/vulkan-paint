# PDF-Export (v1.10)

Ein-Seiten-PDF 1.4, ohne externe Tools.

## Struktur

5 Objekte: Catalog, Pages, Page, Contents, Image-XObject; xref/Trailer;
Content-Stream `q w 0 0 h x y cm /Im0 Do Q`; Bild als RGB8 mit
`FlateDecode` (zlib).

## Seiten

| Format | Maße |
|---|---|
| A4 | 595.28 × 841.89 pt |
| Letter | 612 × 792 pt |
| Bildgröße | Bildmaß in pt (1 px = 1 pt), Rand entfällt |

- A4/Letter: Bild proportional in `Seite − 2·Rand` eingepasst und zentriert
- Rand 0–144 pt (NaN→36), Bildgröße ignoriert den Rand
- PDF-1.4-Koordinatenlimit 14.400 pt pro Seite

## Pixel

- `doc.composite()` (sichtbare Ebenen/Gruppen)
- Alpha über Weiß geflattet
- zlib-Deflate, deterministische Bytes

## UI

**Datei → Als PDF exportieren…** → Pfad → Optionsdialog (A4/Letter/Bildgröße,
Rand) → Export. Status/MRU, keine History-Änderung.

## Verifikation

- IO 75 Tests + 1 Doctest; 12 PDF-Tests
- QA 10 Tests (`tests/qa/tests/pdf_export.rs`) inkl. unabhängigem xref-Parser
  und FlateDecode-Payload == Composite-über-Weiß
- Externe Dev-Validierung: `pdfinfo` (A4, 1 Seite), Ghostscript-Rendering
- Gesamt: 522 Workspace + 437 QA, 33 Headless-Vulkan-Tests

## Drucken (v1.56)

- **Datei → Drucken… / Ctrl+P**
- Seitenformat A4/Letter/Bildgröße, Rand 0–100 pt, Kopien 1–99
- **Drucken** erzeugt ein temporäres PDF und ruft `lp -n <copies> <pdf>` auf
  (getrennte Argumente, keine Shell); fehlt `lp`, kommt ein Hinweis auf den
  PDF-Export
- **PDF-Vorschau** öffnet das temporäre PDF mit `xdg-open`
- Temp-PDF wird nach dem Drucken aufgeräumt; Vorschau behält die Datei
