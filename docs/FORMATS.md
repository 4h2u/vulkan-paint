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
| DDS | ✅ (DXT) | ❌ | `DDS ` |
| AVIF | ✅ | ❌ | `ftypavif` |

- Import: Content-Detection, Header-Limits 16384² / 512 MiB vor Dekodierung
- Export: atomar (Temp + fsync + Rename)
- AVIF-Decode über `avif-native` (libdav1d), Crate-Feature `avif` default an;
  `--no-default-features` deaktiviert AVIF
- DDS/AVIF sind import-only (kein Encoder in `image`)
- `.vpaint` weiterhin eigenes JSON-v2-Projektformat
- TGA braucht zwingend die Endung `.tga`
- JPEG hat kein Alpha: transparente Pixel werden über Weiß komponiert

## Verifikation

- IO 57 Tests + 1 Doctest
- QA 17 Formattests (`tests/qa/tests/image_formats.rs`)
- Gesamtstand: 440 Workspace + 336 QA, 29 Headless-Vulkan-Tests
