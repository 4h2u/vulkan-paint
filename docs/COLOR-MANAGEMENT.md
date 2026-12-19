# ICC Color Management (v1.24)

## vpaint-color

New crate, dynamic loading of `liblcms2.so.2` (libloading, no link requirement):

```rust
convert_to_srgb(profile: &[u8], rgba: &mut [u8]) -> Result<(), ColorError>
srgb_profile_bytes() -> Option<Vec<u8>>
available() -> bool
```

- RGBA8 straight alpha, in-place; alpha remains unchanged
- sRGB→sRGB ≤1 LSB; errors/missing lib → `ColorError`, buffer unchanged
- Transform per call → thread-safe; 8-thread test

## PNG iCCP Import

- Chunk parser (signature, length/type, CRC skip, up to IDAT/IEND)
- iCCP: keyword (1–79, NUL), compression 0, zlib profile
- Caps: 8 MiB compressed / 16 MiB decompressed
- Conversion to sRGB in `load_image`; every error → original pixels
- Other formats unchanged; export without embedded-profile roundtrip

## Verification

- `vpaint-color` 8 tests
- IO 111 tests (iCCP parser + loader + linear RGB fixture)
- QA `tests/icc_color.rs` 9 tests
- Total: 628 workspace + 549 QA, 45 headless Vulkan tests
