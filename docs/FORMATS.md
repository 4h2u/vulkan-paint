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
| PDN3 | ✅ (alle Layer/Metadaten) | ✅ | Magic `PDN3` (Endung `.pdn`) |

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
- PDN3 über `jflib-img-pdn 0.2.2`: Import/Export aller Layer mit Name,
  Opacity, Visible, Blend (14), DPI und ICC; Gruppen werden beim Export als
  Bitmap-Layer gerendert; NRBF/MS-NRBF + XML/Thumbnail
- `.vpaint` weiterhin eigenes JSON-v2-Projektformat
- TGA braucht zwingend die Endung `.tga`
- JPEG hat kein Alpha: transparente Pixel werden über Weiß komponiert

## Verifikation

- IO 123 Tests + 1 Doctest
- QA 17 Formattests (`tests/qa/tests/image_formats.rs`)
- Gesamtstand: 677 Workspace + 592 QA, 49 Headless-Vulkan-Tests
