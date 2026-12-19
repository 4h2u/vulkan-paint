# Image Formats (v1.1)

| Format | Import | Export | Detection |
|---|---|---|---|
| PNG | ✅ | ✅ | Magic |
| JPEG | ✅ | ✅ | Magic |
| WebP | ✅ | ✅ | Magic |
| BMP | ✅ | ✅ | Magic |
| TGA | ✅ | ✅ | `.tga` extension only (no magic) |
| TIFF | ✅ | ✅ | `II*\0` / `MM\0*` |
| QOI | ✅ | ✅ | `qoif` |
| DDS | ✅ (DXT + uncompressed BGRA) | ✅ (uncompressed BGRA) | `DDS ` |
| AVIF | ✅ | ✅* | `ftypavif` |
| JXL | ✅* | ✅* | `.jxl` extension (no content sniff) |
| PDN3 | ✅ (all layers/metadata) | ✅ | Magic `PDN3` (extension `.pdn`) |

- Import: content detection, header limits 16384² / 512 MiB before decoding
- Export: atomic (temp + fsync + rename)
- AVIF decode via `avif-native` (libdav1d), crate feature `avif` default on;
  `--no-default-features` disables AVIF
- DDS export: uncompressed 32-bit BGRA, 128-byte header, no mips;
  import additionally DXT/BC; narrow fallback reader for its own layout
- AVIF import via avif-native (dav1d); export optionally via `avifenc`
  (`-q 90 --qalpha 100`, alpha lossless), error without the tool as IoError
- JXL is optional via the libjxl CLI (`djxl`/`cjxl`); if the tool is missing,
  a clear error message appears; export q90, alpha lossless, temporary files are
  cleaned up
- PDN3 via `jflib-img-pdn 0.2.2`: import/export of all layers with name,
  opacity, visible, blend (14), DPI and ICC; groups are rendered as
  bitmap layers on export; NRBF/MS-NRBF + XML/thumbnail
- `.vpaint` remains its own JSON v2 project format
- TGA strictly requires the `.tga` extension
- JPEG has no alpha: transparent pixels are composited over white

## Verification

- IO 123 tests + 1 doctest
- QA 17 format tests (`tests/qa/tests/image_formats.rs`)
- Overall: 677 workspace + 592 QA, 49 headless Vulkan tests
