# ICC-Farbmanagement (v1.24)

## vpaint-color

Neue Crate, dynamisches Laden von `liblcms2.so.2` (libloading, kein Link-Zwang):

```rust
convert_to_srgb(profile: &[u8], rgba: &mut [u8]) -> Result<(), ColorError>
srgb_profile_bytes() -> Option<Vec<u8>>
available() -> bool
```

- RGBA8 straight alpha, in-place; Alpha bleibt unverändert
- sRGB→sRGB ≤1 LSB; Fehler/fehlende lib → `ColorError`, Buffer unverändert
- Transform pro Aufruf → threadsicher; 8-Thread-Test

## PNG-iCCP-Import

- Chunk-Parser (Signature, Length/Type, CRC-Skip, bis IDAT/IEND)
- iCCP: Keyword (1–79, NUL), Compression 0, zlib-Profil
- Caps: 8 MiB komprimiert / 16 MiB dekomprimiert
- Konvertierung nach sRGB in `load_image`; jeder Fehler → Originalpixel
- andere Formate unverändert; Export ohne Embedded-Profile-Roundtrip

## Verifikation

- `vpaint-color` 8 Tests
- IO 111 Tests (iCCP-Parser + Loader + Linear-RGB-Fixture)
- QA `tests/icc_color.rs` 9 Tests
- Gesamt: 628 Workspace + 549 QA, 45 Headless-Vulkan-Tests
