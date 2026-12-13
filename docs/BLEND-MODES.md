# Blend-Modi (v1.25)

14 Modi (`BlendMode::ALL`), Shader-IDs 0–13:

| ID | Modus | Formel |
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

- Source-over-Blending mit `(1−base.a)`-Backdrop-Term
- Inputs/Ergebnis auf 0..1 geklemmt, NaN→0
- GPU `blend.wgsl` exakt CPU: **0 LSB**, Alpha byte-exakt
- UI-Dropdown nutzt `BlendMode::ALL`, Serde-Namen stabil, Projekt-Roundtrip

## Verifikation

- Core 326 Tests
- GPU 46 Tests (14 Modi, Grenz-/Padding-Surfaces)
- QA `tests/blend_modes_extra.rs` 7 Tests
- Gesamt: 633 Workspace + 556 QA, 46 Headless-Vulkan-Tests
