# Effects (v0.2)

## Supported Effects

| Effect | Parameters | Semantics |
|---|---|---|
| Invert | — | `1 - c` per RGB channel, alpha unchanged |
| Grayscale | — | Rec.601 luma `0.299R + 0.587G + 0.114B`, alpha unchanged |
| Brightness/Contrast | `brightness`, `contrast` ∈ [−1, 1] | `(c−0.5)·(1+contrast)+0.5+brightness`, clamp 0..1 |
| Sepia | — | classic 3×3 sepia matrix, alpha unchanged |

Calculation on sRGB-encoded values (no linearization), result clamped 0..1.
NaN→0, ±Inf saturates, parameters are sanitized before CPU/GPU upload.

## Paths

```
UI menu "Effects"
   ├─ GPU available: GpuEngine::apply_effect (Vulkan compute, readback)
   │      └─ Error: CPU fallback + status message
   └─ no GPU: vpaint_core::apply_effect
        │
        ▼
   apply_masked(base, effected, selection)
        │  outside selection original, inside coverage lerp
        ▼
   replace active layer surface + history snapshot
```

The GPU path reads the result back synchronously because the CPU remains the
source of truth for undo/saving. Per effect call, source/target
textures and the readback buffer are newly created; the pipeline is cached.

## API

```rust
use vpaint_core::{EffectSpec, apply_effect, apply_masked};

let effected = apply_effect(&layer_surface, &EffectSpec::Invert);
let result = apply_masked(&layer_surface, &effected, doc.selection());
```

GPU:

```rust
let out = gpu_engine.apply_effect(&layer_surface, &EffectSpec::Sepia)?;
```

## Tests

- CPU: `crates/vpaint-core/src/effects.rs` (formulas, alpha, masks, NaN/Inf)
- GPU: `crates/vpaint-gpu/src/headless.rs` (Vulkan vs. CPU, all specs, padding sizes)
- QA: `tests/qa/tests/effects_cpu.rs`, `effects_gpu.rs`, `blur_combine_cpu.rs`, `blur_gpu.rs` (120 QA tests total)
- UI: `crates/vpaint-app/src/effects.rs` (parameters, masking logic, identity)

## Limits / Next Effects

- Pointwise effects + Gaussian blur; no noise/stylize/levels/curves yet.
- No effect preview before Apply (only dialog parameters + undo).
- GPU readback blocks the UI thread for very large images (deliberately simple
  for v0.2; later async job + progress).
- No Paint.NET `Effect` ABI compatibility (deliberate; own Rust API).

## Extension (Blur + Combine)

- **Gaussian blur**: `EffectSpec::GaussianBlur { radius }`, radius 0..64; separable
  H/V convolution on sRGB values, alpha byte-identical, edge repeat, CPU/GPU kernels
  from the same normalized weight table (`vpaint_core::gaussian_kernel`).
  GPU: two compute passes with ping-pong, measured CPU/GPU deviation ≤2 LSB.
- **Selection combine**: `SelectionCombineMode {Replace, Add, Subtract, Intersect, Xor}`
  with `Selection::combine/combined`; UI: ComboBox + Shift=Add, Alt=Subtract,
  Shift+Alt=Intersect, Ctrl/Cmd=Xor. Every real change is an undo step.

## Further Effect Expansion (v0.2)

- **Levels**: black point/white point/gamma (0.1–10); CPU and GPU use
  the same 256-entry LUT, therefore **bit-exact**; alpha unchanged.
- **Posterize**: steps 2–32; quantization `floor(c·n)/(n−1)` via CPU LUT,
  GPU bit-exact; always a change (no no-op).
- GPU uniforms: `mode + p0..p3`; Levels uses p0=black, p1=white, p2=gamma;
  Posterize p0=levels. LUT as a storage buffer.

## Pixelate / Edge Detect / Threshold (v0.3)

- **Pixelate { size }** (2–64): block average RGB at the canvas origin,
  edge blocks use the actual pixel count, alpha byte-identical; size<=1 identity.
- **Edge Detect { strength }** (0–4): Sobel on Rec.601 luma, edge repeat,
  magnitude `sqrt(gx²+gy²)/4 * strength`, R=G=B, alpha unchanged.
  Strength 0 is **not** a no-op, but a black image.
- **Threshold { level }** (0–1): luma >= level → white, else black; alpha
  unchanged; boundary is inclusive.
- GPU: Pixelate/EdgeDetect run via `neighborhood.wgsl`, Threshold via the
  pointwise pass. Parity: Pixelate ≤1 LSB, EdgeDetect 0 LSB, Threshold bit-exact.

## Noise / Sharpen / Emboss (v0.4)

| Effect | Parameters | Semantics |
|---|---|---|
| **Noise** | `amount` 0–1, monochrome bool | deterministic wrapping u32 hash from absolute pixel coordinates + seeds; RGB additive `clamp(c+(n−0.5)·amount)`; alpha unchanged; amount 0 identity |
| **Sharpen** | `amount` 0–2 | 3×3 kernel `[0,-1,0;-1,5,-1;0,-1,0]` per RGB, edge repeat, clamp `sharp` before mixing, `c'=clamp(c+(sharp−c)·amount)`; alpha unchanged |
| **Emboss** | `amount` 0–2 | 3×3 kernel `[-2,-1,0;-1,1,1;0,1,2]` on Rec.601 luma, +0.5, gray; alpha unchanged |

GPU: Noise in the pointwise pass (bit-exact), Sharpen/Emboss in the neighborhood pass
(Sharpen ≤1 LSB, Emboss 0 LSB). `EffectSpec::COUNT = 13`.

## Effect Preview (v0.7)

- All 13 effect dialogs show a CPU thumbnail of the active bitmap layer,
  bilinearly scaled to max 256 px, including the selection mask.
- Cache via `EffectSpec` + surface/selection signature; parameter changes
  invalidate selectively.
- Global toggle in the Effects menu: "Preview before applying"; Invert/
  Grayscale/Sepia use a confirmation dialog when preview is enabled.
- Apply itself remains full-res and GPU-first with CPU fallback; the preview
  is pure CPU and does not panic on an empty/0-size layer.

## Curves (v0.8)

- `EffectSpec::Curves { points: [u8;5] }`, mode 13, `COUNT = 14`
- 5 control points at x = 0/64/128/192/255, y 0..=255
- 256-entry LUT piecewise linear (last segment span 63), endpoints clamped;
  identity `[0,64,128,192,255]`
- RGB via LUT, alpha byte-identical; CPU/GPU load the same LUT → **bit-exact**
- UI: interactive curve graph (5 draggable points, grid/axes, numeric
  DragValues), EffectPreview, Reset/Apply/Cancel

## Glow (v0.9)

- `EffectSpec::Glow { radius, intensity }`, mode 14, `COUNT = 15`
- Radius 0–64 (NaN→0), intensity 0–4 (NaN→1)
- CPU: Gaussian blur RGB (existing kernel), then screen
  `1 − (1 − c)(1 − glow·intensity)`, alpha byte-identical
- GPU: separable blur in `Rgba32Float` + quantized screen combine →
  **bit-exact (0 LSB)** to the CPU
- Identity: `radius <= 0 || intensity <= 0`
- UI: "Glow…" dialog with radius/intensity, EffectPreview

## Oil Paint / Kuwahara (v1.3)

- `EffectSpec::OilPaint { brush_size }`, mode 15, `COUNT = 16`
- brush_size clamp 1..=8 (default 3), window (2r+1)²
- Kuwahara: four quadrants (r+1)² including center, Rec.601 luma population variance,
  output RGB mean of the lowest-variance quadrant; **epsilon tie-break 1e-5**
  (TL→TR→BL→BR), edge repeat
- Alpha byte-identical; never identity
- GPU ≤1 LSB (epsilon prevents quadrant flips from FMA rounding)
- UI: "Oil Paint…" dialog (brush size 1–8) + EffectPreview

## Motion Blur / Pencil Sketch (v1.5)

- **Motion Blur** `{ distance, angle }`, mode 16: distance 0–64, angle in degrees,
  `d=round(clamp(distance))`, taps -d..=d along `(cos,sin)` with half-away rounding,
  RGB average, edge repeat, alpha centered; identity `distance<0.5`
- **Pencil Sketch** `{ strength }`, mode 17: Sobel on Rec.601 luma,
  `edge=clamp(mag/4·strength)`, RGB = `1−edge` (bright paper look),
  alpha centered; never identity, strength 0–4
- GPU: both **bit-exact (0 LSB)** to the CPU, same tap/Sobel order
- UI: "Motion Blur…" and "Pencil Sketch…" with EffectPreview

## Hue/Saturation (v1.9)

- `EffectSpec::HueSaturation { hue, saturation, lightness }`, mode 18, `COUNT = 19`
- Hue −180..=180 degrees (NaN→0), saturation/lightness −1..=1 (NaN→0)
- RGB→HSL, hue wrap 360, S/L add+clamp, HSL→RGB; alpha byte-identical
- Identity: all three 0 (byte-exact)
- GPU ≤1 LSB (HSL path in the pointwise shader)
- UI: "Hue/Saturation…" with three sliders + EffectPreview

## Exposure / Temperature-Tint / Desaturate / Invert Alpha (v1.28)

| Effect | ID | Formula | Identity |
|---|---|---|---|
| **Exposure** | 19 | `c' = clamp(c · 2^amount)`, amount −5..5 | 0 |
| **Temperature/Tint** | 20 | `r *= 1+.3t`, `b *= 1−.3t`, `g *= 1+.3tint`, t/tint −1..1 | 0/0 |
| **Desaturate** | 21 | `c' = lerp(c, Rec.601 luma, amount)`, 0..1 | 0 |
| **Invert Alpha** | 22 | `alpha' = 255−alpha`, RGB unchanged | never |

- `COUNT = 23`; GPU pointwise, CPU/GPU ≤1 LSB (Exposure/Desat/Invert 0)
- Alpha byte-identical except InvertAlpha (intentionally alpha-inverting)
- UI: Exposure…, Temperature/Tint…, Desaturate…, Invert Alpha
  (direct/preview confirmation), each with EffectPreview

## Auto Level (v1.30)

- `EffectSpec::AutoLevel`, mode 23, `COUNT = 24`
- CPU: per RGB channel min/max over all pixels (alpha ignored);
  `span_steps = round(max·255) − round(min·255)`;
  `span_steps < 1` → channel unchanged, otherwise `c' = clamp((c/255 − min)/span)`
- Alpha byte-identical; flat images remain unchanged
- GPU: CPU computes `(min, span)` per channel, shader stretches identically
  → ≤1 LSB
- UI: **Effects → Auto Contrast** (direct effect, EffectPreview);
  pixel-identical result → no undo step

## Vignette (v1.31)

- `EffectSpec::Vignette { amount, radius }`, mode 24, `COUNT = 25`
- amount 0–1 (NaN→0), radius 0–1 (NaN→0.5)
- Normalized coordinates, `d = |p−center| / 0.70710678`, corner radius 1
- `t = clamp((d−radius)/(1−radius))`, smoothstep `t²(3−2t)`,
  `factor = 1−amount·falloff`; RGB×factor, alpha byte-identical
- Radius 1 → identity (pixel centers never reach d≥1); 1×1 unchanged
- GPU pointwise with `textureDimensions` → **0 LSB**
- UI: "Vignette…" with strength/radius, EffectPreview

## Ink Sketch / Clouds (v1.35)

- **Ink Sketch** `{ strength }`, mode 25: Sobel on Rec.601 luma (edge repeat),
  `edge = clamp(mag/4·strength)`, `RGB *= 1−edge`; alpha exact;
  strength 0 = identity, 0–4; never brightens; GPU **bit-exact**
- **Clouds** `{ scale, seed }`, mode 26: deterministic 4-octave value-noise fBm
  with wrapping u32 hash, smoothstep bilinear, `0.5^o` amplitudes; grayscale,
  alpha exact; scale 4–256, seed u32; GPU ≤1 LSB
- UI: "Ink Sketch…", "Clouds…" (scale/seed + reroll) with EffectPreview

## Drop Shadow (v1.36)

- `EffectSpec::DropShadow { offset_x, offset_y, radius, opacity, color }`, mode 27,
  `COUNT = 28`
- Offsets ±4096, radius 0–64, opacity 0–1, color including alpha
- Gaussian-blur alpha mask (existing taps), offset, shadow color×opacity,
  shadow **under** the source; alpha is composited (exception)
- Identity `radius<0.5 && opacity<=0` byte-exact
- GPU: f32 alpha blur + `drop_shadow.wgsl` combine → **0 LSB bit-exact**
- UI: "Drop Shadow…" with offset/radius/opacity/color + EffectPreview

## Outline (v1.37)

- `EffectSpec::Outline { width, color }`, mode 28, `COUNT = 29`
- Width 1–64, color including alpha; circularly dilate the alpha mask
  (`dx²+dy² <= width²`, edge repeat), colorize, place **behind** the source;
  alpha is composited (exception)
- `is_identity()` always false; width 0→1
- GPU: neighborhood max pass + DropShadow combine → **0 LSB bit-exact**
- UI: "Outline…" with width/color, EffectPreview

## Sharpen (Laplacian) / Emboss (Directional) (v1.38)

- **SharpenLaplacian** `{ amount }`, mode 29: `c' = clamp(c + amount·(4c − l − r − u − d))`,
  4 neighbors edge repeat, amount 0–10; identity 0; alpha exact; GPU ≤1 LSB
- **DirectionalEmboss** `{ angle, strength }`, mode 30: luma 0–255 along
  ±direction (integer offset from sin/cos), `v = clamp(128 + (L(−dir) − L(+dir))·strength)`,
  grayscale, alpha exact; never identity; GPU ≤1 LSB
- UI: "Sharpen…" / "Emboss…" with EffectPreview
- Note: additive variants; older `Sharpen` (11) / `Emboss` (12) remain

## Radial Blur / Zoom Blur (v1.39)

- **RadialBlur** `{ angle_degrees }`, mode 31: 16 samples, radius vector rotated by
  `t·angle` around the center, nearest+clamp, **RGBA averaged**;
  angle 0–360 (NaN→15), identity 0; GPU ≤1 LSB
- **ZoomBlur** `{ amount }`, mode 32: 16 samples along `c + v·(1−t·amount)`,
  nearest+clamp, RGBA averaged; strength 0–1 (NaN→0.1), identity 0; GPU ≤1 LSB
- `NEAREST_SAMPLE_BIAS = 1e-4` for deterministic sample choice
- Alpha is averaged → compose exception
- UI: "Radial Blur…", "Zoom Blur…" with EffectPreview

## Bulge / Twist (v1.40)

- **Bulge** `{ amount }`, mode 33: inverse radial mapping around the center,
  `r = dist/half_diag`, `r_src = r^(1/(1+amount))`, nearest+bias+clamp,
  RGBA including alpha; amount −1..1 (NaN→0), identity 0; GPU **0 LSB**
- **Twist** `{ angle_degrees }`, mode 34: `θ_src = θ + angle·(1−r)`,
  same radius, nearest+bias+clamp, RGBA including alpha; angle −360..360
  (NaN→30), identity 0; GPU **0 LSB**
- `amount == −1` special case (corners themselves, inner center) stabilized on CPU/GPU
  with `distance < half_diag` comparison
- UI: "Bulge…", "Twist…" with EffectPreview

## Black & White / Median Blur (v1.41)

- **BlackAndWhite** `{ red, green, blue }`, mode 35: weights 0–2
  (NaN→Rec.601), `v = (R·red+G·green+B·blue)/sum` (sum≈0 → Rec.601),
  RGB=v; alpha byte-identical; never identity; GPU **0 LSB**
- **MedianBlur** `{ radius }`, mode 36: radius 1–5, square window
  `(2r+1)²`, per-channel u8 median, edge repeat; alpha byte-identical;
  never identity; GPU **0 LSB** (histogram re-zeroed per channel)
- UI: "Black & White…", "Median…" with EffectPreview

## Surface Blur / Red Eye Removal (v1.43)

- **SurfaceBlur** `{ radius, threshold }`, mode 37: square window
  `(2r+1)²`, edge repeat; only neighbors with `|Δluma255| <= threshold` count
  (center included), RGB average, alpha byte-identical; radius 1–5,
  threshold 0–255; never identity; GPU ≤1 LSB (CPU-prepared luma plane)
- **RedEyeRemoval** `{ amount }`, mode 38: `redness=(R−max(G,B))/255`,
  `t=clamp((redness−0.15)/0.85)·amount`, `R'=R(1−t)+((G+B)/2)t`;
  G/B/alpha byte-identical; amount 0 identity; GPU **0 LSB**
- UI: "Surface Blur…", "Remove Red Eye…" with preview

## Fragment Blur / Tile (v1.44)

- **FragmentBlur** `{ fragments, distance, rotation_degrees }`, mode 39:
  original + fragments copies on a circle (distance, rotation),
  nearest+bias+clamp, RGBA average including alpha; distance 0 identity;
  GPU ≤1 LSB
- **Tile** `{ tile_size, intensity, rotation_degrees }`, mode 40:
  Pinta displacement `scale=π/tile_size`, `I=sign·intensity²/10`,
  `dx/dy=I·sin(...)`, nearest+bias+clamp, RGBA; intensity 0 identity;
  GPU **0 LSB**
- UI: "Fragment…", "Tile…" with EffectPreview

## Color Balance / Highlights & Shadows (v1.45)

- **ColorBalance** `{ cyan_red, magenta_green, yellow_blue }`, mode 41:
  each −1…1 (NaN→0), `r+=0.2·cr`, `g+=0.2·mg`, `b+=0.2·yb`, clamp;
  alpha byte-identical; identity all 0; GPU ≤1 LSB
- **HighlightsShadows** `{ highlights, shadows }`, mode 42: each −1…1,
  Rec.601 luma, `delta = shadows·0.5·(1−luma)² − highlights·0.5·luma²`,
  `c+delta` clamp; alpha byte-identical; identity 0/0; GPU ≤1 LSB
- UI: "Color Balance…", "Highlights & Shadows…" with EffectPreview

## Julia Fractal / Mandelbrot (v1.48)

- **JuliaFractal** `{ zoom, angle_degrees, iterations }`, mode 43:
  z0 mapping, c=0.7885·(cos,sin), iteration z²+c, escape |z|>2,
  RGB=escape/iterations gray; alpha exact; GPU **0 LSB**
- **Mandelbrot** `{ zoom, center_x, center_y }`, mode 44: c=center+pixel,
  z=0, 128 iterations, same color; alpha exact; GPU **0 LSB**
- FMA contraction (nested FMA real, plain imag) tied to ACO/RADV;
  reverify on other backends
- UI: "Julia Fractal…", "Mandelbrot…" with EffectPreview

## Live Preview in Canvas (v1.52)

- While an effect dialog is open, the canvas shows the effect on the
  active bitmap layer (50 ms throttle) instead of only a thumbnail.
- The base document is remembered on the first frame; parameter changes affect
  a copy, without a history/dirty entry.
- **Apply** discards the preview, restores the base and applies the
  effect regularly → exactly **one** undo step.
- **Cancel/Esc/window close** restores the base.
- Thumbnail remains optional; checkbox "Live preview on canvas".

## Lens / Dents (v1.54)

- **Lens** `{ amount }`, mode 45: inverse radial mapping
  `r_src = r/(1+amount·(1−r))`, center/corners stable, nearest+bias+clamp,
  RGBA including alpha; amount −1..1, identity 0; GPU **0 LSB**
- **Dents** `{ scale, depth }`, mode 46: deterministic Clouds fBm displacement
  `dx/dy = depth·(noise−0.5)` (seeds 0/1), nearest+bias+clamp, RGBA;
  scale 4–256, depth 0–32, identity depth 0; GPU **0 LSB**
- UI: "Lens…", "Dents…" with live preview

## Bevel (v1.60)

- `EffectSpec::Bevel { angle_degrees, strength }`, mode 47, `COUNT = 48`
- Alpha Sobel with edge repeat, light vector `L=(cosθ,sinθ)`
- `lit = −(gx·Lx + gy·Ly)/4`, `delta = strength·lit·255`
- RGB + delta clamp, **alpha byte-identical**
- Flat/full alpha unchanged; strength 0 = identity
- Angle 0–360°, strength 0–2
- GPU ≤1 LSB
- UI: "Bevel…" with live preview

## Polar Inversion / Soften (v1.66)

- **PolarInversion** `{ amount }`, mode 48: radial inversion around the center,
  `factor = lerp(1, radius2/|d|², amount)`, nearest+bias+clamp, RGBA including
  alpha; amount −4..4, identity 0; GPU **0 LSB**
- **Soften** `{ amount }`, mode 49: Gaussian blur with radius `amount·8`, alpha
  byte-identical; amount 0–1, identity 0; GPU ≤1 LSB
- UI: "Polar Inversion…", "Soften…" with live preview
- **Milestone: 50 effects**

## Reduce Noise (v1.71)

- `EffectSpec::ReduceNoise { radius, strength }`, mode 50, `COUNT = 51`
- Radius 1–5, strength 0–1 (NaN→0.5), identity strength ≤ 0
- Window `(2r+1)²`, edge repeat; center w=1
- Neighbor `w = clamp(1 − strength·|Δluma255|/255, 0, 1)`
- Weighted RGB average, **alpha byte-identical**
- Edge-preserving; GPU **≤1 LSB**
- UI: "Reduce Noise…" with live preview

## Solarize / Vibrance / Colorize / Scanlines / Chromatic / Frosted (v1.74)

- **Solarize** `{ threshold }`, mode 51: channel `c > threshold` becomes `1-c`, otherwise
  unchanged; threshold 0–1 (NaN→0.5), identity 1; alpha byte-identical
- **Vibrance** `{ amount }`, mode 52: boost pale colors, flatten saturated ones
  via luma distance; amount −1..1, identity 0; alpha byte-identical
- **Colorize** `{ hue, saturation, amount }`, mode 53: HSL hue with preserved
  lightness, then lerp; hue 0–360, saturation/amount 0–1, identity amount 0
- **Scanlines** `{ spacing, strength }`, mode 54: row `spacing-1` with
  `rgb * (1-strength)`; spacing 2–16, strength 0–1, identity strength 0;
  alpha byte-identical
- **ChromaticAberration** `{ offset }`, mode 55: red from `x-offset`, blue from
  `x+offset`, edge clamped; offset −32..32 (rounded), identity 0;
  alpha stays at the destination pixel
- **FrostedGlass** `{ radius, seed }`, mode 56: RGB from the hash neighbor within
  radius (span `2r+1`), edge clamped; radius 0–16, identity 0; alpha stays at the destination pixel
- `COUNT = 57`
- UI: "Solarize…", "Vibrance…", "Colorize…", "Scanlines…",
  "Chromatic Aberration…", "Frosted Glass…" with live preview

## Wave / Kaleidoscope / Halftone / Duotone / Slice / Thermal

- **Wave** `{ wavelength, amplitude }`, mode 57: triangle wave, offset
  `tri * 2 * amplitude / half - amplitude`; wavelength 4–64, amplitude 0–32,
  identity 0; alpha stays at the destination pixel
- **Kaleidoscope** `{ tile, amount }`, mode 58: fold and mirror x in a tile of width `tile`,
  then byte lerp; tile 4–128, amount 0–1 (NaN→0),
  identity byte 0
- **Halftone** `{ cell, strength }`, mode 59: black dot on white, radius
  via `dist2 * 255² <= darkness² * half²`; cell 4–16, strength 0–1, identity 0
- **Duotone** `{ shadow rgb, highlight rgb, amount }`, mode 60: luma byte
  `(299r+587g+114b)/1000` between two colors, then lerp; identity amount byte 0
- **Slice** `{ band, amount, seed }`, mode 61: each band height gets a hash offset
  in `±amount`; band 2–64, amount 0–48, identity 0
- **Thermal** `{ amount }`, mode 62: same luma on a 5-stop ramp
  (0 / 64 / 128 / 192 / 255), then lerp; identity amount byte 0
- `COUNT = 63`
- UI: "Wave…", "Kaleidoscope…", "Halftone…", "Duotone…", "Slice…",
  "Thermal…" with live preview

## Mirror / Offset / Shear / Ripple / Bayer / BlockShift / SplitTone / Bleach / Cyanotype / NightVision

- **Mirror** `{ axis, amount }`, mode 63: axis 0 folds x, otherwise y; byte lerp;
  identity amount byte 0
- **Offset** `{ dx, dy }`, mode 64: wrap, ±64; identity 0/0
- **Shear** `{ amount }`, mode 65: `y * amount / 8`, ±32; identity 0
- **Ripple** `{ wavelength, amplitude }`, mode 66: Chebyshev ring plus
  triangle wave; wavelength 4–64, amplitude 0–16; identity 0
- **Bayer** `{ levels, amount }`, mode 67: 4×4 dither, levels 2–8; identity
  amount byte 0
- **BlockShift** `{ cell, amount, seed }`, mode 68: hash offset per cell;
  cell 4–32, amount 0–16; identity 0
- **SplitTone** `{ shadow rgb, highlight rgb, amount }`, mode 69: center
  (luma 128) stays; identity amount byte 0
- **BleachBypass** `{ amount }`, mode 70: contrast ×3/2, then mix to luma
- **Cyanotype** `{ amount }`, mode 71: fixed blue ramp
- **NightVision** `{ amount }`, mode 72: green, row `y % 3 == 2` darker
- Alpha stays at the destination pixel. `COUNT = 73`
- UI: "Mirror…", "Offset…", "Shear…", "Ripple…", "Bayer Dither…",
  "Block Shift…", "Split Tone…", "Bleach…", "Cyanotype…", "Night Vision…"

## Advanced Recoloring

All effects in this group preserve alpha byte-identically, use the standard live
preview and selection mask, and create one undo step on Apply. `EffectSpec::COUNT = 85`.

- **Gradient Map** (77): four editable colors, two middle luma positions with
  fixed 0/255 endpoints, presets and strength; a 256-entry OkLab-interpolated LUT.
  Runs on the GPU pointwise path (mode 77) with the precomputed LUT uploaded
  as a storage buffer; CPU fallback is used when no GPU is available.
- **OkLCh Tint** (78): target hue/chroma, neutral threshold, strength and optional
  neutrals-only mode; preserves OkLab L, keeps black/white neutral and reduces
  chroma for out-of-gamut colors.
- **Palette Map** (79): six editable colors, Earth/Jewel/Default presets, soft
  assignment, strength and optional source-luminance preservation. Neutral pixels
  use luminance distance while colored pixels also use chroma distance.
  Runs on the GPU pointwise path (mode 79) with palette OkLab values uploaded
  via the aux buffer; CPU fallback is used when no GPU is available.
- **Color Transfer** (80): load a reference image path; its OkLab means/stddevs
  are snapshotted into the effect. Reinhard-style transfer with a 0.02 source
  chroma floor, optional luminance preservation and strength. Missing/invalid
  references produce a visible error and a neutral effect.
- **Histogram Match** (81): load 3×17 reference quantile knots from an image and
  apply independent 1D quantile/optimal-transport matching on OkLab L/a/b, with
  optional luminance preservation and strength.
- **3D LUT (.cube)** (82): standard `LUT_3D_SIZE`, `DOMAIN_MIN/MAX`, exact table
  validation and trilinear interpolation. Sizes 2–4 are accepted; larger files
  are rejected. The same lookup runs on the GPU effect path (packed table in
  the effect storage buffer, domain and strength in the effect uniforms) and
  falls back to the CPU reference if the device is unavailable. Strength 0 is
  identity. Alpha is preserved. The table is uploaded on every dispatch, so a
  changed LUT cannot reuse a stale GPU cache.
- **Selective Hue/Chroma** (83): source hue, soft circular hue width, target hue,
  chroma scale, neutral threshold and strength. Neutral gray is skipped; use
  OkLCh Tint when the goal is to add chroma to grayscale.

## Neonfy

- `EffectSpec::Neonfy { strength, whiteness, neonization, cool_tint, glow }`,
  mode 84. Defaults produce vivid colour, dark blue/cyan shadows, strongly
  clipped white highlights and a restrained bright-pass bloom.
- Strength, Whiteness and Cool Tint clamp to 0–1; Neonization and Glow clamp to
  0–3 for aggressive colour forcing and strong bloom. Strength 0 is identity;
  Glow 0 skips all blur/resampling. Whiteness controls highlight push/contrast,
  Neonization chroma gain and Cool Tint the shadow/midtone blue/cyan bias.
- Bloom is computed at quarter linear resolution with Gaussian blur, then
  bilinearly upsampled and screen-blended once. This avoids the full-resolution
  blur while retaining a smooth low-frequency glow. The dialog provides Neon
  Blue, White Hot and Strong Glow presets.
- CPU-only: the GPU engine explicitly falls back to the CPU implementation;
  there is no identity or fake GPU shader. Live preview, selection masking,
  batch/apply and one-step Undo use the standard effect path.

## Glitch effects

Still-image glitch effects, modes 85–94. Pixel Sort (86) is CPU-only, like
Neonfy. The other nine are integer GPU/CPU parity effects. Alpha stays on the
destination pixel.

- **Highlight Streak** (85), **Tracking Tear** (87), **RGB Split** (88),
  **Chroma Bleed** (89), **Echo Trail** (90), **Edge Displace** (91),
  **Macroblock Copy** (92), **Bit Crush** (93), **Signal Dropout** (94).
- **Chroma Bleed** (89): horizontal chroma smear with luma restored. Radius is
  0–24 (default 8); radius 0 with pair 0 is the exact identity.
- **Pixel Sort** (86): stable luma-run sort. Not dispatched to `effect.wgsl`.

## Atkinson Dither (95)

- `EffectSpec::Atkinson { threshold, amount }`; threshold 0–1 (default 0.5),
  strength 0–1 (default 1). Strength 0 is an exact identity and creates no
  history step. Non-finite values sanitize to their defaults.
- Rec.601 luma is quantized to one-bit black/white in left-to-right,
  top-to-bottom order. Six neighbours receive 1/8 of the error each:
  `(x+1,y)`, `(x+2,y)`, `(x-1,y+1)`, `(x,y+1)`, `(x+1,y+1)`, `(x,y+2)`.
  The remaining quarter is discarded, as in classic Atkinson dithering.
- Strength blends the monochrome result with the original RGB after diffusion;
  alpha is preserved. The GPU engine explicitly delegates this sequential
  effect to the same CPU function rather than running an inexact parallel pass.
- The dialog provides live preview, threshold/strength, Reset/Apply/Cancel/Esc;
  Apply uses the standard selection mask and one-step Undo path.

## Dither category: Floyd–Steinberg (96), Palette Dither (97), Blue-Noise (98)

- The dedicated **Dither** menu contains Bayer, Atkinson and these three
  effects. Halftone remains under Stylize.
- **Floyd–Steinberg** `{ threshold, amount }`: Rec.601 luma to one-bit BW with
  7/16 right, 3/16 down-left, 5/16 down and 1/16 down-right. Sequential
  CPU-only, threshold 0–1 (0.5), strength 0–1 (1), exact alpha and identity at
  strength zero.
- **Palette Dither** `{ kernel, amount }`: OkLab error diffusion onto the
  existing six PaletteMap colours. Neutral distance is luminance-only;
  chromatic distance uses the same L/a/b metric as PaletteMap. Kernel 0 is
  Floyd–Steinberg, 1 is Atkinson. CPU-only, exact alpha and identity at zero.
- **Blue-Noise Dither** `{ levels, amount }`: a fixed committed 64×64
  void-and-cluster threshold mask, 2–4 gray levels (default 2), deterministic
  integer quantization and post-dither strength blend. The pointwise GPU path
  reads the same 4096-byte mask from the aux buffer and matches CPU exactly.
- All three provide live preview, Reset/Apply/Cancel/Esc, selection masking and
  one-step Undo. Non-finite strengths/thresholds sanitize to their defaults.

### Color and palette options

- Atkinson, Floyd–Steinberg and Blue-Noise also accept `color: bool`, with
  `#[serde(default)] = false` so old projects keep their monochrome output.
  RGB mode diffuses/quantizes R, G and B independently with the same kernel,
  threshold/mask and strength. Blue-Noise uses the same fixed mask per channel
  and retains exact CPU/GPU parity. Dialogs expose **Color (RGB)**.
- Palette Dither accepts `palette: u32`, default 0 = the unchanged six
  PaletteMap colours. Choice 1 = **Extended 16**, a varied PICO-8-style palette:
  `#000000 #1d2b53 #7e2553 #008751 #ab5236 #5f574f #c2c3c7 #fff1e8`
  `#ff004d #ffa300 #ffec27 #00e436 #29adff #83769c #ff77a8 #ffccaa`.
  OkLab distance and kernel semantics are identical for both palettes. The
  dialog exposes **Default 6 / Extended 16**; old serialized specs load as 0.
