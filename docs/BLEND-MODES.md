# Blend Modes (v1.25)

14 modes (`BlendMode::ALL`), shader IDs 0–13:

| ID | Mode | Formula |
|---|---|---|
| 0 | Normal | `s` |
| 1 | Multiply | `b·s` |
| 2 | Screen | `1−(1−b)(1−s)` |
| 3 | Overlay | `b<0.5 ? 2bs : 1−2(1−b)(1−s)` |
| 4 | Darken | `min(b,s)` |
| 5 | Lighten | `max(b,s)` |
| 6 | Difference | `|b−s|` |
| 7 | Add | `min(1,b+s)` |
| 8 | Color Burn | `s≤0 ? 0 : 1−min(1,(1−b)/s)` |
| 9 | Color Dodge | `s≥1 ? 1 : min(1,b/(1−s))` |
| 10 | Reflect | `s≥1 ? 1 : min(1,b²/(1−s))` |
| 11 | Glow | `b≥1 ? 1 : min(1,s²/(1−b))` |
| 12 | Negation | `1−|1−b−s|` |
| 13 | Xor | `b+s−2bs` |

- Source-over blending with `(1−base.a)` backdrop term
- Inputs/result clamped to 0..1, NaN→0
- GPU `blend.wgsl` exactly matches CPU: **0 LSB**, alpha byte-exact
- UI dropdown uses `BlendMode::ALL`, serde names stable, project roundtrip

## Verification

- Core 326 tests
- GPU 46 tests (14 modes, edge/padding surfaces)
- QA `tests/blend_modes_extra.rs` 7 tests
- Total: 633 workspace + 556 QA, 46 headless Vulkan tests
