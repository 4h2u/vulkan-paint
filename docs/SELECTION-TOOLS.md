# Selection Tools (v0.2)

## Shapes and Combine

Rectangle, ellipse and lasso produce soft 8-bit coverage masks
(2×2 supersampling for ellipse, even-odd scanline for lasso).

`SelectionCombineMode`:

| Mode | Formula |
|---|---|
| Replace | `b` |
| Add | `max(a,b)` |
| Subtract | `a·(255−b)/255` |
| Intersect | `a·b/255` |
| Xor | `a+b−2·(a·b/255)` |

UI: ComboBox in the selection panel; modifiers **Shift=Add, Alt=Subtract,
Shift+Alt=Intersect, Ctrl/Cmd=Xor**. Every real change is an undo step.

## Feather

`Selection::feather(radius)` (0–64): separable Gaussian on the mask,
edge repeat, f32 intermediate pass, result u8; radius 0/NaN = exact copy.
UI: *Feather Selection…* with radius dialog.

## Magic Wand

`magic_wand(surface, seed, tolerance: u8, options)`:

- Reference color = seed pixel; match when **max per-channel distance including alpha**
  ≤ tolerance
- `Contiguous`: 4-neighbor flood fill; `Global`: all matches in the surface
- Seed outside/empty surface → empty selection
- UI: tool **W**, tolerance slider 0–255, checkbox "Contiguous";
  click creates a selection (active layer) and combines it with the current
  combine mode/modifiers; right-click clears the selection.

## Verification

- Core: `selection.rs`, `effects.rs` (169 tests)
- QA: `tests/feather_magic_wand.rs` (15 tests), `blur_combine_cpu.rs`
- GPU effect masking: 19 headless Vulkan tests
- Overall: 258 workspace + 164 QA

## Select All / Invert / Deselect (v1.6)

- **Ctrl+A**: select all; if the selection is already full, no undo entry
- **Ctrl+I**: invert selection (`Selection::inverted`, `255 - coverage`,
  soft edges remain soft; without a selection → select all)
- **Esc**: clear selection
- History/undo only on an actual change; status messages

## Real Selection Outline (v1.49)

- Canvas no longer draws `Selection::bounds()`, but the real outline from
  `Selection::boundary_segments(128)` (pixel corners -> screen).
- Lasso, ellipse, Magic Wand and soft masks thus show their actual
  shape; rectangular selections stay rectangular.
- Segment semantics: unit edges between coverage>=threshold and
  not-selected/outer edge, each edge exactly once.

## Selection Transform (v1.69)

**Edit → Transform Selection…**

- Scale X/Y 10–400 %
- Rotation −180…180°
- Transformation around the document center
- Inverse mapping, nearest, coverage copied exactly (soft edges)
- Outside → 0
- **one** history step "Transform Selection"
- Identity 100 %/100 %/0° or empty selection = no-op
- Cancel/Esc without change
