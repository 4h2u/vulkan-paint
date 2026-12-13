# Bildformate (v1.1)

| Format | Import | Export | Detection |
|---|---|---|---|
| PNG | ✅ | ✅ | Magic |
| JPEG | ✅ | ✅ | Magic |
| WebP | ✅ | ✅ | Magic |
| BMP | ✅ | ✅ | Magic |
| TGA | ✅ | ✅ | nur Endung `.tga` (kein Magic) |
| TIFF | ✅ | ✅ | `II*\0` / `MM\0*` |
| QOI | ✅ | ✅ | `qoif` |
| DDS | ✅ (DXT + uncompressed BGRA) | ✅ (uncompressed BGRA) | `DDS ` |
| AVIF | ✅ | ✅* | `ftypavif` |
| JXL | ✅* | ✅* | Endung `.jxl` (kein Content-Sniff) |
| PDN3 | ✅ (1–64 Layer) | ❌ | Magic `PDN3` (Endung `.pdn`) |

- Import: Content-Detection, Header-Limits 16384² / 512 MiB vor Dekodierung
- Export: atomar (Temp + fsync + Rename)
- AVIF-Decode über `avif-native` (libdav1d), Crate-Feature `avif` default an;
  `--no-default-features` deaktiviert AVIF
- DDS-Export: unkomprimiertes 32-bit-BGRA, 128-Byte-Header, keine Mips;
  Import zusätzlich DXT/BC; schmaler Fallback-Reader für das eigene Layout
- AVIF-Import über avif-native (dav1d); Export optional über `avifenc`
  (`-q 90 --qalpha 100`, Alpha lossless), Fehler ohne Tool als IoError
- JXL ist optional über libjxl-CLI (`djxl`/`cjxl`); fehlt das Tool, kommt eine
  klare Fehlermeldung; Export q90, Alpha verlustfrei, temporäre Dateien werden
  aufgeräumt
- PDN3: Magic + u24-XML-Länge + GZip-Chunks; BGRA→RGBA; 1–64 Layer,
  Container-Reihenfolge, Namen „Ebene i“, sichtbar/Normal/100 %;
  Per-Layer-Metadaten (echte Namen/Opacity/Blend/Gruppen) werden approximiert;
  Export nicht unterstützt
- `.vpaint` weiterhin eigenes JSON-v2-Projektformat
- TGA braucht zwingend die Endung `.tga`
- JPEG hat kein Alpha: transparente Pixel werden über Weiß komponiert

## Verifikation

- IO 132 Tests + 1 Doctest
- QA 17 Formattests (`tests/qa/tests/image_formats.rs`)
- Gesamtstand: 666 Workspace + 583 QA, 47 Headless-Vulkan-Tests
