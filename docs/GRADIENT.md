# Gradient Tool (v0.6)

## Core

```rust
GradientKind { Linear, Radial }
GradientOptions { kind, start: Rgba8, end: Rgba8 }
paint_gradient(surface, selection, from, to, options)
```

- **Linear:** `t = clamp(dot(p−from, to−from) / |to−from|², 0, 1)`
- **Radial:** `t = clamp(|p−from| / |to−from|, 0, 1)`
- RGBA straight lerp start→end (including alpha)
- `from == to` → fill with the start color
- Selection coverage multiplies alpha, source-over onto existing content, clipping
- Extreme coordinates safe (cast before subtraction, regression test)

`Tool::Gradient`, shortcut **G**, `Tool::COUNT = 14`.

## UI

- Toolbar/key **G**
- Panel **Gradient (G)**: Linear/Radial, second color + alpha
  (start = primary color, end = secondary color)
- Drag on canvas with live preview (line + color dots), release paints
- Click without dragging = point fill with the start color
- Selection masks; group selection blocks; undo/GPU dirty/status
- `secondary_color` and gradient type are persisted in the settings

## Verification

- Core: `gradient.rs`, 254 tests
- App: 74 tests (shortcut/parameters/degenerate/settings)
- QA: `tests/gradient_tool.rs` 14 tests (independent linear/radial reference,
  extreme-coordinate regression)
- Total: 401 workspace + 296 QA, 27 headless Vulkan tests

## 7 Gradient Types (v1.59)

`GradientKind::COUNT = 7`:

- **Linear** — projection along from→to
- **Linear Reflected** — `|projection|` (symmetric around from)
- **Diamond** — `(|dx|+|dy|)/|v|`
- **Radial** — `|d|/|v|`
- **Conical** — angle around from relative to from→to
- **Spiral Clockwise / Anticlockwise** — Conical ± Radial, mod 1

All: t clamped 0..1, straight alpha lerp, selection coverage, `from==to` =
start color. UI combo box with German labels; settings roundtrip.
