# DPI / Resolution (v1.23)

## Core

```rust
Document::new_with_dpi(w, h, dpi_x, dpi_y)
Document::dpi(), dpi_x(), dpi_y(), set_dpi(x, y)
```

- Default 96×96; clamp 1–1000, NaN→96, ±Inf saturates
- `DocumentSnapshot`/undo include DPI; restore repairs invalid values
- All image/layer operations preserve DPI

## Project Format

- `.vpaint` v2: optional `dpi_x`/`dpi_y` (default 96)
- v1: 96; smuggled DPI fields in v1 are ignored
- Custom DPI forces v2 (even a single axis)
- Out-of-range values clamped on load; non-float = schema error

## UI

- **File → New…**: DPI X/Y
- **Image → Scale Image…**: DPI X/Y, size+DPI as one undo step
- Status bar: "96×96 DPI" (decimals when needed)
- No-op when size and DPI are unchanged

## Verification

- Core 322 tests (7 DPI)
- IO 98 tests (project DPI)
- App 141 tests (4 DPI)
- QA `tests/dpi_contract.rs` 8 tests
- Total: 607 workspace + 540 QA, 45 headless Vulkan tests
