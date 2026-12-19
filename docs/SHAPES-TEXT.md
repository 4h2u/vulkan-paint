# Shapes and Text (v0.3)

## Tools

| Tool | Shortcut | Behavior |
|---|---|---|
| Rectangle | U | Drag creates a rectangle, Filled/Outline |
| Ellipse | O | Drag creates an ellipse, 4×4 supersampling AA |
| Line | L | Drag creates a line with width/AA |
| Text | T | Click sets the position, dialog for text/size/color |

## Shape Helpers (Core)

```rust
ShapeStyle { Filled, Outline }
ShapeOptions { style, stroke_width }
paint_rect(surface, selection, rect, color, options)
paint_ellipse(surface, selection, rect, color, options)
paint_line_shape(surface, selection, from, to, color, width)
```

- Straight alpha, `BlendMode::Normal`, selection coverage, surface clipping
- Rect outline: outer rect minus inset rect (fractional AA edge)
- Ellipse: 4×4 supersampling, outline = outer ellipse minus inner ellipse
- Line: distance coverage with 1px feather; `from == to` paints a dot
- Stroke width clamp 1..16384, NaN→1, no panic at extreme coordinates

## Text (App)

- `fontdue` + embedded **DejaVu Sans** (`assets/DejaVuSans.ttf`)
- Layout: hard `\n`, word wrap at canvas width, character-wise wrap for
  overly long words
- Rasterization: glyph coverage × selection coverage × alpha, `blend_over`,
  clipping; no change for empty text/alpha 0
- Position by click on canvas; text/size (4–512)/color in dialog
- Undo/history only for visible pixels

## UI

- Toolbar contains all 13 `Tool` variants
- Panel "Shapes": Filled/Outline radio + stroke width 1–64
- Live preview while dragging; commit on release
- Text dialog: multiline, size, color+alpha, Reset/Stamp/Cancel,
  Esc closes

## Verification

- Core: `shapes.rs` + tool (220 tests)
- UI: `text.rs`, canvas/actions/panels (52 tests)
- QA: `tests/shapes_tools.rs` (22 tests) + workspace run
- Total: 328 workspace + 240 QA, 21 headless Vulkan tests

## Text Formatting (v1.16)

- Embedded DejaVu variants: Regular, **Bold**, **Oblique**, **BoldOblique**
- `TextStyle { bold, italic }` with fallback to Regular
- `TextAlign { Left, Center, Right }`: each line is aligned at the text position;
  line spacing from font metrics
- Dialog: Bold/Italic checkboxes + alignment; word/character wrap remains
- Rendering: glyph coverage × selection × alpha, `blend_over`, clipping
- Tests: App 17 text tests; QA checks sfnt structure/hashes of the font assets

## Pencil + Freeform Shape (v1.50)

- **Pencil (P)**: 1-px Bresenham line in the primary color, no brush/AA
  settings; selection coverage multiplies alpha; offscreen clipping.
- **Freeform Shape (K)**: clicks set polygon points, double-click/Enter
  closes, Esc discards; fill via polygon mask or outline with
  stroke width; selection/undo/GPU dirty.
- `Tool::COUNT = 18`.

## Curve Tool (v1.57)

- `Tool::CurveShape`, O group: Line → Curve → Rectangle → Ellipse → Freeform
  (Shift backward), `Tool::COUNT = 22`
- Quadratic Bézier curve: control point = midpoint + normal·`bend·|d|/2`
- Curvature −2…2 in the Shapes panel, 0 = straight line (byte-exact LineShape)
- Sample polyline 16…256 segments, stroke width/color/selection like shapes
- Drag preview, release paints, one undo step; Esc discards

## Font Families (v1.64)

- The text dialog has a **family combo box** of all installed
  system fonts (fontdb/fontconfig), deduplicated/sorted.
- Embedded **DejaVu Sans** is always available and serves as fallback
  for unknown/empty families.
- Bold/Italic are looked up via weight/style of the family, otherwise Regular.
- Fonts are cached per (family, style); layout/wrap/alignment,
  alpha and selection masking remain unchanged.
