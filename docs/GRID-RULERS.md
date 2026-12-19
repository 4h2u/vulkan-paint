# Grid and Rulers (v1.21)

## Settings

- `show_grid` (default false)
- `grid_size` (default 32, 4–256 document pixels)
- `show_rulers` (default true)
- Dialog **Edit → Settings…**, reset to defaults, autosave

## Canvas

- **Grid**: semi-transparent lines in the document grid, zoom-scaled, anchored at
  the document origin, clipped to the image area; hidden when the on-screen spacing
  is <3 px
- **Rulers**: 18-px bands at the top/left, ticks and labels in document pixels,
  "nice" step sizes 1/2/5/10/… with `step·zoom ≥ 50 px`,
  yellow mouse-position marker
- Interaction/outside area unchanged

## Verification

- App 137 tests (grid/ruler helpers, settings clamp/roundtrip)
- QA `tests/grid_ruler_contract.rs` 7 tests (grid formula, 4096 cap,
  ruler step/ticks/labels, defaults/clamps)
- Total: 590 workspace + 525 QA, 45 headless Vulkan tests
