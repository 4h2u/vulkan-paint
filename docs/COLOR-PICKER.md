# Color Picker HSV/Hex/Palette (v1.18)

## Panel

- Target switch **Primary / Secondary**
- RGB color button + **HSV sliders** (H 0–360°, S/V 0–100 %)
- **Hex field** (`#RRGGBB`, `RRGGBB`, `#RGB`/`RGB`, case-insensitive)
  - Valid → immediate application, alpha stays
  - Invalid → red message, color unchanged
- Separate alpha slider per target
- **24-color palette**: left click primary, right click/Ctrl/Shift secondary
- Footer with hex + RGBA

## Helpers

- `rgb_to_hsv` / `hsv_to_rgb` (H 0–360 wrap, S/V clamp, NaN-safe, gray H=0)
- `parse_hex` / `format_hex`
- Palette opaque and unique, including gray ramp

## Verification

- App 133 tests (7 color picker tests)
- QA `tests/color_picker_contract.rs` 6 tests (independent reference, >400 RGB grid)
- Total: 574 workspace + 498 QA, 33 headless Vulkan tests
