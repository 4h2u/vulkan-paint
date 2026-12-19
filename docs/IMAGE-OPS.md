# Layer and Image Operations

## Merge Down

`Document::merge_down(index)` merges layer `index` (top) with `index - 1`
(below):

- Top blend mode/opacity are applied, opacity of the lower layer is baked into alpha,
- Result is a `Normal` layer with opacity 1, name/ID of the lower layer,
- Active index follows the merged layer,
- `false` at the bottom/out-of-range and on **mixed visibility** of the two
  layers (WYSIWYG: a hidden layer must not suddenly become visible),
- Both hidden is allowed; the result stays hidden.

Known limit: the lower layer's blend mode is not baked into the resulting
Normal layer; this is documented and covered by tests.

## Crop / Crop to Selection

`Document::crop(rect)` crops all layers to `rect ∩ document`, updates
the document dimensions, clears the selection and returns `false` without overlap.
`crop_to_selection()` uses `Selection::bounds()`, is `false` without or with an empty
selection.

## Rotation / Flip

- `rotate_90_cw`/`rotate_90_ccw`: all layers, dimensions are swapped,
  selection cleared.
- `flip_horizontal`/`flip_vertical`: all layers, dimensions stay.
- 4× rotation and 2× flip are identity (pixels + dimensions).

## Resize Image

`Document::resize_image(w, h, filter)` with `ResampleFilter::{Nearest, Bilinear}`:

- Target dimensions `[1, 16384]`, aspect ratio free,
- All layers are resampled, selection cleared, same size = `false`,
- Nearest: pixel centers `floor((x+0.5)·src/dst)`, clamped,
- Bilinear: `(x+0.5)·src/dst−0.5`, clamped, **premultiplied** interpolation
  (no dark transparency edges).

## UI

Menu **Layer → Merge Down** (disabled at the bottom or on mixed visibility,
with hover reason).

Menu **Image**:

- **Crop to Selection** (only active with a selection)
- **Scale Image…** — width/height, aspect-ratio lock, Nearest/Bilinear,
  original size/Reset, Scale/Cancel (Esc)
- **Rotate 90° Clockwise/Counterclockwise**
- **Flip Horizontal/Vertical**

All actions write a history snapshot beforehand; size changes trigger
a canvas refit and GPU recomposite. Undo/redo restores dimensions and layers.

## Verification

- Core: `crates/vpaint-core/src/document.rs`, `surface.rs` (152 tests)
- QA: `tests/qa/tests/layer_canvas_ops.rs` (26 tests)
- UI: `crates/vpaint-app/src/app.rs`/`actions.rs`/`panels.rs` (28 tests)
- Total: 232 workspace + 146 QA, 17 headless Vulkan tests

## Canvas Size with Anchor (v0.3)

`CanvasAnchor` (9 variants: TopLeft, Top, …, BottomRight) positions the
existing image content in the new canvas. `Document::resize_canvas_anchored(w,h,anchor)`:

- Target size clamp 1..16384,
- Growing → transparent area on the opposite side,
- Shrinking → crop matching the anchor,
- All layers, layer metadata remain, selection is cleared,
- `false` on the same (clamped) size.

UI: **Image → Canvas Size…** with 3×3 anchor grid, size fields and info whether
content is filled/cropped.

## Free Rotation

`Document::rotate(degrees)` (clockwise, −180..180 in the UI, 0.1° steps):

- NaN/±Inf → 0, normalized to [0,360),
- 90/180/270 exact via pixel permutation,
- Otherwise inverse bilinear rotation around the center, premultiplied alpha,
  sampling outside → transparent,
- Canvas expands to the bounding box (`rotated_canvas_size`),
- All layers, selection is cleared, 0/360 = no-op.

UI: **Image → Rotate…** with angle slider, quick buttons ±90/0/180,
size preview, undo/refit. The existing 90° menu items remain.

## Canvas Fill Color (v0.5)

`resize_canvas_anchored_with_fill(w,h,anchor,fill: Rgba8)` like
`resize_canvas_anchored`, but the newly exposed area is pre-filled with `fill`
including alpha; old pixels (including transparent ones) lie above.
Recursive over groups, selection is cleared, clamp 1..16384,
same size = `false`.

UI: **Image → Canvas Size…** with color picker + alpha and quick choice
Transparent/White/Current Color.

## Active Layer Transformations (v0.5)

- `rotate_active_layer(degrees)`: only the active bitmap layer (also a child of
  a group), **document size stays**; 90/180/270 exact and centered, otherwise
  bilinear rotation around the center, transparent outside; 0/360/NaN = no-op;
  group -> `false`; selection remains.
- `flip_active_layer_horizontal/vertical`: only active bitmap, involution,
  document size/selection/other layers unchanged.

UI: **Layer → Transform Layer** (90° CW/CCW, 180°, H/V flip), active
only for bitmap layers/children; group selection disables the submenu.

## Import Image as Layer (v1.4)

- **File → Import as Layer…** (path dialog)
- **Drag&drop with Ctrl/Cmd** = import as layer; without modifier open document
- Flow: `vpaint_io::load_image` → composite → **centered** on the document size
  and **clipped** outside → new top-level bitmap layer above the active layer
  (or above the active group), name = file stem
- New layer becomes active; undo/history, `gpu_dirty`, status with original dimensions
- Errors (missing/corrupt file) as status, document remains unchanged

## Rotate/Scale Layer (v1.11)

`Document::transform_active_layer(angle_degrees, scale)`:

- Only active bitmap layer (also group child), document size stays
- Angle clockwise, NaN→0; scale 0.01–16, NaN→1; identity 0°/1 → `false`
- 90/180/270 at scale 1 exact (centered permutation), otherwise inverse
  rotation/scaling around the center with bilinear premultiplied sampling,
  transparent outside
- Alpha/selection/other layers unchanged; groups → `false`
- UI: **Layer → Rotate/Scale Layer…** (angle −180..180, scale 0.1–4,
  Reset/Apply/Cancel/Esc), exactly one undo step
