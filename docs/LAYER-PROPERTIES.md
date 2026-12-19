# Layer Properties and Image Information (v1.27)

## Layer Properties

**Layer → Properties…** or **double-click the layer name**:

- Name: trimmed, non-empty, **max. 128 characters** (characters, not bytes),
  live counter/validation
- Visibility, opacity 0–1 (NaN→1), blend mode (all 14)
- **one** history step "Layer: Properties"; no-op without change
- Cancel/Esc without change
- Groups: metadata on the group node; child editable via path

## Image Information

**Image → Information…** (read-only):

- Width × height
- DPI (decimals only when needed)
- Top-level and total layers (recursive)
- Active path ("Layer 2 / Child 1")
- Selection status (`none`, `empty`, `W×H at (x,y)`)
- GPU backend or CPU fallback
- Does not mutate the document

## Verification

- App 143 tests
- QA `tests/layer_properties_info.rs` 8 tests
- Total: 651 workspace + 574 QA, 46 headless Vulkan tests
