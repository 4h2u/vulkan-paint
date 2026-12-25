//! Pointwise image effects: the CPU reference implementation for the GPU
//! effect pass.
//!
//! # Color space and rounding
//!
//! All math runs on the stored 8-bit sRGB-encoded channels, normalized to
//! `[0, 1]` (`channel as f32 / 255.0`). No linear <-> sRGB conversion happens,
//! exactly like the compositor pass, which keeps GPU and CPU results comparable.
//! Results are clamped to `[0, 1]` and rounded half away from zero
//! ([`Rgba8::from_f32`]); the GPU writes through a normalized unorm texture and
//! may differ by one unit per channel.
//!
//! Alpha is never modified by an effect: it is carried over from the input
//! pixel, so applying an effect to a layer cannot change its coverage.
//!
//! # Formulas (GPU shader must mirror these)
//!
//! * `Invert`: `c' = 1 - c`
//! * `Grayscale`: `y = 0.299*r + 0.587*g + 0.114*b`, `c' = y` for all channels
//! * `Sepia`:
//!   ```text
//!   r' = 0.393*r + 0.769*g + 0.189*b
//!   g' = 0.349*r + 0.686*g + 0.168*b
//!   b' = 0.272*r + 0.534*g + 0.131*b
//!   ```
//! * `BrightnessContrast { brightness, contrast }` with both parameters clamped
//!   to `[-1, 1]` and NaN mapped to `0`:
//!   ```text
//!   c' = clamp((c - 0.5) * (1 + contrast) + 0.5 + brightness)
//!   ```
//!   (`contrast = -1` collapses to a flat `0.5 + brightness` grey,
//!   `contrast = +1` doubles the distance from mid-grey).
//! * `GaussianBlur { radius }`: separable two-pass Gaussian on the RGB
//!   channels. `r = round(clamp(radius, 0, 64))`,
//!   `sigma = max(clamp(radius, 0, 64) / 2, 0.5)`, taps
//!   `w[k] = exp(-k^2 / (2 * sigma^2))` for `k in 0..=r`, normalized so that
//!   `w[0] + 2 * sum(w[1..]) = 1`. Horizontal pass first, then vertical; the
//!   border is clamped (edge-repeat):
//!   ```text
//!   tmp(x, y) = sum_{k=-r..r} w[|k|] * src(clamp(x + k, 0, w-1), y)
//!   out(x, y) = sum_{k=-r..r} w[|k|] * tmp(x, clamp(y + k, 0, h-1))
//!   ```
//!   `r = 0` is a byte-exact identity. Alpha is copied from the input.
//! * `Levels { black, white, gamma }`: per-channel tone curve on sRGB-encoded
//!   values with sanitized `black`/`white` in `[0, 1]` (swapped when reversed,
//!   span forced `>= 1e-6`) and `gamma` in `[0.1, 10]`:
//!   ```text
//!   t  = clamp((c - black) / (white - black), 0, 1)
//!   c' = clamp(t^(1 / gamma), 0, 1)
//!   ```
//! * `Posterize { levels }`: quantize to `n = clamp(levels, 2, 32)` bands:
//!   ```text
//!   q  = min(floor(c * n), n - 1)
//!   c' = q / (n - 1)
//!   ```
//!   followed by the normal `(c' * 255).round()` store.
//! * `Pixelate { size }`: RGB block average over `n = clamp(size, 2, 64)`
//!   aligned to the canvas origin (`block = (x / n, y / n)`), edge blocks
//!   averaged over the pixels that exist. Alpha is copied byte-identically from
//!   the input pixel (not averaged). `size <= 1` is an identity.
//! * `EdgeDetect { strength }`: Sobel on the Rec.601 luma plane, edge-repeat
//!   border:
//!   ```text
//!   gx = -L(-1,-1) + L(1,-1) - 2 L(-1,0) + 2 L(1,0) - L(-1,1) + L(1,1)
//!   gy = -L(-1,-1) - 2 L(0,-1) - L(1,-1) + L(-1,1) + 2 L(0,1) + L(1,1)
//!   m  = clamp(sqrt(gx^2 + gy^2) / 4, 0, 1) * strength    (strength in [0, 4])
//!   RGB = clamp(m, 0, 1), alpha copied byte-identically
//!   ```
//!   `strength = 0` produces black (the Sobel magnitude is zero), not the
//!   original image, so `EdgeDetect` is never an identity.
//! * `Threshold { level }`: Rec.601 luma `L`; `RGB = 255` when `L >= level`,
//!   else `0` (alpha preserved). `level` is clamped to `[0, 1]`, NaN -> 0.5.
//!   `level = 0` turns every pixel white, `level = 1` only keeps pixels whose
//!   luma is exactly 1.0; never an identity.
//! * `Noise { amount, monochrome }`: deterministic additive noise.
//!   `amount` is clamped to `[0, 1]` (NaN -> 0). For every pixel the integer
//!   hash `noise_hash(x, y, seed)` is evaluated with absolute surface
//!   coordinates and `n = (hash >> 8) as f32 / 16777216.0` in `[0, 1)`.
//!   Monochrome uses one `n` (seed 0) for R, G and B, colour uses seeds
//!   0/1/2. RGB becomes `clamp(c + (n - 0.5) * amount, 0, 1)`; alpha is copied
//!   byte-identically. `amount = 0` is an identity.
//! * `Sharpen { amount }`: 3x3 kernel `[[0,-1,0],[-1,5,-1],[0,-1,0]]` per RGB
//!   channel with edge-repeat, `amount` clamped to `[0, 2]` (NaN -> 1):
//!   ```text
//!   sharp = clamp(5 C - L - R - U - D, 0, 1)
//!   c'    = clamp(c + (sharp - c) * amount, 0, 1)
//!   ```
//! * `Emboss { amount }`: 3x3 kernel `[[-2,-1,0],[-1,1,1],[0,1,2]]` on the
//!   Rec.601 luma plane with edge-repeat, centred at `0.5`, `amount` clamped to
//!   `[0, 2]` (NaN -> 1):
//!   ```text
//!   g  = clamp(sum(kernel * L) + 0.5, 0, 1)
//!   c' = clamp(c + (g - c) * amount, 0, 1)
//!   ```
//!   `amount = 1` yields a grey relief (`c' = g`), `amount = 0` is the identity.
//! * `Curves { points }`: five control points `y` at `x = 0, 64, 128, 192, 255`
//!   (identity `[0, 64, 128, 192, 255]`). A 256-entry LUT interpolates linearly
//!   per segment with the endpoints clamped, then the LUT is applied to R, G and
//!   B; alpha is copied byte-identically. `curves_lut`/`curve_channel` are the
//!   exact CPU reference and are shared with the GPU pass (bit-exact).
//! * `Glow { radius, intensity }`: Gaussian-blur the RGB channels (same kernel
//!   as [`gaussian_blur`]), then screen-blend the blurred image scaled by
//!   `intensity` over the original:
//!   ```text
//!   s  = clamp(blur(c) * intensity, 0, 1)
//!   c' = clamp(1 - (1 - c) * (1 - s), 0, 1)
//!   ```
//!   `radius <= 0` or `intensity <= 0` is an identity; alpha is copied
//!   byte-identically.
//! * `OilPaint { brush_size }`: Kuwahara filter with `r = clamp(brush_size, 1, 8)`
//!   and a `(2r+1)^2` window. The four `(r+1)^2` quadrants (TL/TR/BL/BR, each
//!   including the centre row/column) sample with edge-repeat; per quadrant the
//!   mean and population variance of the Rec.601 luma are computed in f32. The
//!   RGB mean of the quadrant with the smallest variance (strict `<`, scan order
//!   TL, TR, BL, BR) is written to R/G/B; alpha is copied byte-identically.
//! * `MotionBlur { distance, angle }`: linear directional blur. With
//!   `d = round(clamp(distance, 0, 64))` and the direction
//!   `(cos(angle), sin(angle))` (angle in degrees) the material samples
//!   `source[round(t * cos), round(t * sin)]` for `t in -d..=d`
//!   (2d+1 taps, edge-repeat), averages the RGB channels and copies the centre
//!   alpha. `distance < 0.5` is an identity.
//! * `PencilSketch { strength }`: Sobel magnitude on the Rec.601 luma (same
//!   kernel/normalisation as [`EffectSpec::EdgeDetect`], edge-repeat),
//!   `edge = clamp(mag/4 * strength, 0, 1)`, RGB = `1 - edge` (grey, i.e.
//!   `255*(1-edge)` in bytes); alpha copied byte-identically. Strength is
//!   clamped to `[0, 4]` (NaN -> 1); never an identity (strength 0 = white).
//! * `HueSaturation { hue, saturation, lightness }`: RGB (sRGB-coded) is
//!   converted to HSL, `h += hue` (degrees, wrapped into `[0, 360)`),
//!   `s = clamp(s + saturation)`, `l = clamp(l + lightness)` and converted back
//!   to RGB; alpha is copied byte-identically. `hue` is clamped to `[-180, 180]`,
//!   `saturation`/`lightness` to `[-1, 1]` (NaN -> 0); all three zero is the
//!   identity.
//! * `Exposure { amount }`: `c' = clamp(c * 2^amount)`, amount in `[-5, 5]`
//!   (NaN -> 0); alpha byte-identically preserved; `amount == 0` is the identity.
//! * `TemperatureTint { temperature, tint }`: `r *= 1 + 0.3*temperature`,
//!   `b *= 1 - 0.3*temperature`, `g *= 1 + 0.3*tint`, clamped; both in `[-1, 1]`
//!   (NaN -> 0); alpha preserved; both zero is the identity.
//! * `Desaturate { amount }`: `c' = lerp(c, Rec.601-luma, amount)`, amount in
//!   `[0, 1]` (NaN -> 0); alpha preserved; `amount == 0` is the identity.
//! * `InvertAlpha`: `alpha' = 255 - alpha`, RGB untouched; never an identity.
//! * `AutoLevel`: per RGB channel stretch to the full range using the channel
//!   min/max over all pixels: `c' = clamp((c - min) / (max - min))`; a channel
//!   with `max - min < 1/255` is left unchanged. Alpha is byte-identical.
//!   Never a parameter-level identity (but flat images stay unchanged).
//! * `Vignette { amount, radius }`: normalized pixel coordinates,
//!   `d = |p - centre| / 0.70710678` (corner radius 1),
//!   `t = clamp((d - radius) / (1 - radius))`, smoothstep `falloff = t^2 (3-2t)`
//!   and `factor = 1 - amount * falloff`; RGB is multiplied by the factor and
//!   clamped, alpha is byte-identical. `amount` in `[0, 1]` (NaN -> 0), `radius`
//!   in `[0, 1]` (NaN -> 0.5); `amount == 0` is the identity.
//! * `InkSketch { strength }`: Sobel magnitude on the Rec.601 luma (same kernel as
//!   `PencilSketch`, edge-repeat), `edge = clamp(mag/4 * strength, 0, 1)` and
//!   `c' = c * (1 - edge)` per RGB channel; alpha is byte-identical. Strength is
//!   clamped to `[0, 4]` (NaN -> 1); `strength <= 0` is the identity.
//! * `Clouds { scale, seed }`: deterministic 4-octave value-noise fBm. `scale`
//!   (pixels per feature) is clamped to `[4, 256]` (NaN -> 64). For octave
//!   `o in 0..4` the lattice frequency is `2^o / scale`; lattice values come from
//!   the wrapping `u32` hash [`clouds_hash`] mapped to `[0, 1]`, interpolated
//!   with smoothstep in x and y and summed with amplitude `0.5^o`, then divided
//!   by `1.875` (sum of amplitudes). The value is written as grey to R, G and B;
//!   alpha is copied byte-identically. Fully deterministic for a given
//!   `scale`/`seed`.
//! * `DropShadow { offset_x, offset_y, radius, opacity, color }`: the source
//!   **alpha mask** is blurred with the existing Gaussian kernel, shifted by
//!   `(offset_x, offset_y)`, tinted with `color.rgb` and scaled by
//!   `opacity * color.a`; the source is composed Normal over that shadow, so
//!   `out = source over shadow`. Offsets are clamped to `[-4096, 4096]`,
//!   `radius` to `[0, 64]` (NaN -> 0), `opacity` to `[0, 1]` (NaN -> 1).
//!   `radius < 0.5 && opacity <= 0` is the identity.
//! * `Outline { width, color }`: the source alpha mask is dilated with a maximum
//!   filter over a **circle of radius `width`** (edge-repeat), tinted with
//!   `color.rgb` and scaled by `color.a`; the source is composed Normal over that
//!   outline (`out = source over outline`). `width` is clamped to `[1, 64]`
//!   (0 -> 1); never a parameter-level identity.
//! * `SharpenLaplacian { amount }`: 4-neighbour Laplacian sharpening,
//!   `c' = clamp(c + amount * (4c - left - right - up - down))` per RGB channel
//!   (edge-repeat); `amount` clamped to `[0, 10]` (NaN -> 0), alpha
//!   byte-identical; `amount == 0` is the identity. The older 3x3
//!   [`EffectSpec::Sharpen`] (mode 11) is unchanged.
//! * `DirectionalEmboss { angle, strength }`: luma difference along the direction
//!   `(cos(angle), sin(angle))` (screen coordinates, `round`ed to an integer
//!   offset): `v = clamp(128 + (L(p - dir) - L(p + dir)) * strength, 0, 255)` with
//!   `L = 255 * Rec.601-luma`; RGB = v, alpha byte-identical. `angle` in
//!   `[0, 360]` (NaN -> 45), `strength` in `[0, 10]` (NaN -> 1); never an
//!   identity (strength 0 = grey 128). The older [`EffectSpec::Emboss`] (mode 12)
//!   is unchanged.
//! * `RadialBlur { angle_degrees }`: 16 samples per pixel. With the centre
//!   `((w-1)/2, (h-1)/2)` the radius vector is rotated by `t * angle` for
//!   `t = k/15`, `k = 0..16`, sampled with the **nearest neighbour** (rounded
//!   half away from zero, clamped) and averaged over R, G, B **and A**
//!   (compose exception: alpha is averaged too). `angle` in `[0, 360]`
//!   (NaN -> 15); `angle == 0` is a byte-exact identity.
//! * `ZoomBlur { amount }`: 16 samples along `c + v * (1 - t * amount)` for
//!   `t = k/15` (`v = pixel - centre`), nearest neighbour (clamped), averaged
//!   over R, G, B and A. `amount` in `[0, 1]` (NaN -> 0.1); `amount == 0` is a
//!   byte-exact identity.
//! * `Bulge { amount }`: distortion around the centre `((w-1)/2, (h-1)/2)`.
//!   With `half_diag` the centre-to-corner distance, `r = dist / half_diag`
//!   (corner radius 1) and `r_src = r^(1/(1+amount))` the inverse mapping samples
//!   `centre + v * (r_src/r)` with the nearest neighbour (`NEAREST_SAMPLE_BIAS`,
//!   clamped); the sampled RGBA (alpha included) is written. `amount` in
//!   `[-1, 1]` (NaN -> 0); `amount == 0` is a byte-exact identity.
//! * `Twist { angle_degrees }`: rotate each pixel by
//!   `angle * (1 - r)` around the same centre at the same radius (nearest
//!   neighbour with `NEAREST_SAMPLE_BIAS`, clamped; sampled RGBA including
//!   alpha). `angle` in `[-360, 360]` (NaN -> 30); `angle == 0` is a byte-exact
//!   identity.
//! * `BlackAndWhite { red, green, blue }`: RGB weights in `[0, 2]` (NaN ->
//!   `0.299/0.587/0.114`); `sum = red+green+blue`, `v = (R*red + G*green +
//!   B*blue) / sum` (a `sum <= f32::EPSILON` falls back to the standard Rec.601
//!   weights), clamped, written to R, G and B; alpha byte-identical. Never a
//!   parameter-level identity.
//! * `MedianBlur { radius }`: per-channel median over a `(2r+1)^2` square window
//!   with edge-repeat (u8 sorting; odd window size); alpha byte-identical.
//!   `radius` clamps to `[1, 5]` (0 -> 1); never an identity.
//! * `SurfaceBlur { radius, threshold }`: per pixel the `(2r+1)^2` square window
//!   (edge-repeat) is averaged only over neighbours whose
//!   `|luma255 - luma255(centre)| <= threshold` (the centre always counts);
//!   RGB is averaged (f32, rounded once), alpha byte-identical. `radius` clamps
//!   to `[1, 5]` (0 -> 1); never a parameter identity.
//! * `RedEyeRemoval { amount }`: `redness = (R - max(G, B)) / 255`; if
//!   `redness > 0.15` then `t = clamp((redness-0.15)/0.85, 0, 1) * amount` and
//!   `R' = R*(1-t) + ((G+B)/2)*t` (G, B and alpha are untouched). `amount` in
//!   `[0, 1]` (NaN -> 1); `amount == 0` is a byte-exact identity.
//! * `FragmentBlur { fragments, distance, rotation_degrees }`: the original plus
//!   `fragments` copies, whose offset vectors are evenly spread over 360 degrees
//!   (rotated by `rotation_degrees`) with length `distance`; each sample uses the
//!   nearest neighbour ([`NEAREST_SAMPLE_BIAS`], clamped) and the RGBA channels
//!   (alpha included) are averaged. `fragments` clamps to `[2, 50]` (0 -> 2),
//!   `distance` to `[0, 100]` (NaN -> 8), `rotation` to `[0, 360]` (NaN -> 0);
//!   `distance == 0` is a byte-exact identity.
//! * `Tile { tile_size, intensity, rotation_degrees }`: Pinta-style displacement
//!   `scale = pi / tile_size`, `theta = rotation`, `I = sign(intensity) *
//!   intensity^2 / 10`, `dx = I * sin((x cos theta + y sin theta) * scale)`,
//!   `dy = I * sin((-x sin theta + y cos theta) * scale)`; the sample `p + (dx, dy)`
//!   uses the nearest neighbour (clamped) and its RGBA (alpha included) is
//!   written. `tile_size` clamps to `[2, 200]` (0 -> 40), `intensity` to
//!   `[-20, 20]` (NaN -> 8), `rotation` to `[-45, 45]` (NaN -> 30);
//!   `intensity == 0` is a byte-exact identity.
//! * `ColorBalance { cyan_red, magenta_green, yellow_blue }`: each component in
//!   `[-1, 1]` (NaN -> 0); `r' = clamp(r + 0.2*cyan_red)`,
//!   `g' = clamp(g + 0.2*magenta_green)`, `b' = clamp(b + 0.2*yellow_blue)` per
//!   normalized channel; alpha byte-identical; all zero is the identity.
//! * `HighlightsShadows { highlights, shadows }`: each in `[-1, 1]` (NaN -> 0);
//!   `luma` is the Rec.601 luma of the pixel,
//!   `delta = shadows*0.5*(1-luma)^2 - highlights*0.5*luma^2`,
//!   `c' = clamp(c + delta)` for R, G and B; alpha byte-identical; `0/0` is the
//!   identity.
//! * `JuliaFractal { zoom, angle_degrees, iterations }`: centre
//!   `((w-1)/2, (h-1)/2)`, scale `min(w, h)/2`;
//!   `z0 = ((x-cx)/scale/zoom, (y-cy)/scale/zoom)`,
//!   `c = 0.7885 * (cos(angle), sin(angle))`; iterate `z = z^2 + c` and record the
//!   first iteration `i+1` with `|z| > 2` (or `iterations` if it never escapes);
//!   RGB = `escape / iterations * 255` (grey), alpha byte-identical. `zoom` in
//!   `[0.1, 8]` (NaN -> 1), `angle` in `[0, 360]` (NaN -> 45), `iterations` in
//!   `[16, 256]` (0 -> 64).
//! * `Mandelbrot { zoom, center_x, center_y }`: same centre/scale,
//!   `c = (center_x, center_y) + ((x-cx)/scale, (y-cy)/scale)/zoom`, `z = 0`,
//!   fixed 128 iterations and the same escape/colour rule; alpha byte-identical.
//!   `zoom` in `[0.1, 8]` (NaN -> 1), centres in `[-2.5, 2.5]`
//!   (NaN -> -0.5 / 0).
//! * `Lens { amount }`: distortion around the centre `((w-1)/2, (h-1)/2)` with
//!   `half_diag` the centre-to-corner distance; `r = dist / half_diag` and the
//!   inverse mapping `r_src = r / (1 + amount*(1-r))` samples
//!   `centre + v * (r_src / r)` with the nearest neighbour
//!   ([`NEAREST_SAMPLE_BIAS`], clamped); the sampled RGBA (alpha included) is
//!   written. `amount` in `[-1, 1]` (NaN -> 0); `amount == 0` is a byte-exact
//!   identity (the centre/half_diag are stable for `r = 0, 1`).
//! * `Dents { scale, depth }`: deterministic 4-octave Clouds fBm at
//!   `(x, y)` with `scale` and two seeds (`DENTS_SEED_X`, `DENTS_SEED_Y`); the
//!   sample is `p + (depth*(noise_x - 0.5), depth*(noise_y - 0.5))` with the
//!   nearest neighbour ([`NEAREST_SAMPLE_BIAS`], clamped), RGBA including alpha.
//!   `scale` in `[4, 256]` (NaN -> 32), `depth` in `[0, 32]` (NaN -> 4);
//!   `depth == 0` is a byte-exact identity.
//! * `Bevel { angle_degrees, strength }`: bevels the alpha silhouette. The
//!   alpha-Sobel gradient `(gx, gy)` (edge-repeat) is compared with the light
//!   vector `L = (cos angle, sin angle)`:
//!   `lit = -(gx*Lx + gy*Ly) / 4` (normalized Sobel, edge = 1) and
//!   `delta = strength * lit * 255`; `RGB' = clamp(RGB + delta)` (brighter for
//!   positive, darker for negative delta), alpha byte-identical. `angle` in
//!   `[0, 360]` (NaN -> 45), `strength` in `[0, 2]` (NaN -> 0.5);
//!   `strength == 0` is a byte-exact identity. Flat/opaque alpha has no gradient
//!   and therefore leaves the image unchanged.
//! * `PolarInversion { amount }`: radial inversion around the centre
//!   `((w-1)/2, (h-1)/2)` with `radius2 = half_diag^2` (centre-to-corner
//!   distance squared); with `d = p - centre` the sampling factor is
//!   `factor = lerp(1, radius2 / max(|d|^2, POLAR_INVERSION_EPSILON), amount)`
//!   and the sample `centre + d * factor` uses the nearest neighbour
//!   ([`NEAREST_SAMPLE_BIAS`], clamped), RGBA including alpha. `amount` in
//!   `[-4, 4]` (NaN -> 0); `amount == 0` is a byte-exact identity (the centre
//!   and corners are fixed points of the mapping).
//! * `Soften { amount }`: Gaussian blur with radius `amount * 8` using the
//!   existing separable kernel and edge-repeat rule; alpha byte-identical.
//!   `amount` in `[0, 1]` (NaN -> 0); `amount == 0` is a byte-exact identity
//!   (the kernel radius rounds, so amounts below `1/16` are no-ops too).
//! * `ReduceNoise { radius, strength }`: for every pixel the `(2r+1)^2` square
//!   window (edge-repeat) is averaged with luma-similarity weights: the centre
//!   weighs 1 and a neighbour `q` weighs
//!   `w = clamp(1 - strength*|luma255(q) - luma255(centre)|/255, 0, 1)`; RGB is
//!   the weighted mean (one rounding), alpha byte-identical. `radius` clamps to
//!   `[1, 5]` (0 -> 1), `strength` to `[0, 1]` (NaN -> 0.5);
//!   `strength <= 0` is a byte-exact identity.

include!("blue_noise_mask.rs");
use serde::{Deserialize, Serialize};

use crate::{
    blend::{BlendMode, blend_over_f32},
    color::Rgba8,
    geom::Point,
    selection::Selection,
    surface::Surface,
};

/// Rec. 601 luma coefficients used by [`EffectSpec::Grayscale`].
pub const LUMA_RED: f32 = 0.299;
pub const LUMA_GREEN: f32 = 0.587;
pub const LUMA_BLUE: f32 = 0.114;

/// Rec. 601 luma of normalized sRGB channels.
pub fn luma(color: Rgba8) -> f32 {
    let [r, g, b, _] = color.to_f32();
    LUMA_RED * r + LUMA_GREEN * g + LUMA_BLUE * b
}

/// Smallest allowed distance between the `Levels` `black` and `white` points.
const MIN_LEVELS_SPAN: f32 = 1e-6;
/// Lower gamma bound for [`EffectSpec::Levels`].
pub const LEVELS_GAMMA_MIN: f32 = 0.1;
/// Upper gamma bound for [`EffectSpec::Levels`].
pub const LEVELS_GAMMA_MAX: f32 = 10.0;
/// Lowest accepted [`EffectSpec::Posterize`] band count.
pub const POSTERIZE_MIN_LEVELS: u32 = 2;
/// Highest accepted [`EffectSpec::Posterize`] band count.
pub const POSTERIZE_MAX_LEVELS: u32 = 32;
/// Neutral/default band count for [`EffectSpec::Posterize`] (8 bands).
pub const POSTERIZE_DEFAULT_LEVELS: u32 = 8;
/// Largest accepted [`EffectSpec::Pixelate`] block size.
pub const PIXELATE_MAX_SIZE: u32 = 64;
/// Default [`EffectSpec::Pixelate`] block size.
pub const PIXELATE_DEFAULT_SIZE: u32 = 8;
/// Largest accepted [`EffectSpec::EdgeDetect`] strength.
pub const EDGE_STRENGTH_MAX: f32 = 4.0;
/// Default [`EffectSpec::EdgeDetect`] strength.
pub const EDGE_STRENGTH_DEFAULT: f32 = 1.0;
/// Default [`EffectSpec::Threshold`] level.
pub const THRESHOLD_LEVEL_DEFAULT: f32 = 0.5;
/// Default [`EffectSpec::Noise`] amount.
pub const NOISE_DEFAULT_AMOUNT: f32 = 0.25;
/// Largest accepted [`EffectSpec::Sharpen`] amount.
pub const SHARPEN_AMOUNT_MAX: f32 = 2.0;
/// Default [`EffectSpec::Sharpen`] amount.
pub const SHARPEN_DEFAULT_AMOUNT: f32 = 1.0;
/// Largest accepted [`EffectSpec::Emboss`] amount.
pub const EMBOSS_AMOUNT_MAX: f32 = 2.0;
/// Default [`EffectSpec::Emboss`] amount.
pub const EMBOSS_DEFAULT_AMOUNT: f32 = 1.0;
/// Seed used for monochrome noise (all channels) and for the red channel of
/// coloured noise. Green uses `1`, blue uses `2`.
pub const NOISE_SEED_MONO: u32 = 0;
/// Control-point x positions for [`EffectSpec::Curves`].
pub const CURVE_KNOTS: [u8; 5] = [0, 64, 128, 192, 255];
/// Neutral [`EffectSpec::Curves`] control points (identity mapping).
pub const CURVES_IDENTITY: [u8; 5] = [0, 64, 128, 192, 255];
/// Largest accepted [`EffectSpec::Glow`] intensity.
pub const GLOW_INTENSITY_MAX: f32 = 4.0;
/// Default [`EffectSpec::Glow`] intensity.
pub const GLOW_INTENSITY_DEFAULT: f32 = 1.0;
/// Default [`EffectSpec::Glow`] radius (same bounds as the Gaussian blur).
pub const GLOW_RADIUS_DEFAULT: f32 = 8.0;
/// Smallest accepted [`EffectSpec::OilPaint`] brush size.
pub const OIL_PAINT_MIN_BRUSH_SIZE: u32 = 1;
/// Largest accepted [`EffectSpec::OilPaint`] brush size.
pub const OIL_PAINT_MAX_BRUSH_SIZE: u32 = 8;
/// Default [`EffectSpec::OilPaint`] brush size.
pub const OIL_PAINT_DEFAULT_BRUSH_SIZE: u32 = 3;
/// Largest accepted [`EffectSpec::MotionBlur`] distance.
pub const MOTION_BLUR_MAX_DISTANCE: f32 = 64.0;
/// Default [`EffectSpec::MotionBlur`] distance.
pub const MOTION_BLUR_DEFAULT_DISTANCE: f32 = 8.0;
/// Default [`EffectSpec::MotionBlur`] angle in degrees (horizontal).
pub const MOTION_BLUR_DEFAULT_ANGLE: f32 = 0.0;
/// Largest absolute [`EffectSpec::HueSaturation`] hue shift in degrees.
pub const HUE_SATURATION_HUE_LIMIT: f32 = 180.0;

/// Largest accepted [`EffectSpec::Exposure`] amount (stops).
pub const EXPOSURE_AMOUNT_MAX: f32 = 5.0;
/// Largest accepted absolute [`EffectSpec::TemperatureTint`] value.
pub const TEMPERATURE_TINT_MAX: f32 = 1.0;

/// Minimum channel span for [`EffectSpec::AutoLevel`] to stretch a channel
/// (`1/255`): a channel with a smaller range is copied unchanged.
pub const AUTO_LEVEL_MIN_SPAN: f32 = 1.0 / 255.0;

/// Smallest accepted fractal zoom.
pub const FRACTAL_MIN_ZOOM: f32 = 0.1;
/// Largest accepted fractal zoom.
pub const FRACTAL_MAX_ZOOM: f32 = 8.0;
/// Default fractal zoom.
pub const FRACTAL_DEFAULT_ZOOM: f32 = 1.0;
/// Default [`EffectSpec::JuliaFractal`] angle in degrees.
pub const JULIA_DEFAULT_ANGLE: f32 = 45.0;
/// Smallest accepted [`EffectSpec::JuliaFractal`] iteration count.
pub const JULIA_MIN_ITERATIONS: u32 = 16;
/// Largest accepted [`EffectSpec::JuliaFractal`] iteration count.
pub const JULIA_MAX_ITERATIONS: u32 = 256;
/// Default [`EffectSpec::JuliaFractal`] iteration count.
pub const JULIA_DEFAULT_ITERATIONS: u32 = 64;
/// Fixed iteration count of [`EffectSpec::Mandelbrot`].
pub const MANDELBROT_ITERATIONS: u32 = 128;
/// Default [`EffectSpec::Mandelbrot`] centre x.
pub const MANDELBROT_DEFAULT_CENTER_X: f32 = -0.5;
/// Default [`EffectSpec::Mandelbrot`] centre y.
pub const MANDELBROT_DEFAULT_CENTER_Y: f32 = 0.0;
/// Smallest accepted [`EffectSpec::Mandelbrot`] centre coordinate.
pub const MANDELBROT_MIN_CENTER: f32 = -2.5;
/// Largest accepted [`EffectSpec::Mandelbrot`] centre coordinate.
pub const MANDELBROT_MAX_CENTER: f32 = 2.5;

/// Largest accepted [`EffectSpec::Lens`] strength.
pub const LENS_AMOUNT_MAX: f32 = 1.0;
/// Smallest accepted [`EffectSpec::Dents`] noise scale.
pub const DENTS_MIN_SCALE: f32 = 4.0;
/// Largest accepted [`EffectSpec::Dents`] noise scale.
pub const DENTS_MAX_SCALE: f32 = 256.0;
/// Default [`EffectSpec::Dents`] noise scale.
pub const DENTS_DEFAULT_SCALE: f32 = 32.0;
/// Largest accepted [`EffectSpec::Dents`] depth in pixels.
pub const DENTS_MAX_DEPTH: f32 = 32.0;
/// Default [`EffectSpec::Dents`] depth in pixels.
pub const DENTS_DEFAULT_DEPTH: f32 = 4.0;
/// Seed of the x-displacement Clouds noise for [`EffectSpec::Dents`].
pub const DENTS_SEED_X: u32 = 0;
/// Seed of the y-displacement Clouds noise for [`EffectSpec::Dents`].
pub const DENTS_SEED_Y: u32 = 1;

/// Smallest accepted [`EffectSpec::ReduceNoise`] radius.
pub const REDUCE_NOISE_MIN_RADIUS: u32 = 1;
/// Largest accepted [`EffectSpec::ReduceNoise`] radius.
pub const REDUCE_NOISE_MAX_RADIUS: u32 = 5;
/// Default [`EffectSpec::ReduceNoise`] radius.
pub const REDUCE_NOISE_DEFAULT_RADIUS: u32 = 2;
/// Largest accepted [`EffectSpec::ReduceNoise`] strength.
pub const REDUCE_NOISE_STRENGTH_MAX: f32 = 1.0;
/// Default [`EffectSpec::ReduceNoise`] strength.
pub const REDUCE_NOISE_DEFAULT_STRENGTH: f32 = 0.5;

/// Solarize threshold. Channels above it invert; `1` is the identity.
pub const SOLARIZE_DEFAULT_THRESHOLD: f32 = 0.5;
/// Signed vibrance. Positive lifts dull colors, negative flattens saturated ones.
pub const VIBRANCE_DEFAULT_AMOUNT: f32 = 0.5;
/// Colorize hue in degrees.
pub const COLORIZE_DEFAULT_HUE: f32 = 30.0;
/// Colorize saturation applied to the source lightness.
pub const COLORIZE_DEFAULT_SATURATION: f32 = 0.6;
/// Colorize blend. `0` keeps the source.
pub const COLORIZE_DEFAULT_AMOUNT: f32 = 0.8;
/// Smallest scanline period, in rows.
pub const SCANLINE_MIN_SPACING: u32 = 1;
/// Largest scanline period, in rows.
pub const SCANLINE_MAX_SPACING: u32 = 16;
/// Default scanline period.
pub const SCANLINE_DEFAULT_SPACING: u32 = 2;
/// Default scanline darkening. `0` is the identity.
pub const SCANLINE_DEFAULT_STRENGTH: f32 = 0.45;
/// Largest chromatic split, in pixels. `0` is the identity.
pub const CHROMATIC_MAX_OFFSET: f32 = 32.0;
/// Default chromatic split, in pixels.
pub const CHROMATIC_DEFAULT_OFFSET: f32 = 4.0;
/// Largest frosted-glass sample radius. `0` is the identity.
pub const FROSTED_MAX_RADIUS: u32 = 16;
/// Default frosted-glass radius.
pub const FROSTED_DEFAULT_RADIUS: u32 = 4;
/// Default frosted-glass hash seed.
pub const FROSTED_DEFAULT_SEED: u32 = 1;
/// Shortest triangle-wave period, in rows.
pub const WAVE_MIN_WAVELENGTH: u32 = 4;
/// Longest triangle-wave period, in rows.
pub const WAVE_MAX_WAVELENGTH: u32 = 64;
/// Default triangle-wave period.
pub const WAVE_DEFAULT_WAVELENGTH: u32 = 16;
/// Largest horizontal wave shift, in pixels. `0` is the identity.
pub const WAVE_MAX_AMPLITUDE: u32 = 32;
/// Default horizontal wave shift.
pub const WAVE_DEFAULT_AMPLITUDE: u32 = 8;
/// Narrowest kaleidoscope tile, in pixels.
pub const KALEIDO_MIN_TILE: u32 = 4;
/// Widest kaleidoscope tile, in pixels.
pub const KALEIDO_MAX_TILE: u32 = 128;
/// Default kaleidoscope tile.
pub const KALEIDO_DEFAULT_TILE: u32 = 32;
/// Default kaleidoscope blend. `0` is the identity.
pub const KALEIDO_DEFAULT_AMOUNT: f32 = 1.0;
/// Smallest halftone cell, in pixels.
pub const HALFTONE_MIN_CELL: u32 = 4;
/// Largest halftone cell, in pixels.
pub const HALFTONE_MAX_CELL: u32 = 16;
/// Default halftone cell.
pub const HALFTONE_DEFAULT_CELL: u32 = 6;
/// Default halftone ink strength. `0` is the identity.
pub const HALFTONE_DEFAULT_STRENGTH: f32 = 1.0;
/// Default duotone blend. `0` is the identity.
pub const DUOTONE_DEFAULT_AMOUNT: f32 = 1.0;
/// Shortest slice band, in rows.
pub const SLICE_MIN_BAND: u32 = 2;
/// Longest slice band, in rows.
pub const SLICE_MAX_BAND: u32 = 64;
/// Default slice band.
pub const SLICE_DEFAULT_BAND: u32 = 8;
/// Largest slice shift, in pixels. `0` is the identity.
pub const SLICE_MAX_AMOUNT: u32 = 48;
/// Default slice shift.
pub const SLICE_DEFAULT_AMOUNT: u32 = 12;
/// Default slice hash seed.
pub const SLICE_DEFAULT_SEED: u32 = 1;
/// Default thermal blend. `0` is the identity.
pub const THERMAL_DEFAULT_AMOUNT: f32 = 1.0;
/// Default mirror blend. `0` is the identity.
pub const MIRROR_DEFAULT_AMOUNT: f32 = 1.0;
/// Largest wrap offset, in pixels, either axis.
pub const OFFSET_MAX: i32 = 64;
/// Default wrap offset.
pub const OFFSET_DEFAULT: i32 = 8;
/// Largest shear, in eighths of a pixel per row.
pub const SHEAR_MAX: i32 = 32;
/// Default shear.
pub const SHEAR_DEFAULT: i32 = 8;
/// Shortest ripple period, in chebyshev rings.
pub const RIPPLE_MIN_WAVELENGTH: u32 = 4;
/// Longest ripple period.
pub const RIPPLE_MAX_WAVELENGTH: u32 = 64;
/// Default ripple period.
pub const RIPPLE_DEFAULT_WAVELENGTH: u32 = 16;
/// Largest ripple shift. `0` is the identity.
pub const RIPPLE_MAX_AMPLITUDE: u32 = 16;
/// Default ripple shift.
pub const RIPPLE_DEFAULT_AMPLITUDE: u32 = 4;
/// Fewest Bayer levels.
pub const BAYER_MIN_LEVELS: u32 = 2;
/// Most Bayer levels.
pub const BAYER_MAX_LEVELS: u32 = 8;
/// Default Bayer levels.
pub const BAYER_DEFAULT_LEVELS: u32 = 4;
/// Default Bayer blend. `0` is the identity.
pub const BAYER_DEFAULT_AMOUNT: f32 = 1.0;
/// Smallest block-shift cell, in pixels.
pub const BLOCK_MIN_CELL: u32 = 4;
/// Largest block-shift cell.
pub const BLOCK_MAX_CELL: u32 = 32;
/// Default block-shift cell.
pub const BLOCK_DEFAULT_CELL: u32 = 8;
/// Largest block shift. `0` is the identity.
pub const BLOCK_MAX_AMOUNT: u32 = 16;
/// Default block shift.
pub const BLOCK_DEFAULT_AMOUNT: u32 = 4;
/// Default block-shift hash seed.
pub const BLOCK_DEFAULT_SEED: u32 = 1;
/// Default split-tone blend. `0` is the identity.
pub const SPLIT_TONE_DEFAULT_AMOUNT: f32 = 1.0;
/// Default bleach-bypass blend. `0` is the identity.
pub const BLEACH_DEFAULT_AMOUNT: f32 = 0.7;
/// Default cyanotype blend. `0` is the identity.
pub const CYANOTYPE_DEFAULT_AMOUNT: f32 = 1.0;
pub const NEONFY_DEFAULT_STRENGTH: f32 = 1.0;
pub const NEONFY_DEFAULT_WHITENESS: f32 = 0.8;
pub const NEONFY_DEFAULT_NEONIZATION: f32 = 0.85;
pub const NEONFY_DEFAULT_COOL_TINT: f32 = 0.65;
pub const NEONFY_DEFAULT_GLOW: f32 = 0.35;
pub const NEONFY_EXTENDED_MAX: f32 = 3.0;
/// Default night-vision blend. `0` is the identity.
pub const NIGHT_DEFAULT_AMOUNT: f32 = 1.0;

/// Largest accepted [`EffectSpec::PolarInversion`] strength.
pub const POLAR_INVERSION_AMOUNT_MAX: f32 = 4.0;
/// Singularity guard for the polar inversion radius (`max(|d|^2, eps)`).
pub const POLAR_INVERSION_EPSILON: f32 = 1e-6;
/// Largest accepted [`EffectSpec::Soften`] amount.
pub const SOFTEN_AMOUNT_MAX: f32 = 1.0;
/// Largest Gaussian radius (pixels) used by [`EffectSpec::Soften`]
/// (`amount * 8`).
pub const SOFTEN_MAX_RADIUS: f32 = 8.0;

/// Largest accepted [`EffectSpec::Bevel`] angle in degrees.
pub const BEVEL_ANGLE_MAX: f32 = 360.0;
/// Default [`EffectSpec::Bevel`] angle in degrees.
pub const BEVEL_DEFAULT_ANGLE: f32 = 45.0;
/// Largest accepted [`EffectSpec::Bevel`] strength.
pub const BEVEL_STRENGTH_MAX: f32 = 2.0;
/// Default [`EffectSpec::Bevel`] strength.
pub const BEVEL_DEFAULT_STRENGTH: f32 = 0.5;

/// Smallest accepted [`EffectSpec::FragmentBlur`] fragment count.
pub const FRAGMENT_BLUR_MIN_FRAGMENTS: u32 = 2;
/// Largest accepted [`EffectSpec::FragmentBlur`] fragment count.
pub const FRAGMENT_BLUR_MAX_FRAGMENTS: u32 = 50;
/// Default [`EffectSpec::FragmentBlur`] fragment count.
pub const FRAGMENT_BLUR_DEFAULT_FRAGMENTS: u32 = 8;
/// Largest accepted [`EffectSpec::FragmentBlur`] distance in pixels.
pub const FRAGMENT_BLUR_MAX_DISTANCE: f32 = 100.0;
/// Default [`EffectSpec::FragmentBlur`] distance in pixels.
pub const FRAGMENT_BLUR_DEFAULT_DISTANCE: f32 = 8.0;
/// Default [`EffectSpec::FragmentBlur`] rotation in degrees.
pub const FRAGMENT_BLUR_DEFAULT_ROTATION: f32 = 0.0;
/// Smallest accepted [`EffectSpec::Tile`] tile size.
pub const TILE_MIN_SIZE: u32 = 2;
/// Largest accepted [`EffectSpec::Tile`] tile size.
pub const TILE_MAX_SIZE: u32 = 200;
/// Default [`EffectSpec::Tile`] tile size.
pub const TILE_DEFAULT_SIZE: u32 = 40;
/// Smallest accepted [`EffectSpec::Tile`] intensity.
pub const TILE_MIN_INTENSITY: f32 = -20.0;
/// Largest accepted [`EffectSpec::Tile`] intensity.
pub const TILE_MAX_INTENSITY: f32 = 20.0;
/// Default [`EffectSpec::Tile`] intensity.
pub const TILE_DEFAULT_INTENSITY: f32 = 8.0;
/// Smallest accepted [`EffectSpec::Tile`] rotation in degrees.
pub const TILE_MIN_ROTATION: f32 = -45.0;
/// Largest accepted [`EffectSpec::Tile`] rotation in degrees.
pub const TILE_MAX_ROTATION: f32 = 45.0;
/// Default [`EffectSpec::Tile`] rotation in degrees.
pub const TILE_DEFAULT_ROTATION: f32 = 30.0;

/// Smallest accepted [`EffectSpec::SurfaceBlur`] radius.
pub const SURFACE_BLUR_MIN_RADIUS: u32 = 1;
/// Largest accepted [`EffectSpec::SurfaceBlur`] radius.
pub const SURFACE_BLUR_MAX_RADIUS: u32 = 5;
/// Default [`EffectSpec::SurfaceBlur`] radius.
pub const SURFACE_BLUR_DEFAULT_RADIUS: u32 = 2;
/// Default [`EffectSpec::SurfaceBlur`] luma threshold.
pub const SURFACE_BLUR_DEFAULT_THRESHOLD: u8 = 32;
/// Default [`EffectSpec::RedEyeRemoval`] strength.
pub const RED_EYE_DEFAULT_AMOUNT: f32 = 1.0;

/// Largest accepted [`EffectSpec::BlackAndWhite`] weight.
pub const BLACK_AND_WHITE_WEIGHT_MAX: f32 = 2.0;
/// Default red weight of [`EffectSpec::BlackAndWhite`] (Rec.601).
pub const BLACK_AND_WHITE_DEFAULT_RED: f32 = 0.299;
/// Default green weight of [`EffectSpec::BlackAndWhite`] (Rec.601).
pub const BLACK_AND_WHITE_DEFAULT_GREEN: f32 = 0.587;
/// Default blue weight of [`EffectSpec::BlackAndWhite`] (Rec.601).
pub const BLACK_AND_WHITE_DEFAULT_BLUE: f32 = 0.114;
/// Smallest accepted [`EffectSpec::MedianBlur`] radius.
pub const MEDIAN_BLUR_MIN_RADIUS: u32 = 1;
/// Largest accepted [`EffectSpec::MedianBlur`] radius.
pub const MEDIAN_BLUR_MAX_RADIUS: u32 = 5;
/// Default [`EffectSpec::MedianBlur`] radius.
pub const MEDIAN_BLUR_DEFAULT_RADIUS: u32 = 2;

/// Largest absolute [`EffectSpec::Bulge`] amount.
pub const BULGE_AMOUNT_MAX: f32 = 1.0;
/// Default [`EffectSpec::Bulge`] amount.
pub const BULGE_DEFAULT_AMOUNT: f32 = 0.5;
/// Largest absolute [`EffectSpec::Twist`] angle in degrees.
pub const TWIST_ANGLE_MAX: f32 = 360.0;
/// Default [`EffectSpec::Twist`] angle in degrees.
pub const TWIST_DEFAULT_ANGLE: f32 = 30.0;

/// Number of samples used by [`EffectSpec::RadialBlur`] and
/// [`EffectSpec::ZoomBlur`].
pub const BLUR_SAMPLE_COUNT: u32 = 16;
/// Tie-break bias for the nearest-neighbour sampling of the blur effects.
///
/// Screen-space coordinates can land exactly on `.5` (e.g. odd/even centres and
/// 90 degree rotations); a fixed `+NEAREST_SAMPLE_BIAS` before rounding resolves
/// such ties deterministically towards `+infinity` and keeps CPU/GPU results
/// stable when their `sin`/`cos` implementations differ by an ulp.
pub const NEAREST_SAMPLE_BIAS: f32 = 1e-4;
/// Largest accepted [`EffectSpec::RadialBlur`] angle in degrees.
pub const RADIAL_BLUR_ANGLE_MAX: f32 = 360.0;
/// Default [`EffectSpec::RadialBlur`] angle in degrees.
pub const RADIAL_BLUR_DEFAULT_ANGLE: f32 = 15.0;
/// Largest accepted [`EffectSpec::ZoomBlur`] amount.
pub const ZOOM_BLUR_AMOUNT_MAX: f32 = 1.0;
/// Default [`EffectSpec::ZoomBlur`] amount.
pub const ZOOM_BLUR_DEFAULT_AMOUNT: f32 = 0.1;

/// Largest accepted [`EffectSpec::SharpenLaplacian`] amount.
pub const LAPLACIAN_SHARPEN_AMOUNT_MAX: f32 = 10.0;
/// Default [`EffectSpec::SharpenLaplacian`] amount.
pub const LAPLACIAN_SHARPEN_DEFAULT_AMOUNT: f32 = 1.0;
/// Largest accepted [`EffectSpec::DirectionalEmboss`] angle in degrees.
pub const DIRECTIONAL_EMBOSS_ANGLE_MAX: f32 = 360.0;
/// Default [`EffectSpec::DirectionalEmboss`] angle in degrees.
pub const DIRECTIONAL_EMBOSS_DEFAULT_ANGLE: f32 = 45.0;
/// Largest accepted [`EffectSpec::DirectionalEmboss`] strength.
pub const DIRECTIONAL_EMBOSS_STRENGTH_MAX: f32 = 10.0;
/// Default [`EffectSpec::DirectionalEmboss`] strength.
pub const DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH: f32 = 1.0;

/// Smallest accepted [`EffectSpec::Outline`] width.
pub const OUTLINE_MIN_WIDTH: u32 = 1;
/// Largest accepted [`EffectSpec::Outline`] width.
pub const OUTLINE_MAX_WIDTH: u32 = 64;
/// Default [`EffectSpec::Outline`] width.
pub const OUTLINE_DEFAULT_WIDTH: u32 = 3;

/// Largest absolute [`EffectSpec::DropShadow`] offset in pixels.
pub const DROP_SHADOW_MAX_OFFSET: i32 = 4096;
/// Default [`EffectSpec::DropShadow`] offset (down-right).
pub const DROP_SHADOW_DEFAULT_OFFSET: i32 = 4;
/// Default [`EffectSpec::DropShadow`] blur radius.
pub const DROP_SHADOW_DEFAULT_RADIUS: f32 = 6.0;
/// Default [`EffectSpec::DropShadow`] opacity.
pub const DROP_SHADOW_DEFAULT_OPACITY: f32 = 0.5;

/// Default [`EffectSpec::InkSketch`] strength.
pub const INK_SKETCH_DEFAULT_STRENGTH: f32 = 1.0;
/// Smallest accepted [`EffectSpec::Clouds`] scale (pixels per feature).
pub const CLOUDS_MIN_SCALE: f32 = 4.0;
/// Largest accepted [`EffectSpec::Clouds`] scale.
pub const CLOUDS_MAX_SCALE: f32 = 256.0;
/// Default [`EffectSpec::Clouds`] scale.
pub const CLOUDS_DEFAULT_SCALE: f32 = 64.0;
/// Number of value-noise octaves used by [`EffectSpec::Clouds`].
pub const CLOUDS_OCTAVES: u32 = 4;

/// Default [`EffectSpec::Vignette`] strength.
pub const VIGNETTE_DEFAULT_AMOUNT: f32 = 0.5;
/// Default [`EffectSpec::Vignette`] radius (0 = from the centre, 1 = corners).
pub const VIGNETTE_DEFAULT_RADIUS: f32 = 0.5;

/// Largest accepted [`EffectSpec::PencilSketch`] strength.
pub const PENCIL_SKETCH_STRENGTH_MAX: f32 = 4.0;
/// Default [`EffectSpec::PencilSketch`] strength.
pub const PENCIL_SKETCH_DEFAULT_STRENGTH: f32 = 1.0;

/// Near-tie tolerance for the Kuwahara quadrant variance (squared-luma units).
///
/// Quadrants whose variances differ by less than this are treated as equal and
/// the earlier one in TL, TR, BL, BR order wins. This keeps the tie-break
/// deterministic across CPU/GPU float rounding.
pub const OIL_PAINT_VARIANCE_EPSILON: f32 = 1e-5;

#[inline]
fn unit_or(value: f32, fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(0.0, 1.0)
    }
}

#[inline]
fn clamp_range_or(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_nan() {
        fallback
    } else {
        value.clamp(min, max)
    }
}

/// Clamp and normalize `Levels` parameters: `black`/`white` into `[0, 1]` with
/// NaN defaults `0`/`1`, reversed points swapped, a strictly positive span
/// (at least `1e-6`) and `gamma` into `[0.1, 10]` with NaN default `1`.
pub fn sanitize_levels(black: f32, white: f32, gamma: f32) -> (f32, f32, f32) {
    let mut black = unit_or(black, 0.0);
    let mut white = unit_or(white, 1.0);
    if black > white {
        std::mem::swap(&mut black, &mut white);
    }
    if white - black < MIN_LEVELS_SPAN {
        white = (black + MIN_LEVELS_SPAN).min(1.0);
        if white - black < MIN_LEVELS_SPAN {
            black = (white - MIN_LEVELS_SPAN).max(0.0);
        }
    }
    let gamma = clamp_range_or(gamma, LEVELS_GAMMA_MIN, LEVELS_GAMMA_MAX, 1.0);
    (black, white, gamma)
}

/// Clamp a [`EffectSpec::Posterize`] band count into `[2, 32]`.
pub fn sanitize_posterize_levels(levels: u32) -> u32 {
    levels.clamp(POSTERIZE_MIN_LEVELS, POSTERIZE_MAX_LEVELS)
}

/// Apply the Levels curve to one normalized sRGB channel (in `[0, 1]`).
///
/// ```text
/// t  = clamp((c - black) / (white - black), 0, 1)
/// c' = clamp(t^(1 / gamma), 0, 1)
/// ```
///
/// Parameters are sanitized internally, so the helper is safe for GPU parity
/// tests built from raw UI values.
pub fn levels_channel(channel: f32, black: f32, white: f32, gamma: f32) -> f32 {
    let (black, white, gamma) = sanitize_levels(black, white, gamma);
    let c = unit_or(channel, 0.0);
    let t = ((c - black) / (white - black)).clamp(0.0, 1.0);
    t.powf(1.0 / gamma).clamp(0.0, 1.0)
}

/// Quantize one normalized sRGB channel to `levels` bands (`2..=32`).
///
/// ```text
/// q  = min(floor(c * n), n - 1)
/// c' = q / (n - 1)
/// ```
pub fn posterize_channel(channel: f32, levels: u32) -> f32 {
    let bands = sanitize_posterize_levels(levels) as f32;
    let c = unit_or(channel, 0.0);
    let q = (c * bands).floor().min(bands - 1.0);
    (q / (bands - 1.0)).clamp(0.0, 1.0)
}

/// 256-entry lookup table for [`EffectSpec::Levels`] (input byte -> output byte).
///
/// Levels is a per-channel function, so a LUT makes the CPU path fast and lets a
/// GPU implementation be bit-exact (upload the LUT instead of computing `pow` in
/// the shader).
pub fn levels_lut(black: f32, white: f32, gamma: f32) -> [u8; 256] {
    let (black, white, gamma) = sanitize_levels(black, white, gamma);
    let mut lut = [0u8; 256];
    for (value, slot) in lut.iter_mut().enumerate() {
        let c = value as f32 / 255.0;
        *slot = (levels_channel(c, black, white, gamma) * 255.0).round() as u8;
    }
    lut
}

/// 256-entry lookup table for [`EffectSpec::Posterize`] (input byte -> output byte).
pub fn posterize_lut(levels: u32) -> [u8; 256] {
    let levels = sanitize_posterize_levels(levels);
    let mut lut = [0u8; 256];
    for (value, slot) in lut.iter_mut().enumerate() {
        let c = value as f32 / 255.0;
        *slot = (posterize_channel(c, levels) * 255.0).round() as u8;
    }
    lut
}

/// Canonicalize a [`EffectSpec::Pixelate`] block size: `0`/`1` stay `1`
/// (identity), values `>= 2` are clamped to `[2, 64]`.
pub fn sanitize_pixelate_size(size: u32) -> u32 {
    if size <= 1 {
        1
    } else {
        size.clamp(2, PIXELATE_MAX_SIZE)
    }
}

/// Clamp an [`EffectSpec::EdgeDetect`] strength into `[0, 4]`; NaN -> `1`,
/// infinities saturate.
pub fn sanitize_edge_strength(strength: f32) -> f32 {
    clamp_range_or(strength, 0.0, EDGE_STRENGTH_MAX, EDGE_STRENGTH_DEFAULT)
}

/// Clamp a [`EffectSpec::Threshold`] level into `[0, 1]`; NaN -> `0.5`.
pub fn sanitize_threshold_level(level: f32) -> f32 {
    unit_or(level, THRESHOLD_LEVEL_DEFAULT)
}

/// Block-average RGB, alpha copied byte-identically from the source pixel.
///
/// Blocks are aligned to the canvas origin (`block = (x / size, y / size)`).
/// Edge blocks are clipped to the pixels that exist (the divisor is the actual
/// pixel count). The average is the unweighted mean of the stored sRGB RGB
/// channels in row-major order, rounded with [`Rgba8::from_f32`].
pub fn pixelate(input: &Surface, size: u32) -> Surface {
    let size = sanitize_pixelate_size(size);
    let mut out = input.clone();
    if size <= 1 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let block = size as usize;
    for block_y in (0..height).step_by(block) {
        let rows = block.min(height - block_y);
        for block_x in (0..width).step_by(block) {
            let columns = block.min(width - block_x);
            let mut sum = [0.0f32; 3];
            for y in block_y..block_y + rows {
                for x in block_x..block_x + columns {
                    let [r, g, b, _] = input.pixels()[y * width + x].to_f32();
                    sum[0] += r;
                    sum[1] += g;
                    sum[2] += b;
                }
            }
            let count = (rows * columns) as f32;
            let average = [sum[0] / count, sum[1] / count, sum[2] / count];
            for y in block_y..block_y + rows {
                for x in block_x..block_x + columns {
                    let source = input.pixels()[y * width + x];
                    out.pixels_mut()[y * width + x] = Rgba8::from_f32([
                        average[0],
                        average[1],
                        average[2],
                        f32::from(source.a) / 255.0,
                    ])
                    .with_alpha(source.a);
                }
            }
        }
    }
    out
}

/// Sobel edge magnitude on the Rec.601 luma plane, written to all RGB channels.
///
/// ```text
/// gx = -L(-1,-1) + L(1,-1) - 2 L(-1,0) + 2 L(1,0) - L(-1,1) + L(1,1)
/// gy = -L(-1,-1) - 2 L(0,-1) - L(1,-1) + L(-1,1) + 2 L(0,1) + L(1,1)
/// m  = clamp(sqrt(gx^2 + gy^2) / 4, 0, 1) * strength
/// ```
///
/// Sampling uses edge-repeat (clamp to the border). Alpha is copied
/// byte-identically; the result is `clamp(m, 0, 1)` on R, G and B.
pub fn edge_detect(input: &Surface, strength: f32) -> Surface {
    let strength = sanitize_edge_strength(strength);
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let luma_plane: Vec<f32> = input.pixels().iter().map(|pixel| luma(*pixel)).collect();
    let sample = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        luma_plane[y * width + x]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let gx = -sample(x - 1, y - 1) + sample(x + 1, y - 1) - 2.0 * sample(x - 1, y)
                + 2.0 * sample(x + 1, y)
                - sample(x - 1, y + 1)
                + sample(x + 1, y + 1);
            let gy = -sample(x - 1, y - 1) - 2.0 * sample(x, y - 1) - sample(x + 1, y - 1)
                + sample(x - 1, y + 1)
                + 2.0 * sample(x, y + 1)
                + sample(x + 1, y + 1);
            let magnitude = ((gx * gx + gy * gy).sqrt() / 4.0).clamp(0.0, 1.0);
            let value = (magnitude * strength).clamp(0.0, 1.0);
            let index = y as usize * width + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] =
                Rgba8::from_f32([value, value, value, f32::from(alpha) / 255.0]).with_alpha(alpha);
        }
    }
    out
}

/// Threshold one normalized Rec.601 luma value (`>= level` -> 1.0, else 0.0).
///
/// Both inputs are sanitized: luma into `[0, 1]` (NaN -> 0), level into `[0, 1]`
/// (NaN -> 0.5).
pub fn threshold_luma(luma: f32, level: f32) -> f32 {
    let level = sanitize_threshold_level(level);
    let luma = unit_or(luma, 0.0);
    if luma >= level { 1.0 } else { 0.0 }
}

/// Clamp a [`EffectSpec::Noise`] amount to `[0, 1]`; NaN -> `0`.
pub fn sanitize_noise_amount(amount: f32) -> f32 {
    unit_or(amount, 0.0)
}

/// Clamp a [`EffectSpec::Sharpen`] amount to `[0, 2]`; NaN -> `1`.
pub fn sanitize_sharpen_amount(amount: f32) -> f32 {
    clamp_range_or(amount, 0.0, SHARPEN_AMOUNT_MAX, SHARPEN_DEFAULT_AMOUNT)
}

/// Clamp an [`EffectSpec::Emboss`] amount to `[0, 2]`; NaN -> `1`.
pub fn sanitize_emboss_amount(amount: f32) -> f32 {
    clamp_range_or(amount, 0.0, EMBOSS_AMOUNT_MAX, EMBOSS_DEFAULT_AMOUNT)
}

/// Clamp a [`EffectSpec::Glow`] intensity into `[0, 4]`; NaN -> `1`,
/// infinities saturate.
pub fn sanitize_glow_intensity(intensity: f32) -> f32 {
    clamp_range_or(intensity, 0.0, GLOW_INTENSITY_MAX, GLOW_INTENSITY_DEFAULT)
}

/// Clamp an [`EffectSpec::OilPaint`] brush size into `[1, 8]`.
pub fn sanitize_oil_brush_size(brush_size: u32) -> u32 {
    brush_size.clamp(OIL_PAINT_MIN_BRUSH_SIZE, OIL_PAINT_MAX_BRUSH_SIZE)
}

/// Clamp a [`EffectSpec::MotionBlur`] distance into `[0, 64]`; NaN -> `0`.
pub fn sanitize_motion_blur_distance(distance: f32) -> f32 {
    clamp_range_or(distance, 0.0, MOTION_BLUR_MAX_DISTANCE, 0.0)
}

/// Sanitize a [`EffectSpec::MotionBlur`] angle in degrees: NaN and infinities
/// become 0 (degrees), finite values pass through unchanged.
pub fn sanitize_motion_blur_angle(angle: f32) -> f32 {
    if angle.is_finite() { angle } else { 0.0 }
}

/// Clamp a [`EffectSpec::PencilSketch`] strength into `[0, 4]`; NaN -> `1`.
pub fn sanitize_pencil_sketch_strength(strength: f32) -> f32 {
    clamp_range_or(
        strength,
        0.0,
        PENCIL_SKETCH_STRENGTH_MAX,
        PENCIL_SKETCH_DEFAULT_STRENGTH,
    )
}

/// Clamp a [`EffectSpec::HueSaturation`] hue shift into `[-180, 180]` degrees;
/// NaN -> `0`, infinities saturate.
pub fn sanitize_hue(hue: f32) -> f32 {
    clamp_range_or(
        hue,
        -HUE_SATURATION_HUE_LIMIT,
        HUE_SATURATION_HUE_LIMIT,
        0.0,
    )
}

/// Convert normalized sRGB channels to HSL: hue in degrees `[0, 360)`,
/// saturation and lightness in `[0, 1]`.
pub fn rgb_to_hsl(r: f32, g: f32, b: f32) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    if delta <= f32::EPSILON {
        return [0.0, 0.0, lightness.clamp(0.0, 1.0)];
    }
    let saturation = if lightness > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };
    let mut hue = if (max - r).abs() <= f32::EPSILON {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if (max - g).abs() <= f32::EPSILON {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    if hue < 0.0 {
        hue += 360.0;
    }
    [
        hue.rem_euclid(360.0),
        saturation.clamp(0.0, 1.0),
        lightness.clamp(0.0, 1.0),
    ]
}

/// Convert HSL (hue in degrees, saturation/lightness in `[0, 1]`) to normalized
/// sRGB channels.
pub fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [f32; 3] {
    let saturation = saturation.clamp(0.0, 1.0);
    let lightness = lightness.clamp(0.0, 1.0);
    if saturation <= f32::EPSILON {
        return [lightness, lightness, lightness];
    }
    let h = hue.rem_euclid(360.0) / 360.0;
    let q = if lightness < 0.5 {
        lightness * (1.0 + saturation)
    } else {
        lightness + saturation - lightness * saturation
    };
    let p = 2.0 * lightness - q;
    let channel = |t: f32| {
        let t = t.rem_euclid(1.0);
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    [channel(h + 1.0 / 3.0), channel(h), channel(h - 1.0 / 3.0)]
}

/// Hue rotation plus additive saturation/lightness in HSL space; alpha is
/// copied byte-identically.
///
/// `hue` is clamped to `[-180, 180]` degrees, `saturation`/`lightness` to
/// `[-1, 1]` (NaN -> 0). The hue shift wraps into `[0, 360)`; saturation and
/// lightness are added and clamped to `[0, 1]`. All-zero parameters return a
/// byte-exact clone.
pub fn hue_saturation(input: &Surface, hue: f32, saturation: f32, lightness: f32) -> Surface {
    let hue = sanitize_hue(hue);
    let saturation = clamp_unit_signed(saturation);
    let lightness = clamp_unit_signed(lightness);
    let mut out = input.clone();
    if (hue == 0.0 && saturation == 0.0 && lightness == 0.0) || input.is_empty() {
        return out;
    }
    for (index, pixel) in input.pixels().iter().enumerate() {
        let [r, g, b, _] = pixel.to_f32();
        let [pixel_hue, pixel_saturation, pixel_lightness] = rgb_to_hsl(r, g, b);
        let shifted_hue = (pixel_hue + hue).rem_euclid(360.0);
        let shifted_saturation = (pixel_saturation + saturation).clamp(0.0, 1.0);
        let shifted_lightness = (pixel_lightness + lightness).clamp(0.0, 1.0);
        let [r, g, b] = hsl_to_rgb(shifted_hue, shifted_saturation, shifted_lightness);
        out.pixels_mut()[index] =
            Rgba8::from_f32([r, g, b, f32::from(pixel.a) / 255.0]).with_alpha(pixel.a);
    }
    out
}

/// Clamp an [`EffectSpec::InkSketch`] strength into `[0, 4]`; NaN -> `1`.
pub fn sanitize_ink_sketch_strength(strength: f32) -> f32 {
    clamp_range_or(
        strength,
        0.0,
        PENCIL_SKETCH_STRENGTH_MAX,
        INK_SKETCH_DEFAULT_STRENGTH,
    )
}

/// Clamp a [`EffectSpec::Clouds`] scale into `[4, 256]`; NaN -> `64`.
pub fn sanitize_clouds_scale(scale: f32) -> f32 {
    clamp_range_or(
        scale,
        CLOUDS_MIN_SCALE,
        CLOUDS_MAX_SCALE,
        CLOUDS_DEFAULT_SCALE,
    )
}

/// Wrapping `u32` lattice hash used by [`EffectSpec::Clouds`] (documented as
/// part of the effect's deterministic definition):
///
/// ```text
/// h = seed ^ 0x9E3779B9;
/// h = (h + (ix as u32)) * 0x85EBCA6B;  h ^= h >> 13;
/// h = (h + (iy as u32)) * 0xC2B2AE35;  h ^= h >> 16;
/// h = h * 0x27D4EB2F;                  h ^= h >> 15;
/// ```
///
/// All arithmetic wraps modulo `2^32`; `ix`/`iy` are converted with an
/// `as u32` cast (two's complement for negative lattice coordinates).
pub fn clouds_hash(ix: i32, iy: i32, seed: u32) -> u32 {
    let mut h = seed ^ 0x9E37_79B9;
    h = h.wrapping_add(ix as u32).wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_add(iy as u32).wrapping_mul(0xC2B2_AE35);
    h ^= h >> 16;
    h = h.wrapping_mul(0x27D4_EB2F);
    h ^ (h >> 15)
}

/// Lattice value of [`clouds_hash`] normalized to `[0, 1]`.
#[inline]
fn clouds_unit(ix: i32, iy: i32, seed: u32) -> f32 {
    clouds_hash(ix, iy, seed) as f32 / u32::MAX as f32
}

/// Deterministic value-noise fBm value in `[0, 1]` for one pixel.
///
/// Four octaves; octave `o` samples the lattice at `(x, y) * 2^o / scale`,
/// interpolates bilinearly with smoothstep `t^2 (3-2t)` and contributes with
/// amplitude `0.5^o`; the sum is divided by `1.875`.
pub fn clouds_value(x: u32, y: u32, scale: f32, seed: u32) -> f32 {
    let scale = sanitize_clouds_scale(scale);
    let mut total = 0.0f32;
    let mut amplitude = 1.0f32;
    let mut amplitude_sum = 0.0f32;
    for octave in 0..CLOUDS_OCTAVES {
        let frequency = (1u32 << octave) as f32 / scale;
        let sample_x = x as f32 * frequency;
        let sample_y = y as f32 * frequency;
        let lattice_x = sample_x.floor();
        let lattice_y = sample_y.floor();
        let tx = sample_x - lattice_x;
        let ty = sample_y - lattice_y;
        let u = tx * tx * (3.0 - 2.0 * tx);
        let v = ty * ty * (3.0 - 2.0 * ty);
        let ix = lattice_x as i32;
        let iy = lattice_y as i32;
        let n00 = clouds_unit(ix, iy, seed);
        let n10 = clouds_unit(ix + 1, iy, seed);
        let n01 = clouds_unit(ix, iy + 1, seed);
        let n11 = clouds_unit(ix + 1, iy + 1, seed);
        let top = n00 + (n10 - n00) * u;
        let bottom = n01 + (n11 - n01) * u;
        let value = top + (bottom - top) * v;
        total += value * amplitude;
        amplitude_sum += amplitude;
        amplitude *= 0.5;
    }
    (total / amplitude_sum).clamp(0.0, 1.0)
}

/// Ink sketch: darken the RGB channels by the Sobel edge amount; alpha is copied
/// byte-identically.
///
/// `edge = clamp(mag/4 * strength, 0, 1)` with the same Sobel kernel and `/4`
/// normalisation as [`EffectSpec::PencilSketch`] on the Rec.601 luma plane
/// (edge-repeat); `c' = c * (1 - edge)`. `strength` is clamped to `[0, 4]`
/// (NaN -> 1); `strength <= 0` returns a byte-exact clone.
pub fn ink_sketch(input: &Surface, strength: f32) -> Surface {
    let strength = sanitize_ink_sketch_strength(strength);
    let mut out = input.clone();
    if strength <= 0.0 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let luma_plane: Vec<f32> = input.pixels().iter().map(|pixel| luma(*pixel)).collect();
    let sample = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        luma_plane[y * width + x]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let gx = -sample(x - 1, y - 1) + sample(x + 1, y - 1) - 2.0 * sample(x - 1, y)
                + 2.0 * sample(x + 1, y)
                - sample(x - 1, y + 1)
                + sample(x + 1, y + 1);
            let gy = -sample(x - 1, y - 1) - 2.0 * sample(x, y - 1) - sample(x + 1, y - 1)
                + sample(x - 1, y + 1)
                + 2.0 * sample(x, y + 1)
                + sample(x + 1, y + 1);
            let magnitude = ((gx * gx + gy * gy).sqrt() / 4.0).clamp(0.0, 1.0);
            let edge = (magnitude * strength).clamp(0.0, 1.0);
            let index = y as usize * width + x as usize;
            let pixel = input.pixels()[index];
            let [r, g, b, _] = pixel.to_f32();
            let factor = 1.0 - edge;
            out.pixels_mut()[index] = Rgba8::from_f32([
                color_channel(r * factor),
                color_channel(g * factor),
                color_channel(b * factor),
                f32::from(pixel.a) / 255.0,
            ])
            .with_alpha(pixel.a);
        }
    }
    out
}

/// Deterministic value-noise clouds as grey RGB; alpha is copied byte-identically.
///
/// `scale` (pixels per feature) is clamped to `[4, 256]` (NaN -> 64); output is
/// `round(clouds_value * 255)` for R, G and B.
pub fn clouds(input: &Surface, scale: f32, seed: u32) -> Surface {
    let scale = sanitize_clouds_scale(scale);
    let mut out = input.clone();
    let width = input.width();
    let height = input.height();
    let destination = out.pixels_mut();
    for y in 0..height {
        for x in 0..width {
            let value = clouds_value(x, y, scale, seed);
            let grey = (value * 255.0).round().clamp(0.0, 255.0) as u8;
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            destination[index] = Rgba8::new(grey, grey, grey, alpha);
        }
    }
    out
}

/// Clamp an [`EffectSpec::Outline`] width into `[1, 64]` (0 -> 1).
pub fn sanitize_outline_width(width: u32) -> u32 {
    width.clamp(OUTLINE_MIN_WIDTH, OUTLINE_MAX_WIDTH)
}

/// Outline behind the image: circular alpha-mask dilation, tinted with `color`.
///
/// The source alpha mask is dilated with a maximum filter over a circle of
/// radius `width` (`dx*dx + dy*dy <= width*width`, edge-repeat sampling) and
/// tinted with `color.rgb`; its alpha is `clamp(dilated_alpha * color.a/255)`.
/// The source is then composed Normal over the outline (`out = source over
/// outline`), so opaque source pixels and the interior stay untouched and the
/// outline only shows around the alpha silhouette. `width` is clamped to
/// `[1, 64]`; never a parameter-level identity.
pub fn outline(input: &Surface, width: u32, color: Rgba8) -> Surface {
    let width = sanitize_outline_width(width);
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let surface_width = input.width() as i64;
    let surface_height = input.height() as i64;
    let radius = i64::from(width);
    let color_alpha = f32::from(color.a) / 255.0;
    let color_rgb = [
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
    ];
    let alpha_at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, surface_width - 1) as usize;
        let y = y.clamp(0, surface_height - 1) as usize;
        f32::from(input.pixels()[y * surface_width as usize + x].a) / 255.0
    };
    let mut disk = Vec::new();
    for dy in -radius..=radius {
        let remaining = radius * radius - dy * dy;
        let limit = (remaining as f64).sqrt() as i64;
        for dx in -limit..=limit {
            disk.push((dx, dy));
        }
    }
    let destination = out.pixels_mut();
    for y in 0..surface_height {
        for x in 0..surface_width {
            let mut dilated = 0.0f32;
            for &(dx, dy) in &disk {
                let value = alpha_at(x + dx, y + dy);
                if value > dilated {
                    dilated = value;
                }
                if dilated >= 1.0 {
                    break;
                }
            }
            let outline_alpha = (dilated * color_alpha).clamp(0.0, 1.0);
            let index = y as usize * surface_width as usize + x as usize;
            let source = input.pixels()[index];
            if outline_alpha <= 0.0 {
                destination[index] = source;
                continue;
            }
            let outline_color = [color_rgb[0], color_rgb[1], color_rgb[2], outline_alpha];
            destination[index] = Rgba8::from_f32(blend_over_f32(
                outline_color,
                source.to_f32(),
                BlendMode::Normal,
                1.0,
            ));
        }
    }
    out
}

/// Clamp a [`EffectSpec::SharpenLaplacian`] amount into `[0, 10]`; NaN -> `0`.
pub fn sanitize_laplacian_sharpen_amount(amount: f32) -> f32 {
    clamp_range_or(amount, 0.0, LAPLACIAN_SHARPEN_AMOUNT_MAX, 0.0)
}

/// Clamp a [`EffectSpec::DirectionalEmboss`] angle into `[0, 360]`; NaN -> `45`.
pub fn sanitize_directional_emboss_angle(angle: f32) -> f32 {
    clamp_range_or(
        angle,
        0.0,
        DIRECTIONAL_EMBOSS_ANGLE_MAX,
        DIRECTIONAL_EMBOSS_DEFAULT_ANGLE,
    )
}

/// Clamp a [`EffectSpec::DirectionalEmboss`] strength into `[0, 10]`;
/// NaN -> `1`.
pub fn sanitize_directional_emboss_strength(strength: f32) -> f32 {
    clamp_range_or(
        strength,
        0.0,
        DIRECTIONAL_EMBOSS_STRENGTH_MAX,
        DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH,
    )
}

/// 4-neighbour Laplacian sharpening; alpha is copied byte-identically.
///
/// `c' = clamp(c + amount * (4c - left - right - up - down))` per RGB channel on
/// normalized sRGB values (edge-repeat); `amount` clamps to `[0, 10]` (NaN -> 0)
/// and `amount == 0` returns a byte-exact clone.
pub fn sharpen_laplacian(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_laplacian_sharpen_amount(amount);
    let mut out = input.clone();
    if amount <= 0.0 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let sample = |x: i64, y: i64| -> [f32; 3] {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        let [r, g, b, _] = input.pixels()[y * width + x].to_f32();
        [r, g, b]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let centre = sample(x, y);
            let left = sample(x - 1, y);
            let right = sample(x + 1, y);
            let up = sample(x, y - 1);
            let down = sample(x, y + 1);
            let mut result = [0.0f32; 3];
            for channel in 0..3 {
                let laplacian = 4.0 * centre[channel]
                    - left[channel]
                    - right[channel]
                    - up[channel]
                    - down[channel];
                result[channel] = (centre[channel] + amount * laplacian).clamp(0.0, 1.0);
            }
            let index = y as usize * width + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] =
                Rgba8::from_f32([result[0], result[1], result[2], f32::from(alpha) / 255.0])
                    .with_alpha(alpha);
        }
    }
    out
}

/// Directional emboss along `angle` degrees; alpha is copied byte-identically.
///
/// The direction is `(cos(angle), sin(angle))` in screen coordinates (y down),
/// rounded to an integer offset with Rust `f32::round` (half away from zero).
/// Luma is computed on the 0..=255 scale (`255 * Rec.601`); then
/// `v = clamp(128 + (L(p - dir) - L(p + dir)) * strength, 0, 255)` and RGB = v.
/// `angle` clamps to `[0, 360]` (NaN -> 45), `strength` to `[0, 10]` (NaN -> 1);
/// `strength == 0` produces flat grey 128, so this is never an identity.
pub fn directional_emboss(input: &Surface, angle: f32, strength: f32) -> Surface {
    let angle = sanitize_directional_emboss_angle(angle);
    let strength = sanitize_directional_emboss_strength(strength);
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let (sin, cos) = angle.to_radians().sin_cos();
    let offset_x = cos.round() as i64;
    let offset_y = sin.round() as i64;
    let luma_plane: Vec<f32> = input
        .pixels()
        .iter()
        .map(|pixel| luma(*pixel) * 255.0)
        .collect();
    let sample = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        luma_plane[y * width + x]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let minus = sample(x - offset_x, y - offset_y);
            let plus = sample(x + offset_x, y + offset_y);
            let value = (128.0 + (minus - plus) * strength).clamp(0.0, 255.0);
            let grey = value.round().clamp(0.0, 255.0) as u8;
            let index = y as usize * width + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = Rgba8::new(grey, grey, grey, alpha);
        }
    }
    out
}

/// Clamp a [`EffectSpec::RadialBlur`] angle into `[0, 360]` degrees; NaN -> `15`.
pub fn sanitize_radial_blur_angle(angle_degrees: f32) -> f32 {
    clamp_range_or(
        angle_degrees,
        0.0,
        RADIAL_BLUR_ANGLE_MAX,
        RADIAL_BLUR_DEFAULT_ANGLE,
    )
}

/// Clamp a [`EffectSpec::ZoomBlur`] amount into `[0, 1]`; NaN -> `0.1`.
pub fn sanitize_zoom_blur_amount(amount: f32) -> f32 {
    clamp_range_or(amount, 0.0, ZOOM_BLUR_AMOUNT_MAX, ZOOM_BLUR_DEFAULT_AMOUNT)
}

/// Nearest-neighbour sample: the coordinate is biased by
/// [`NEAREST_SAMPLE_BIAS`] (deterministic `.5` tie-break towards `+infinity`),
/// rounded, clamped to the surface bounds and fetched (the alpha channel is
/// sampled too).
fn sample_nearest_clamped(surface: &Surface, x: f32, y: f32) -> Rgba8 {
    let width = surface.width() as i64;
    let height = surface.height() as i64;
    let index_x = ((x + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, width - 1) as usize;
    let index_y = ((y + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, height - 1) as usize;
    surface.pixels()[index_y * width as usize + index_x]
}

/// Average the RGBA of 16 samples given as float coordinates (nearest
/// neighbour, clamped). Alpha is averaged as well (compose exception).
fn average_samples(surface: &Surface, mut coordinates: impl Iterator<Item = (f32, f32)>) -> Rgba8 {
    let mut sum = [0.0f32; 4];
    let mut count = 0.0f32;
    for (x, y) in coordinates.by_ref().take(BLUR_SAMPLE_COUNT as usize) {
        let [r, g, b, a] = sample_nearest_clamped(surface, x, y).to_f32();
        sum[0] += r;
        sum[1] += g;
        sum[2] += b;
        sum[3] += a;
        count += 1.0;
    }
    Rgba8::from_f32([
        sum[0] / count,
        sum[1] / count,
        sum[2] / count,
        sum[3] / count,
    ])
}

/// Radial blur: 16 rotated samples around the centre; alpha is averaged too.
///
/// For a pixel with radius vector `v = pixel - centre` the samples are
/// `centre + rotate(v, t * angle)` for `t = k/(16-1)`, `k = 0..16`, using the
/// nearest-neighbour/clamped sample. `angle_degrees` clamps to `[0, 360]`
/// (NaN -> 15); `angle_degrees == 0` returns a byte-exact clone.
pub fn radial_blur(input: &Surface, angle_degrees: f32) -> Surface {
    let angle_degrees = sanitize_radial_blur_angle(angle_degrees);
    let mut out = input.clone();
    if input.is_empty() || angle_degrees <= 0.0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let last = (BLUR_SAMPLE_COUNT - 1) as f32;
    let angle = angle_degrees.to_radians();
    let rotations: Vec<(f32, f32)> = (0..BLUR_SAMPLE_COUNT as usize)
        .map(|step| (step as f32 / last * angle).sin_cos())
        .collect();
    let destination = out.pixels_mut();
    for y in 0..height {
        for x in 0..width {
            let vector_x = x as f32 - centre_x;
            let vector_y = y as f32 - centre_y;
            let position = y as usize * width as usize + x as usize;
            destination[position] = average_samples(
                input,
                rotations.iter().map(|&(sin, cos)| {
                    (
                        centre_x + vector_x * cos - vector_y * sin,
                        centre_y + vector_x * sin + vector_y * cos,
                    )
                }),
            );
        }
    }
    out
}

/// Zoom blur: 16 samples along the ray towards the centre; alpha averaged too.
///
/// Samples are `pixel + v * (1 - t * amount)` with `v = pixel - centre` and
/// `t = k/15`, `k = 0..16`, nearest neighbour and clamped. `amount` clamps to
/// `[0, 1]` (NaN -> 0.1); `amount == 0` returns a byte-exact clone.
pub fn zoom_blur(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_zoom_blur_amount(amount);
    let mut out = input.clone();
    if input.is_empty() || amount <= 0.0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let last = (BLUR_SAMPLE_COUNT - 1) as f32;
    let factors: Vec<f32> = (0..BLUR_SAMPLE_COUNT as usize)
        .map(|step| 1.0 - (step as f32 / last) * amount)
        .collect();
    let destination = out.pixels_mut();
    for y in 0..height {
        for x in 0..width {
            let vector_x = x as f32 - centre_x;
            let vector_y = y as f32 - centre_y;
            let position = y as usize * width as usize + x as usize;
            destination[position] = average_samples(
                input,
                factors
                    .iter()
                    .map(|&factor| (centre_x + vector_x * factor, centre_y + vector_y * factor)),
            );
        }
    }
    out
}

/// Clamp a [`EffectSpec::Bulge`] amount into `[-1, 1]`; NaN -> `0`.
pub fn sanitize_bulge_amount(amount: f32) -> f32 {
    clamp_range_or(amount, -BULGE_AMOUNT_MAX, BULGE_AMOUNT_MAX, 0.0)
}

/// Clamp a [`EffectSpec::Twist`] angle into `[-360, 360]` degrees; NaN -> `30`.
pub fn sanitize_twist_angle(angle_degrees: f32) -> f32 {
    clamp_range_or(
        angle_degrees,
        -TWIST_ANGLE_MAX,
        TWIST_ANGLE_MAX,
        TWIST_DEFAULT_ANGLE,
    )
}

/// Distortion centre and centre-to-corner distance of a surface (in pixel
/// coordinates; the corner is exactly `r = 1`).
fn distortion_geometry(surface: &Surface) -> (f32, f32, f32) {
    let centre_x = (surface.width() as f32 - 1.0) / 2.0;
    let centre_y = (surface.height() as f32 - 1.0) / 2.0;
    (
        centre_x,
        centre_y,
        (centre_x * centre_x + centre_y * centre_y).sqrt(),
    )
}

/// Bulge/pinch distortion; the sampled RGBA (including alpha) is written.
///
/// Centre `((w-1)/2, (h-1)/2)`, `r = dist / half_diag` (corner radius 1) and
/// `r_src = r^(1/(1+amount))`; the inverse mapping samples
/// `centre + v * (r_src/r)` with the nearest neighbour
/// ([`NEAREST_SAMPLE_BIAS`], clamped). `amount` clamps to `[-1, 1]` (NaN -> 0);
/// `amount == 0` returns a byte-exact clone. `amount == -1` maps everything
/// inside the corner circle to the centre (`r_src = 0`).
pub fn bulge(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_bulge_amount(amount);
    let mut out = input.clone();
    if input.is_empty() || amount == 0.0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let (centre_x, centre_y, half_diag) = distortion_geometry(input);
    if half_diag <= 0.0 {
        return out;
    }
    for y in 0..height {
        for x in 0..width {
            let vector_x = x as f32 - centre_x;
            let vector_y = y as f32 - centre_y;
            let distance = (vector_x * vector_x + vector_y * vector_y).sqrt();
            let radius = distance / half_diag;
            let factor = if distance <= 0.0 {
                1.0
            } else {
                // Compare in distance space: `distance / half_diag` can round to
                // exactly 1.0 for a pixel just inside the corner circle, while
                // the mathematically equivalent `distance < half_diag` keeps the
                // corner/interior split identical to the GPU (which compares the
                // distances too).
                let source_radius = if amount <= -1.0 {
                    if distance < half_diag { 0.0 } else { 1.0 }
                } else {
                    radius.powf(1.0 / (1.0 + amount))
                };
                source_radius / radius
            };
            let sample_x = centre_x + vector_x * factor;
            let sample_y = centre_y + vector_y * factor;
            let position = y as usize * width as usize + x as usize;
            out.pixels_mut()[position] = sample_nearest_clamped(input, sample_x, sample_y);
        }
    }
    out
}

/// Twist distortion around the centre; the sampled RGBA (including alpha) is
/// written.
///
/// Each pixel is rotated by `angle * (1 - r)` around the centre at the same
/// radius (`r = dist / half_diag`); the nearest neighbour with
/// [`NEAREST_SAMPLE_BIAS`] and clamping is sampled. `angle` clamps to
/// `[-360, 360]` degrees (NaN -> 30); `angle == 0` returns a byte-exact clone.
pub fn twist(input: &Surface, angle_degrees: f32) -> Surface {
    let angle_degrees = sanitize_twist_angle(angle_degrees);
    let mut out = input.clone();
    if input.is_empty() || angle_degrees == 0.0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let (centre_x, centre_y, half_diag) = distortion_geometry(input);
    if half_diag <= 0.0 {
        return out;
    }
    let angle = angle_degrees.to_radians();
    for y in 0..height {
        for x in 0..width {
            let vector_x = x as f32 - centre_x;
            let vector_y = y as f32 - centre_y;
            let distance = (vector_x * vector_x + vector_y * vector_y).sqrt();
            let radius = (distance / half_diag).clamp(0.0, 1.0);
            let delta = angle * (1.0 - radius);
            let (sin, cos) = delta.sin_cos();
            let sample_x = centre_x + vector_x * cos - vector_y * sin;
            let sample_y = centre_y + vector_x * sin + vector_y * cos;
            let position = y as usize * width as usize + x as usize;
            out.pixels_mut()[position] = sample_nearest_clamped(input, sample_x, sample_y);
        }
    }
    out
}

/// Clamp a [`EffectSpec::BlackAndWhite`] weight into `[0, 2]`; NaN -> `default`.
pub fn sanitize_black_and_white_weight(weight: f32, default: f32) -> f32 {
    clamp_range_or(weight, 0.0, BLACK_AND_WHITE_WEIGHT_MAX, default)
}

/// Clamp a [`EffectSpec::MedianBlur`] radius into `[1, 5]` (0 -> 1).
pub fn sanitize_median_blur_radius(radius: u32) -> u32 {
    radius.clamp(MEDIAN_BLUR_MIN_RADIUS, MEDIAN_BLUR_MAX_RADIUS)
}

/// Weighted black & white conversion; alpha is copied byte-identically.
///
/// Weights are clamped to `[0, 2]` (NaN -> `0.299`/`0.587`/`0.114`);
/// `sum = red + green + blue` and `v = (R*red + G*green + B*blue) / sum`,
/// clamped to `[0, 1]` and written to R, G and B. A `sum <= f32::EPSILON`
/// (e.g. all weights zero) falls back to the standard Rec.601 weights.
pub fn black_and_white(input: &Surface, red: f32, green: f32, blue: f32) -> Surface {
    let red = sanitize_black_and_white_weight(red, BLACK_AND_WHITE_DEFAULT_RED);
    let green = sanitize_black_and_white_weight(green, BLACK_AND_WHITE_DEFAULT_GREEN);
    let blue = sanitize_black_and_white_weight(blue, BLACK_AND_WHITE_DEFAULT_BLUE);
    let mut sum = red + green + blue;
    let (red, green, blue) = if sum <= f32::EPSILON {
        // Degenerate weights: fall back to Rec.601.
        (
            BLACK_AND_WHITE_DEFAULT_RED,
            BLACK_AND_WHITE_DEFAULT_GREEN,
            BLACK_AND_WHITE_DEFAULT_BLUE,
        )
    } else {
        (red, green, blue)
    };
    sum = red + green + blue;
    let mut out = input.clone();
    for (index, pixel) in input.pixels().iter().enumerate() {
        let [r, g, b, _] = pixel.to_f32();
        let value = ((r * red + g * green + b * blue) / sum).clamp(0.0, 1.0);
        out.pixels_mut()[index] =
            Rgba8::from_f32([value, value, value, f32::from(pixel.a) / 255.0]).with_alpha(pixel.a);
    }
    out
}

/// Per-channel median filter with a `(2*radius+1)^2` square window and
/// edge-repeat sampling; alpha is copied byte-identically.
///
/// `radius` clamps to `[1, 5]` (0 -> 1); the odd window size makes the median
/// the middle element of the sorted per-channel `u8` values.
pub fn median_blur(input: &Surface, radius: u32) -> Surface {
    let radius = sanitize_median_blur_radius(radius);
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let width = input.width() as i64;
    let height = input.height() as i64;
    let reach = i64::from(radius);
    let pixels = input.pixels();
    let destination = out.pixels_mut();
    for y in 0..height {
        let mut red = [0u32; 256];
        let mut green = [0u32; 256];
        let mut blue = [0u32; 256];
        for dy in -reach..=reach {
            let sample_y = (y + dy).clamp(0, height - 1) as usize;
            for dx in -reach..=reach {
                let pixel = pixels[sample_y * width as usize + dx.clamp(0, width - 1) as usize];
                red[pixel.r as usize] += 1;
                green[pixel.g as usize] += 1;
                blue[pixel.b as usize] += 1;
            }
        }
        for x in 0..width {
            let middle = ((2 * reach + 1) * (2 * reach + 1) / 2) as u32;
            let median = |histogram: &[u32; 256]| {
                let mut cumulative = 0u32;
                for (value, count) in histogram.iter().enumerate() {
                    cumulative += *count;
                    if cumulative > middle {
                        return value as u8;
                    }
                }
                255
            };
            let index = y as usize * width as usize + x as usize;
            destination[index] =
                Rgba8::new(median(&red), median(&green), median(&blue), pixels[index].a);
            if x + 1 < width {
                for dy in -reach..=reach {
                    let sample_y = (y + dy).clamp(0, height - 1) as usize;
                    let old_pixel = pixels
                        [sample_y * width as usize + (x - reach).clamp(0, width - 1) as usize];
                    let new_pixel = pixels
                        [sample_y * width as usize + (x + 1 + reach).clamp(0, width - 1) as usize];
                    red[old_pixel.r as usize] -= 1;
                    green[old_pixel.g as usize] -= 1;
                    blue[old_pixel.b as usize] -= 1;
                    red[new_pixel.r as usize] += 1;
                    green[new_pixel.g as usize] += 1;
                    blue[new_pixel.b as usize] += 1;
                }
            }
        }
    }
    out
}

/// Clamp a [`EffectSpec::SurfaceBlur`] radius into `[1, 5]` (0 -> 1).
pub fn sanitize_surface_blur_radius(radius: u32) -> u32 {
    radius.clamp(SURFACE_BLUR_MIN_RADIUS, SURFACE_BLUR_MAX_RADIUS)
}

/// Clamp a [`EffectSpec::RedEyeRemoval`] amount into `[0, 1]`; NaN -> `1`.
pub fn sanitize_red_eye_amount(amount: f32) -> f32 {
    clamp_range_or(amount, 0.0, 1.0, RED_EYE_DEFAULT_AMOUNT)
}

/// Luma of one pixel on the 0..=255 scale (f32, not rounded).
#[inline]
fn luma255(pixel: Rgba8) -> f32 {
    luma(pixel) * 255.0
}

/// Luma-threshold surface blur; alpha is copied byte-identically.
///
/// `radius` clamps to `[1, 5]` (0 -> 1). For every pixel the `(2r+1)^2` square
/// window (edge-repeat) is averaged over the neighbours whose luma differs from
/// the centre's `luma255` by at most `threshold` (the centre always counts);
/// only R, G and B are averaged (f32 sum/count, rounded once).
pub fn surface_blur(input: &Surface, radius: u32, threshold: u8) -> Surface {
    let radius = sanitize_surface_blur_radius(radius);
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let width = input.width() as i64;
    let height = input.height() as i64;
    let reach = i64::from(radius);
    let threshold = f32::from(threshold);
    let luma_plane: Vec<f32> = input.pixels().iter().map(|pixel| luma255(*pixel)).collect();
    let luma_at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width - 1) as usize;
        let y = y.clamp(0, height - 1) as usize;
        luma_plane[y * width as usize + x]
    };
    let destination = out.pixels_mut();
    for y in 0..height {
        for x in 0..width {
            let centre_luma = luma_at(x, y);
            let mut sum = [0.0f32; 3];
            let mut count = 0.0f32;
            for dy in -reach..=reach {
                let sample_y = (y + dy).clamp(0, height - 1) as usize;
                for dx in -reach..=reach {
                    let sample_x = (x + dx).clamp(0, width - 1) as usize;
                    if (luma_at(x + dx, y + dy) - centre_luma).abs() > threshold {
                        continue;
                    }
                    let [r, g, b, _] =
                        input.pixels()[sample_y * width as usize + sample_x].to_f32();
                    sum[0] += r;
                    sum[1] += g;
                    sum[2] += b;
                    count += 1.0;
                }
            }
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            destination[index] = if count > 0.0 {
                Rgba8::from_f32([
                    sum[0] / count,
                    sum[1] / count,
                    sum[2] / count,
                    f32::from(alpha) / 255.0,
                ])
                .with_alpha(alpha)
            } else {
                input.pixels()[index]
            };
        }
    }
    out
}

/// Red-eye removal on the red channel; G, B and alpha are untouched.
///
/// `redness = (R - max(G, B)) / 255`; for `redness > 0.15` the reduction factor
/// is `t = clamp((redness - 0.15) / 0.85, 0, 1) * amount` and
/// `R' = R*(1 - t) + ((G + B) / 2) * t`. `amount` clamps to `[0, 1]`
/// (NaN -> 1); `amount == 0` returns a byte-exact clone.
pub fn red_eye_removal(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_red_eye_amount(amount);
    let mut out = input.clone();
    if amount <= 0.0 || input.is_empty() {
        return out;
    }
    for (index, pixel) in input.pixels().iter().enumerate() {
        let red = f32::from(pixel.r);
        let green = f32::from(pixel.g);
        let blue = f32::from(pixel.b);
        let redness = (red - green.max(blue)) / 255.0;
        if redness <= 0.15 {
            continue;
        }
        let t = ((redness - 0.15) / 0.85).clamp(0.0, 1.0) * amount;
        let replacement = (green + blue) / 2.0;
        let new_red = (red * (1.0 - t) + replacement * t)
            .round()
            .clamp(0.0, 255.0) as u8;
        out.pixels_mut()[index] = Rgba8::new(new_red, pixel.g, pixel.b, pixel.a);
    }
    out
}

/// Clamp a [`EffectSpec::FragmentBlur`] fragment count into `[2, 50]`.
pub fn sanitize_fragment_blur_count(fragments: u32) -> u32 {
    fragments.clamp(FRAGMENT_BLUR_MIN_FRAGMENTS, FRAGMENT_BLUR_MAX_FRAGMENTS)
}

/// Clamp a [`EffectSpec::FragmentBlur`] distance into `[0, 100]`; NaN -> `8`.
pub fn sanitize_fragment_blur_distance(distance: f32) -> f32 {
    clamp_range_or(
        distance,
        0.0,
        FRAGMENT_BLUR_MAX_DISTANCE,
        FRAGMENT_BLUR_DEFAULT_DISTANCE,
    )
}

/// Clamp a [`EffectSpec::FragmentBlur`] rotation into `[0, 360]`; NaN -> `0`.
pub fn sanitize_fragment_blur_rotation(rotation_degrees: f32) -> f32 {
    clamp_range_or(rotation_degrees, 0.0, 360.0, FRAGMENT_BLUR_DEFAULT_ROTATION)
}

/// Clamp a [`EffectSpec::Tile`] size into `[2, 200]`; `0` maps to the default
/// `40` (the contract's documented `0 -> 40` rule), other values clamp normally.
pub fn sanitize_tile_size(tile_size: u32) -> u32 {
    if tile_size == 0 {
        TILE_DEFAULT_SIZE
    } else {
        tile_size.clamp(TILE_MIN_SIZE, TILE_MAX_SIZE)
    }
}

/// Clamp a [`EffectSpec::Tile`] intensity into `[-20, 20]`; NaN -> `8`.
pub fn sanitize_tile_intensity(intensity: f32) -> f32 {
    clamp_range_or(
        intensity,
        TILE_MIN_INTENSITY,
        TILE_MAX_INTENSITY,
        TILE_DEFAULT_INTENSITY,
    )
}

/// Clamp a [`EffectSpec::Tile`] rotation into `[-45, 45]`; NaN -> `30`.
pub fn sanitize_tile_rotation(rotation_degrees: f32) -> f32 {
    clamp_range_or(
        rotation_degrees,
        TILE_MIN_ROTATION,
        TILE_MAX_ROTATION,
        TILE_DEFAULT_ROTATION,
    )
}

/// Fragment blur: original plus rotated copies averaged over RGBA.
///
/// Each of the `fragments` copies gets the offset `(cos, sin) * distance` with
/// an angle evenly spread over 360 degrees and rotated by `rotation_degrees`;
/// every sample is a nearest neighbour ([`NEAREST_SAMPLE_BIAS`], clamped) and
/// the average includes the original pixel. `distance == 0` returns a
/// byte-exact clone; alpha is averaged as well.
pub fn fragment_blur(
    input: &Surface,
    fragments: u32,
    distance: f32,
    rotation_degrees: f32,
) -> Surface {
    let fragments = sanitize_fragment_blur_count(fragments);
    let distance = sanitize_fragment_blur_distance(distance);
    let rotation_degrees = sanitize_fragment_blur_rotation(rotation_degrees);
    let mut out = input.clone();
    if input.is_empty() || distance <= 0.0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let rotation = rotation_degrees.to_radians();
    let step = std::f32::consts::TAU / fragments as f32;
    let sample_count = fragments as f32 + 1.0;
    let offsets: Vec<(f32, f32)> = (0..fragments)
        .map(|fragment| {
            let (sin, cos) = (rotation + step * fragment as f32).sin_cos();
            (cos * distance, sin * distance)
        })
        .collect();
    let destination = out.pixels_mut();
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0f32; 4];
            let original = input.pixels()[y as usize * width as usize + x as usize].to_f32();
            for channel in 0..4 {
                sum[channel] += original[channel];
            }
            for &(offset_x, offset_y) in &offsets {
                let sample_x = x as f32 + offset_x;
                let sample_y = y as f32 + offset_y;
                let [r, g, b, a] = sample_nearest_clamped(input, sample_x, sample_y).to_f32();
                sum[0] += r;
                sum[1] += g;
                sum[2] += b;
                sum[3] += a;
            }
            let index = y as usize * width as usize + x as usize;
            destination[index] = Rgba8::from_f32([
                sum[0] / sample_count,
                sum[1] / sample_count,
                sum[2] / sample_count,
                sum[3] / sample_count,
            ]);
        }
    }
    out
}

/// Tile displacement (Pinta semantics); the sampled RGBA (alpha included) is
/// written.
///
/// `scale = pi / tile_size`, `theta = rotation_degrees`,
/// `I = sign(intensity) * intensity^2 / 10`,
/// `dx = I * sin((x cos theta + y sin theta) * scale)`,
/// `dy = I * sin((-x sin theta + y cos theta) * scale)`; the sample `p + (dx, dy)`
/// is a nearest neighbour ([`NEAREST_SAMPLE_BIAS`], clamped). `tile_size` clamps
/// to `[2, 200]` (0 -> 40), `intensity` to `[-20, 20]` (NaN -> 8), `rotation` to
/// `[-45, 45]` (NaN -> 30); `intensity == 0` returns a byte-exact clone.
pub fn tile(input: &Surface, tile_size: u32, intensity: f32, rotation_degrees: f32) -> Surface {
    let tile_size = sanitize_tile_size(tile_size);
    let intensity = sanitize_tile_intensity(intensity);
    let rotation_degrees = sanitize_tile_rotation(rotation_degrees);
    let mut out = input.clone();
    if input.is_empty() || intensity == 0.0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let scale = std::f32::consts::PI / tile_size as f32;
    let rotation = rotation_degrees.to_radians();
    let (sin_theta, cos_theta) = rotation.sin_cos();
    let sign = if intensity < 0.0 { -1.0 } else { 1.0 };
    let strength = intensity * intensity / 10.0 * sign;
    for y in 0..height {
        for x in 0..width {
            let xf = x as f32;
            let yf = y as f32;
            let offset_x = strength * ((xf * cos_theta + yf * sin_theta) * scale).sin();
            let offset_y = strength * ((-xf * sin_theta + yf * cos_theta) * scale).sin();
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = sample_nearest_clamped(input, xf + offset_x, yf + offset_y);
        }
    }
    out
}

/// Colour balance: additive per-channel offsets (0.2 * component); alpha is
/// copied byte-identically.
///
/// Components clamp to `[-1, 1]` (NaN -> 0): `r' = clamp(r + 0.2*cyan_red)`,
/// `g' = clamp(g + 0.2*magenta_green)`, `b' = clamp(b + 0.2*yellow_blue)` on
/// normalized sRGB channels. All zero returns a byte-exact clone.
pub fn color_balance(
    input: &Surface,
    cyan_red: f32,
    magenta_green: f32,
    yellow_blue: f32,
) -> Surface {
    let cyan_red = clamp_unit_signed(cyan_red);
    let magenta_green = clamp_unit_signed(magenta_green);
    let yellow_blue = clamp_unit_signed(yellow_blue);
    let mut out = input.clone();
    if cyan_red == 0.0 && magenta_green == 0.0 && yellow_blue == 0.0 {
        return out;
    }
    for (index, pixel) in input.pixels().iter().enumerate() {
        let [r, g, b, _] = pixel.to_f32();
        out.pixels_mut()[index] = Rgba8::from_f32([
            color_channel(r + 0.2 * cyan_red),
            color_channel(g + 0.2 * magenta_green),
            color_channel(b + 0.2 * yellow_blue),
            f32::from(pixel.a) / 255.0,
        ])
        .with_alpha(pixel.a);
    }
    out
}

/// Highlights/shadows lift/dampen based on the Rec.601 luma; alpha is copied
/// byte-identically.
///
/// `delta = shadows*0.5*(1-luma)^2 - highlights*0.5*luma^2` and
/// `c' = clamp(c + delta)` for R, G and B; `luma` is the Rec.601 luma of the
/// source pixel. Both components clamp to `[-1, 1]` (NaN -> 0); `0/0` returns a
/// byte-exact clone.
pub fn highlights_shadows(input: &Surface, highlights: f32, shadows: f32) -> Surface {
    let highlights = clamp_unit_signed(highlights);
    let shadows = clamp_unit_signed(shadows);
    let mut out = input.clone();
    if highlights == 0.0 && shadows == 0.0 {
        return out;
    }
    for (index, pixel) in input.pixels().iter().enumerate() {
        let luma = luma(*pixel);
        let delta = shadows * 0.5 * (1.0 - luma) * (1.0 - luma) - highlights * 0.5 * luma * luma;
        let [r, g, b, _] = pixel.to_f32();
        out.pixels_mut()[index] = Rgba8::from_f32([
            color_channel(r + delta),
            color_channel(g + delta),
            color_channel(b + delta),
            f32::from(pixel.a) / 255.0,
        ])
        .with_alpha(pixel.a);
    }
    out
}

/// Clamp a fractal zoom into `[0.1, 8]`; NaN -> `1`.
pub fn sanitize_fractal_zoom(zoom: f32) -> f32 {
    clamp_range_or(
        zoom,
        FRACTAL_MIN_ZOOM,
        FRACTAL_MAX_ZOOM,
        FRACTAL_DEFAULT_ZOOM,
    )
}

/// Clamp a [`EffectSpec::JuliaFractal`] angle into `[0, 360]`; NaN -> `45`.
pub fn sanitize_julia_angle(angle_degrees: f32) -> f32 {
    clamp_range_or(angle_degrees, 0.0, 360.0, JULIA_DEFAULT_ANGLE)
}

/// Clamp [`EffectSpec::JuliaFractal`] iterations into `[16, 256]`; `0` -> `64`.
pub fn sanitize_julia_iterations(iterations: u32) -> u32 {
    if iterations == 0 {
        JULIA_DEFAULT_ITERATIONS
    } else {
        iterations.clamp(JULIA_MIN_ITERATIONS, JULIA_MAX_ITERATIONS)
    }
}

/// Clamp [`EffectSpec::Mandelbrot`] centre x into `[-2.5, 2.5]`;
/// NaN -> `-0.5`.
pub fn sanitize_mandelbrot_center_x(center_x: f32) -> f32 {
    clamp_range_or(
        center_x,
        MANDELBROT_MIN_CENTER,
        MANDELBROT_MAX_CENTER,
        MANDELBROT_DEFAULT_CENTER_X,
    )
}

/// Clamp [`EffectSpec::Mandelbrot`] centre y into `[-2.5, 2.5]`; NaN -> `0`.
pub fn sanitize_mandelbrot_center_y(center_y: f32) -> f32 {
    clamp_range_or(
        center_y,
        MANDELBROT_MIN_CENTER,
        MANDELBROT_MAX_CENTER,
        MANDELBROT_DEFAULT_CENTER_Y,
    )
}

/// One complex `z = z^2 + c` step, rounded exactly like the GPU shader.
///
/// The GPU backend (ACO/RADV) contracts `zr^2 - zi^2 + cr` into
/// `fma(-zi, zi, zr^2 + cr)`: `zr^2` is rounded separately, `zr^2 + cr` is
/// rounded, and `-zi^2` is fused into that sum. The CPU reference mirrors this
/// pattern **explicitly** so the chaotic Julia/Mandelbrot boundary pixels get
/// bit-identical escape counters (any other rounding order differs by up to one
/// ulp and can move a boundary pixel by a whole escape step).
///
/// ```text
/// nr = (-zi).mul_add(zi, zr.mul_add(zr, cr))   // nested FMA (GPU contraction)
/// ni = 2.0 * zr * zi + ci                     // plain, NOT contracted
/// ```
///
/// The real part is two nested fused multiply-adds (`fma(zr, zr, cr)`, then
/// `fma(-zi, zi, ...)`); the imaginary part stays **plain** because ACO does not
/// fuse it. Both details were verified by reading back the GPU escape plane
/// (15 real x 3 imaginary x 2 escape-check patterns over 4 Julia + 3 Mandelbrot
/// cases, 3304 pixels: only this combination had zero mismatches). Any different
/// rounding order moves boundary pixels by a whole escape step.
#[inline]
fn complex_square_add((zr, zi): (f32, f32), (cr, ci): (f32, f32)) -> (f32, f32) {
    let real = (-zi).mul_add(zi, zr.mul_add(zr, cr));
    let imaginary = 2.0 * zr * zi + ci;
    (real, imaginary)
}

/// Escape iteration of the Julia/Mandelbrot iteration (1-based, `iterations`
/// when the point never escapes `|z| > 2`).
#[inline]
fn escape_iteration(start: (f32, f32), constant: (f32, f32), iterations: u32) -> u32 {
    let mut z = start;
    for step in 0..iterations {
        z = complex_square_add(z, constant);
        // Explicit FMA for the squared magnitude as well (same rounding on the
        // GPU, no contraction into `|z|^2`).
        if z.0.mul_add(z.0, z.1 * z.1) > 4.0 {
            return step + 1;
        }
    }
    iterations
}

/// Grey value of an escape iteration (`escape / iterations * 255`).
#[inline]
fn fractal_grey(escape: u32, iterations: u32) -> u8 {
    let value = escape as f32 / iterations as f32;
    Rgba8::from_f32([value, value, value, 1.0]).r
}

/// Write the fractal grey levels (alpha copied from the input pixel).
fn render_fractal(
    input: &Surface,
    iterations: u32,
    mut sample: impl FnMut(u32, u32) -> u32,
) -> Surface {
    let width = input.width();
    let height = input.height();
    let mut out = input.clone();
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * width as usize + x as usize;
            let escape = sample(x, y);
            let grey = fractal_grey(escape, iterations);
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = Rgba8::new(grey, grey, grey, alpha);
        }
    }
    out
}

/// Julia set render; alpha is copied byte-identically.
///
/// Centre `((w-1)/2, (h-1)/2)`, scale `min(w, h)/2`; `z0 = (p - centre) / scale
/// / zoom`, `c = 0.7885 * (cos(angle), sin(angle))`; iterates `z = z^2 + c` and
/// uses `escape / iterations * 255` as grey level. `zoom` clamps to `[0.1, 8]`
/// (NaN -> 1), `angle` to `[0, 360]` degrees (NaN -> 45), `iterations` to
/// `[16, 256]` (0 -> 64).
pub fn julia_fractal(input: &Surface, zoom: f32, angle_degrees: f32, iterations: u32) -> Surface {
    let zoom = sanitize_fractal_zoom(zoom);
    let angle = sanitize_julia_angle(angle_degrees);
    let iterations = sanitize_julia_iterations(iterations);
    if input.is_empty() {
        return input.clone();
    }
    let width = input.width();
    let height = input.height();
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let scale = width.min(height) as f32 / 2.0;
    let (sin, cos) = angle.to_radians().sin_cos();
    let constant = (0.7885 * cos, 0.7885 * sin);
    let x_axis: Vec<f32> = (0..width)
        .map(|x| (x as f32 - centre_x) / scale / zoom)
        .collect();
    let y_axis: Vec<f32> = (0..height)
        .map(|y| (y as f32 - centre_y) / scale / zoom)
        .collect();
    render_fractal(input, iterations, |x, y| {
        let start = (x_axis[x as usize], y_axis[y as usize]);
        escape_iteration(start, constant, iterations)
    })
}

/// Mandelbrot set render; alpha is copied byte-identically.
///
/// `c = (center_x, center_y) + ((x-cx)/scale, (y-cy)/scale) / zoom` with the same
/// centre/scale as the Julia set; `z = 0`, fixed 128 iterations and the same
/// escape/colour rule. `zoom` clamps to `[0.1, 8]` (NaN -> 1), centres to
/// `[-2.5, 2.5]` (NaN -> -0.5 / 0).
pub fn mandelbrot(input: &Surface, zoom: f32, center_x: f32, center_y: f32) -> Surface {
    let zoom = sanitize_fractal_zoom(zoom);
    let center_x = sanitize_mandelbrot_center_x(center_x);
    let center_y = sanitize_mandelbrot_center_y(center_y);
    if input.is_empty() {
        return input.clone();
    }
    let width = input.width();
    let height = input.height();
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let scale = width.min(height) as f32 / 2.0;
    let x_axis: Vec<f32> = (0..width)
        .map(|x| (x as f32 - centre_x) / scale / zoom)
        .collect();
    let y_axis: Vec<f32> = (0..height)
        .map(|y| (y as f32 - centre_y) / scale / zoom)
        .collect();
    render_fractal(input, MANDELBROT_ITERATIONS, |x, y| {
        let constant = (center_x + x_axis[x as usize], center_y + y_axis[y as usize]);
        escape_iteration((0.0, 0.0), constant, MANDELBROT_ITERATIONS)
    })
}

/// Clamp a [`EffectSpec::Lens`] amount into `[-1, 1]`; NaN -> `0`.
pub fn sanitize_lens_amount(amount: f32) -> f32 {
    clamp_range_or(amount, -LENS_AMOUNT_MAX, LENS_AMOUNT_MAX, 0.0)
}

/// Clamp a [`EffectSpec::Dents`] noise scale into `[4, 256]`; NaN -> `32`.
pub fn sanitize_dents_scale(scale: f32) -> f32 {
    clamp_range_or(scale, DENTS_MIN_SCALE, DENTS_MAX_SCALE, DENTS_DEFAULT_SCALE)
}

/// Clamp a [`EffectSpec::Dents`] depth into `[0, 32]`; NaN -> `4`.
pub fn sanitize_dents_depth(depth: f32) -> f32 {
    clamp_range_or(depth, 0.0, DENTS_MAX_DEPTH, DENTS_DEFAULT_DEPTH)
}

/// Lens distortion; the sampled RGBA (alpha included) is written.
///
/// Centre `((w-1)/2, (h-1)/2)`, `half_diag` the centre-to-corner distance,
/// `r = dist / half_diag`, `r_src = r / (1 + amount*(1-r))` and the sample
/// `centre + v * (r_src / r)` uses the nearest neighbour
/// ([`NEAREST_SAMPLE_BIAS`], clamped). The mapping is stable at `r = 0` (centre
/// stays put) and `r = 1` (corners stay put). `amount == 0` returns a byte-exact
/// clone; NaN -> 0.
pub fn lens(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_lens_amount(amount);
    let mut out = input.clone();
    if input.is_empty() || amount == 0.0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    if width <= 1 && height <= 1 {
        return out;
    }
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let half_diag = (centre_x * centre_x + centre_y * centre_y).sqrt();
    if half_diag <= 0.0 {
        return out;
    }
    for y in 0..height {
        for x in 0..width {
            let vx = x as f32 - centre_x;
            let vy = y as f32 - centre_y;
            let radius = (vx * vx + vy * vy).sqrt() / half_diag;
            let factor = if radius <= 0.0 {
                1.0
            } else {
                let source_radius = radius / (1.0 + amount * (1.0 - radius));
                source_radius / radius
            };
            let sample_x = centre_x + vx * factor;
            let sample_y = centre_y + vy * factor;
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = sample_nearest_clamped(input, sample_x, sample_y);
        }
    }
    out
}

/// Dents distortion: Clouds-noise displacement of up to `depth` pixels.
///
/// `noise_x = clouds_value(x, y, scale, DENTS_SEED_X)` and
/// `noise_y = clouds_value(x, y, scale, DENTS_SEED_Y)`; the sample
/// `p + (depth*(noise_x - 0.5), depth*(noise_y - 0.5))` uses the nearest
/// neighbour ([`NEAREST_SAMPLE_BIAS`], clamped) and its RGBA (alpha included).
/// `scale` clamps to `[4, 256]` (NaN -> 32), `depth` to `[0, 32]` (NaN -> 4);
/// `depth == 0` returns a byte-exact clone.
pub fn dents(input: &Surface, scale: f32, depth: f32) -> Surface {
    let scale = sanitize_dents_scale(scale);
    let depth = sanitize_dents_depth(depth);
    let mut out = input.clone();
    if input.is_empty() || depth == 0.0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let destination = out.pixels_mut();
    for y in 0..height {
        for x in 0..width {
            let noise_x = clouds_value(x, y, scale, DENTS_SEED_X);
            let noise_y = clouds_value(x, y, scale, DENTS_SEED_Y);
            let offset_x = depth * (noise_x - 0.5);
            let offset_y = depth * (noise_y - 0.5);
            let index = y as usize * width as usize + x as usize;
            destination[index] =
                sample_nearest_clamped(input, x as f32 + offset_x, y as f32 + offset_y);
        }
    }
    out
}

/// Clamp a [`EffectSpec::Bevel`] angle into `[0, 360]`; NaN -> `45`.
pub fn sanitize_bevel_angle(angle_degrees: f32) -> f32 {
    clamp_range_or(angle_degrees, 0.0, BEVEL_ANGLE_MAX, BEVEL_DEFAULT_ANGLE)
}

/// Clamp a [`EffectSpec::Bevel`] strength into `[0, 2]`; NaN -> `0.5`.
pub fn sanitize_bevel_strength(strength: f32) -> f32 {
    clamp_range_or(strength, 0.0, BEVEL_STRENGTH_MAX, BEVEL_DEFAULT_STRENGTH)
}

/// Bevel the alpha silhouette; the RGB channels get a directional light delta
/// and alpha is copied byte-identically.
///
/// The alpha-Sobel gradient is the normalized kernel gradient
/// (`/4`, so a full alpha step has magnitude 1), sampled with edge-repeat.
/// With `L = (cos angle, sin angle)` and `lit = -(gx*Lx + gy*Ly) / 4` the
/// per-pixel byte delta is `strength * lit * 255`; `RGB' = clamp(RGB + delta)`.
/// `angle` clamps to `[0, 360]` (NaN -> 45), `strength` to `[0, 2]`
/// (NaN -> 0.5); `strength == 0` returns a byte-exact clone.
pub fn bevel(input: &Surface, angle_degrees: f32, strength: f32) -> Surface {
    let angle = sanitize_bevel_angle(angle_degrees);
    let strength = sanitize_bevel_strength(strength);
    let mut out = input.clone();
    if input.is_empty() || strength == 0.0 {
        return out;
    }
    let width = i64::from(input.width());
    let height = i64::from(input.height());
    let (sin, cos) = angle.to_radians().sin_cos();
    let alpha_at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width - 1) as usize;
        let y = y.clamp(0, height - 1) as usize;
        f32::from(input.pixels()[y * width as usize + x].a) / 255.0
    };
    for y in 0..height {
        for x in 0..width {
            let gx = -alpha_at(x - 1, y - 1) + alpha_at(x + 1, y - 1) - 2.0 * alpha_at(x - 1, y)
                + 2.0 * alpha_at(x + 1, y)
                - alpha_at(x - 1, y + 1)
                + alpha_at(x + 1, y + 1);
            let gy = -alpha_at(x - 1, y - 1) - 2.0 * alpha_at(x, y - 1) - alpha_at(x + 1, y - 1)
                + alpha_at(x - 1, y + 1)
                + 2.0 * alpha_at(x, y + 1)
                + alpha_at(x + 1, y + 1);
            let lit = -(gx * cos + gy * sin) / 4.0;
            let delta = strength * lit * 255.0;
            let index = y as usize * width as usize + x as usize;
            let [r, g, b, _] = input.pixels()[index].to_f32();
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] = Rgba8::from_f32([
                r + delta / 255.0,
                g + delta / 255.0,
                b + delta / 255.0,
                f32::from(alpha) / 255.0,
            ])
            .with_alpha(alpha);
        }
    }
    out
}

/// Clamp a [`EffectSpec::PolarInversion`] amount into `[-4, 4]`; NaN -> `0`.
pub fn sanitize_polar_inversion_amount(amount: f32) -> f32 {
    clamp_range_or(
        amount,
        -POLAR_INVERSION_AMOUNT_MAX,
        POLAR_INVERSION_AMOUNT_MAX,
        0.0,
    )
}

/// Clamp a [`EffectSpec::Soften`] amount into `[0, 1]`; NaN -> `0`.
pub fn sanitize_soften_amount(amount: f32) -> f32 {
    clamp_range_or(amount, 0.0, SOFTEN_AMOUNT_MAX, 0.0)
}

/// Polar inversion around the image centre; the sampled RGBA (alpha included)
/// is written.
///
/// Centre `((w-1)/2, (h-1)/2)`, `radius2 = half_diag^2`, `d = p - centre` and
/// `factor = lerp(1, radius2 / max(|d|^2, POLAR_INVERSION_EPSILON), amount)`;
/// the sample `centre + d*factor` uses the nearest neighbour
/// ([`NEAREST_SAMPLE_BIAS`], clamped). The centre and the corners are fixed
/// points of the mapping. `amount == 0` returns a byte-exact clone; NaN -> 0.
pub fn polar_inversion(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_polar_inversion_amount(amount);
    let mut out = input.clone();
    if input.is_empty() || amount == 0.0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    if width <= 1 && height <= 1 {
        return out;
    }
    let centre_x = (width as f32 - 1.0) / 2.0;
    let centre_y = (height as f32 - 1.0) / 2.0;
    let radius2 = centre_x * centre_x + centre_y * centre_y;
    if radius2 <= 0.0 {
        return out;
    }
    for y in 0..height {
        for x in 0..width {
            let dx = x as f32 - centre_x;
            let dy = y as f32 - centre_y;
            let distance_sq = dx * dx + dy * dy;
            let inverted = radius2 / distance_sq.max(POLAR_INVERSION_EPSILON);
            let factor = 1.0 + (inverted - 1.0) * amount;
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] =
                sample_nearest_clamped(input, centre_x + dx * factor, centre_y + dy * factor);
        }
    }
    out
}

/// Gaussian soften: blur with radius `amount * 8`; alpha is byte-identical.
///
/// Uses the existing separable Gaussian kernel and edge-repeat rule of
/// [`gaussian_blur`]. `amount` clamps to `[0, 1]` (NaN -> 0); `amount == 0`
/// returns a byte-exact clone. The kernel radius is rounded, so very small
/// amounts (`< 1/16`) are no-ops as well.
pub fn soften(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_soften_amount(amount);
    if input.is_empty() || amount == 0.0 {
        return input.clone();
    }
    let radius = amount * SOFTEN_MAX_RADIUS;
    gaussian_blur(input, radius)
}

/// Clamp a [`EffectSpec::ReduceNoise`] radius into `[1, 5]` (0 -> 1).
pub fn sanitize_reduce_noise_radius(radius: u32) -> u32 {
    radius.clamp(REDUCE_NOISE_MIN_RADIUS, REDUCE_NOISE_MAX_RADIUS)
}

/// Clamp a [`EffectSpec::ReduceNoise`] strength into `[0, 1]`; NaN -> `0.5`.
pub fn sanitize_reduce_noise_strength(strength: f32) -> f32 {
    clamp_range_or(
        strength,
        0.0,
        REDUCE_NOISE_STRENGTH_MAX,
        REDUCE_NOISE_DEFAULT_STRENGTH,
    )
}

/// Edge-preserving noise reduction; alpha is copied byte-identically.
///
/// For every pixel the `(2r+1)^2` square window (edge-repeat) is averaged with
/// luma-similarity weights: the centre weighs `1`, a neighbour `q` weighs
/// `w = clamp(1 - strength*|luma255(q) - luma255(centre)|/255, 0, 1)`. `radius`
/// clamps to `[1, 5]` (0 -> 1), `strength` to `[0, 1]` (NaN -> 0.5);
/// `strength <= 0` returns a byte-exact clone.
pub fn reduce_noise(input: &Surface, radius: u32, strength: f32) -> Surface {
    let radius = sanitize_reduce_noise_radius(radius);
    let strength = sanitize_reduce_noise_strength(strength);
    let mut out = input.clone();
    if input.is_empty() || strength <= 0.0 {
        return out;
    }
    let width = i64::from(input.width());
    let height = i64::from(input.height());
    let reach = i64::from(radius);
    let luma_plane: Vec<f32> = input.pixels().iter().map(|pixel| luma255(*pixel)).collect();
    let luma_at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width - 1) as usize;
        let y = y.clamp(0, height - 1) as usize;
        luma_plane[y * width as usize + x]
    };
    let destination = out.pixels_mut();
    for y in 0..height {
        for x in 0..width {
            let centre_luma = luma_at(x, y);
            let mut sum = [0.0f32; 3];
            let mut weight_sum = 0.0f32;
            for dy in -reach..=reach {
                let sample_y = (y + dy).clamp(0, height - 1) as usize;
                for dx in -reach..=reach {
                    let sample_x = (x + dx).clamp(0, width - 1) as usize;
                    let difference = (luma_at(x + dx, y + dy) - centre_luma).abs() / 255.0;
                    let weight = (1.0 - strength * difference).clamp(0.0, 1.0);
                    if weight <= 0.0 {
                        continue;
                    }
                    let [r, g, b, _] =
                        input.pixels()[sample_y * width as usize + sample_x].to_f32();
                    sum[0] += r * weight;
                    sum[1] += g * weight;
                    sum[2] += b * weight;
                    weight_sum += weight;
                }
            }
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            destination[index] = if weight_sum > 0.0 {
                Rgba8::from_f32([
                    sum[0] / weight_sum,
                    sum[1] / weight_sum,
                    sum[2] / weight_sum,
                    f32::from(alpha) / 255.0,
                ])
                .with_alpha(alpha)
            } else {
                input.pixels()[index]
            };
        }
    }
    out
}

/// Clamp a [`EffectSpec::DropShadow`] offset into `[-4096, 4096]`.
pub fn sanitize_drop_shadow_offset(offset: i32) -> i32 {
    offset.clamp(-DROP_SHADOW_MAX_OFFSET, DROP_SHADOW_MAX_OFFSET)
}

/// Clamp a [`EffectSpec::DropShadow`] opacity into `[0, 1]`; NaN -> `1`.
pub fn sanitize_drop_shadow_opacity(opacity: f32) -> f32 {
    clamp_range_or(opacity, 0.0, 1.0, 1.0)
}

/// Drop shadow behind the image.
///
/// The source alpha mask is Gaussian-blurred with the existing kernel
/// (`gaussian_blur` on a surface whose RGB channels are the alpha values),
/// shifted by `(offset_x, offset_y)` and tinted with `color.rgb`; its alpha is
/// `clamp(blurred_alpha * opacity * color.a/255, 0, 1)`. The source is then
/// composed Normal over the shadow (`out = source over shadow`), so opaque
/// source pixels stay untouched and the shadow only shows through transparent
/// or semi-transparent source pixels. Offsets clamp to `[-4096, 4096]`, radius
/// to `[0, 64]` (NaN -> 0), opacity to `[0, 1]` (NaN -> 1). The identity
/// (`radius < 0.5 && opacity <= 0`) returns a byte-exact clone.
pub fn drop_shadow(
    input: &Surface,
    offset_x: i32,
    offset_y: i32,
    radius: f32,
    opacity: f32,
    color: Rgba8,
) -> Surface {
    let offset_x = i64::from(sanitize_drop_shadow_offset(offset_x));
    let offset_y = i64::from(sanitize_drop_shadow_offset(offset_y));
    let radius = sanitize_gaussian_radius(radius);
    let opacity = sanitize_drop_shadow_opacity(opacity);
    let mut out = input.clone();
    if input.is_empty() || (radius < 0.5 && opacity <= 0.0) {
        return out;
    }
    let width = input.width() as i64;
    let height = input.height() as i64;
    // Blur the alpha mask: RGB = alpha, so the existing blur filters it.
    let mut mask = input.clone();
    for pixel in mask.pixels_mut() {
        let alpha = pixel.a;
        *pixel = Rgba8::new(alpha, alpha, alpha, 255);
    }
    let blurred = gaussian_blur(&mask, radius);
    let color_alpha = f32::from(color.a) / 255.0;
    let shadow_rgb = [
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
    ];
    for y in 0..height {
        for x in 0..width {
            let source_x = x - offset_x;
            let source_y = y - offset_y;
            let shadow_alpha =
                if source_x < 0 || source_y < 0 || source_x >= width || source_y >= height {
                    0.0
                } else {
                    let index = source_y as usize * width as usize + source_x as usize;
                    let blurred_alpha = f32::from(blurred.pixels()[index].r) / 255.0;
                    (blurred_alpha * opacity * color_alpha).clamp(0.0, 1.0)
                };
            let index = y as usize * width as usize + x as usize;
            let source = input.pixels()[index];
            if shadow_alpha <= 0.0 {
                out.pixels_mut()[index] = source;
                continue;
            }
            let shadow = [shadow_rgb[0], shadow_rgb[1], shadow_rgb[2], shadow_alpha];
            out.pixels_mut()[index] = Rgba8::from_f32(blend_over_f32(
                shadow,
                source.to_f32(),
                BlendMode::Normal,
                1.0,
            ));
        }
    }
    out
}

/// Clamp a [`EffectSpec::Vignette`] amount into `[0, 1]`; NaN -> `0`.
pub fn sanitize_vignette_amount(amount: f32) -> f32 {
    clamp_range_or(amount, 0.0, 1.0, 0.0)
}

/// Clamp a [`EffectSpec::Vignette`] radius into `[0, 1]`; NaN -> `0.5`.
pub fn sanitize_vignette_radius(radius: f32) -> f32 {
    clamp_range_or(radius, 0.0, 1.0, VIGNETTE_DEFAULT_RADIUS)
}

/// Radial vignette factor for one normalized pixel.
///
/// `d = |p - (0.5, 0.5)| / 0.70710678` (1 at the ideal corners),
/// `t = clamp((d - radius) / (1 - radius), 0, 1)` (with `radius == 1` the
/// vignette only reaches the ideal corners), `falloff = t^2 (3 - 2t)` and
/// `factor = 1 - amount * falloff`.
pub fn vignette_factor(x: u32, y: u32, width: u32, height: u32, amount: f32, radius: f32) -> f32 {
    let amount = sanitize_vignette_amount(amount);
    let radius = sanitize_vignette_radius(radius);
    if width == 0 || height == 0 {
        return 1.0;
    }
    let nx = (x as f32 + 0.5) / width as f32 - 0.5;
    let ny = (y as f32 + 0.5) / height as f32 - 0.5;
    let distance = (nx * nx + ny * ny).sqrt() / std::f32::consts::FRAC_1_SQRT_2;
    let t = if radius >= 1.0 {
        if distance >= 1.0 { 1.0 } else { 0.0 }
    } else {
        ((distance - radius) / (1.0 - radius)).clamp(0.0, 1.0)
    };
    let falloff = t * t * (3.0 - 2.0 * t);
    (1.0 - amount * falloff).clamp(0.0, 1.0)
}

/// Radial vignette; alpha is copied byte-identically.
///
/// `amount` in `[0, 1]` (NaN -> 0), `radius` in `[0, 1]` (NaN -> 0.5). The RGB
/// channels are multiplied by [`vignette_factor`] (see there for the exact
/// formula) and clamped; `amount == 0` returns a byte-exact clone.
pub fn vignette(input: &Surface, amount: f32, radius: f32) -> Surface {
    let amount = sanitize_vignette_amount(amount);
    let radius = sanitize_vignette_radius(radius);
    let mut out = input.clone();
    if amount <= 0.0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    for y in 0..height {
        for x in 0..width {
            let factor = vignette_factor(x, y, width, height, amount, radius);
            let index = y as usize * width as usize + x as usize;
            let pixel = input.pixels()[index];
            let [r, g, b, _] = pixel.to_f32();
            out.pixels_mut()[index] = Rgba8::from_f32([
                color_channel(r * factor),
                color_channel(g * factor),
                color_channel(b * factor),
                f32::from(pixel.a) / 255.0,
            ])
            .with_alpha(pixel.a);
        }
    }
    out
}

/// Per-RGB-channel minimum/maximum over all pixels, normalized to `0..=1` and
/// in `(min, max)` order for R, G and B (alpha is ignored).
///
/// An empty surface has no pixel range; it reports the neutral full range
/// `[(0, 1); 3]` so that [`auto_level`] leaves nothing to stretch.
pub fn auto_level_channel_stats(input: &Surface) -> [(f32, f32); 3] {
    if input.is_empty() {
        return [(0.0, 1.0); 3];
    }
    let mut minima = [255u8; 3];
    let mut maxima = [0u8; 3];
    for pixel in input.pixels() {
        for (channel, value) in [pixel.r, pixel.g, pixel.b].into_iter().enumerate() {
            minima[channel] = minima[channel].min(value);
            maxima[channel] = maxima[channel].max(value);
        }
    }
    [
        (f32::from(minima[0]) / 255.0, f32::from(maxima[0]) / 255.0),
        (f32::from(minima[1]) / 255.0, f32::from(maxima[1]) / 255.0),
        (f32::from(minima[2]) / 255.0, f32::from(maxima[2]) / 255.0),
    ]
}

/// Stretch every RGB channel to the full `0..=1` range; alpha is copied
/// byte-identically.
///
/// Uses [`auto_level_channel_stats`]; a channel whose 8-bit `max - min` span is
/// below [`AUTO_LEVEL_MIN_SPAN`] (`1/255`, i.e. zero steps) is copied unchanged,
/// otherwise `c' = clamp((c - min) / (max - min))`. The comparison happens in
/// 8-bit units so a one-step span (e.g. 100 and 101) is stretched, not skipped.
pub fn auto_level(input: &Surface) -> Surface {
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let stats = auto_level_channel_stats(input);
    // Compare the span in 8-bit units: the normalized f32 difference of two
    // u8/255 values can be one ULP below 1/255, which must still count as a
    // one-step span (`max - min < 1/255` is only true for an empty range).
    let spans = [
        (stats[0].1 * 255.0).round() - (stats[0].0 * 255.0).round(),
        (stats[1].1 * 255.0).round() - (stats[1].0 * 255.0).round(),
        (stats[2].1 * 255.0).round() - (stats[2].0 * 255.0).round(),
    ];
    for (index, pixel) in input.pixels().iter().enumerate() {
        let channels = [pixel.r, pixel.g, pixel.b];
        let mut stretched = [0u8; 3];
        for channel in 0..3 {
            stretched[channel] = if spans[channel] < 1.0 {
                channels[channel]
            } else {
                let span = spans[channel] / 255.0;
                let value = (f32::from(channels[channel]) / 255.0 - stats[channel].0) / span;
                let stretched_channel = color_channel(value);
                (stretched_channel * 255.0).round() as u8
            };
        }
        out.pixels_mut()[index] = Rgba8::new(stretched[0], stretched[1], stretched[2], pixel.a);
    }
    out
}

/// Clamp an [`EffectSpec::Exposure`] amount into `[-5, 5]`; NaN -> `0`.
pub fn sanitize_exposure_amount(amount: f32) -> f32 {
    clamp_range_or(amount, -EXPOSURE_AMOUNT_MAX, EXPOSURE_AMOUNT_MAX, 0.0)
}

/// Clamp an [`EffectSpec::TemperatureTint`] component into `[-1, 1]`; NaN -> `0`.
pub fn sanitize_temperature_tint(value: f32) -> f32 {
    clamp_range_or(value, -TEMPERATURE_TINT_MAX, TEMPERATURE_TINT_MAX, 0.0)
}

/// Clamp a [`EffectSpec::Desaturate`] amount into `[0, 1]`; NaN -> `0`.
pub fn sanitize_desaturate_amount(amount: f32) -> f32 {
    clamp_range_or(amount, 0.0, 1.0, 0.0)
}

/// Clamp one channel value (`NaN` -> `0`) and saturate into `[0, 1]`.
#[inline]
fn color_channel(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Exposure in stops; alpha is copied byte-identically.
///
/// `c' = clamp(c * 2^amount)` with `amount` clamped to `[-5, 5]` (NaN -> 0).
pub fn exposure(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_exposure_amount(amount);
    let factor = 2.0f32.powf(amount);
    let mut out = input.clone();
    for (index, pixel) in input.pixels().iter().enumerate() {
        let [r, g, b, _] = pixel.to_f32();
        out.pixels_mut()[index] = Rgba8::from_f32([
            color_channel(r * factor),
            color_channel(g * factor),
            color_channel(b * factor),
            f32::from(pixel.a) / 255.0,
        ])
        .with_alpha(pixel.a);
    }
    out
}

/// Warm/cool temperature plus green/magenta tint; alpha copied byte-identically.
///
/// `r *= 1 + 0.3*temperature`, `b *= 1 - 0.3*temperature`, `g *= 1 + 0.3*tint`,
/// both components clamped to `[-1, 1]` (NaN -> 0) and each channel saturated
/// into `[0, 1]`.
pub fn temperature_tint(input: &Surface, temperature: f32, tint: f32) -> Surface {
    let temperature = sanitize_temperature_tint(temperature);
    let tint = sanitize_temperature_tint(tint);
    let red_factor = 1.0 + 0.3 * temperature;
    let blue_factor = 1.0 - 0.3 * temperature;
    let green_factor = 1.0 + 0.3 * tint;
    let mut out = input.clone();
    for (index, pixel) in input.pixels().iter().enumerate() {
        let [r, g, b, _] = pixel.to_f32();
        out.pixels_mut()[index] = Rgba8::from_f32([
            color_channel(r * red_factor),
            color_channel(g * green_factor),
            color_channel(b * blue_factor),
            f32::from(pixel.a) / 255.0,
        ])
        .with_alpha(pixel.a);
    }
    out
}

/// Blend RGB towards the Rec.601 luma; alpha is copied byte-identically.
///
/// `c' = lerp(c, luma, amount)` with `amount` clamped to `[0, 1]` (NaN -> 0);
/// `amount == 1` produces a greyscale image, `0` is the identity.
pub fn desaturate(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_desaturate_amount(amount);
    let mut out = input.clone();
    if amount <= 0.0 {
        return out;
    }
    if amount >= 1.0 {
        for (index, pixel) in input.pixels().iter().enumerate() {
            let grey = color_channel(luma(*pixel));
            out.pixels_mut()[index] =
                Rgba8::from_f32([grey, grey, grey, f32::from(pixel.a) / 255.0]).with_alpha(pixel.a);
        }
        return out;
    }
    for (index, pixel) in input.pixels().iter().enumerate() {
        let [r, g, b, _] = pixel.to_f32();
        let grey = luma(*pixel);
        let mix = |channel: f32| color_channel(channel + (grey - channel) * amount);
        out.pixels_mut()[index] =
            Rgba8::from_f32([mix(r), mix(g), mix(b), f32::from(pixel.a) / 255.0])
                .with_alpha(pixel.a);
    }
    out
}

/// Invert the alpha channel, keeping RGB untouched (`alpha' = 255 - alpha`).
pub fn invert_alpha(input: &Surface) -> Surface {
    let mut out = input.clone();
    for (destination, source) in out.pixels_mut().iter_mut().zip(input.pixels()) {
        destination.a = 255 - source.a;
    }
    out
}

/// Linear directional motion blur; alpha is copied byte-identically.
///
/// `d = round(clamp(distance, 0, 64))`, direction `(cos(angle), sin(angle))`
/// with `angle` in degrees. For every pixel the 2d+1 material samples are
/// `source[round(t*cos), round(t*sin)]` for `t in -d..=d` (edge-repeat); the RGB
/// channels are averaged (unweighted) and the centre alpha is kept.
///
/// The rounding is Rust `f32::round` (half away from zero). A GPU port must not
/// emulate it with `floor(x + 0.5)`: e.g. `cos(60°) = 0.49999997` makes
/// `0.49999997 + 0.5` round to `1.0` in f32, which would flip the tap offset by
/// one pixel. Compare the fractional part against `0.5` instead.
pub fn motion_blur(input: &Surface, distance: f32, angle: f32) -> Surface {
    let distance = sanitize_motion_blur_distance(distance);
    let angle = sanitize_motion_blur_angle(angle);
    let mut out = input.clone();
    let taps = distance.round() as i64;
    if taps == 0 || input.is_empty() {
        return out;
    }
    let width = i64::from(input.width());
    let height = i64::from(input.height());
    let (sin, cos) = angle.to_radians().sin_cos();
    let offsets: Vec<(i64, i64)> = (-taps..=taps)
        .map(|step| {
            (
                (step as f32 * cos).round() as i64,
                (step as f32 * sin).round() as i64,
            )
        })
        .collect();
    let sample = |x: i64, y: i64| -> Rgba8 {
        let x = x.clamp(0, width - 1) as usize;
        let y = y.clamp(0, height - 1) as usize;
        input.pixels()[y * width as usize + x]
    };
    let divisor = (2 * taps + 1) as f32;
    let destination = out.pixels_mut();
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0.0f32; 3];
            for &(offset_x, offset_y) in &offsets {
                let [r, g, b, _] = sample(x + offset_x, y + offset_y).to_f32();
                sum[0] += r;
                sum[1] += g;
                sum[2] += b;
            }
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            destination[index] = Rgba8::from_f32([
                sum[0] / divisor,
                sum[1] / divisor,
                sum[2] / divisor,
                f32::from(alpha) / 255.0,
            ])
            .with_alpha(alpha);
        }
    }
    out
}

/// Pencil sketch from the Sobel edge magnitude; alpha is copied byte-identically.
///
/// The magnitude uses the same kernel and `/4` normalisation as
/// [`EffectSpec::EdgeDetect`] on the Rec.601 luma plane with edge-repeat;
/// `edge = clamp(mag/4 * strength, 0, 1)` and the RGB channels are set to
/// `1 - edge` (white paper, dark lines). `strength` is clamped to `[0, 4]`.
pub fn pencil_sketch(input: &Surface, strength: f32) -> Surface {
    let strength = sanitize_pencil_sketch_strength(strength);
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let luma_plane: Vec<f32> = input.pixels().iter().map(|pixel| luma(*pixel)).collect();
    let sample = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        luma_plane[y * width + x]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let gx = -sample(x - 1, y - 1) + sample(x + 1, y - 1) - 2.0 * sample(x - 1, y)
                + 2.0 * sample(x + 1, y)
                - sample(x - 1, y + 1)
                + sample(x + 1, y + 1);
            let gy = -sample(x - 1, y - 1) - 2.0 * sample(x, y - 1) - sample(x + 1, y - 1)
                + sample(x - 1, y + 1)
                + 2.0 * sample(x, y + 1)
                + sample(x + 1, y + 1);
            let magnitude = ((gx * gx + gy * gy).sqrt() / 4.0).clamp(0.0, 1.0);
            let edge = (magnitude * strength).clamp(0.0, 1.0);
            let value = 1.0 - edge;
            let index = y as usize * width + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] =
                Rgba8::from_f32([value, value, value, f32::from(alpha) / 255.0]).with_alpha(alpha);
        }
    }
    out
}

/// Kuwahara oil-paint filter; alpha is copied byte-identically.
///
/// `r = clamp(brush_size, 1, 8)`; the window is `(2r+1)^2`. Four quadrants of
/// `(r+1)^2` pixels each (including the centre row/column, so they overlap):
/// TL `dx,dy in [-r,0]`, TR `dx in [0,r], dy in [-r,0]`, BL `dx in [-r,0],
/// dy in [0,r]`, BR `dx,dy in [0,r]`. For each quadrant the population variance
/// of the Rec.601 luma (`E[L^2] - E[L]^2`, clamped to `>= 0`, f32) and the RGB
/// mean are computed with edge-repeat sampling; the RGB mean of the quadrant with
/// the smallest variance wins (scan order TL, TR, BL, BR; variances within
/// [`OIL_PAINT_VARIANCE_EPSILON`] of the current best count as a tie, so the
/// earlier quadrant wins deterministically).
pub fn oil_paint(input: &Surface, brush_size: u32) -> Surface {
    let radius = i64::from(sanitize_oil_brush_size(brush_size));
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let width = i64::from(input.width());
    let height = i64::from(input.height());
    let sample = |x: i64, y: i64| -> Rgba8 {
        let x = x.clamp(0, width - 1) as usize;
        let y = y.clamp(0, height - 1) as usize;
        input.pixels()[y * width as usize + x]
    };
    let destination = out.pixels_mut();
    for y in 0..height {
        for x in 0..width {
            let mut best_variance = f32::INFINITY;
            let mut best_mean = [0.0f32; 3];
            let mut has_best = false;
            // Quadrant order: TL, TR, BL, BR with a strict `<` tie-break.
            for quadrant in 0..4u32 {
                let (x_start, x_end, y_start, y_end) = match quadrant {
                    0 => (x - radius, x, y - radius, y),
                    1 => (x, x + radius, y - radius, y),
                    2 => (x - radius, x, y, y + radius),
                    _ => (x, x + radius, y, y + radius),
                };
                let mut sum_luma = 0.0f32;
                let mut sum_luma_sq = 0.0f32;
                let mut sum_rgb = [0.0f32; 3];
                let mut count = 0.0f32;
                for sample_y in y_start..=y_end {
                    for sample_x in x_start..=x_end {
                        let pixel = sample(sample_x, sample_y);
                        let [r, g, b, _] = pixel.to_f32();
                        let luma = LUMA_RED * r + LUMA_GREEN * g + LUMA_BLUE * b;
                        sum_luma += luma;
                        sum_luma_sq += luma * luma;
                        sum_rgb[0] += r;
                        sum_rgb[1] += g;
                        sum_rgb[2] += b;
                        count += 1.0;
                    }
                }
                let mean_luma = sum_luma / count;
                let variance = (sum_luma_sq / count - mean_luma * mean_luma).max(0.0);
                // Earlier quadrants win near-ties (deterministic across CPU/GPU).
                if !has_best || variance < best_variance - OIL_PAINT_VARIANCE_EPSILON {
                    has_best = true;
                    best_variance = variance;
                    best_mean = [sum_rgb[0] / count, sum_rgb[1] / count, sum_rgb[2] / count];
                }
            }
            let index = y as usize * width as usize + x as usize;
            let alpha = input.pixels()[index].a;
            destination[index] = Rgba8::from_f32([
                best_mean[0],
                best_mean[1],
                best_mean[2],
                f32::from(alpha) / 255.0,
            ])
            .with_alpha(alpha);
        }
    }
    out
}

/// Gaussian glow on the RGB channels; alpha is copied byte-identically.
///
/// The RGB channels are blurred with [`gaussian_blur`] (same kernel, edge
/// repeat), scaled by `intensity` and screen-blended over the original:
/// `c' = clamp(1 - (1 - c) * (1 - clamp(blur * intensity, 0, 1)), 0, 1)`.
/// `radius <= 0` or `intensity <= 0` returns a clone.
pub fn glow(input: &Surface, radius: f32, intensity: f32) -> Surface {
    let radius = sanitize_gaussian_radius(radius);
    let intensity = sanitize_glow_intensity(intensity);
    let mut out = input.clone();
    if radius <= 0.0 || intensity <= 0.0 || input.is_empty() {
        return out;
    }
    let blurred = gaussian_blur(input, radius);
    for (destination, (source, blur)) in out
        .pixels_mut()
        .iter_mut()
        .zip(input.pixels().iter().zip(blurred.pixels()))
    {
        let [r, g, b, _] = source.to_f32();
        let [br, bg, bb, _] = blur.to_f32();
        let glow_channel = |channel: f32, blur_channel: f32| {
            let screen_source = (blur_channel * intensity).clamp(0.0, 1.0);
            (1.0 - (1.0 - channel) * (1.0 - screen_source)).clamp(0.0, 1.0)
        };
        *destination = Rgba8::from_f32([
            glow_channel(r, br),
            glow_channel(g, bg),
            glow_channel(b, bb),
            f32::from(source.a) / 255.0,
        ])
        .with_alpha(source.a);
    }
    out
}

/// Apply the Curves LUT to one channel value: piecewise-linear interpolation
/// between the five control points at `x = 0, 64, 128, 192, 255`, rounded half
/// away from zero and clamped to `0..=255`.
pub fn curve_channel(input: u8, points: [u8; 5]) -> u8 {
    let x = u32::from(input);
    let mut segment = CURVE_KNOTS.len() - 2;
    for index in 0..CURVE_KNOTS.len() - 1 {
        if x <= u32::from(CURVE_KNOTS[index + 1]) {
            segment = index;
            break;
        }
    }
    let x0 = f64::from(CURVE_KNOTS[segment]);
    let x1 = f64::from(CURVE_KNOTS[segment + 1]);
    let y0 = f64::from(points[segment]);
    let y1 = f64::from(points[segment + 1]);
    let t = (f64::from(x) - x0) / (x1 - x0);
    let value = y0 + (y1 - y0) * t;
    value.round().clamp(0.0, 255.0) as u8
}

/// 256-entry lookup table for [`EffectSpec::Curves`].
///
/// The GPU pass uploads exactly this table, so CPU and GPU are bit-exact.
pub fn curves_lut(points: [u8; 5]) -> [u8; 256] {
    let mut lut = [0u8; 256];
    for (value, slot) in lut.iter_mut().enumerate() {
        *slot = curve_channel(value as u8, points);
    }
    lut
}

/// Deterministic per-pixel noise hash over absolute surface coordinates.
///
/// Pure wrapping `u32` arithmetic, so the exact same function can be written in
/// WGSL (integer overflow wraps in both languages):
///
/// ```text
/// v = x * 0x9E3779B1 ^ y * 0x85EBCA77 ^ seed * 0xC2B2AE3D ^ 0x27D4EB2F
/// v = (v ^ 61) ^ (v >> 16)
/// v = v + (v << 3)
/// v = v ^ (v >> 4)
/// v = v * 0x27D4EB2D
/// v = v ^ (v >> 15)
/// ```
///
/// The multiplications and the addition are wrapping (`u32::wrapping_mul` /
/// `wrapping_add`).
pub fn noise_hash(x: u32, y: u32, seed: u32) -> u32 {
    let mut value = x.wrapping_mul(0x9E37_79B1)
        ^ y.wrapping_mul(0x85EB_CA77)
        ^ seed.wrapping_mul(0xC2B2_AE3D)
        ^ 0x27D4_EB2F;
    value = (value ^ 61) ^ (value >> 16);
    value = value.wrapping_add(value << 3);
    value ^= value >> 4;
    value = value.wrapping_mul(0x27D4_EB2D);
    value ^ (value >> 15)
}

/// Normalized noise value in `[0, 1)` from the top 24 bits of [`noise_hash`].
///
/// `n = (hash >> 8) as f32 / 16777216.0` (exact in binary floating point).
pub fn noise_unit(x: u32, y: u32, seed: u32) -> f32 {
    (noise_hash(x, y, seed) >> 8) as f32 / 16_777_216.0
}

/// Deterministic additive noise on the RGB channels; alpha is copied
/// byte-identically.
///
/// `c' = clamp(c + (n - 0.5) * amount, 0, 1)` with `n` from [`noise_unit`] using
/// absolute pixel coordinates. Monochrome uses seed `0` for all channels,
/// coloured noise uses seeds `0` (R), `1` (G) and `2` (B).
pub fn noise(input: &Surface, amount: f32, monochrome: bool) -> Surface {
    let amount = sanitize_noise_amount(amount);
    let mut out = input.clone();
    if amount <= 0.0 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let adjust =
        |channel: f32, noise_value: f32| (channel + (noise_value - 0.5) * amount).clamp(0.0, 1.0);
    for (index, pixel) in input.pixels().iter().enumerate() {
        let x = (index % width) as u32;
        let y = (index / width) as u32;
        let [r, g, b, _] = pixel.to_f32();
        let (nr, ng, nb) = if monochrome {
            let n = noise_unit(x, y, NOISE_SEED_MONO);
            (n, n, n)
        } else {
            (
                noise_unit(x, y, NOISE_SEED_MONO),
                noise_unit(x, y, 1),
                noise_unit(x, y, 2),
            )
        };
        out.pixels_mut()[index] = Rgba8::from_f32([
            adjust(r, nr),
            adjust(g, ng),
            adjust(b, nb),
            f32::from(pixel.a) / 255.0,
        ])
        .with_alpha(pixel.a);
    }
    out
}

/// 3x3 sharpen (`[[0,-1,0],[-1,5,-1],[0,-1,0]]`) per RGB channel, edge-repeat,
/// blended with the original by `amount`.
pub fn sharpen(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_sharpen_amount(amount);
    let mut out = input.clone();
    if amount <= 0.0 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let sample = |x: i64, y: i64| -> [f32; 3] {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        let [r, g, b, _] = input.pixels()[y * width + x].to_f32();
        [r, g, b]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let centre = sample(x, y);
            let left = sample(x - 1, y);
            let right = sample(x + 1, y);
            let up = sample(x, y - 1);
            let down = sample(x, y + 1);
            let mut result = [0.0f32; 3];
            for channel in 0..3 {
                let sharp = (5.0 * centre[channel]
                    - left[channel]
                    - right[channel]
                    - up[channel]
                    - down[channel])
                    .clamp(0.0, 1.0);
                result[channel] =
                    (centre[channel] + (sharp - centre[channel]) * amount).clamp(0.0, 1.0);
            }
            let index = y as usize * width + x as usize;
            let alpha = input.pixels()[index].a;
            out.pixels_mut()[index] =
                Rgba8::from_f32([result[0], result[1], result[2], f32::from(alpha) / 255.0])
                    .with_alpha(alpha);
        }
    }
    out
}

/// 3x3 emboss (`[[-2,-1,0],[-1,1,1],[0,1,2]]`) on the Rec.601 luma plane,
/// centred at 0.5, blended towards grey by `amount`.
pub fn emboss(input: &Surface, amount: f32) -> Surface {
    let amount = sanitize_emboss_amount(amount);
    let mut out = input.clone();
    if amount <= 0.0 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let luma_plane: Vec<f32> = input.pixels().iter().map(|pixel| luma(*pixel)).collect();
    let sample = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, width as i64 - 1) as usize;
        let y = y.clamp(0, height as i64 - 1) as usize;
        luma_plane[y * width + x]
    };
    for y in 0..height as i64 {
        for x in 0..width as i64 {
            let convolution = -2.0 * sample(x - 1, y - 1) - sample(x, y - 1) - sample(x - 1, y)
                + sample(x, y)
                + sample(x + 1, y)
                + sample(x, y + 1)
                + 2.0 * sample(x + 1, y + 1);
            let grey = (convolution + 0.5).clamp(0.0, 1.0);
            let index = y as usize * width + x as usize;
            let source = input.pixels()[index];
            let [r, g, b, _] = source.to_f32();
            let mix = |channel: f32| (channel + (grey - channel) * amount).clamp(0.0, 1.0);
            out.pixels_mut()[index] =
                Rgba8::from_f32([mix(r), mix(g), mix(b), f32::from(source.a) / 255.0])
                    .with_alpha(source.a);
        }
    }
    out
}

/// Pointwise effect description. Serialized (snake_case) because the UI stores
/// the last used effect; the project format does not contain effect history.
mod serde_cube_table {
    use crate::{Rgba8, cube_lut::CUBE_LUT_TABLE_LEN};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        value: &[Rgba8; CUBE_LUT_TABLE_LEN],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value.to_vec().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<[Rgba8; CUBE_LUT_TABLE_LEN], D::Error> {
        let values = Vec::<Rgba8>::deserialize(deserializer)?;
        if values.len() != CUBE_LUT_TABLE_LEN {
            return Err(serde::de::Error::custom(
                "expected exactly 64 cube LUT entries",
            ));
        }
        let mut result = [Rgba8::BLACK; CUBE_LUT_TABLE_LEN];
        result.copy_from_slice(&values);
        Ok(result)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectSpec {
    Invert,
    Grayscale,
    /// `brightness` and `contrast` are normalized to `[-1, 1]` (0 = unchanged).
    BrightnessContrast {
        brightness: f32,
        contrast: f32,
    },
    Sepia,
    /// Separable Gaussian blur, `radius` in pixels clamped to `[0, 64]`.
    GaussianBlur {
        radius: f32,
    },
    /// Per-channel black/white point + gamma curve (`black`/`white` in `[0, 1]`,
    /// `gamma` in `[0.1, 10]`).
    Levels {
        black: f32,
        white: f32,
        gamma: f32,
    },
    /// Quantize each channel to `levels` bands (clamped to `2..=32`).
    Posterize {
        levels: u32,
    },
    /// Block-average RGB with `size` x `size` blocks (`2..=64`); alpha is copied
    /// from the source pixel. `size <= 1` is an identity.
    Pixelate {
        size: u32,
    },
    /// Sobel edge magnitude on the Rec.601 luma plane; `strength` in `[0, 4]`.
    EdgeDetect {
        strength: f32,
    },
    /// Black/white split of the Rec.601 luma at `level` in `[0, 1]`.
    Threshold {
        level: f32,
    },
    /// Deterministic additive RGB noise; `amount` in `[0, 1]`. Monochrome uses
    /// one hash value for R/G/B, otherwise the channels use seeds 0/1/2.
    Noise {
        amount: f32,
        monochrome: bool,
    },
    /// 3x3 sharpen kernel (`[[0,-1,0],[-1,5,-1],[0,-1,0]]`) blended by
    /// `amount` in `[0, 2]`.
    Sharpen {
        amount: f32,
    },
    /// 3x3 emboss kernel on the Rec.601 luma, centred at 0.5, blended by
    /// `amount` in `[0, 2]`; output is grey.
    Emboss {
        amount: f32,
    },
    /// Five control points `y` at `x = 0, 64, 128, 192, 255` applied as a
    /// piecewise-linear 256-entry LUT on R, G and B; alpha is preserved.
    Curves {
        points: [u8; 5],
    },
    /// Gaussian glow: blur the RGB channels and screen-blend them back with
    /// `intensity`. `radius` in `[0, 64]`, `intensity` in `[0, 4]`.
    Glow {
        radius: f32,
        intensity: f32,
    },
    /// Kuwahara oil-paint filter with `brush_size` in `[1, 8]`.
    OilPaint {
        brush_size: u32,
    },
    /// Linear directional blur: `distance` in `[0, 64]`, `angle` in degrees.
    MotionBlur {
        distance: f32,
        angle: f32,
    },
    /// Pencil sketch from the Sobel edge magnitude: `strength` in `[0, 4]`.
    PencilSketch {
        strength: f32,
    },
    /// Hue rotation (degrees, `[-180, 180]`) plus additive saturation and
    /// lightness in `[-1, 1]` in HSL space.
    HueSaturation {
        hue: f32,
        saturation: f32,
        lightness: f32,
    },
    /// Exposure in stops: `c' = clamp(c * 2^amount)`, `amount` in `[-5, 5]`.
    Exposure {
        amount: f32,
    },
    /// Warm/cool colour temperature plus green/magenta tint, both in `[-1, 1]`.
    TemperatureTint {
        temperature: f32,
        tint: f32,
    },
    /// Blend the RGB channels towards their Rec.601 luma, `amount` in `[0, 1]`.
    Desaturate {
        amount: f32,
    },
    /// Invert the alpha channel only (`alpha' = 255 - alpha`), keeping RGB.
    InvertAlpha,
    /// Per-RGB-channel auto-level stretch to the full range.
    AutoLevel,
    /// Radial darkening towards the corners: `amount` in `[0, 1]`, `radius` in
    /// `[0, 1]` (NaN -> 0.5).
    Vignette {
        amount: f32,
        radius: f32,
    },
    /// Ink sketch: darken edges of the Sobel luma, `strength` in `[0, 4]`.
    InkSketch {
        strength: f32,
    },
    /// Deterministic value-noise clouds: `scale` in `[4, 256]` pixels per
    /// feature, plus a `seed`.
    Clouds {
        scale: f32,
        seed: u32,
    },
    /// Drop shadow behind the image: blurred alpha mask, offset, shadow colour
    /// and the source composed normally on top.
    DropShadow {
        offset_x: i32,
        offset_y: i32,
        radius: f32,
        opacity: f32,
        color: Rgba8,
    },
    /// Outline behind the image: alpha mask dilated with a circular maximum
    /// filter of radius `width`, drawn in `color`.
    Outline {
        width: u32,
        color: Rgba8,
    },
    /// 4-neighbour Laplacian sharpening; `amount` in `[0, 10]`.
    SharpenLaplacian {
        amount: f32,
    },
    /// Directional emboss along `angle` degrees; `strength` in `[0, 10]`.
    DirectionalEmboss {
        angle: f32,
        strength: f32,
    },
    /// Radial blur by rotating the radius vector; `angle_degrees` in `[0, 360]`.
    RadialBlur {
        angle_degrees: f32,
    },
    /// Zoom blur towards/away from the centre; `amount` in `[0, 1]`.
    ZoomBlur {
        amount: f32,
    },
    /// Bulge/pinch distortion; `amount` in `[-1, 1]`.
    Bulge {
        amount: f32,
    },
    /// Twist distortion; `angle_degrees` in `[-360, 360]`.
    Twist {
        angle_degrees: f32,
    },
    /// Weighted black & white conversion; weights in `[0, 2]`.
    BlackAndWhite {
        red: f32,
        green: f32,
        blue: f32,
    },
    /// Per-channel median filter; `radius` in `[1, 5]`.
    MedianBlur {
        radius: u32,
    },
    /// Luma-threshold surface blur; `radius` in `[1, 5]`, `threshold` in bytes.
    SurfaceBlur {
        radius: u32,
        threshold: u8,
    },
    /// Red-eye removal for the red channel; `amount` in `[0, 1]`.
    RedEyeRemoval {
        amount: f32,
    },
    /// Fragment blur: original plus evenly rotated copies; alpha is averaged.
    FragmentBlur {
        fragments: u32,
        distance: f32,
        rotation_degrees: f32,
    },
    /// Pinta-style tile displacement; `intensity == 0` is the identity.
    Tile {
        tile_size: u32,
        intensity: f32,
        rotation_degrees: f32,
    },
    /// Per-channel colour balance offsets (`[-0.2, 0.2]` effective).
    ColorBalance {
        cyan_red: f32,
        magenta_green: f32,
        yellow_blue: f32,
    },
    /// Lift/dampen the shadows and highlights by the Rec.601 luma.
    HighlightsShadows {
        highlights: f32,
        shadows: f32,
    },
    /// Julia set render effect (`z0` from coordinates, fixed `c`).
    JuliaFractal {
        zoom: f32,
        angle_degrees: f32,
        iterations: u32,
    },
    /// Mandelbrot set render effect (`c` from coordinates, `z = 0`).
    Mandelbrot {
        zoom: f32,
        center_x: f32,
        center_y: f32,
    },
    /// Radial lens distortion (`amount == 0` is the identity).
    Lens {
        amount: f32,
    },
    /// Clouds-noise dents displacement (`depth == 0` is the identity).
    Dents {
        scale: f32,
        depth: f32,
    },
    /// Alpha-silhouette bevel lit from `angle_degrees`.
    Bevel {
        angle_degrees: f32,
        strength: f32,
    },
    /// Radial inversion around the image centre.
    PolarInversion {
        amount: f32,
    },
    /// Gaussian soften (`radius = amount * 8`).
    Soften {
        amount: f32,
    },
    /// Edge-preserving luma-weighted noise reduction.
    ReduceNoise {
        radius: u32,
        strength: f32,
    },
    /// Invert each channel that is strictly above `threshold`. `1` is the identity.
    Solarize {
        threshold: f32,
    },
    /// Saturation lift weighted by how unsaturated the pixel already is.
    /// `amount == 0` is the identity.
    Vibrance {
        amount: f32,
    },
    /// Recolor toward `hue`/`saturation`, keeping lightness, blended by `amount`.
    /// `amount == 0` is the identity.
    Colorize {
        hue: f32,
        saturation: f32,
        amount: f32,
    },
    /// Darken every `spacing`-th row by `strength`. `strength == 0` is the identity.
    Scanlines {
        spacing: u32,
        strength: f32,
    },
    /// Shift red by `-offset` pixels and blue by `+offset`. `0` is the identity.
    /// Alpha stays on the destination pixel.
    ChromaticAberration {
        offset: f32,
    },
    /// Replace RGB with a hash-picked neighbor inside `radius`. `0` is the identity.
    /// Alpha stays on the destination pixel.
    FrostedGlass {
        radius: u32,
        seed: u32,
    },
    /// Triangle-wave horizontal shift. `amplitude == 0` is the identity.
    /// Alpha stays on the destination pixel.
    Wave {
        wavelength: u32,
        amplitude: u32,
    },
    /// Fold x into a tile and blend toward that sample. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    Kaleidoscope {
        tile: u32,
        amount: f32,
    },
    /// Luma-sized ink dots. `strength == 0` is the identity.
    /// Alpha stays on the destination pixel.
    Halftone {
        cell: u32,
        strength: f32,
    },
    /// Map luma between two colors. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    Duotone {
        shadow_r: u8,
        shadow_g: u8,
        shadow_b: u8,
        highlight_r: u8,
        highlight_g: u8,
        highlight_b: u8,
        amount: f32,
    },
    /// Shift each row-band by a hash offset. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    Slice {
        band: u32,
        amount: u32,
        seed: u32,
    },
    /// Map luma onto a false-color ramp. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    Thermal {
        amount: f32,
    },
    /// Fold one half onto the other. `axis == 0` mirrors x, anything else mirrors y.
    /// `amount == 0` is the identity. Alpha stays on the destination pixel.
    Mirror {
        axis: u32,
        amount: f32,
    },
    /// Wrap-shift by `dx`/`dy`. Both `0` is the identity.
    /// Alpha stays on the destination pixel.
    Offset {
        dx: i32,
        dy: i32,
    },
    /// Shift x by `y * amount / 8`. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    Shear {
        amount: i32,
    },
    /// Shift x by a triangle wave of the chebyshev distance from the centre.
    /// `amplitude == 0` is the identity. Alpha stays on the destination pixel.
    Ripple {
        wavelength: u32,
        amplitude: u32,
    },
    /// Ordered 4×4 dither to `levels` steps. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    Bayer {
        levels: u32,
        amount: f32,
    },
    /// Shift each cell by one hash offset. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    BlockShift {
        cell: u32,
        amount: u32,
        seed: u32,
    },
    /// Tint shadows and highlights, leave the mid grey. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    SplitTone {
        shadow_r: u8,
        shadow_g: u8,
        shadow_b: u8,
        highlight_r: u8,
        highlight_g: u8,
        highlight_b: u8,
        amount: f32,
    },
    /// Raise contrast, then mix toward luma. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    BleachBypass {
        amount: f32,
    },
    /// Map luma onto a fixed blue print. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    Cyanotype {
        amount: f32,
    },
    /// Map luma onto green, and darken every third row. `amount == 0` is the identity.
    /// Alpha stays on the destination pixel.
    NightVision {
        amount: f32,
    },
    /// Extended difference-of-Gaussians ink. `paper == 0` is white paper.
    XdogInk {
        sigma: f32,
        tau: f32,
        epsilon: f32,
        phi: f32,
        paper: u8,
    },
    /// Thresholded Sobel lines. `paper == 0` is white paper.
    SobelLines {
        strength: f32,
        threshold: f32,
        paper: u8,
    },
    /// Parallel hatching; `cross != 0` adds the perpendicular set.
    Hatching {
        angle: f32,
        spacing: f32,
        thickness: f32,
        density: f32,
        cross: u8,
    },
    /// Iso-luminance contours.
    Contour {
        levels: u32,
        thickness: u32,
    },
    /// Four-stop luminance → color ramp. `amount == 0` is the identity.
    GradientMap {
        positions: [u8; 4],
        colors: [Rgba8; 4],
        amount: f32,
    },
    /// L-preserving OkLCh tint with neutral selection and gamut mapping.
    OklchTint {
        hue: f32,
        chroma: f32,
        neutral_threshold: f32,
        strength: f32,
        neutrals_only: bool,
    },
    /// Soft nearest-palette assignment in OkLab, distinct from a luma ramp.
    PaletteMap {
        colors: [Rgba8; 6],
        softness: f32,
        strength: f32,
        preserve_luminance: bool,
    },
    /// Reference-image OkLab mean/std transfer (Reinhard-style).
    ColorTransfer {
        moments: [f32; 6],
        preserve_luminance: bool,
        strength: f32,
    },
    /// Reference-image 1D quantile matching independently in OkLab L/a/b.
    HistogramMatch {
        target_quantiles: [[u8; crate::recolor_effects::REFERENCE_QUANTILE_COUNT]; 3],
        preserve_luminance: bool,
        strength: f32,
    },
    /// default .cube 3D LUT, sizes 2–4, with trilinear interpolation.
    CubeLut {
        size: u8,
        #[serde(with = "serde_cube_table")]
        table: [Rgba8; crate::cube_lut::CUBE_LUT_TABLE_LEN],
        domain_min: [f32; 3],
        domain_max: [f32; 3],
        strength: f32,
    },
    /// Soft source-hue range selection with target hue/chroma.
    SelectiveChroma {
        source_hue: f32,
        hue_width: f32,
        target_hue: f32,
        chroma_scale: f32,
        neutral_threshold: f32,
        strength: f32,
    },
    /// Vivid cool neon, deep blue shadows, strong white highlights and bloom.
    /// `strength == 0` is the identity; alpha is preserved.
    Neonfy {
        strength: f32,
        whiteness: f32,
        neonization: f32,
        cool_tint: f32,
        glow: f32,
    },
    /// Screen samples at or above `threshold` along `axis`. `length == 0` or
    /// `decay == 0` is the identity. Alpha stays on the destination pixel.
    HighlightStreak {
        length: u32,
        threshold: u8,
        decay: u8,
        axis: u32,
    },
    /// Sort luma runs. `amount == 0` is the identity. CPU-only.
    PixelSort {
        lo: u8,
        hi: u8,
        direction: u32,
        mode: u32,
        amount: f32,
    },
    /// Sparse hash-gated horizontal tears. `chance == 0` is the identity.
    TrackingTear {
        band: u32,
        chance: u8,
        amount: u32,
        bar: u8,
        skew: u8,
        wrap: u8,
        seed: u32,
    },
    /// Independent per-channel offsets. All zeros is the identity.
    RgbSplit {
        rx: i32,
        ry: i32,
        gx: i32,
        gy: i32,
        bx: i32,
        by: i32,
    },
    /// Horizontal chroma smear with luma restored. `radius == 0` and
    /// `subsample == 0` is the identity, with no colour roundtrip.
    ChromaBleed {
        radius: u32,
        subsample: u8,
    },
    /// Directional ghosts. Zero count, decay, or offset is the identity.
    EchoTrail {
        dx: i32,
        dy: i32,
        count: u32,
        decay: u8,
    },
    /// Shift along the integer Sobel gradient. `amount == 0` or `max_shift == 0`
    /// is the identity.
    EdgeDisplace {
        amount: u32,
        threshold: u8,
        max_shift: u32,
        axis: u32,
    },
    /// Copy sparse blocks from a hash neighbour. `chance == 0` or `amount == 0`
    /// is the identity.
    MacroblockCopy {
        cell: u32,
        chance: u8,
        amount: u32,
        seed: u32,
    },
    /// Bit shift plus a coordinate XOR, blended by `amount`. `amount == 0` is
    /// the identity.
    BitCrush {
        shift_r: u8,
        shift_g: u8,
        shift_b: u8,
        mask: u8,
        xor_x: u8,
        xor_y: u8,
        amount: f32,
    },
    /// Sparse partial-width bars. `chance == 0` is the identity.
    SignalDropout {
        chance: u8,
        max_bars: u8,
        max_width: u32,
        mode: u32,
        seed: u32,
        /// 0 = horizontal rows (default/backward compatible), 1 = vertical columns.
        #[serde(default)]
        axis: u32,
    },
    /// Classic Atkinson 1-bit error diffusion. Zero `amount` is the identity.
    Atkinson {
        threshold: f32,
        amount: f32,
        #[serde(default)]
        color: bool,
    },
    FloydSteinberg {
        threshold: f32,
        amount: f32,
        #[serde(default)]
        color: bool,
    },
    PaletteDither {
        kernel: u32,
        amount: f32,
        #[serde(default)]
        palette: u32,
    },
    BlueNoise {
        levels: u32,
        amount: f32,
        #[serde(default)]
        color: bool,
    },
}

impl Default for EffectSpec {
    /// Identity default, so a UI that starts from `Default` never applies an
    /// unexpected effect.
    fn default() -> Self {
        Self::BrightnessContrast {
            brightness: 0.0,
            contrast: 0.0,
        }
    }
}

impl EffectSpec {
    /// All variants with neutral parameters. Handy for GPU/CPU parity tests and
    /// UI menus that iterate the available effects.
    pub const ALL: [Self; 99] = [
        Self::Invert,
        Self::Grayscale,
        Self::BrightnessContrast {
            brightness: 0.0,
            contrast: 0.0,
        },
        Self::Sepia,
        Self::GaussianBlur { radius: 0.0 },
        Self::Levels {
            black: 0.0,
            white: 1.0,
            gamma: 1.0,
        },
        Self::Posterize {
            levels: POSTERIZE_DEFAULT_LEVELS,
        },
        Self::Pixelate {
            size: PIXELATE_DEFAULT_SIZE,
        },
        Self::EdgeDetect {
            strength: EDGE_STRENGTH_DEFAULT,
        },
        Self::Threshold {
            level: THRESHOLD_LEVEL_DEFAULT,
        },
        Self::Noise {
            amount: NOISE_DEFAULT_AMOUNT,
            monochrome: false,
        },
        Self::Sharpen {
            amount: SHARPEN_DEFAULT_AMOUNT,
        },
        Self::Emboss {
            amount: EMBOSS_DEFAULT_AMOUNT,
        },
        Self::Curves {
            points: CURVES_IDENTITY,
        },
        Self::Glow {
            radius: GLOW_RADIUS_DEFAULT,
            intensity: GLOW_INTENSITY_DEFAULT,
        },
        Self::OilPaint {
            brush_size: OIL_PAINT_DEFAULT_BRUSH_SIZE,
        },
        Self::MotionBlur {
            distance: MOTION_BLUR_DEFAULT_DISTANCE,
            angle: MOTION_BLUR_DEFAULT_ANGLE,
        },
        Self::PencilSketch {
            strength: PENCIL_SKETCH_DEFAULT_STRENGTH,
        },
        Self::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.0,
        },
        Self::Exposure { amount: 0.0 },
        Self::TemperatureTint {
            temperature: 0.0,
            tint: 0.0,
        },
        Self::Desaturate { amount: 0.0 },
        Self::InvertAlpha,
        Self::AutoLevel,
        Self::Vignette {
            amount: VIGNETTE_DEFAULT_AMOUNT,
            radius: VIGNETTE_DEFAULT_RADIUS,
        },
        Self::InkSketch {
            strength: INK_SKETCH_DEFAULT_STRENGTH,
        },
        Self::Clouds {
            scale: CLOUDS_DEFAULT_SCALE,
            seed: 0,
        },
        Self::DropShadow {
            offset_x: DROP_SHADOW_DEFAULT_OFFSET,
            offset_y: DROP_SHADOW_DEFAULT_OFFSET,
            radius: DROP_SHADOW_DEFAULT_RADIUS,
            opacity: DROP_SHADOW_DEFAULT_OPACITY,
            color: Rgba8::BLACK,
        },
        Self::Outline {
            width: OUTLINE_DEFAULT_WIDTH,
            color: Rgba8::BLACK,
        },
        Self::SharpenLaplacian {
            amount: LAPLACIAN_SHARPEN_DEFAULT_AMOUNT,
        },
        Self::DirectionalEmboss {
            angle: DIRECTIONAL_EMBOSS_DEFAULT_ANGLE,
            strength: DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH,
        },
        Self::RadialBlur {
            angle_degrees: RADIAL_BLUR_DEFAULT_ANGLE,
        },
        Self::ZoomBlur {
            amount: ZOOM_BLUR_DEFAULT_AMOUNT,
        },
        Self::Bulge {
            amount: BULGE_DEFAULT_AMOUNT,
        },
        Self::Twist {
            angle_degrees: TWIST_DEFAULT_ANGLE,
        },
        Self::BlackAndWhite {
            red: BLACK_AND_WHITE_DEFAULT_RED,
            green: BLACK_AND_WHITE_DEFAULT_GREEN,
            blue: BLACK_AND_WHITE_DEFAULT_BLUE,
        },
        Self::MedianBlur {
            radius: MEDIAN_BLUR_DEFAULT_RADIUS,
        },
        Self::SurfaceBlur {
            radius: SURFACE_BLUR_DEFAULT_RADIUS,
            threshold: SURFACE_BLUR_DEFAULT_THRESHOLD,
        },
        Self::RedEyeRemoval {
            amount: RED_EYE_DEFAULT_AMOUNT,
        },
        Self::FragmentBlur {
            fragments: FRAGMENT_BLUR_DEFAULT_FRAGMENTS,
            distance: FRAGMENT_BLUR_DEFAULT_DISTANCE,
            rotation_degrees: FRAGMENT_BLUR_DEFAULT_ROTATION,
        },
        Self::Tile {
            tile_size: TILE_DEFAULT_SIZE,
            intensity: TILE_DEFAULT_INTENSITY,
            rotation_degrees: TILE_DEFAULT_ROTATION,
        },
        Self::ColorBalance {
            cyan_red: 0.0,
            magenta_green: 0.0,
            yellow_blue: 0.0,
        },
        Self::HighlightsShadows {
            highlights: 0.0,
            shadows: 0.0,
        },
        Self::JuliaFractal {
            zoom: FRACTAL_DEFAULT_ZOOM,
            angle_degrees: JULIA_DEFAULT_ANGLE,
            iterations: JULIA_DEFAULT_ITERATIONS,
        },
        Self::Mandelbrot {
            zoom: FRACTAL_DEFAULT_ZOOM,
            center_x: MANDELBROT_DEFAULT_CENTER_X,
            center_y: MANDELBROT_DEFAULT_CENTER_Y,
        },
        Self::Lens { amount: 0.0 },
        Self::Dents {
            scale: DENTS_DEFAULT_SCALE,
            depth: DENTS_DEFAULT_DEPTH,
        },
        Self::Bevel {
            angle_degrees: BEVEL_DEFAULT_ANGLE,
            strength: BEVEL_DEFAULT_STRENGTH,
        },
        Self::PolarInversion { amount: 0.0 },
        Self::Soften { amount: 0.0 },
        Self::ReduceNoise {
            radius: REDUCE_NOISE_DEFAULT_RADIUS,
            strength: REDUCE_NOISE_DEFAULT_STRENGTH,
        },
        Self::Solarize {
            threshold: SOLARIZE_DEFAULT_THRESHOLD,
        },
        Self::Vibrance {
            amount: VIBRANCE_DEFAULT_AMOUNT,
        },
        Self::Colorize {
            hue: COLORIZE_DEFAULT_HUE,
            saturation: COLORIZE_DEFAULT_SATURATION,
            amount: COLORIZE_DEFAULT_AMOUNT,
        },
        Self::Scanlines {
            spacing: SCANLINE_DEFAULT_SPACING,
            strength: SCANLINE_DEFAULT_STRENGTH,
        },
        Self::ChromaticAberration {
            offset: CHROMATIC_DEFAULT_OFFSET,
        },
        Self::FrostedGlass {
            radius: FROSTED_DEFAULT_RADIUS,
            seed: FROSTED_DEFAULT_SEED,
        },
        Self::Wave {
            wavelength: WAVE_DEFAULT_WAVELENGTH,
            amplitude: WAVE_DEFAULT_AMPLITUDE,
        },
        Self::Kaleidoscope {
            tile: KALEIDO_DEFAULT_TILE,
            amount: KALEIDO_DEFAULT_AMOUNT,
        },
        Self::Halftone {
            cell: HALFTONE_DEFAULT_CELL,
            strength: HALFTONE_DEFAULT_STRENGTH,
        },
        Self::Duotone {
            shadow_r: 0,
            shadow_g: 0,
            shadow_b: 0,
            highlight_r: 255,
            highlight_g: 96,
            highlight_b: 0,
            amount: DUOTONE_DEFAULT_AMOUNT,
        },
        Self::Slice {
            band: SLICE_DEFAULT_BAND,
            amount: SLICE_DEFAULT_AMOUNT,
            seed: SLICE_DEFAULT_SEED,
        },
        Self::Thermal {
            amount: THERMAL_DEFAULT_AMOUNT,
        },
        Self::Mirror {
            axis: 0,
            amount: MIRROR_DEFAULT_AMOUNT,
        },
        Self::Offset {
            dx: OFFSET_DEFAULT,
            dy: 0,
        },
        Self::Shear {
            amount: SHEAR_DEFAULT,
        },
        Self::Ripple {
            wavelength: RIPPLE_DEFAULT_WAVELENGTH,
            amplitude: RIPPLE_DEFAULT_AMPLITUDE,
        },
        Self::Bayer {
            levels: BAYER_DEFAULT_LEVELS,
            amount: BAYER_DEFAULT_AMOUNT,
        },
        Self::BlockShift {
            cell: BLOCK_DEFAULT_CELL,
            amount: BLOCK_DEFAULT_AMOUNT,
            seed: BLOCK_DEFAULT_SEED,
        },
        Self::SplitTone {
            shadow_r: 20,
            shadow_g: 40,
            shadow_b: 90,
            highlight_r: 255,
            highlight_g: 210,
            highlight_b: 140,
            amount: SPLIT_TONE_DEFAULT_AMOUNT,
        },
        Self::BleachBypass {
            amount: BLEACH_DEFAULT_AMOUNT,
        },
        Self::Cyanotype {
            amount: CYANOTYPE_DEFAULT_AMOUNT,
        },
        Self::NightVision {
            amount: NIGHT_DEFAULT_AMOUNT,
        },
        Self::XdogInk {
            sigma: 1.2,
            tau: 0.98,
            epsilon: 0.0,
            phi: 8.0,
            paper: 0,
        },
        Self::SobelLines {
            strength: 1.2,
            threshold: 0.12,
            paper: 0,
        },
        Self::Hatching {
            angle: 45.0,
            spacing: 5.0,
            thickness: 1.2,
            density: 0.85,
            cross: 0,
        },
        Self::Contour {
            levels: 5,
            thickness: 1,
        },
        Self::GradientMap {
            positions: crate::recolor_effects::GRADIENT_MAP_DEFAULT_POSITIONS,
            colors: crate::recolor_effects::GRADIENT_MAP_DEFAULT_COLORS,
            amount: 1.0,
        },
        Self::OklchTint {
            hue: crate::recolor_effects::OKLCH_DEFAULT_HUE,
            chroma: crate::recolor_effects::OKLCH_DEFAULT_CHROMA,
            neutral_threshold: crate::recolor_effects::OKLCH_DEFAULT_NEUTRAL_THRESHOLD,
            strength: crate::recolor_effects::OKLCH_DEFAULT_STRENGTH,
            neutrals_only: false,
        },
        Self::PaletteMap {
            colors: crate::recolor_effects::PALETTE_MAP_DEFAULT_COLORS,
            softness: 0.25,
            strength: 0.0,
            preserve_luminance: true,
        },
        Self::ColorTransfer {
            moments: [0.5, 0.0, 0.0, 1.0, 1.0, 1.0],
            preserve_luminance: true,
            strength: 0.0,
        },
        Self::HistogramMatch {
            target_quantiles: crate::recolor_effects::IDENTITY_QUANTILES,
            preserve_luminance: false,
            strength: 0.0,
        },
        Self::CubeLut {
            size: 2,
            table: [Rgba8::BLACK; crate::cube_lut::CUBE_LUT_TABLE_LEN],
            domain_min: [0.0; 3],
            domain_max: [1.0; 3],
            strength: 0.0,
        },
        Self::SelectiveChroma {
            source_hue: 0.0,
            hue_width: 30.0,
            target_hue: 180.0,
            chroma_scale: 1.0,
            neutral_threshold: 0.02,
            strength: 0.0,
        },
        Self::Neonfy {
            strength: NEONFY_DEFAULT_STRENGTH,
            whiteness: NEONFY_DEFAULT_WHITENESS,
            neonization: NEONFY_DEFAULT_NEONIZATION,
            cool_tint: NEONFY_DEFAULT_COOL_TINT,
            glow: NEONFY_DEFAULT_GLOW,
        },
        Self::HighlightStreak {
            length: crate::glitch_effects::HIGHLIGHT_STREAK_DEFAULT_LENGTH,
            threshold: crate::glitch_effects::HIGHLIGHT_STREAK_DEFAULT_THRESHOLD,
            decay: crate::glitch_effects::HIGHLIGHT_STREAK_DEFAULT_DECAY,
            axis: crate::glitch_effects::HIGHLIGHT_STREAK_DEFAULT_AXIS,
        },
        Self::PixelSort {
            lo: crate::glitch_effects::PIXEL_SORT_DEFAULT_LO,
            hi: crate::glitch_effects::PIXEL_SORT_DEFAULT_HI,
            direction: crate::glitch_effects::PIXEL_SORT_DEFAULT_DIRECTION,
            mode: crate::glitch_effects::PIXEL_SORT_DEFAULT_MODE,
            amount: crate::glitch_effects::PIXEL_SORT_DEFAULT_AMOUNT,
        },
        Self::TrackingTear {
            band: crate::glitch_effects::TRACKING_DEFAULT_BAND,
            chance: crate::glitch_effects::TRACKING_DEFAULT_CHANCE,
            amount: crate::glitch_effects::TRACKING_DEFAULT_AMOUNT,
            bar: crate::glitch_effects::TRACKING_DEFAULT_BAR,
            skew: crate::glitch_effects::TRACKING_DEFAULT_SKEW,
            wrap: crate::glitch_effects::TRACKING_DEFAULT_WRAP,
            seed: crate::glitch_effects::TRACKING_DEFAULT_SEED,
        },
        Self::RgbSplit {
            rx: crate::glitch_effects::RGB_SPLIT_DEFAULT_RX,
            ry: crate::glitch_effects::RGB_SPLIT_DEFAULT_RY,
            gx: crate::glitch_effects::RGB_SPLIT_DEFAULT_GX,
            gy: crate::glitch_effects::RGB_SPLIT_DEFAULT_GY,
            bx: crate::glitch_effects::RGB_SPLIT_DEFAULT_BX,
            by: crate::glitch_effects::RGB_SPLIT_DEFAULT_BY,
        },
        Self::ChromaBleed {
            radius: crate::glitch_effects::CHROMA_BLEED_DEFAULT_RADIUS,
            subsample: crate::glitch_effects::CHROMA_BLEED_DEFAULT_SUBSAMPLE,
        },
        Self::EchoTrail {
            dx: crate::glitch_effects::ECHO_DEFAULT_DX,
            dy: crate::glitch_effects::ECHO_DEFAULT_DY,
            count: crate::glitch_effects::ECHO_DEFAULT_COUNT,
            decay: crate::glitch_effects::ECHO_DEFAULT_DECAY,
        },
        Self::EdgeDisplace {
            amount: crate::glitch_effects::EDGE_DISPLACE_DEFAULT_AMOUNT,
            threshold: crate::glitch_effects::EDGE_DISPLACE_DEFAULT_THRESHOLD,
            max_shift: crate::glitch_effects::EDGE_DISPLACE_DEFAULT_SHIFT,
            axis: crate::glitch_effects::EDGE_DISPLACE_DEFAULT_AXIS,
        },
        Self::MacroblockCopy {
            cell: crate::glitch_effects::MACROBLOCK_DEFAULT_CELL,
            chance: crate::glitch_effects::MACROBLOCK_DEFAULT_CHANCE,
            amount: crate::glitch_effects::MACROBLOCK_DEFAULT_AMOUNT,
            seed: crate::glitch_effects::MACROBLOCK_DEFAULT_SEED,
        },
        Self::BitCrush {
            shift_r: crate::glitch_effects::BITCRUSH_DEFAULT_SHIFT_R,
            shift_g: crate::glitch_effects::BITCRUSH_DEFAULT_SHIFT_G,
            shift_b: crate::glitch_effects::BITCRUSH_DEFAULT_SHIFT_B,
            mask: crate::glitch_effects::BITCRUSH_DEFAULT_MASK,
            xor_x: crate::glitch_effects::BITCRUSH_DEFAULT_XOR_X,
            xor_y: crate::glitch_effects::BITCRUSH_DEFAULT_XOR_Y,
            amount: crate::glitch_effects::BITCRUSH_DEFAULT_AMOUNT,
        },
        Self::SignalDropout {
            chance: crate::glitch_effects::DROPOUT_DEFAULT_CHANCE,
            max_bars: crate::glitch_effects::DROPOUT_DEFAULT_BARS,
            max_width: crate::glitch_effects::DROPOUT_DEFAULT_WIDTH,
            mode: crate::glitch_effects::DROPOUT_DEFAULT_MODE,
            seed: crate::glitch_effects::DROPOUT_DEFAULT_SEED,
            axis: 0,
        },
        Self::Atkinson {
            threshold: 0.5,
            amount: 1.0,
            color: false,
        },
        Self::FloydSteinberg {
            threshold: 0.5,
            amount: 1.0,
            color: false,
        },
        Self::PaletteDither {
            kernel: 0,
            amount: 1.0,
            palette: 0,
        },
        Self::BlueNoise {
            levels: 2,
            amount: 1.0,
            color: false,
        },
    ];

    pub const COUNT: usize = Self::ALL.len();

    /// Stable numeric id shared with the GPU effect shader (`effect.wgsl`):
    /// 0 Invert, 1 Grayscale, 2 BrightnessContrast, 3 Sepia, 4 GaussianBlur,
    /// 5 Levels, 6 Posterize, 7 Pixelate, 8 EdgeDetect, 9 Threshold,
    /// 10 Noise, 11 Sharpen, 12 Emboss, 13 Curves, 14 Glow, 15 OilPaint,
    /// 16 MotionBlur, 17 PencilSketch, 18 HueSaturation, 19 Exposure,
    /// 20 TemperatureTint, 21 Desaturate, 22 InvertAlpha, 23 AutoLevel,
    /// 24 Vignette, 25 InkSketch, 26 Clouds, 27 DropShadow, 28 Outline,
    /// 29 SharpenLaplacian, 30 DirectionalEmboss, 31 RadialBlur, 32 ZoomBlur,
    /// 33 Bulge, 34 Twist, 35 BlackAndWhite, 36 MedianBlur, 37 SurfaceBlur,
    /// 38 RedEyeRemoval, 39 FragmentBlur, 40 Tile, 41 ColorBalance,
    /// 42 HighlightsShadows, 43 JuliaFractal, 44 Mandelbrot, 45 Lens, 46 Dents,
    /// 47 Bevel, 48 PolarInversion, 49 Soften, 50 ReduceNoise,
    /// 51 Solarize, 52 Vibrance, 53 Colorize, 54 Scanlines,
    /// 55 ChromaticAberration, 56 FrostedGlass, 57 Wave, 58 Kaleidoscope,
    /// 59 Halftone, 60 Duotone, 61 Slice, 62 Thermal,
    /// 63 Mirror, 64 Offset, 65 Shear, 66 Ripple, 67 Bayer, 68 BlockShift,
    /// 69 SplitTone, 70 BleachBypass, 71 Cyanotype, 72 NightVision,
    /// 73 XdogInk, 74 SobelLines, 75 Hatching, 76 Contour,
    /// 77 GradientMap, 78 OklchTint, 79 PaletteMap, 80 ColorTransfer,
    /// 81 HistogramMatch, 82 CubeLut, 83 SelectiveChroma, 84 Neonfy,
    /// 85 HighlightStreak, 86 PixelSort, 87 TrackingTear, 88 RgbSplit,
    /// 89 ChromaBleed, 90 EchoTrail, 91 EdgeDisplace, 92 MacroblockCopy,
    /// 93 BitCrush, 94 SignalDropout, 95 Atkinson, 96 FloydSteinberg,
    /// 97 PaletteDither, 98 BlueNoise.
    pub const fn mode_id(&self) -> u32 {
        match self {
            Self::Invert => 0,
            Self::Grayscale => 1,
            Self::BrightnessContrast { .. } => 2,
            Self::Sepia => 3,
            Self::GaussianBlur { .. } => 4,
            Self::Levels { .. } => 5,
            Self::Posterize { .. } => 6,
            Self::Pixelate { .. } => 7,
            Self::EdgeDetect { .. } => 8,
            Self::Threshold { .. } => 9,
            Self::Noise { .. } => 10,
            Self::Sharpen { .. } => 11,
            Self::Emboss { .. } => 12,
            Self::Curves { .. } => 13,
            Self::Glow { .. } => 14,
            Self::OilPaint { .. } => 15,
            Self::MotionBlur { .. } => 16,
            Self::PencilSketch { .. } => 17,
            Self::HueSaturation { .. } => 18,
            Self::Exposure { .. } => 19,
            Self::TemperatureTint { .. } => 20,
            Self::Desaturate { .. } => 21,
            Self::InvertAlpha => 22,
            Self::AutoLevel => 23,
            Self::Vignette { .. } => 24,
            Self::InkSketch { .. } => 25,
            Self::Clouds { .. } => 26,
            Self::DropShadow { .. } => 27,
            Self::Outline { .. } => 28,
            Self::SharpenLaplacian { .. } => 29,
            Self::DirectionalEmboss { .. } => 30,
            Self::RadialBlur { .. } => 31,
            Self::ZoomBlur { .. } => 32,
            Self::Bulge { .. } => 33,
            Self::Twist { .. } => 34,
            Self::BlackAndWhite { .. } => 35,
            Self::MedianBlur { .. } => 36,
            Self::SurfaceBlur { .. } => 37,
            Self::RedEyeRemoval { .. } => 38,
            Self::FragmentBlur { .. } => 39,
            Self::Tile { .. } => 40,
            Self::ColorBalance { .. } => 41,
            Self::HighlightsShadows { .. } => 42,
            Self::JuliaFractal { .. } => 43,
            Self::Mandelbrot { .. } => 44,
            Self::Lens { .. } => 45,
            Self::Dents { .. } => 46,
            Self::Bevel { .. } => 47,
            Self::PolarInversion { .. } => 48,
            Self::Soften { .. } => 49,
            Self::ReduceNoise { .. } => 50,
            Self::Solarize { .. } => 51,
            Self::Vibrance { .. } => 52,
            Self::Colorize { .. } => 53,
            Self::Scanlines { .. } => 54,
            Self::ChromaticAberration { .. } => 55,
            Self::FrostedGlass { .. } => 56,
            Self::Wave { .. } => 57,
            Self::Kaleidoscope { .. } => 58,
            Self::Halftone { .. } => 59,
            Self::Duotone { .. } => 60,
            Self::Slice { .. } => 61,
            Self::Thermal { .. } => 62,
            Self::Mirror { .. } => 63,
            Self::Offset { .. } => 64,
            Self::Shear { .. } => 65,
            Self::Ripple { .. } => 66,
            Self::Bayer { .. } => 67,
            Self::BlockShift { .. } => 68,
            Self::SplitTone { .. } => 69,
            Self::BleachBypass { .. } => 70,
            Self::Cyanotype { .. } => 71,
            Self::NightVision { .. } => 72,
            Self::XdogInk { .. } => 73,
            Self::SobelLines { .. } => 74,
            Self::Hatching { .. } => 75,
            Self::Contour { .. } => 76,
            Self::GradientMap { .. } => 77,
            Self::OklchTint { .. } => 78,
            Self::PaletteMap { .. } => 79,
            Self::ColorTransfer { .. } => 80,
            Self::HistogramMatch { .. } => 81,
            Self::CubeLut { .. } => 82,
            Self::SelectiveChroma { .. } => 83,
            Self::Neonfy { .. } => 84,
            Self::HighlightStreak { .. } => 85,
            Self::PixelSort { .. } => 86,
            Self::TrackingTear { .. } => 87,
            Self::RgbSplit { .. } => 88,
            Self::ChromaBleed { .. } => 89,
            Self::EchoTrail { .. } => 90,
            Self::EdgeDisplace { .. } => 91,
            Self::MacroblockCopy { .. } => 92,
            Self::BitCrush { .. } => 93,
            Self::SignalDropout { .. } => 94,
            Self::Atkinson { .. } => 95,
            Self::FloydSteinberg { .. } => 96,
            Self::PaletteDither { .. } => 97,
            Self::BlueNoise { .. } => 98,
        }
    }

    /// Line-art modes are CPU-only until a matching shader exists. The GPU
    /// pointwise pass treats unknown ids as identity, which would hide them.
    pub const fn runs_on_cpu_only(&self) -> bool {
        matches!(
            self,
            Self::XdogInk { .. }
                | Self::SobelLines { .. }
                | Self::Hatching { .. }
                | Self::Contour { .. }
                | Self::GradientMap { .. }
                | Self::OklchTint { .. }
                | Self::ColorTransfer { .. }
                | Self::HistogramMatch { .. }
                | Self::SelectiveChroma { .. }
                | Self::Neonfy { .. }
                | Self::PixelSort { .. }
                | Self::Atkinson { .. }
                | Self::FloydSteinberg { .. }
                | Self::PaletteDither { .. }
        )
    }

    /// Inverse of [`Self::mode_id`], with neutral brightness/contrast.
    pub const fn from_mode_id(id: u32) -> Option<Self> {
        match id {
            0 => Some(Self::Invert),
            1 => Some(Self::Grayscale),
            2 => Some(Self::BrightnessContrast {
                brightness: 0.0,
                contrast: 0.0,
            }),
            3 => Some(Self::Sepia),
            4 => Some(Self::GaussianBlur { radius: 0.0 }),
            5 => Some(Self::Levels {
                black: 0.0,
                white: 1.0,
                gamma: 1.0,
            }),
            6 => Some(Self::Posterize {
                levels: POSTERIZE_DEFAULT_LEVELS,
            }),
            7 => Some(Self::Pixelate {
                size: PIXELATE_DEFAULT_SIZE,
            }),
            8 => Some(Self::EdgeDetect {
                strength: EDGE_STRENGTH_DEFAULT,
            }),
            9 => Some(Self::Threshold {
                level: THRESHOLD_LEVEL_DEFAULT,
            }),
            10 => Some(Self::Noise {
                amount: NOISE_DEFAULT_AMOUNT,
                monochrome: false,
            }),
            11 => Some(Self::Sharpen {
                amount: SHARPEN_DEFAULT_AMOUNT,
            }),
            12 => Some(Self::Emboss {
                amount: EMBOSS_DEFAULT_AMOUNT,
            }),
            13 => Some(Self::Curves {
                points: CURVES_IDENTITY,
            }),
            14 => Some(Self::Glow {
                radius: GLOW_RADIUS_DEFAULT,
                intensity: GLOW_INTENSITY_DEFAULT,
            }),
            15 => Some(Self::OilPaint {
                brush_size: OIL_PAINT_DEFAULT_BRUSH_SIZE,
            }),
            16 => Some(Self::MotionBlur {
                distance: MOTION_BLUR_DEFAULT_DISTANCE,
                angle: MOTION_BLUR_DEFAULT_ANGLE,
            }),
            17 => Some(Self::PencilSketch {
                strength: PENCIL_SKETCH_DEFAULT_STRENGTH,
            }),
            18 => Some(Self::HueSaturation {
                hue: 0.0,
                saturation: 0.0,
                lightness: 0.0,
            }),
            19 => Some(Self::Exposure { amount: 0.0 }),
            20 => Some(Self::TemperatureTint {
                temperature: 0.0,
                tint: 0.0,
            }),
            21 => Some(Self::Desaturate { amount: 0.0 }),
            22 => Some(Self::InvertAlpha),
            23 => Some(Self::AutoLevel),
            24 => Some(Self::Vignette {
                amount: VIGNETTE_DEFAULT_AMOUNT,
                radius: VIGNETTE_DEFAULT_RADIUS,
            }),
            25 => Some(Self::InkSketch {
                strength: INK_SKETCH_DEFAULT_STRENGTH,
            }),
            26 => Some(Self::Clouds {
                scale: CLOUDS_DEFAULT_SCALE,
                seed: 0,
            }),
            27 => Some(Self::DropShadow {
                offset_x: DROP_SHADOW_DEFAULT_OFFSET,
                offset_y: DROP_SHADOW_DEFAULT_OFFSET,
                radius: DROP_SHADOW_DEFAULT_RADIUS,
                opacity: DROP_SHADOW_DEFAULT_OPACITY,
                color: Rgba8::BLACK,
            }),
            28 => Some(Self::Outline {
                width: OUTLINE_DEFAULT_WIDTH,
                color: Rgba8::BLACK,
            }),
            29 => Some(Self::SharpenLaplacian {
                amount: LAPLACIAN_SHARPEN_DEFAULT_AMOUNT,
            }),
            30 => Some(Self::DirectionalEmboss {
                angle: DIRECTIONAL_EMBOSS_DEFAULT_ANGLE,
                strength: DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH,
            }),
            31 => Some(Self::RadialBlur {
                angle_degrees: RADIAL_BLUR_DEFAULT_ANGLE,
            }),
            32 => Some(Self::ZoomBlur {
                amount: ZOOM_BLUR_DEFAULT_AMOUNT,
            }),
            33 => Some(Self::Bulge {
                amount: BULGE_DEFAULT_AMOUNT,
            }),
            34 => Some(Self::Twist {
                angle_degrees: TWIST_DEFAULT_ANGLE,
            }),
            35 => Some(Self::BlackAndWhite {
                red: BLACK_AND_WHITE_DEFAULT_RED,
                green: BLACK_AND_WHITE_DEFAULT_GREEN,
                blue: BLACK_AND_WHITE_DEFAULT_BLUE,
            }),
            36 => Some(Self::MedianBlur {
                radius: MEDIAN_BLUR_DEFAULT_RADIUS,
            }),
            37 => Some(Self::SurfaceBlur {
                radius: SURFACE_BLUR_DEFAULT_RADIUS,
                threshold: SURFACE_BLUR_DEFAULT_THRESHOLD,
            }),
            38 => Some(Self::RedEyeRemoval {
                amount: RED_EYE_DEFAULT_AMOUNT,
            }),
            39 => Some(Self::FragmentBlur {
                fragments: FRAGMENT_BLUR_DEFAULT_FRAGMENTS,
                distance: FRAGMENT_BLUR_DEFAULT_DISTANCE,
                rotation_degrees: FRAGMENT_BLUR_DEFAULT_ROTATION,
            }),
            40 => Some(Self::Tile {
                tile_size: TILE_DEFAULT_SIZE,
                intensity: TILE_DEFAULT_INTENSITY,
                rotation_degrees: TILE_DEFAULT_ROTATION,
            }),
            41 => Some(Self::ColorBalance {
                cyan_red: 0.0,
                magenta_green: 0.0,
                yellow_blue: 0.0,
            }),
            42 => Some(Self::HighlightsShadows {
                highlights: 0.0,
                shadows: 0.0,
            }),
            43 => Some(Self::JuliaFractal {
                zoom: FRACTAL_DEFAULT_ZOOM,
                angle_degrees: JULIA_DEFAULT_ANGLE,
                iterations: JULIA_DEFAULT_ITERATIONS,
            }),
            44 => Some(Self::Mandelbrot {
                zoom: FRACTAL_DEFAULT_ZOOM,
                center_x: MANDELBROT_DEFAULT_CENTER_X,
                center_y: MANDELBROT_DEFAULT_CENTER_Y,
            }),
            45 => Some(Self::Lens { amount: 0.0 }),
            46 => Some(Self::Dents {
                scale: DENTS_DEFAULT_SCALE,
                depth: DENTS_DEFAULT_DEPTH,
            }),
            47 => Some(Self::Bevel {
                angle_degrees: BEVEL_DEFAULT_ANGLE,
                strength: BEVEL_DEFAULT_STRENGTH,
            }),
            48 => Some(Self::PolarInversion { amount: 0.0 }),
            49 => Some(Self::Soften { amount: 0.0 }),
            50 => Some(Self::ReduceNoise {
                radius: REDUCE_NOISE_DEFAULT_RADIUS,
                strength: REDUCE_NOISE_DEFAULT_STRENGTH,
            }),
            51 => Some(Self::Solarize {
                threshold: SOLARIZE_DEFAULT_THRESHOLD,
            }),
            52 => Some(Self::Vibrance {
                amount: VIBRANCE_DEFAULT_AMOUNT,
            }),
            53 => Some(Self::Colorize {
                hue: COLORIZE_DEFAULT_HUE,
                saturation: COLORIZE_DEFAULT_SATURATION,
                amount: COLORIZE_DEFAULT_AMOUNT,
            }),
            54 => Some(Self::Scanlines {
                spacing: SCANLINE_DEFAULT_SPACING,
                strength: SCANLINE_DEFAULT_STRENGTH,
            }),
            55 => Some(Self::ChromaticAberration {
                offset: CHROMATIC_DEFAULT_OFFSET,
            }),
            56 => Some(Self::FrostedGlass {
                radius: FROSTED_DEFAULT_RADIUS,
                seed: FROSTED_DEFAULT_SEED,
            }),
            57 => Some(Self::Wave {
                wavelength: WAVE_DEFAULT_WAVELENGTH,
                amplitude: WAVE_DEFAULT_AMPLITUDE,
            }),
            58 => Some(Self::Kaleidoscope {
                tile: KALEIDO_DEFAULT_TILE,
                amount: KALEIDO_DEFAULT_AMOUNT,
            }),
            59 => Some(Self::Halftone {
                cell: HALFTONE_DEFAULT_CELL,
                strength: HALFTONE_DEFAULT_STRENGTH,
            }),
            60 => Some(Self::Duotone {
                shadow_r: 0,
                shadow_g: 0,
                shadow_b: 0,
                highlight_r: 255,
                highlight_g: 96,
                highlight_b: 0,
                amount: DUOTONE_DEFAULT_AMOUNT,
            }),
            61 => Some(Self::Slice {
                band: SLICE_DEFAULT_BAND,
                amount: SLICE_DEFAULT_AMOUNT,
                seed: SLICE_DEFAULT_SEED,
            }),
            62 => Some(Self::Thermal {
                amount: THERMAL_DEFAULT_AMOUNT,
            }),
            63 => Some(Self::Mirror {
                axis: 0,
                amount: MIRROR_DEFAULT_AMOUNT,
            }),
            64 => Some(Self::Offset {
                dx: OFFSET_DEFAULT,
                dy: 0,
            }),
            65 => Some(Self::Shear {
                amount: SHEAR_DEFAULT,
            }),
            66 => Some(Self::Ripple {
                wavelength: RIPPLE_DEFAULT_WAVELENGTH,
                amplitude: RIPPLE_DEFAULT_AMPLITUDE,
            }),
            67 => Some(Self::Bayer {
                levels: BAYER_DEFAULT_LEVELS,
                amount: BAYER_DEFAULT_AMOUNT,
            }),
            68 => Some(Self::BlockShift {
                cell: BLOCK_DEFAULT_CELL,
                amount: BLOCK_DEFAULT_AMOUNT,
                seed: BLOCK_DEFAULT_SEED,
            }),
            69 => Some(Self::SplitTone {
                shadow_r: 20,
                shadow_g: 40,
                shadow_b: 90,
                highlight_r: 255,
                highlight_g: 210,
                highlight_b: 140,
                amount: SPLIT_TONE_DEFAULT_AMOUNT,
            }),
            70 => Some(Self::BleachBypass {
                amount: BLEACH_DEFAULT_AMOUNT,
            }),
            71 => Some(Self::Cyanotype {
                amount: CYANOTYPE_DEFAULT_AMOUNT,
            }),
            72 => Some(Self::NightVision {
                amount: NIGHT_DEFAULT_AMOUNT,
            }),
            73 => Some(Self::XdogInk {
                sigma: 1.2,
                tau: 0.98,
                epsilon: 0.0,
                phi: 8.0,
                paper: 0,
            }),
            74 => Some(Self::SobelLines {
                strength: 1.2,
                threshold: 0.12,
                paper: 0,
            }),
            75 => Some(Self::Hatching {
                angle: 45.0,
                spacing: 5.0,
                thickness: 1.2,
                density: 0.85,
                cross: 0,
            }),
            76 => Some(Self::Contour {
                levels: 5,
                thickness: 1,
            }),
            77 => Some(Self::GradientMap {
                positions: crate::recolor_effects::GRADIENT_MAP_DEFAULT_POSITIONS,
                colors: crate::recolor_effects::GRADIENT_MAP_DEFAULT_COLORS,
                amount: 1.0,
            }),
            78 => Some(Self::OklchTint {
                hue: crate::recolor_effects::OKLCH_DEFAULT_HUE,
                chroma: crate::recolor_effects::OKLCH_DEFAULT_CHROMA,
                neutral_threshold: crate::recolor_effects::OKLCH_DEFAULT_NEUTRAL_THRESHOLD,
                strength: crate::recolor_effects::OKLCH_DEFAULT_STRENGTH,
                neutrals_only: false,
            }),
            79 => Some(Self::PaletteMap {
                colors: crate::recolor_effects::PALETTE_MAP_DEFAULT_COLORS,
                softness: 0.25,
                strength: 0.0,
                preserve_luminance: true,
            }),
            80 => Some(Self::ColorTransfer {
                moments: [0.5, 0.0, 0.0, 1.0, 1.0, 1.0],
                preserve_luminance: true,
                strength: 0.0,
            }),
            81 => Some(Self::HistogramMatch {
                target_quantiles: crate::recolor_effects::IDENTITY_QUANTILES,
                preserve_luminance: false,
                strength: 0.0,
            }),
            82 => Some(Self::CubeLut {
                size: 2,
                table: [Rgba8::BLACK; crate::cube_lut::CUBE_LUT_TABLE_LEN],
                domain_min: [0.0; 3],
                domain_max: [1.0; 3],
                strength: 0.0,
            }),
            83 => Some(Self::SelectiveChroma {
                source_hue: 0.0,
                hue_width: 30.0,
                target_hue: 180.0,
                chroma_scale: 1.0,
                neutral_threshold: 0.02,
                strength: 0.0,
            }),
            84 => Some(Self::Neonfy {
                strength: NEONFY_DEFAULT_STRENGTH,
                whiteness: NEONFY_DEFAULT_WHITENESS,
                neonization: NEONFY_DEFAULT_NEONIZATION,
                cool_tint: NEONFY_DEFAULT_COOL_TINT,
                glow: NEONFY_DEFAULT_GLOW,
            }),
            85 => Some(Self::HighlightStreak {
                length: crate::glitch_effects::HIGHLIGHT_STREAK_DEFAULT_LENGTH,
                threshold: crate::glitch_effects::HIGHLIGHT_STREAK_DEFAULT_THRESHOLD,
                decay: crate::glitch_effects::HIGHLIGHT_STREAK_DEFAULT_DECAY,
                axis: crate::glitch_effects::HIGHLIGHT_STREAK_DEFAULT_AXIS,
            }),
            86 => Some(Self::PixelSort {
                lo: crate::glitch_effects::PIXEL_SORT_DEFAULT_LO,
                hi: crate::glitch_effects::PIXEL_SORT_DEFAULT_HI,
                direction: crate::glitch_effects::PIXEL_SORT_DEFAULT_DIRECTION,
                mode: crate::glitch_effects::PIXEL_SORT_DEFAULT_MODE,
                amount: crate::glitch_effects::PIXEL_SORT_DEFAULT_AMOUNT,
            }),
            87 => Some(Self::TrackingTear {
                band: crate::glitch_effects::TRACKING_DEFAULT_BAND,
                chance: crate::glitch_effects::TRACKING_DEFAULT_CHANCE,
                amount: crate::glitch_effects::TRACKING_DEFAULT_AMOUNT,
                bar: crate::glitch_effects::TRACKING_DEFAULT_BAR,
                skew: crate::glitch_effects::TRACKING_DEFAULT_SKEW,
                wrap: crate::glitch_effects::TRACKING_DEFAULT_WRAP,
                seed: crate::glitch_effects::TRACKING_DEFAULT_SEED,
            }),
            88 => Some(Self::RgbSplit {
                rx: crate::glitch_effects::RGB_SPLIT_DEFAULT_RX,
                ry: crate::glitch_effects::RGB_SPLIT_DEFAULT_RY,
                gx: crate::glitch_effects::RGB_SPLIT_DEFAULT_GX,
                gy: crate::glitch_effects::RGB_SPLIT_DEFAULT_GY,
                bx: crate::glitch_effects::RGB_SPLIT_DEFAULT_BX,
                by: crate::glitch_effects::RGB_SPLIT_DEFAULT_BY,
            }),
            89 => Some(Self::ChromaBleed {
                radius: crate::glitch_effects::CHROMA_BLEED_DEFAULT_RADIUS,
                subsample: crate::glitch_effects::CHROMA_BLEED_DEFAULT_SUBSAMPLE,
            }),
            90 => Some(Self::EchoTrail {
                dx: crate::glitch_effects::ECHO_DEFAULT_DX,
                dy: crate::glitch_effects::ECHO_DEFAULT_DY,
                count: crate::glitch_effects::ECHO_DEFAULT_COUNT,
                decay: crate::glitch_effects::ECHO_DEFAULT_DECAY,
            }),
            91 => Some(Self::EdgeDisplace {
                amount: crate::glitch_effects::EDGE_DISPLACE_DEFAULT_AMOUNT,
                threshold: crate::glitch_effects::EDGE_DISPLACE_DEFAULT_THRESHOLD,
                max_shift: crate::glitch_effects::EDGE_DISPLACE_DEFAULT_SHIFT,
                axis: crate::glitch_effects::EDGE_DISPLACE_DEFAULT_AXIS,
            }),
            92 => Some(Self::MacroblockCopy {
                cell: crate::glitch_effects::MACROBLOCK_DEFAULT_CELL,
                chance: crate::glitch_effects::MACROBLOCK_DEFAULT_CHANCE,
                amount: crate::glitch_effects::MACROBLOCK_DEFAULT_AMOUNT,
                seed: crate::glitch_effects::MACROBLOCK_DEFAULT_SEED,
            }),
            93 => Some(Self::BitCrush {
                shift_r: crate::glitch_effects::BITCRUSH_DEFAULT_SHIFT_R,
                shift_g: crate::glitch_effects::BITCRUSH_DEFAULT_SHIFT_G,
                shift_b: crate::glitch_effects::BITCRUSH_DEFAULT_SHIFT_B,
                mask: crate::glitch_effects::BITCRUSH_DEFAULT_MASK,
                xor_x: crate::glitch_effects::BITCRUSH_DEFAULT_XOR_X,
                xor_y: crate::glitch_effects::BITCRUSH_DEFAULT_XOR_Y,
                amount: crate::glitch_effects::BITCRUSH_DEFAULT_AMOUNT,
            }),
            94 => Some(Self::SignalDropout {
                chance: crate::glitch_effects::DROPOUT_DEFAULT_CHANCE,
                max_bars: crate::glitch_effects::DROPOUT_DEFAULT_BARS,
                max_width: crate::glitch_effects::DROPOUT_DEFAULT_WIDTH,
                mode: crate::glitch_effects::DROPOUT_DEFAULT_MODE,
                seed: crate::glitch_effects::DROPOUT_DEFAULT_SEED,
                axis: 0,
            }),
            95 => Some(Self::Atkinson {
                threshold: 0.5,
                amount: 1.0,
                color: false,
            }),
            96 => Some(Self::FloydSteinberg {
                threshold: 0.5,
                amount: 1.0,
                color: false,
            }),
            97 => Some(Self::PaletteDither {
                kernel: 0,
                amount: 1.0,
                palette: 0,
            }),
            98 => Some(Self::BlueNoise {
                levels: 2,
                amount: 1.0,
                color: false,
            }),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Invert => "Invert",
            Self::Atkinson { .. } => "Atkinson Dither",
            Self::FloydSteinberg { .. } => "Floyd–Steinberg",
            Self::PaletteDither { .. } => "Palette Dither",
            Self::BlueNoise { .. } => "Blue-Noise Dither",
            Self::Grayscale => "Grayscale",
            Self::BrightnessContrast { .. } => "Brightness/Contrast",
            Self::Sepia => "Sepia",
            Self::GaussianBlur { .. } => "Gaussian Blur",
            Self::Levels { .. } => "Levels",
            Self::Posterize { .. } => "Posterize",
            Self::Pixelate { .. } => "Pixelate",
            Self::EdgeDetect { .. } => "Edge Detect",
            Self::Threshold { .. } => "Threshold",
            Self::Noise { .. } => "Noise",
            Self::Sharpen { .. } => "Sharpen",
            Self::Emboss { .. } => "Emboss",
            Self::Curves { .. } => "Curves",
            Self::Glow { .. } => "Glow",
            Self::OilPaint { .. } => "Oil Paint",
            Self::MotionBlur { .. } => "Motion Blur",
            Self::PencilSketch { .. } => "Pencil Sketch",
            Self::HueSaturation { .. } => "Hue/Saturation",
            Self::Exposure { .. } => "Exposure",
            Self::TemperatureTint { .. } => "Temperature/Tint",
            Self::Desaturate { .. } => "Desaturate",
            Self::InvertAlpha => "Invert Alpha",
            Self::AutoLevel => "Auto Level",
            Self::Vignette { .. } => "Vignette",
            Self::InkSketch { .. } => "Ink Sketch",
            Self::Clouds { .. } => "Clouds",
            Self::DropShadow { .. } => "Drop Shadow",
            Self::Outline { .. } => "Outline",
            Self::SharpenLaplacian { .. } => "Sharpen (Laplacian)",
            Self::DirectionalEmboss { .. } => "Emboss (Directional)",
            Self::RadialBlur { .. } => "Radial Blur",
            Self::ZoomBlur { .. } => "Zoom Blur",
            Self::Bulge { .. } => "Bulge",
            Self::Twist { .. } => "Twist",
            Self::BlackAndWhite { .. } => "Black & White",
            Self::MedianBlur { .. } => "Median Blur",
            Self::SurfaceBlur { .. } => "Surface Blur",
            Self::RedEyeRemoval { .. } => "Red Eye Removal",
            Self::FragmentBlur { .. } => "Fragment Blur",
            Self::Tile { .. } => "Tile",
            Self::ColorBalance { .. } => "Color Balance",
            Self::HighlightsShadows { .. } => "Highlights & Shadows",
            Self::JuliaFractal { .. } => "Julia Fractal",
            Self::Mandelbrot { .. } => "Mandelbrot",
            Self::Lens { .. } => "Lens",
            Self::Dents { .. } => "Dents",
            Self::Bevel { .. } => "Bevel",
            Self::PolarInversion { .. } => "Polar Inversion",
            Self::Soften { .. } => "Soften",
            Self::ReduceNoise { .. } => "Reduce Noise",
            Self::Solarize { .. } => "Solarize",
            Self::Vibrance { .. } => "Vibrance",
            Self::Colorize { .. } => "Colorize",
            Self::Scanlines { .. } => "Scanlines",
            Self::ChromaticAberration { .. } => "Chromatic Aberration",
            Self::FrostedGlass { .. } => "Frosted Glass",
            Self::Wave { .. } => "Wave",
            Self::Kaleidoscope { .. } => "Kaleidoscope",
            Self::Halftone { .. } => "Halftone",
            Self::Duotone { .. } => "Duotone",
            Self::Slice { .. } => "Slice",
            Self::Thermal { .. } => "Thermal",
            Self::Mirror { .. } => "Mirror",
            Self::Offset { .. } => "Offset",
            Self::Shear { .. } => "Shear",
            Self::Ripple { .. } => "Ripple",
            Self::Bayer { .. } => "Bayer",
            Self::BlockShift { .. } => "Block Shift",
            Self::SplitTone { .. } => "Split Tone",
            Self::BleachBypass { .. } => "Bleach Bypass",
            Self::Cyanotype { .. } => "Cyanotype",
            Self::NightVision { .. } => "Night Vision",
            Self::XdogInk { .. } => "XDoG Ink",
            Self::SobelLines { .. } => "Sobel Lines",
            Self::Hatching { .. } => "Hatching",
            Self::Contour { .. } => "Contour",
            Self::GradientMap { .. } => "Gradient Map",
            Self::OklchTint { .. } => "OkLCh Tint",
            Self::PaletteMap { .. } => "Palette Map",
            Self::ColorTransfer { .. } => "Color Transfer",
            Self::HistogramMatch { .. } => "Histogram Match",
            Self::CubeLut { .. } => "3D LUT (.cube)",
            Self::SelectiveChroma { .. } => "Selective Hue/Chroma",
            Self::Neonfy { .. } => "Neonfy",
            Self::HighlightStreak { .. } => "Highlight Streak",
            Self::PixelSort { .. } => "Pixel Sort",
            Self::TrackingTear { .. } => "Tracking Tear",
            Self::RgbSplit { .. } => "RGB Split",
            Self::ChromaBleed { .. } => "Chroma Bleed",
            Self::EchoTrail { .. } => "Echo Trail",
            Self::EdgeDisplace { .. } => "Edge Displace",
            Self::MacroblockCopy { .. } => "Macroblock Copy",
            Self::BitCrush { .. } => "Bit Crush",
            Self::SignalDropout { .. } => "Signal Dropout",
        }
    }

    /// Clamped copy of the spec: parameters are limited to `[-1, 1]`, NaN
    /// becomes `0` and infinities saturate. Other variants are unchanged.
    pub fn sanitized(&self) -> Self {
        match *self {
            Self::BrightnessContrast {
                brightness,
                contrast,
            } => Self::BrightnessContrast {
                brightness: clamp_unit_signed(brightness),
                contrast: clamp_unit_signed(contrast),
            },
            Self::GaussianBlur { radius } => Self::GaussianBlur {
                radius: sanitize_gaussian_radius(radius),
            },
            Self::Glow { radius, intensity } => Self::Glow {
                radius: sanitize_gaussian_radius(radius),
                intensity: sanitize_glow_intensity(intensity),
            },
            Self::OilPaint { brush_size } => Self::OilPaint {
                brush_size: sanitize_oil_brush_size(brush_size),
            },
            Self::MotionBlur { distance, angle } => Self::MotionBlur {
                distance: sanitize_motion_blur_distance(distance),
                angle: sanitize_motion_blur_angle(angle),
            },
            Self::PencilSketch { strength } => Self::PencilSketch {
                strength: sanitize_pencil_sketch_strength(strength),
            },
            Self::HueSaturation {
                hue,
                saturation,
                lightness,
            } => Self::HueSaturation {
                hue: sanitize_hue(hue),
                saturation: clamp_unit_signed(saturation),
                lightness: clamp_unit_signed(lightness),
            },
            Self::Exposure { amount } => Self::Exposure {
                amount: sanitize_exposure_amount(amount),
            },
            Self::TemperatureTint { temperature, tint } => Self::TemperatureTint {
                temperature: sanitize_temperature_tint(temperature),
                tint: sanitize_temperature_tint(tint),
            },
            Self::Desaturate { amount } => Self::Desaturate {
                amount: sanitize_desaturate_amount(amount),
            },
            Self::InvertAlpha => Self::InvertAlpha,
            Self::AutoLevel => Self::AutoLevel,
            Self::Vignette { amount, radius } => Self::Vignette {
                amount: sanitize_vignette_amount(amount),
                radius: sanitize_vignette_radius(radius),
            },
            Self::InkSketch { strength } => Self::InkSketch {
                strength: sanitize_ink_sketch_strength(strength),
            },
            Self::Clouds { scale, seed } => Self::Clouds {
                scale: sanitize_clouds_scale(scale),
                seed,
            },
            Self::DropShadow {
                offset_x,
                offset_y,
                radius,
                opacity,
                color,
            } => Self::DropShadow {
                offset_x: sanitize_drop_shadow_offset(offset_x),
                offset_y: sanitize_drop_shadow_offset(offset_y),
                radius: sanitize_gaussian_radius(radius),
                opacity: sanitize_drop_shadow_opacity(opacity),
                color,
            },
            Self::Outline { width, color } => Self::Outline {
                width: sanitize_outline_width(width),
                color,
            },
            Self::SharpenLaplacian { amount } => Self::SharpenLaplacian {
                amount: sanitize_laplacian_sharpen_amount(amount),
            },
            Self::DirectionalEmboss { angle, strength } => Self::DirectionalEmboss {
                angle: sanitize_directional_emboss_angle(angle),
                strength: sanitize_directional_emboss_strength(strength),
            },
            Self::RadialBlur { angle_degrees } => Self::RadialBlur {
                angle_degrees: sanitize_radial_blur_angle(angle_degrees),
            },
            Self::ZoomBlur { amount } => Self::ZoomBlur {
                amount: sanitize_zoom_blur_amount(amount),
            },
            Self::Bulge { amount } => Self::Bulge {
                amount: sanitize_bulge_amount(amount),
            },
            Self::Twist { angle_degrees } => Self::Twist {
                angle_degrees: sanitize_twist_angle(angle_degrees),
            },
            Self::BlackAndWhite { red, green, blue } => Self::BlackAndWhite {
                red: sanitize_black_and_white_weight(red, BLACK_AND_WHITE_DEFAULT_RED),
                green: sanitize_black_and_white_weight(green, BLACK_AND_WHITE_DEFAULT_GREEN),
                blue: sanitize_black_and_white_weight(blue, BLACK_AND_WHITE_DEFAULT_BLUE),
            },
            Self::MedianBlur { radius } => Self::MedianBlur {
                radius: sanitize_median_blur_radius(radius),
            },
            Self::SurfaceBlur { radius, threshold } => Self::SurfaceBlur {
                radius: sanitize_surface_blur_radius(radius),
                threshold,
            },
            Self::RedEyeRemoval { amount } => Self::RedEyeRemoval {
                amount: sanitize_red_eye_amount(amount),
            },
            Self::FragmentBlur {
                fragments,
                distance,
                rotation_degrees,
            } => Self::FragmentBlur {
                fragments: sanitize_fragment_blur_count(fragments),
                distance: sanitize_fragment_blur_distance(distance),
                rotation_degrees: sanitize_fragment_blur_rotation(rotation_degrees),
            },
            Self::Tile {
                tile_size,
                intensity,
                rotation_degrees,
            } => Self::Tile {
                tile_size: sanitize_tile_size(tile_size),
                intensity: sanitize_tile_intensity(intensity),
                rotation_degrees: sanitize_tile_rotation(rotation_degrees),
            },
            Self::ColorBalance {
                cyan_red,
                magenta_green,
                yellow_blue,
            } => Self::ColorBalance {
                cyan_red: clamp_unit_signed(cyan_red),
                magenta_green: clamp_unit_signed(magenta_green),
                yellow_blue: clamp_unit_signed(yellow_blue),
            },
            Self::HighlightsShadows {
                highlights,
                shadows,
            } => Self::HighlightsShadows {
                highlights: clamp_unit_signed(highlights),
                shadows: clamp_unit_signed(shadows),
            },
            Self::JuliaFractal {
                zoom,
                angle_degrees,
                iterations,
            } => Self::JuliaFractal {
                zoom: sanitize_fractal_zoom(zoom),
                angle_degrees: sanitize_julia_angle(angle_degrees),
                iterations: sanitize_julia_iterations(iterations),
            },
            Self::Mandelbrot {
                zoom,
                center_x,
                center_y,
            } => Self::Mandelbrot {
                zoom: sanitize_fractal_zoom(zoom),
                center_x: sanitize_mandelbrot_center_x(center_x),
                center_y: sanitize_mandelbrot_center_y(center_y),
            },
            Self::Lens { amount } => Self::Lens {
                amount: sanitize_lens_amount(amount),
            },
            Self::Dents { scale, depth } => Self::Dents {
                scale: sanitize_dents_scale(scale),
                depth: sanitize_dents_depth(depth),
            },
            Self::Bevel {
                angle_degrees,
                strength,
            } => Self::Bevel {
                angle_degrees: sanitize_bevel_angle(angle_degrees),
                strength: sanitize_bevel_strength(strength),
            },
            Self::PolarInversion { amount } => Self::PolarInversion {
                amount: sanitize_polar_inversion_amount(amount),
            },
            Self::Soften { amount } => Self::Soften {
                amount: sanitize_soften_amount(amount),
            },
            Self::ReduceNoise { radius, strength } => Self::ReduceNoise {
                radius: sanitize_reduce_noise_radius(radius),
                strength: sanitize_reduce_noise_strength(strength),
            },
            Self::Solarize { threshold } => Self::Solarize {
                threshold: sanitize_solarize_threshold(threshold),
            },
            Self::Vibrance { amount } => Self::Vibrance {
                amount: sanitize_vibrance_amount(amount),
            },
            Self::Colorize {
                hue,
                saturation,
                amount,
            } => Self::Colorize {
                hue: sanitize_colorize_hue(hue),
                saturation: sanitize_colorize_saturation(saturation),
                amount: sanitize_colorize_amount(amount),
            },
            Self::Scanlines { spacing, strength } => Self::Scanlines {
                spacing: sanitize_scanline_spacing(spacing),
                strength: sanitize_scanline_strength(strength),
            },
            Self::ChromaticAberration { offset } => Self::ChromaticAberration {
                offset: sanitize_chromatic_offset(offset),
            },
            Self::FrostedGlass { radius, seed } => Self::FrostedGlass {
                radius: sanitize_frosted_radius(radius),
                seed,
            },
            Self::Wave {
                wavelength,
                amplitude,
            } => Self::Wave {
                wavelength: sanitize_wave_wavelength(wavelength),
                amplitude: sanitize_wave_amplitude(amplitude),
            },
            Self::Kaleidoscope { tile, amount } => Self::Kaleidoscope {
                tile: sanitize_kaleido_tile(tile),
                amount: sanitize_blend_amount(amount),
            },
            Self::Halftone { cell, strength } => Self::Halftone {
                cell: sanitize_halftone_cell(cell),
                strength: sanitize_blend_amount(strength),
            },
            Self::Duotone {
                shadow_r,
                shadow_g,
                shadow_b,
                highlight_r,
                highlight_g,
                highlight_b,
                amount,
            } => Self::Duotone {
                shadow_r,
                shadow_g,
                shadow_b,
                highlight_r,
                highlight_g,
                highlight_b,
                amount: sanitize_blend_amount(amount),
            },
            Self::Slice { band, amount, seed } => Self::Slice {
                band: sanitize_slice_band(band),
                amount: sanitize_slice_amount(amount),
                seed,
            },
            Self::Thermal { amount } => Self::Thermal {
                amount: sanitize_blend_amount(amount),
            },
            Self::Mirror { axis, amount } => Self::Mirror {
                axis: sanitize_mirror_axis(axis),
                amount: sanitize_blend_amount(amount),
            },
            Self::Offset { dx, dy } => Self::Offset {
                dx: sanitize_offset(dx),
                dy: sanitize_offset(dy),
            },
            Self::Shear { amount } => Self::Shear {
                amount: sanitize_shear(amount),
            },
            Self::Ripple {
                wavelength,
                amplitude,
            } => Self::Ripple {
                wavelength: sanitize_ripple_wavelength(wavelength),
                amplitude: sanitize_ripple_amplitude(amplitude),
            },
            Self::Bayer { levels, amount } => Self::Bayer {
                levels: sanitize_bayer_levels(levels),
                amount: sanitize_blend_amount(amount),
            },
            Self::BlockShift { cell, amount, seed } => Self::BlockShift {
                cell: sanitize_block_cell(cell),
                amount: sanitize_block_amount(amount),
                seed,
            },
            Self::SplitTone {
                shadow_r,
                shadow_g,
                shadow_b,
                highlight_r,
                highlight_g,
                highlight_b,
                amount,
            } => Self::SplitTone {
                shadow_r,
                shadow_g,
                shadow_b,
                highlight_r,
                highlight_g,
                highlight_b,
                amount: sanitize_blend_amount(amount),
            },
            Self::BleachBypass { amount } => Self::BleachBypass {
                amount: sanitize_blend_amount(amount),
            },
            Self::Cyanotype { amount } => Self::Cyanotype {
                amount: sanitize_blend_amount(amount),
            },
            Self::NightVision { amount } => Self::NightVision {
                amount: sanitize_blend_amount(amount),
            },
            Self::XdogInk {
                sigma,
                tau,
                epsilon,
                phi,
                paper,
            } => Self::XdogInk {
                sigma: clamp_finite(sigma, 0.4, 6.0, 1.2),
                tau: clamp_finite(tau, 0.8, 1.0, 0.98),
                epsilon: clamp_finite(epsilon, -0.05, 0.1, 0.0),
                phi: clamp_finite(phi, 0.5, 20.0, 8.0),
                paper: if paper == 0 { 0 } else { 1 },
            },
            Self::SobelLines {
                strength,
                threshold,
                paper,
            } => Self::SobelLines {
                strength: clamp_finite(strength, 0.0, 4.0, 1.2),
                threshold: clamp_finite(threshold, 0.0, 1.0, 0.12),
                paper: if paper == 0 { 0 } else { 1 },
            },
            Self::Hatching {
                angle,
                spacing,
                thickness,
                density,
                cross,
            } => Self::Hatching {
                angle: clamp_finite(angle, -180.0, 180.0, 45.0),
                spacing: clamp_finite(spacing, 2.0, 16.0, 5.0),
                thickness: clamp_finite(thickness, 1.0, 3.0, 1.2),
                density: clamp_finite(density, 0.0, 1.0, 0.85),
                cross: if cross == 0 { 0 } else { 1 },
            },
            Self::Contour { levels, thickness } => Self::Contour {
                levels: levels.clamp(2, 12),
                thickness: thickness.clamp(1, 3),
            },
            Self::GradientMap {
                positions,
                colors,
                amount,
            } => Self::GradientMap {
                positions: crate::recolor_effects::sanitize_gradient_positions(positions),
                colors: colors.map(|color| color.with_alpha(255)),
                amount: sanitize_blend_amount(amount),
            },
            Self::OklchTint {
                hue,
                chroma,
                neutral_threshold,
                strength,
                neutrals_only,
            } => Self::OklchTint {
                hue: crate::recolor_effects::sanitize_oklch_hue(hue),
                chroma: crate::recolor_effects::sanitize_oklch_chroma(chroma),
                neutral_threshold: crate::recolor_effects::sanitize_oklch_neutral_threshold(
                    neutral_threshold,
                ),
                strength: crate::recolor_effects::sanitize_oklch_strength(strength),
                neutrals_only,
            },
            Self::PaletteMap {
                colors,
                softness,
                strength,
                preserve_luminance,
            } => Self::PaletteMap {
                colors: colors.map(|color| color.with_alpha(255)),
                softness: if softness.is_finite() {
                    softness.clamp(0.0, 1.0)
                } else {
                    0.25
                },
                strength: crate::recolor_effects::sanitize_oklch_strength(strength),
                preserve_luminance,
            },
            Self::ColorTransfer {
                moments,
                preserve_luminance,
                strength,
            } => Self::ColorTransfer {
                moments: moments.map(|value| if value.is_finite() { value } else { 0.0 }),
                preserve_luminance,
                strength: crate::recolor_effects::sanitize_oklch_strength(strength),
            },
            Self::HistogramMatch {
                target_quantiles,
                preserve_luminance,
                strength,
            } => Self::HistogramMatch {
                target_quantiles,
                preserve_luminance,
                strength: crate::recolor_effects::sanitize_oklch_strength(strength),
            },
            Self::CubeLut {
                size,
                table,
                domain_min,
                domain_max,
                strength,
            } => Self::CubeLut {
                size: size.clamp(2, crate::cube_lut::CUBE_LUT_MAX_SIZE as u8),
                table,
                domain_min: domain_min.map(|value| if value.is_finite() { value } else { 0.0 }),
                domain_max: domain_max.map(|value| if value.is_finite() { value } else { 1.0 }),
                strength: crate::recolor_effects::sanitize_oklch_strength(strength),
            },
            Self::SelectiveChroma {
                source_hue,
                hue_width,
                target_hue,
                chroma_scale,
                neutral_threshold,
                strength,
            } => Self::SelectiveChroma {
                source_hue: crate::recolor_effects::sanitize_oklch_hue(source_hue),
                hue_width: if hue_width.is_finite() {
                    hue_width.clamp(1.0, 180.0)
                } else {
                    30.0
                },
                target_hue: crate::recolor_effects::sanitize_oklch_hue(target_hue),
                chroma_scale: if chroma_scale.is_finite() {
                    chroma_scale.clamp(0.0, 2.0)
                } else {
                    1.0
                },
                neutral_threshold: crate::recolor_effects::sanitize_oklch_neutral_threshold(
                    neutral_threshold,
                ),
                strength: crate::recolor_effects::sanitize_oklch_strength(strength),
            },
            Self::Neonfy {
                strength,
                whiteness,
                neonization,
                cool_tint,
                glow,
            } => Self::Neonfy {
                strength: sanitize_blend_amount(strength),
                whiteness: sanitize_blend_amount(whiteness),
                neonization: sanitize_neonfy_extended(neonization),
                cool_tint: sanitize_blend_amount(cool_tint),
                glow: sanitize_neonfy_extended(glow),
            },
            Self::HighlightStreak {
                length,
                threshold,
                decay,
                axis,
            } => Self::HighlightStreak {
                length: crate::glitch_effects::sanitize_highlight_length(length),
                threshold,
                decay,
                axis: crate::glitch_effects::sanitize_highlight_axis(axis),
            },
            Self::PixelSort {
                lo,
                hi,
                direction,
                mode,
                amount,
            } => {
                let (lo, hi) = crate::glitch_effects::sanitize_pixel_sort_window(lo, hi);
                Self::PixelSort {
                    lo,
                    hi,
                    direction: crate::glitch_effects::sanitize_pixel_sort_direction(direction),
                    mode: crate::glitch_effects::sanitize_pixel_sort_mode(mode),
                    amount: sanitize_blend_amount(amount),
                }
            }
            Self::TrackingTear {
                band,
                chance,
                amount,
                bar,
                skew,
                wrap,
                seed,
            } => Self::TrackingTear {
                band: crate::glitch_effects::sanitize_tracking_band(band),
                chance,
                amount: crate::glitch_effects::sanitize_tracking_amount(amount),
                bar: crate::glitch_effects::sanitize_tracking_bar(bar),
                skew: crate::glitch_effects::sanitize_tracking_skew(skew),
                wrap: crate::glitch_effects::sanitize_tracking_wrap(wrap),
                seed,
            },
            Self::RgbSplit {
                rx,
                ry,
                gx,
                gy,
                bx,
                by,
            } => Self::RgbSplit {
                rx: crate::glitch_effects::sanitize_rgb_split(rx),
                ry: crate::glitch_effects::sanitize_rgb_split(ry),
                gx: crate::glitch_effects::sanitize_rgb_split(gx),
                gy: crate::glitch_effects::sanitize_rgb_split(gy),
                bx: crate::glitch_effects::sanitize_rgb_split(bx),
                by: crate::glitch_effects::sanitize_rgb_split(by),
            },
            Self::ChromaBleed { radius, subsample } => Self::ChromaBleed {
                radius: crate::glitch_effects::sanitize_chroma_radius(radius),
                subsample: crate::glitch_effects::sanitize_chroma_subsample(subsample),
            },
            Self::EchoTrail {
                dx,
                dy,
                count,
                decay,
            } => Self::EchoTrail {
                dx: crate::glitch_effects::sanitize_echo_offset(dx),
                dy: crate::glitch_effects::sanitize_echo_offset(dy),
                count: crate::glitch_effects::sanitize_echo_count(count),
                decay,
            },
            Self::EdgeDisplace {
                amount,
                threshold,
                max_shift,
                axis,
            } => Self::EdgeDisplace {
                amount: crate::glitch_effects::sanitize_edge_amount(amount),
                threshold,
                max_shift: crate::glitch_effects::sanitize_edge_shift(max_shift),
                axis: crate::glitch_effects::sanitize_edge_axis(axis),
            },
            Self::MacroblockCopy {
                cell,
                chance,
                amount,
                seed,
            } => Self::MacroblockCopy {
                cell: crate::glitch_effects::sanitize_macro_cell(cell),
                chance,
                amount: crate::glitch_effects::sanitize_macro_amount(amount),
                seed,
            },
            Self::BitCrush {
                shift_r,
                shift_g,
                shift_b,
                mask,
                xor_x,
                xor_y,
                amount,
            } => Self::BitCrush {
                shift_r: crate::glitch_effects::sanitize_bit_shift(shift_r),
                shift_g: crate::glitch_effects::sanitize_bit_shift(shift_g),
                shift_b: crate::glitch_effects::sanitize_bit_shift(shift_b),
                mask,
                xor_x,
                xor_y,
                amount: sanitize_blend_amount(amount),
            },
            Self::SignalDropout {
                chance,
                max_bars,
                max_width,
                mode,
                seed,
                axis,
            } => Self::SignalDropout {
                chance,
                max_bars: crate::glitch_effects::sanitize_dropout_bars(max_bars),
                max_width: crate::glitch_effects::sanitize_dropout_width(max_width),
                mode: crate::glitch_effects::sanitize_dropout_mode(mode),
                seed,
                axis: crate::glitch_effects::sanitize_dropout_axis(axis),
            },
            Self::Atkinson {
                threshold,
                amount,
                color,
            } => Self::Atkinson {
                threshold: if threshold.is_finite() {
                    threshold.clamp(0.0, 1.0)
                } else {
                    0.5
                },
                amount: if amount.is_finite() {
                    amount.clamp(0.0, 1.0)
                } else {
                    1.0
                },
                color,
            },
            Self::FloydSteinberg {
                threshold,
                amount,
                color,
            } => Self::FloydSteinberg {
                threshold: if threshold.is_finite() {
                    threshold.clamp(0.0, 1.0)
                } else {
                    0.5
                },
                amount: if amount.is_finite() {
                    amount.clamp(0.0, 1.0)
                } else {
                    1.0
                },
                color,
            },
            Self::PaletteDither {
                kernel,
                amount,
                palette,
            } => Self::PaletteDither {
                kernel: kernel.min(1),
                amount: if amount.is_finite() {
                    amount.clamp(0.0, 1.0)
                } else {
                    1.0
                },
                palette: palette.min(1),
            },
            Self::BlueNoise {
                levels,
                amount,
                color,
            } => Self::BlueNoise {
                levels: levels.clamp(2, 4),
                amount: if amount.is_finite() {
                    amount.clamp(0.0, 1.0)
                } else {
                    1.0
                },
                color,
            },
            Self::Levels {
                black,
                white,
                gamma,
            } => {
                let (black, white, gamma) = sanitize_levels(black, white, gamma);
                Self::Levels {
                    black,
                    white,
                    gamma,
                }
            }
            Self::Posterize { levels } => Self::Posterize {
                levels: sanitize_posterize_levels(levels),
            },
            Self::Pixelate { size } => Self::Pixelate {
                size: sanitize_pixelate_size(size),
            },
            Self::EdgeDetect { strength } => Self::EdgeDetect {
                strength: sanitize_edge_strength(strength),
            },
            Self::Threshold { level } => Self::Threshold {
                level: sanitize_threshold_level(level),
            },
            Self::Noise { amount, monochrome } => Self::Noise {
                amount: sanitize_noise_amount(amount),
                monochrome,
            },
            Self::Sharpen { amount } => Self::Sharpen {
                amount: sanitize_sharpen_amount(amount),
            },
            Self::Emboss { amount } => Self::Emboss {
                amount: sanitize_emboss_amount(amount),
            },
            other => other,
        }
    }

    /// `true` when the effect provably leaves every pixel unchanged, so the UI
    /// can skip a no-op history entry. Only a zero brightness/contrast pair
    /// qualifies.
    pub fn is_identity(&self) -> bool {
        match self.sanitized() {
            Self::BrightnessContrast {
                brightness,
                contrast,
            } => brightness == 0.0 && contrast == 0.0,
            Self::GaussianBlur { radius } => radius <= 0.0,
            Self::Levels {
                black,
                white,
                gamma,
            } => black == 0.0 && white == 1.0 && gamma == 1.0,
            // `levels` is clamped to 2..=32, which always quantizes. A
            // hypothetical `levels >= 256` would be an identity, but it is
            // unreachable by design.
            Self::Posterize { .. } => false,
            // Size 0/1 canonicalizes to 1 and leaves the pixels untouched.
            Self::Pixelate { size } => size <= 1,
            // strength 0 yields an all-black Sobel result, not the original.
            Self::EdgeDetect { .. } => false,
            // Threshold always rewrites pixels to black/white.
            Self::Threshold { .. } => false,
            // Amount 0 leaves the pixels untouched for all three.
            Self::Noise { amount, .. } => amount <= 0.0,
            Self::Sharpen { amount } => amount <= 0.0,
            Self::Emboss { amount } => amount <= 0.0,
            Self::Curves { points } => points == CURVES_IDENTITY,
            Self::Glow { radius, intensity } => radius <= 0.0 || intensity <= 0.0,
            // Kuwahara always smooths: brush size 1 is a 3x3 window, never a
            // parameter-level identity.
            Self::OilPaint { .. } => false,
            // `round(distance) == 0` means the tap set is just the centre pixel.
            Self::MotionBlur { distance, .. } => distance < 0.5,
            // Pencil sketch always rewrites the image (strength 0 = white).
            Self::PencilSketch { .. } => false,
            Self::HueSaturation {
                hue,
                saturation,
                lightness,
            } => hue == 0.0 && saturation == 0.0 && lightness == 0.0,
            Self::Exposure { amount } => amount == 0.0,
            Self::TemperatureTint { temperature, tint } => temperature == 0.0 && tint == 0.0,
            Self::Desaturate { amount } => amount == 0.0,
            // Inverting alpha always changes opaque/transparent pixels.
            Self::InvertAlpha => false,
            // Auto-level is data-dependent (flat images stay unchanged), but it
            // has no parameters, so it is never a parameter-level identity.
            Self::AutoLevel => false,
            Self::Vignette { amount, .. } => amount == 0.0,
            Self::InkSketch { strength } => strength <= 0.0,
            // Clouds always replaces the RGB content deterministically.
            Self::Clouds { .. } => false,
            Self::DropShadow {
                radius, opacity, ..
            } => radius < 0.5 && opacity <= 0.0,
            // Width 0 is clamped to 1, so an outline always draws.
            Self::Outline { .. } => false,
            Self::SharpenLaplacian { amount } => amount <= 0.0,
            // Directional emboss always writes grey (strength 0 = grey 128).
            Self::DirectionalEmboss { .. } => false,
            Self::RadialBlur { angle_degrees } => angle_degrees <= 0.0,
            Self::ZoomBlur { amount } => amount <= 0.0,
            Self::Bulge { amount } => amount == 0.0,
            Self::Twist { angle_degrees } => angle_degrees == 0.0,
            // Both always rewrite the image (data-dependent no-ops aside).
            Self::BlackAndWhite { .. } => false,
            Self::MedianBlur { .. } => false,
            Self::SurfaceBlur { .. } => false,
            Self::RedEyeRemoval { amount } => amount <= 0.0,
            Self::FragmentBlur { distance, .. } => distance <= 0.0,
            // Intensity 0 produces no displacement; NaN -> 8 is not identity.
            Self::Tile { intensity, .. } => intensity == 0.0,
            Self::ColorBalance {
                cyan_red,
                magenta_green,
                yellow_blue,
            } => cyan_red == 0.0 && magenta_green == 0.0 && yellow_blue == 0.0,
            Self::HighlightsShadows {
                highlights,
                shadows,
            } => highlights == 0.0 && shadows == 0.0,
            // Render effects always replace the image content.
            Self::JuliaFractal { .. } => false,
            Self::Mandelbrot { .. } => false,
            Self::Lens { amount } => amount == 0.0,
            Self::Dents { depth, .. } => depth == 0.0,
            Self::Bevel { strength, .. } => strength == 0.0,
            Self::PolarInversion { amount } => amount == 0.0,
            Self::Soften { amount } => amount == 0.0,
            Self::ReduceNoise { strength, .. } => strength <= 0.0,
            Self::Solarize { threshold } => sanitize_solarize_threshold(threshold) >= 1.0,
            Self::Vibrance { amount } => sanitize_vibrance_amount(amount) == 0.0,
            Self::Colorize { amount, .. } => sanitize_colorize_amount(amount) == 0.0,
            Self::Scanlines { strength, .. } => sanitize_scanline_strength(strength) <= 0.0,
            Self::ChromaticAberration { offset } => sanitize_chromatic_offset(offset) == 0.0,
            Self::FrostedGlass { radius, .. } => sanitize_frosted_radius(radius) == 0,
            Self::Wave { amplitude, .. } => amplitude == 0,
            Self::Kaleidoscope { amount, .. }
            | Self::Halftone {
                strength: amount, ..
            } => blend_amount_byte(amount) == 0,
            Self::Duotone { amount, .. }
            | Self::Thermal { amount }
            | Self::GradientMap { amount, .. } => blend_amount_byte(amount) == 0,
            Self::OklchTint { strength, .. }
            | Self::PaletteMap { strength, .. }
            | Self::ColorTransfer { strength, .. }
            | Self::HistogramMatch { strength, .. }
            | Self::CubeLut { strength, .. }
            | Self::SelectiveChroma { strength, .. }
            | Self::Neonfy { strength, .. } => {
                crate::recolor_effects::sanitize_oklch_strength(strength) == 0.0
            }
            Self::Slice { amount, .. } => amount == 0,
            Self::Mirror { amount, .. }
            | Self::Bayer { amount, .. }
            | Self::Atkinson { amount, .. }
            | Self::FloydSteinberg { amount, .. }
            | Self::PaletteDither { amount, .. }
            | Self::BlueNoise { amount, .. }
            | Self::SplitTone { amount, .. }
            | Self::BleachBypass { amount }
            | Self::Cyanotype { amount }
            | Self::NightVision { amount } => blend_amount_byte(amount) == 0,
            Self::Offset { dx, dy } => dx == 0 && dy == 0,
            Self::Shear { amount } => amount == 0,
            Self::Ripple { amplitude, .. } => amplitude == 0,
            Self::BlockShift { amount, .. } => amount == 0,
            _ => false,
        }
    }
}

impl std::fmt::Display for EffectSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Map a parameter to `[-1, 1]`; NaN becomes `0`, infinities saturate.
pub fn clamp_unit_signed(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(-1.0, 1.0)
    }
}

/// Hard upper bound for the Gaussian blur radius (in pixels).
pub const MAX_GAUSSIAN_RADIUS: f32 = 64.0;

/// Sanitize a blur radius: NaN becomes `0`, values are clamped to
/// `[0, MAX_GAUSSIAN_RADIUS]`, infinities saturate.
pub fn sanitize_gaussian_radius(radius: f32) -> f32 {
    if radius.is_nan() {
        0.0
    } else {
        radius.clamp(0.0, MAX_GAUSSIAN_RADIUS)
    }
}

/// Integer kernel radius: `round(sanitize(radius))`, so `0.4 -> 0`,
/// `0.5 -> 1`, `2.5 -> 3` (round half away from zero).
pub fn gaussian_radius(radius: f32) -> usize {
    sanitize_gaussian_radius(radius).round() as usize
}

/// Gaussian sigma `max(sanitize(radius) / 2, 0.5)` (note: based on the clamped
/// real radius, not the rounded integer kernel radius).
pub fn gaussian_sigma(radius: f32) -> f32 {
    (sanitize_gaussian_radius(radius) / 2.0).max(0.5)
}

/// Normalized 1-D Gaussian taps `w[0..=r]`.
///
/// `w[k] = exp(-k^2 / (2 * sigma^2))` for `k in 0..=r`, then divided by
/// `w[0] + 2 * sum(w[1..])` so the full symmetric kernel sums to exactly 1.
/// The GPU pass can upload these taps (`<= 65` floats for `r <= 64`) and thereby
/// avoid any `exp` mismatch with the CPU reference.
pub fn gaussian_kernel(radius: f32) -> Vec<f32> {
    let r = gaussian_radius(radius);
    let sigma = gaussian_sigma(radius);
    let two_sigma_sq = 2.0 * sigma * sigma;
    let mut weights = Vec::with_capacity(r + 1);
    weights.push(1.0f32);
    for k in 1..=r {
        let k = k as f32;
        weights.push((-(k * k) / two_sigma_sq).exp());
    }
    let sum = weights[0] + 2.0 * weights[1..].iter().sum::<f32>();
    for weight in &mut weights {
        *weight /= sum;
    }
    weights
}

/// Clamp an out-of-range sample coordinate to the edge (edge-repeat border).
#[inline]
fn edge_index(index: i64, len: usize) -> usize {
    index.clamp(0, len as i64 - 1) as usize
}

/// Separable Gaussian blur of the RGB channels, alpha copied byte-identically.
///
/// Horizontal pass into an f32 scratch buffer, then a vertical pass; both use
/// the same normalized taps from [`gaussian_kernel`] and clamp sampling to the
/// surface edge. See the module docs for the exact formula.
pub fn gaussian_blur(input: &Surface, radius: f32) -> Surface {
    let mut out = input.clone();
    let r = gaussian_radius(radius);
    let width = input.width() as usize;
    let height = input.height() as usize;
    if r == 0 || width == 0 || height == 0 {
        return out;
    }
    let kernel = gaussian_kernel(radius);
    let pixels = input.pixels();

    // Horizontal pass: f32 RGB accumulator per pixel (no intermediate rounding).
    let mut temp = vec![[0.0f32; 3]; width * height];
    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let mut acc = [0.0f32; 3];
            for (k, &weight) in kernel.iter().enumerate() {
                let left = row + edge_index(x as i64 - k as i64, width);
                let [r0, g0, b0, _] = pixels[left].to_f32();
                acc[0] += r0 * weight;
                acc[1] += g0 * weight;
                acc[2] += b0 * weight;
                if k > 0 {
                    let right = row + edge_index(x as i64 + k as i64, width);
                    let [r1, g1, b1, _] = pixels[right].to_f32();
                    acc[0] += r1 * weight;
                    acc[1] += g1 * weight;
                    acc[2] += b1 * weight;
                }
            }
            temp[row + x] = acc;
        }
    }

    // Vertical pass: sample the scratch rows, then write with the original alpha.
    let dst = out.pixels_mut();
    for y in 0..height {
        for x in 0..width {
            let mut acc = [0.0f32; 3];
            for (k, &weight) in kernel.iter().enumerate() {
                let top = edge_index(y as i64 - k as i64, height) * width + x;
                acc[0] += temp[top][0] * weight;
                acc[1] += temp[top][1] * weight;
                acc[2] += temp[top][2] * weight;
                if k > 0 {
                    let bottom = edge_index(y as i64 + k as i64, height) * width + x;
                    acc[0] += temp[bottom][0] * weight;
                    acc[1] += temp[bottom][1] * weight;
                    acc[2] += temp[bottom][2] * weight;
                }
            }
            let alpha = pixels[y * width + x].a;
            dst[y * width + x] =
                Rgba8::from_f32([acc[0], acc[1], acc[2], f32::from(alpha) / 255.0])
                    .with_alpha(alpha);
        }
    }
    out
}

/// Apply a **pointwise** effect to one pixel, preserving its alpha exactly.
///
/// This is the single-pixel primitive behind [`apply_effect`]; it is public so
/// the GPU parity tests and UI previews can reuse the reference math.
/// [`EffectSpec::GaussianBlur`] is not pointwise — for that variant this
/// function returns the pixel unchanged; use [`apply_effect`] or
/// [`gaussian_blur`] instead.
pub fn apply_effect_pixel(pixel: Rgba8, spec: &EffectSpec) -> Rgba8 {
    apply_effect_pixel_sanitized(pixel, &spec.sanitized())
}

fn apply_effect_pixel_sanitized(pixel: Rgba8, spec: &EffectSpec) -> Rgba8 {
    let [r, g, b, _] = pixel.to_f32();
    let (nr, ng, nb) = match *spec {
        EffectSpec::Invert => (1.0 - r, 1.0 - g, 1.0 - b),
        EffectSpec::Grayscale => {
            let y = LUMA_RED * r + LUMA_GREEN * g + LUMA_BLUE * b;
            (y, y, y)
        }
        EffectSpec::Sepia => (
            0.393 * r + 0.769 * g + 0.189 * b,
            0.349 * r + 0.686 * g + 0.168 * b,
            0.272 * r + 0.534 * g + 0.131 * b,
        ),
        EffectSpec::BrightnessContrast {
            brightness,
            contrast,
        } => {
            // Clamping happens inside `sanitized`, so both values are finite.
            let adjust = |c: f32| ((c - 0.5) * (1.0 + contrast) + 0.5 + brightness).clamp(0.0, 1.0);
            (adjust(r), adjust(g), adjust(b))
        }
        EffectSpec::Levels {
            black,
            white,
            gamma,
        } => (
            levels_channel(r, black, white, gamma),
            levels_channel(g, black, white, gamma),
            levels_channel(b, black, white, gamma),
        ),
        EffectSpec::Posterize { levels } => (
            posterize_channel(r, levels),
            posterize_channel(g, levels),
            posterize_channel(b, levels),
        ),
        EffectSpec::Threshold { level } => {
            let value = threshold_luma(luma(pixel), level);
            (value, value, value)
        }
        EffectSpec::Curves { points } => (
            f32::from(curve_channel(pixel.r, points)) / 255.0,
            f32::from(curve_channel(pixel.g, points)) / 255.0,
            f32::from(curve_channel(pixel.b, points)) / 255.0,
        ),
        EffectSpec::Exposure { amount } => {
            let factor = 2.0f32.powf(sanitize_exposure_amount(amount));
            (
                color_channel(r * factor),
                color_channel(g * factor),
                color_channel(b * factor),
            )
        }
        EffectSpec::TemperatureTint { temperature, tint } => {
            let temperature = sanitize_temperature_tint(temperature);
            let tint = sanitize_temperature_tint(tint);
            (
                color_channel(r * (1.0 + 0.3 * temperature)),
                color_channel(g * (1.0 + 0.3 * tint)),
                color_channel(b * (1.0 - 0.3 * temperature)),
            )
        }
        EffectSpec::Desaturate { amount } => {
            let amount = sanitize_desaturate_amount(amount);
            let grey = color_channel(LUMA_RED * r + LUMA_GREEN * g + LUMA_BLUE * b);
            (
                color_channel(r + (grey - r) * amount),
                color_channel(g + (grey - g) * amount),
                color_channel(b + (grey - b) * amount),
            )
        }
        EffectSpec::InvertAlpha => (r, g, b),
        // Auto-level needs the global channel range: not pointwise.
        EffectSpec::AutoLevel => (r, g, b),
        // Vignette needs the pixel coordinates: not pointwise.
        EffectSpec::Vignette { .. } => (r, g, b),
        // Ink sketch and clouds need neighbours/surface coordinates: not pointwise.
        EffectSpec::InkSketch { .. } => (r, g, b),
        EffectSpec::Clouds { .. } => (r, g, b),
        // Drop shadow needs the whole alpha mask: not pointwise.
        EffectSpec::DropShadow { .. } => (r, g, b),
        // Outline needs the whole alpha mask: not pointwise.
        EffectSpec::Outline { .. } => (r, g, b),
        // Laplacian sharpen / directional emboss need neighbours: not pointwise.
        EffectSpec::SharpenLaplacian { .. } => (r, g, b),
        EffectSpec::DirectionalEmboss { .. } => (r, g, b),
        // Radial/zoom/bulge/twist sample the whole surface: not pointwise.
        EffectSpec::RadialBlur { .. } => (r, g, b),
        EffectSpec::ZoomBlur { .. } => (r, g, b),
        EffectSpec::Bulge { .. } => (r, g, b),
        EffectSpec::Twist { .. } => (r, g, b),
        EffectSpec::BlackAndWhite { red, green, blue } => {
            let red = sanitize_black_and_white_weight(red, BLACK_AND_WHITE_DEFAULT_RED);
            let green = sanitize_black_and_white_weight(green, BLACK_AND_WHITE_DEFAULT_GREEN);
            let blue = sanitize_black_and_white_weight(blue, BLACK_AND_WHITE_DEFAULT_BLUE);
            let mut total = red + green + blue;
            let (red, green, blue) = if total <= f32::EPSILON {
                (
                    BLACK_AND_WHITE_DEFAULT_RED,
                    BLACK_AND_WHITE_DEFAULT_GREEN,
                    BLACK_AND_WHITE_DEFAULT_BLUE,
                )
            } else {
                (red, green, blue)
            };
            total = red + green + blue;
            let value = ((r * red + g * green + b * blue) / total).clamp(0.0, 1.0);
            (value, value, value)
        }
        EffectSpec::MedianBlur { .. } => (r, g, b),
        EffectSpec::SurfaceBlur { .. } => (r, g, b),
        EffectSpec::FragmentBlur { .. } => (r, g, b),
        EffectSpec::Tile { .. } => (r, g, b),
        EffectSpec::JuliaFractal { .. } => (r, g, b),
        EffectSpec::Mandelbrot { .. } => (r, g, b),
        EffectSpec::Lens { .. } => (r, g, b),
        EffectSpec::Dents { .. } => (r, g, b),
        EffectSpec::Bevel { .. } => (r, g, b),
        EffectSpec::PolarInversion { .. } => (r, g, b),
        EffectSpec::Soften { .. } => (r, g, b),
        EffectSpec::ReduceNoise { .. } => (r, g, b),
        EffectSpec::Solarize { threshold } => {
            let threshold = sanitize_solarize_threshold(threshold);
            (
                solarize_channel(r, threshold),
                solarize_channel(g, threshold),
                solarize_channel(b, threshold),
            )
        }
        EffectSpec::Vibrance { amount } => vibrance_rgb(r, g, b, sanitize_vibrance_amount(amount)),
        EffectSpec::Colorize {
            hue,
            saturation,
            amount,
        } => colorize_rgb(
            r,
            g,
            b,
            sanitize_colorize_hue(hue),
            sanitize_colorize_saturation(saturation),
            sanitize_colorize_amount(amount),
        ),
        EffectSpec::Scanlines { .. }
        | EffectSpec::ChromaticAberration { .. }
        | EffectSpec::FrostedGlass { .. }
        | EffectSpec::Wave { .. }
        | EffectSpec::Kaleidoscope { .. }
        | EffectSpec::Halftone { .. }
        | EffectSpec::Duotone { .. }
        | EffectSpec::Slice { .. }
        | EffectSpec::Thermal { .. }
        | EffectSpec::Mirror { .. }
        | EffectSpec::Offset { .. }
        | EffectSpec::Shear { .. }
        | EffectSpec::Ripple { .. }
        | EffectSpec::Bayer { .. }
        | EffectSpec::Atkinson { .. }
        | EffectSpec::FloydSteinberg { .. }
        | EffectSpec::PaletteDither { .. }
        | EffectSpec::BlueNoise { .. }
        | EffectSpec::BlockShift { .. }
        | EffectSpec::SplitTone { .. }
        | EffectSpec::BleachBypass { .. }
        | EffectSpec::Cyanotype { .. }
        | EffectSpec::NightVision { .. }
        | EffectSpec::XdogInk { .. }
        | EffectSpec::SobelLines { .. }
        | EffectSpec::Hatching { .. }
        | EffectSpec::Contour { .. }
        | EffectSpec::GradientMap { .. }
        | EffectSpec::OklchTint { .. }
        | EffectSpec::PaletteMap { .. }
        | EffectSpec::ColorTransfer { .. }
        | EffectSpec::HistogramMatch { .. }
        | EffectSpec::CubeLut { .. }
        | EffectSpec::SelectiveChroma { .. }
        | EffectSpec::Neonfy { .. }
        | EffectSpec::HighlightStreak { .. }
        | EffectSpec::PixelSort { .. }
        | EffectSpec::TrackingTear { .. }
        | EffectSpec::RgbSplit { .. }
        | EffectSpec::ChromaBleed { .. }
        | EffectSpec::EchoTrail { .. }
        | EffectSpec::EdgeDisplace { .. }
        | EffectSpec::MacroblockCopy { .. }
        | EffectSpec::BitCrush { .. }
        | EffectSpec::SignalDropout { .. } => (r, g, b),
        EffectSpec::ColorBalance {
            cyan_red,
            magenta_green,
            yellow_blue,
        } => (
            color_channel(r + 0.2 * clamp_unit_signed(cyan_red)),
            color_channel(g + 0.2 * clamp_unit_signed(magenta_green)),
            color_channel(b + 0.2 * clamp_unit_signed(yellow_blue)),
        ),
        EffectSpec::HighlightsShadows {
            highlights,
            shadows,
        } => {
            let highlights = clamp_unit_signed(highlights);
            let shadows = clamp_unit_signed(shadows);
            let luma = LUMA_RED * r + LUMA_GREEN * g + LUMA_BLUE * b;
            let delta =
                shadows * 0.5 * (1.0 - luma) * (1.0 - luma) - highlights * 0.5 * luma * luma;
            (
                color_channel(r + delta),
                color_channel(g + delta),
                color_channel(b + delta),
            )
        }
        EffectSpec::RedEyeRemoval { amount } => {
            let amount = sanitize_red_eye_amount(amount);
            let red = f32::from(pixel.r);
            let green = f32::from(pixel.g);
            let blue = f32::from(pixel.b);
            let redness = (red - green.max(blue)) / 255.0;
            if redness <= 0.15 || amount <= 0.0 {
                (r, g, b)
            } else {
                let t = ((redness - 0.15) / 0.85).clamp(0.0, 1.0) * amount;
                let replacement = (green + blue) / 2.0;
                let new_red = (red * (1.0 - t) + replacement * t)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                (f32::from(new_red) / 255.0, g, b)
            }
        }
        EffectSpec::HueSaturation {
            hue,
            saturation,
            lightness,
        } => {
            let [h, s, l] = rgb_to_hsl(r, g, b);
            let [nr, ng, nb] = hsl_to_rgb(
                (h + hue).rem_euclid(360.0),
                (s + saturation).clamp(0.0, 1.0),
                (l + lightness).clamp(0.0, 1.0),
            );
            (nr, ng, nb)
        }
        // Not pointwise; see the doc comment above.
        EffectSpec::GaussianBlur { .. }
        | EffectSpec::Pixelate { .. }
        | EffectSpec::EdgeDetect { .. }
        | EffectSpec::Noise { .. }
        | EffectSpec::Sharpen { .. }
        | EffectSpec::Emboss { .. }
        | EffectSpec::Glow { .. }
        | EffectSpec::OilPaint { .. }
        | EffectSpec::MotionBlur { .. }
        | EffectSpec::PencilSketch { .. } => (r, g, b),
    };
    Rgba8::from_f32([nr, ng, nb, pixel.a as f32 / 255.0]).with_alpha(pixel.a)
}

/// Clamp a solarize threshold into `[0, 1]`. Non-finite values become the default.
pub fn sanitize_solarize_threshold(value: f32) -> f32 {
    if !value.is_finite() {
        SOLARIZE_DEFAULT_THRESHOLD
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// Clamp vibrance into `[-1, 1]`. Non-finite values become `0`.
pub fn sanitize_vibrance_amount(value: f32) -> f32 {
    clamp_unit_signed(value)
}

/// Clamp a colorize hue into `[0, 360]`. Non-finite values become `0`.
pub fn sanitize_colorize_hue(value: f32) -> f32 {
    if !value.is_finite() {
        0.0
    } else {
        value.clamp(0.0, 360.0)
    }
}

/// Clamp colorize saturation into `[0, 1]`. Non-finite values become the default.
pub fn sanitize_colorize_saturation(value: f32) -> f32 {
    if !value.is_finite() {
        COLORIZE_DEFAULT_SATURATION
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// Clamp a colorize blend into `[0, 1]`. Non-finite values become `0`.
pub fn sanitize_colorize_amount(value: f32) -> f32 {
    if !value.is_finite() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// Clamp a scanline period into `[1, 16]`.
pub fn sanitize_scanline_spacing(value: u32) -> u32 {
    value.clamp(SCANLINE_MIN_SPACING, SCANLINE_MAX_SPACING)
}

/// Clamp scanline strength into `[0, 1]`. Non-finite values become `0`.
pub fn sanitize_scanline_strength(value: f32) -> f32 {
    if !value.is_finite() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// Clamp and round a chromatic split into `[-32, 32]` pixels.
pub fn sanitize_chromatic_offset(value: f32) -> f32 {
    if !value.is_finite() {
        0.0
    } else {
        value
            .clamp(-CHROMATIC_MAX_OFFSET, CHROMATIC_MAX_OFFSET)
            .round()
    }
}

/// Clamp a frosted-glass radius into `[0, 16]`.
pub fn sanitize_frosted_radius(value: u32) -> u32 {
    value.min(FROSTED_MAX_RADIUS)
}

fn solarize_channel(channel: f32, threshold: f32) -> f32 {
    if channel > threshold {
        1.0 - channel
    } else {
        channel
    }
}

fn vibrance_rgb(r: f32, g: f32, b: f32, amount: f32) -> (f32, f32, f32) {
    if amount == 0.0 {
        return (r, g, b);
    }
    let maxc = r.max(g).max(b);
    let minc = r.min(g).min(b);
    let saturation = (maxc - minc).clamp(0.0, 1.0);
    let delta = if amount >= 0.0 {
        amount * (1.0 - saturation)
    } else {
        amount * saturation
    };
    let factor = (1.0 + delta).max(0.0);
    let luma = LUMA_RED * r + LUMA_GREEN * g + LUMA_BLUE * b;
    (
        (luma + (r - luma) * factor).clamp(0.0, 1.0),
        (luma + (g - luma) * factor).clamp(0.0, 1.0),
        (luma + (b - luma) * factor).clamp(0.0, 1.0),
    )
}

fn colorize_rgb(r: f32, g: f32, b: f32, hue: f32, saturation: f32, amount: f32) -> (f32, f32, f32) {
    if amount <= 0.0 {
        return (r, g, b);
    }
    let [_, _, lightness] = rgb_to_hsl(r, g, b);
    let [cr, cg, cb] = hsl_to_rgb(hue, saturation, lightness);
    (
        r + (cr - r) * amount,
        g + (cg - g) * amount,
        b + (cb - b) * amount,
    )
}

fn clamp_coord(index: i32, len: u32) -> usize {
    if len == 0 {
        return 0;
    }
    index.clamp(0, len as i32 - 1) as usize
}

/// Darken every `spacing`-th row. Alpha is copied byte-identically.
pub fn scanlines(input: &Surface, spacing: u32, strength: f32) -> Surface {
    let spacing = sanitize_scanline_spacing(spacing);
    let strength = sanitize_scanline_strength(strength);
    let mut out = input.clone();
    if strength <= 0.0 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let factor = 1.0 - strength;
    let dark_row = spacing as usize - 1;
    for (index, pixel) in out.pixels_mut().iter_mut().enumerate() {
        if index / width % spacing as usize == dark_row {
            let [r, g, b, a] = pixel.to_f32();
            *pixel = Rgba8::from_f32([r * factor, g * factor, b * factor, a]).with_alpha(pixel.a);
        }
    }
    out
}

/// Sample red from `x - offset` and blue from `x + offset`. Alpha stays put.
pub fn chromatic_aberration(input: &Surface, offset: f32) -> Surface {
    let shift = sanitize_chromatic_offset(offset) as i32;
    let mut out = input.clone();
    if shift == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let src = input.pixels();
    let row_stride = width as usize;
    for y in 0..input.height() {
        let row = y as usize * row_stride;
        for x in 0..width {
            let center = src[row + x as usize];
            let left = src[row + clamp_coord(x as i32 - shift, width)];
            let right = src[row + clamp_coord(x as i32 + shift, width)];
            out.pixels_mut()[row + x as usize] = Rgba8::new(left.r, center.g, right.b, center.a);
        }
    }
    out
}

/// Hash-pick a neighbor inside the radius. Alpha stays on the destination pixel.
pub fn frosted_glass(input: &Surface, radius: u32, seed: u32) -> Surface {
    let radius = sanitize_frosted_radius(radius);
    let mut out = input.clone();
    if radius == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    let span = radius * 2 + 1;
    for y in 0..height {
        for x in 0..width {
            let hash = noise_hash(x, y, seed);
            let dx = (hash % span) as i32 - radius as i32;
            let dy = ((hash / span) % span) as i32 - radius as i32;
            let sample = src[clamp_coord(y as i32 + dy, height) * width as usize
                + clamp_coord(x as i32 + dx, width)];
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = Rgba8::new(sample.r, sample.g, sample.b, src[index].a);
        }
    }
    out
}

/// Clamp a wave period to `4..=64`.
pub fn sanitize_wave_wavelength(value: u32) -> u32 {
    value.clamp(WAVE_MIN_WAVELENGTH, WAVE_MAX_WAVELENGTH)
}

/// Clamp a wave shift to `0..=32`.
pub fn sanitize_wave_amplitude(value: u32) -> u32 {
    value.min(WAVE_MAX_AMPLITUDE)
}

/// Clamp a kaleidoscope tile to `4..=128`.
pub fn sanitize_kaleido_tile(value: u32) -> u32 {
    value.clamp(KALEIDO_MIN_TILE, KALEIDO_MAX_TILE)
}

/// Clamp a halftone cell to `4..=16`.
pub fn sanitize_halftone_cell(value: u32) -> u32 {
    value.clamp(HALFTONE_MIN_CELL, HALFTONE_MAX_CELL)
}

/// Clamp a slice band to `2..=64`.
pub fn sanitize_slice_band(value: u32) -> u32 {
    value.clamp(SLICE_MIN_BAND, SLICE_MAX_BAND)
}

/// Clamp a slice shift to `0..=48`.
pub fn sanitize_slice_amount(value: u32) -> u32 {
    value.min(SLICE_MAX_AMOUNT)
}

/// Finite blend in `0..=1`. NaN becomes `0`.
fn clamp_finite(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

pub fn sanitize_blend_amount(value: f32) -> f32 {
    if !value.is_finite() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// Blend weight as a byte. `0` is the source, `255` is the other color.
pub fn blend_amount_byte(value: f32) -> u8 {
    (sanitize_blend_amount(value) * 255.0).round() as u8
}

/// Integer blend. `amount == 0` returns `src`, `255` returns `other`.
pub fn blend_byte(src: u8, other: u8, amount: u8) -> u8 {
    let src = u32::from(src);
    let other = u32::from(other);
    let amount = u32::from(amount);
    ((src * (255 - amount) + other * amount) / 255) as u8
}

/// Rec.601 luma as a byte. `0` and `255` stay exact.
pub fn luma_byte(r: u8, g: u8, b: u8) -> u8 {
    ((299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b)) / 1000) as u8
}

/// Triangle offset for row `y`. Peaks at ±amplitude.
pub fn wave_offset(y: u32, wavelength: u32, amplitude: u32) -> i32 {
    let period = sanitize_wave_wavelength(wavelength);
    let amplitude = sanitize_wave_amplitude(amplitude);
    if amplitude == 0 {
        return 0;
    }
    let half = period / 2;
    let t = y % period;
    let tri = if t < half { t } else { period - t };
    (tri * 2 * amplitude / half) as i32 - amplitude as i32
}

/// Fold `x` into one tile, then mirror it.
pub fn kaleido_x(x: u32, tile: u32) -> u32 {
    let tile = sanitize_kaleido_tile(tile);
    let span = tile * 2;
    let local = x % span;
    if local < tile {
        local
    } else {
        span - 1 - local
    }
}

/// Ink when the pixel sits inside a luma-sized disk. White is empty.
pub fn halftone_ink(x: u32, y: u32, cell: u32, luma: u8) -> bool {
    let cell = sanitize_halftone_cell(cell);
    let half = cell / 2;
    let darkness = 255 - u32::from(luma);
    if darkness == 0 || half == 0 {
        return false;
    }
    let dx = (x % cell) as i32 - half as i32;
    let dy = (y % cell) as i32 - half as i32;
    let dist2 = (dx * dx + dy * dy) as u32;
    dist2 * 255 * 255 <= darkness * darkness * half * half
}

fn thermal_channel(luma: u32, a0: u32, a1: u32, a2: u32, a3: u32, a4: u32) -> u8 {
    let mixed = if luma <= 64 {
        (a0 * (64 - luma) + a1 * luma) / 64
    } else if luma <= 128 {
        let t = luma - 64;
        (a1 * (64 - t) + a2 * t) / 64
    } else if luma <= 192 {
        let t = luma - 128;
        (a2 * (64 - t) + a3 * t) / 64
    } else {
        let t = luma - 192;
        (a3 * (63 - t) + a4 * t) / 63
    };
    mixed as u8
}

/// False-color ramp. `0` is navy, `255` is pale yellow.
pub fn thermal_rgb(luma: u8) -> [u8; 3] {
    let luma = u32::from(luma);
    [
        thermal_channel(luma, 0, 0, 180, 255, 255),
        thermal_channel(luma, 0, 0, 0, 140, 255),
        thermal_channel(luma, 40, 255, 180, 0, 210),
    ]
}

/// Hash offset for a row band. `amount == 0` is zero.
pub fn slice_offset(y: u32, band: u32, amount: u32, seed: u32) -> i32 {
    let band = sanitize_slice_band(band);
    let amount = sanitize_slice_amount(amount);
    if amount == 0 {
        return 0;
    }
    let hash = noise_hash(y / band, 0, seed);
    let span = amount * 2 + 1;
    (hash % span) as i32 - amount as i32
}

fn sample_clamped(src: &[Rgba8], width: u32, height: u32, x: i32, y: i32) -> Rgba8 {
    src[clamp_coord(y, height) * width as usize + clamp_coord(x, width)]
}

/// Shift each row by a triangle wave. Alpha stays on the destination pixel.
pub fn wave(input: &Surface, wavelength: u32, amplitude: u32) -> Surface {
    let amplitude = sanitize_wave_amplitude(amplitude);
    let mut out = input.clone();
    if amplitude == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        let shift = wave_offset(y, wavelength, amplitude);
        for x in 0..width {
            let sample = sample_clamped(src, width, height, x as i32 + shift, y as i32);
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = Rgba8::new(sample.r, sample.g, sample.b, src[index].a);
        }
    }
    out
}

/// Fold x into a mirrored tile and blend. Alpha stays on the destination pixel.
pub fn kaleidoscope(input: &Surface, tile: u32, amount: f32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        for x in 0..width {
            let sample = sample_clamped(src, width, height, kaleido_x(x, tile) as i32, y as i32);
            let index = y as usize * width as usize + x as usize;
            let pixel = src[index];
            out.pixels_mut()[index] = Rgba8::new(
                blend_byte(pixel.r, sample.r, amount_byte),
                blend_byte(pixel.g, sample.g, amount_byte),
                blend_byte(pixel.b, sample.b, amount_byte),
                pixel.a,
            );
        }
    }
    out
}

/// Paint black dots on white, sized by luma, then blend. Alpha stays put.
pub fn halftone(input: &Surface, cell: u32, strength: f32) -> Surface {
    let strength_byte = blend_amount_byte(strength);
    let mut out = input.clone();
    if strength_byte == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * width as usize + x as usize;
            let pixel = src[index];
            let ink = u8::from(!halftone_ink(
                x,
                y,
                cell,
                luma_byte(pixel.r, pixel.g, pixel.b),
            ));
            let ink = ink.saturating_mul(255);
            out.pixels_mut()[index] = Rgba8::new(
                blend_byte(pixel.r, ink, strength_byte),
                blend_byte(pixel.g, ink, strength_byte),
                blend_byte(pixel.b, ink, strength_byte),
                pixel.a,
            );
        }
    }
    out
}

/// Blend toward a luma mix of two colors. Alpha stays on the destination pixel.
pub fn duotone(
    input: &Surface,
    shadow_r: u8,
    shadow_g: u8,
    shadow_b: u8,
    highlight_r: u8,
    highlight_g: u8,
    highlight_b: u8,
    amount: f32,
) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    for pixel in out.pixels_mut() {
        let luma = luma_byte(pixel.r, pixel.g, pixel.b);
        let mixed = [
            blend_byte(shadow_r, highlight_r, luma),
            blend_byte(shadow_g, highlight_g, luma),
            blend_byte(shadow_b, highlight_b, luma),
        ];
        *pixel = Rgba8::new(
            blend_byte(pixel.r, mixed[0], amount_byte),
            blend_byte(pixel.g, mixed[1], amount_byte),
            blend_byte(pixel.b, mixed[2], amount_byte),
            pixel.a,
        );
    }
    out
}

/// Shift each row band by one hash offset. Alpha stays on the destination pixel.
pub fn slice(input: &Surface, band: u32, amount: u32, seed: u32) -> Surface {
    let amount = sanitize_slice_amount(amount);
    let mut out = input.clone();
    if amount == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        let shift = slice_offset(y, band, amount, seed);
        for x in 0..width {
            let sample = sample_clamped(src, width, height, x as i32 + shift, y as i32);
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = Rgba8::new(sample.r, sample.g, sample.b, src[index].a);
        }
    }
    out
}

/// `0` mirrors x, anything else mirrors y.
pub fn sanitize_mirror_axis(axis: u32) -> u32 {
    u32::from(axis != 0)
}

/// Clamp a wrap offset to ±[`OFFSET_MAX`].
pub fn sanitize_offset(value: i32) -> i32 {
    value.clamp(-OFFSET_MAX, OFFSET_MAX)
}

/// Clamp a shear to ±[`SHEAR_MAX`].
pub fn sanitize_shear(value: i32) -> i32 {
    value.clamp(-SHEAR_MAX, SHEAR_MAX)
}

/// Clamp a ripple period to 4..=64.
pub fn sanitize_ripple_wavelength(value: u32) -> u32 {
    value.clamp(RIPPLE_MIN_WAVELENGTH, RIPPLE_MAX_WAVELENGTH)
}

/// Clamp a ripple shift. `0` is the identity.
pub fn sanitize_ripple_amplitude(value: u32) -> u32 {
    value.min(RIPPLE_MAX_AMPLITUDE)
}

/// Clamp Bayer levels to 2..=8.
pub fn sanitize_bayer_levels(value: u32) -> u32 {
    value.clamp(BAYER_MIN_LEVELS, BAYER_MAX_LEVELS)
}

/// Clamp a block cell to 4..=32.
pub fn sanitize_block_cell(value: u32) -> u32 {
    value.clamp(BLOCK_MIN_CELL, BLOCK_MAX_CELL)
}

/// Clamp a block shift. `0` is the identity.
pub fn sanitize_block_amount(value: u32) -> u32 {
    value.min(BLOCK_MAX_AMOUNT)
}

/// Positive remainder. Matches WGSL `%` plus a negative correction.
pub fn wrap_coord(value: i32, size: u32) -> i32 {
    if size == 0 {
        return 0;
    }
    let size = size as i32;
    let mut wrapped = value % size;
    if wrapped < 0 {
        wrapped += size;
    }
    wrapped
}

/// Source coordinate after folding one half onto the other.
pub fn mirror_coord(x: u32, y: u32, width: u32, height: u32, axis: u32) -> (i32, i32) {
    if sanitize_mirror_axis(axis) == 0 {
        let mid = width / 2;
        if width > 0 && x >= mid {
            ((width - 1 - x) as i32, y as i32)
        } else {
            (x as i32, y as i32)
        }
    } else {
        let mid = height / 2;
        if height > 0 && y >= mid {
            (x as i32, (height - 1 - y) as i32)
        } else {
            (x as i32, y as i32)
        }
    }
}

/// `y * amount / 8`, wrapping like WGSL `i32` multiply.
pub fn shear_shift(y: u32, amount: i32) -> i32 {
    (y as i32).wrapping_mul(sanitize_shear(amount)) / 8
}

/// Triangle shift from the chebyshev distance to the centre.
pub fn ripple_shift(
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    wavelength: u32,
    amplitude: u32,
) -> i32 {
    let amplitude = sanitize_ripple_amplitude(amplitude);
    if amplitude == 0 {
        return 0;
    }
    let dx = (x as i32 - (width / 2) as i32).unsigned_abs();
    let dy = (y as i32 - (height / 2) as i32).unsigned_abs();
    wave_offset(dx.max(dy), wavelength, amplitude)
}

const BAYER4: [u32; 16] = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];

/// 4×4 ordered-dither step. `levels` is clamped to 2..=8.
pub fn bayer_channel(channel: u8, x: u32, y: u32, levels: u32) -> u8 {
    let steps = sanitize_bayer_levels(levels) - 1;
    let bayer = BAYER4[((y & 3) * 4 + (x & 3)) as usize];
    let scaled = u32::from(channel) * steps + bayer * 16;
    let quant = (scaled / 256).min(steps);
    (quant * 255 / steps) as u8
}

/// Hash offset of the cell that contains `(x, y)`. `amount == 0` is zero.
pub fn block_delta(x: u32, y: u32, cell: u32, amount: u32, seed: u32) -> (i32, i32) {
    let cell = sanitize_block_cell(cell);
    let amount = sanitize_block_amount(amount);
    if amount == 0 {
        return (0, 0);
    }
    let hash = noise_hash(x / cell, y / cell, seed);
    let span = amount * 2 + 1;
    let dx = (hash % span) as i32 - amount as i32;
    let dy = ((hash / span) % span) as i32 - amount as i32;
    (dx, dy)
}

/// Tint one channel toward shadow or highlight. Mid grey (`luma == 128`) stays.
pub fn split_tone_channel(channel: u8, shadow: u8, highlight: u8, luma: u8) -> u8 {
    let weight = if luma < 128 {
        (128 - u32::from(luma)) * 2
    } else {
        (u32::from(luma) - 128) * 2
    };
    let tint = if luma < 128 { shadow } else { highlight };
    blend_byte(channel, tint, weight.min(255) as u8)
}

/// Contrast ×3/2, then a fixed mix toward luma.
pub fn bleach_channel(channel: u8, luma: u8) -> u8 {
    let contrasted = (128 + (i32::from(channel) - 128) * 3 / 2).clamp(0, 255) as u8;
    blend_byte(contrasted, luma, 160)
}

/// Fixed blue-print map of one luma byte.
pub fn cyanotype_rgb(luma: u8) -> [u8; 3] {
    [
        blend_byte(20, 230, luma),
        blend_byte(40, 240, luma),
        blend_byte(80, 255, luma),
    ]
}

/// Green phosphor. Row `y % 3 == 2` is darkened.
pub fn night_rgb(luma: u8, y: u32) -> [u8; 3] {
    let mut green = u32::from(luma);
    if y % 3 == 2 {
        green = green * 3 / 4;
    }
    [
        (u32::from(luma) / 5) as u8,
        green as u8,
        (u32::from(luma) / 8) as u8,
    ]
}

fn blend_rgb(pixel: Rgba8, mapped: [u8; 3], amount: u8) -> Rgba8 {
    Rgba8::new(
        blend_byte(pixel.r, mapped[0], amount),
        blend_byte(pixel.g, mapped[1], amount),
        blend_byte(pixel.b, mapped[2], amount),
        pixel.a,
    )
}

/// Fold one half onto the other and blend. Alpha stays on the destination pixel.
pub fn mirror(input: &Surface, axis: u32, amount: f32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        for x in 0..width {
            let (sx, sy) = mirror_coord(x, y, width, height, axis);
            let sample = sample_clamped(src, width, height, sx, sy);
            let index = y as usize * width as usize + x as usize;
            let pixel = src[index];
            out.pixels_mut()[index] = Rgba8::new(
                blend_byte(pixel.r, sample.r, amount_byte),
                blend_byte(pixel.g, sample.g, amount_byte),
                blend_byte(pixel.b, sample.b, amount_byte),
                pixel.a,
            );
        }
    }
    out
}

/// Wrap-shift the image. Alpha stays on the destination pixel.
pub fn offset(input: &Surface, dx: i32, dy: i32) -> Surface {
    let dx = sanitize_offset(dx);
    let dy = sanitize_offset(dy);
    let mut out = input.clone();
    if (dx == 0 && dy == 0) || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        for x in 0..width {
            let sx = wrap_coord(x as i32 + dx, width);
            let sy = wrap_coord(y as i32 + dy, height);
            let sample = src[sy as usize * width as usize + sx as usize];
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = Rgba8::new(sample.r, sample.g, sample.b, src[index].a);
        }
    }
    out
}

/// Shear rows. Alpha stays on the destination pixel.
pub fn shear(input: &Surface, amount: i32) -> Surface {
    let amount = sanitize_shear(amount);
    let mut out = input.clone();
    if amount == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        let shift = shear_shift(y, amount);
        for x in 0..width {
            let sample = sample_clamped(src, width, height, x as i32 + shift, y as i32);
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = Rgba8::new(sample.r, sample.g, sample.b, src[index].a);
        }
    }
    out
}

/// Radial triangle shift. Alpha stays on the destination pixel.
pub fn ripple(input: &Surface, wavelength: u32, amplitude: u32) -> Surface {
    let amplitude = sanitize_ripple_amplitude(amplitude);
    let mut out = input.clone();
    if amplitude == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        for x in 0..width {
            let shift = ripple_shift(x, y, width, height, wavelength, amplitude);
            let sample = sample_clamped(src, width, height, x as i32 + shift, y as i32);
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = Rgba8::new(sample.r, sample.g, sample.b, src[index].a);
        }
    }
    out
}

/// Ordered dither, then blend. Alpha stays on the destination pixel.
pub fn bayer(input: &Surface, levels: u32, amount: f32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * width as usize + x as usize;
            let pixel = input.pixels()[index];
            out.pixels_mut()[index] = Rgba8::new(
                blend_byte(pixel.r, bayer_channel(pixel.r, x, y, levels), amount_byte),
                blend_byte(pixel.g, bayer_channel(pixel.g, x, y, levels), amount_byte),
                blend_byte(pixel.b, bayer_channel(pixel.b, x, y, levels), amount_byte),
                pixel.a,
            );
        }
    }
    out
}

/// Classic Atkinson 1-bit error diffusion in left-to-right, top-to-bottom order.
/// Each of the six canonical neighbours receives one eighth of the current
/// error: x+1/x+2 on this row, x-1/x/x+1 on the next, and x on the row after.
/// The remaining quarter is intentionally discarded. `threshold` compares the
/// accumulated luma against 0..1. `amount` blends the final monochrome result
/// with the original RGB; zero is an exact identity. Alpha is preserved.
pub fn atkinson(input: &Surface, threshold: f32, amount: f32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    let threshold = if threshold.is_finite() {
        threshold.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let width = input.width() as usize;
    let height = input.height() as usize;
    let mut work: Vec<f32> = input
        .pixels()
        .iter()
        .map(|p| (0.299 * p.r as f32 + 0.587 * p.g as f32 + 0.114 * p.b as f32) / 255.0)
        .collect();
    for y in 0..height {
        for x in 0..width {
            let index = y * width + x;
            let old = work[index];
            let quantized = if old >= threshold { 1.0 } else { 0.0 };
            let share = (old - quantized) / 8.0;
            for (dx, dy) in [(1isize, 0isize), (2, 0), (-1, 1), (0, 1), (1, 1), (0, 2)] {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && nx < width as isize && ny < height as isize {
                    work[ny as usize * width + nx as usize] += share;
                }
            }
            let mono = (quantized * 255.0) as u8;
            let pixel = input.pixels()[index];
            out.pixels_mut()[index] = Rgba8::new(
                blend_byte(pixel.r, mono, amount_byte),
                blend_byte(pixel.g, mono, amount_byte),
                blend_byte(pixel.b, mono, amount_byte),
                pixel.a,
            );
        }
    }
    out
}

fn diffuse_rgb(input: &Surface, threshold: f32, amount: f32, kernel: u32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    let threshold = if threshold.is_finite() {
        threshold.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let w = input.width() as usize;
    let h = input.height() as usize;
    let mut work: Vec<[f32; 3]> = input
        .pixels()
        .iter()
        .map(|p| [p.r as f32 / 255.0, p.g as f32 / 255.0, p.b as f32 / 255.0])
        .collect();
    const FS: [(isize, isize, f32); 4] = [
        (1, 0, 7.0 / 16.0),
        (-1, 1, 3.0 / 16.0),
        (0, 1, 5.0 / 16.0),
        (1, 1, 1.0 / 16.0),
    ];
    const AT: [(isize, isize, f32); 6] = [
        (1, 0, 1.0 / 8.0),
        (2, 0, 1.0 / 8.0),
        (-1, 1, 1.0 / 8.0),
        (0, 1, 1.0 / 8.0),
        (1, 1, 1.0 / 8.0),
        (0, 2, 1.0 / 8.0),
    ];
    let neighbors = if kernel == 0 { &FS[..] } else { &AT[..] };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let old = work[i];
            let mut q = [0.0; 3];
            let mut error = [0.0; 3];
            for c in 0..3 {
                q[c] = if old[c] >= threshold { 1.0 } else { 0.0 };
                error[c] = old[c] - q[c];
            }
            for (dx, dy, weight) in neighbors {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && nx < w as isize && ny < h as isize {
                    for c in 0..3 {
                        work[ny as usize * w + nx as usize][c] += error[c] * weight;
                    }
                }
            }
            let p = input.pixels()[i];
            out.pixels_mut()[i] = Rgba8::new(
                blend_byte(p.r, (q[0] * 255.0) as u8, amount_byte),
                blend_byte(p.g, (q[1] * 255.0) as u8, amount_byte),
                blend_byte(p.b, (q[2] * 255.0) as u8, amount_byte),
                p.a,
            );
        }
    }
    out
}
pub fn atkinson_with_color(input: &Surface, threshold: f32, amount: f32, color: bool) -> Surface {
    if color {
        diffuse_rgb(input, threshold, amount, 1)
    } else {
        atkinson(input, threshold, amount)
    }
}

/// Classic Floyd–Steinberg 1-bit diffusion (7/16, 3/16, 5/16, 1/16).
pub fn floyd_steinberg(input: &Surface, threshold: f32, amount: f32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    let threshold = if threshold.is_finite() {
        threshold.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let w = input.width() as usize;
    let h = input.height() as usize;
    let mut work: Vec<f32> = input
        .pixels()
        .iter()
        .map(|p| (0.299 * p.r as f32 + 0.587 * p.g as f32 + 0.114 * p.b as f32) / 255.0)
        .collect();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let old = work[i];
            let q = if old >= threshold { 1.0 } else { 0.0 };
            let error = old - q;
            for (dx, dy, weight) in [
                (1isize, 0isize, 7.0f32),
                (-1, 1, 3.0),
                (0, 1, 5.0),
                (1, 1, 1.0),
            ] {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && nx < w as isize && ny < h as isize {
                    work[ny as usize * w + nx as usize] += error * weight / 16.0;
                }
            }
            let mono = (q * 255.0) as u8;
            let p = input.pixels()[i];
            out.pixels_mut()[i] = Rgba8::new(
                blend_byte(p.r, mono, amount_byte),
                blend_byte(p.g, mono, amount_byte),
                blend_byte(p.b, mono, amount_byte),
                p.a,
            );
        }
    }
    out
}
pub fn floyd_steinberg_with_color(
    input: &Surface,
    threshold: f32,
    amount: f32,
    color: bool,
) -> Surface {
    if color {
        diffuse_rgb(input, threshold, amount, 0)
    } else {
        floyd_steinberg(input, threshold, amount)
    }
}

/// Error diffusion onto PaletteMap's exact six colours and OkLab metric.
/// Kernel 0 = Floyd–Steinberg, 1 = Atkinson. Alpha and amount semantics match
/// the other dithers; the source palette itself is not user-serialized here.
pub const DITHER_PALETTE_EXTENDED_16: [Rgba8; 16] = [
    Rgba8::BLACK,
    Rgba8::opaque(0x1d, 0x2b, 0x53),
    Rgba8::opaque(0x7e, 0x25, 0x53),
    Rgba8::opaque(0x00, 0x87, 0x51),
    Rgba8::opaque(0xab, 0x52, 0x36),
    Rgba8::opaque(0x5f, 0x57, 0x4f),
    Rgba8::opaque(0xc2, 0xc3, 0xc7),
    Rgba8::opaque(0xff, 0xf1, 0xe8),
    Rgba8::opaque(0xff, 0x00, 0x4d),
    Rgba8::opaque(0xff, 0xa3, 0x00),
    Rgba8::opaque(0xff, 0xec, 0x27),
    Rgba8::opaque(0x00, 0xe4, 0x36),
    Rgba8::opaque(0x29, 0xad, 0xff),
    Rgba8::opaque(0x83, 0x76, 0x9c),
    Rgba8::opaque(0xff, 0x77, 0xa8),
    Rgba8::opaque(0xff, 0xcc, 0xaa),
];
pub fn palette_dither(input: &Surface, kernel: u32, amount: f32) -> Surface {
    palette_dither_with_palette(input, kernel, amount, 0)
}
pub fn palette_dither_with_palette(
    input: &Surface,
    kernel: u32,
    amount: f32,
    palette_choice: u32,
) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    let colors: &[Rgba8] = if palette_choice == 0 {
        &crate::recolor_effects::PALETTE_MAP_DEFAULT_COLORS
    } else {
        &DITHER_PALETTE_EXTENDED_16
    };
    let palette: Vec<[f32; 3]> = colors
        .iter()
        .map(|p| crate::recolor_effects::rgba_to_oklab(*p))
        .collect();
    let w = input.width() as usize;
    let h = input.height() as usize;
    let n = w * h;
    // SoA layout for cache-friendly streaming: three contiguous f32 planes
    // instead of an AoS Vec<[f32;3]>. Error diffusion touches each plane
    // sequentially, so this halves cache misses on the error-propagation writes.
    let mut work_l = vec![0.0f32; n];
    let mut work_a = vec![0.0f32; n];
    let mut work_b = vec![0.0f32; n];
    for (i, p) in input.pixels().iter().enumerate() {
        let lab = crate::recolor_effects::rgba_to_oklab(*p);
        work_l[i] = lab[0];
        work_a[i] = lab[1];
        work_b[i] = lab[2];
    }
    // Precompute reciprocal constants.
    let inv_neutral = 1.0 / 0.18;
    let inv_chroma_l = 1.0 / 0.30;
    let inv_chroma_ab = 1.0 / 0.02;
    const FS: [(isize, isize, f32); 4] = [
        (1, 0, 7.0 / 16.0),
        (-1, 1, 3.0 / 16.0),
        (0, 1, 5.0 / 16.0),
        (1, 1, 1.0 / 16.0),
    ];
    const AT: [(isize, isize, f32); 6] = [
        (1, 0, 1.0 / 8.0),
        (2, 0, 1.0 / 8.0),
        (-1, 1, 1.0 / 8.0),
        (0, 1, 1.0 / 8.0),
        (1, 1, 1.0 / 8.0),
        (0, 2, 1.0 / 8.0),
    ];
    let neighbors: &[(isize, isize, f32)] = if kernel == 0 { &FS } else { &AT };
    let src = input.pixels();
    let dst = out.pixels_mut();
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let i = row + x;
            let lab = [work_l[i], work_a[i], work_b[i]];
            let neutral = lab[1] * lab[1] + lab[2] * lab[2] <= 0.02 * 0.02;
            let mut best = 0;
            let mut best_dist = f32::INFINITY;
            for (index, candidate) in palette.iter().enumerate() {
                let dl = lab[0] - candidate[0];
                let distance = if neutral {
                    let t = dl * inv_neutral;
                    t * t
                } else {
                    let tl = dl * inv_chroma_l;
                    let da = lab[1] - candidate[1];
                    let db = lab[2] - candidate[2];
                    tl * tl + (da * da + db * db) * inv_chroma_ab
                };
                if distance < best_dist {
                    best_dist = distance;
                    best = index;
                }
            }
            let mapped = palette[best];
            let error = [lab[0] - mapped[0], lab[1] - mapped[1], lab[2] - mapped[2]];
            for (dx, dy, weight) in neighbors {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && nx < w as isize && ny < h as isize {
                    let ni = ny as usize * w + nx as usize;
                    work_l[ni] += error[0] * weight;
                    work_a[ni] += error[1] * weight;
                    work_b[ni] += error[2] * weight;
                }
            }
            let p = src[i];
            let mapped = colors[best];
            dst[i] = Rgba8::new(
                blend_byte(p.r, mapped.r, amount_byte),
                blend_byte(p.g, mapped.g, amount_byte),
                blend_byte(p.b, mapped.b, amount_byte),
                p.a,
            );
        }
    }
    out
}

/// Fixed 64×64 void-and-cluster ordered dither, quantized to 2–4 gray levels.
pub fn blue_noise_channel(luma: u8, x: u32, y: u32, levels: u32) -> u8 {
    let steps = levels.clamp(2, 4) - 1;
    let mask = BLUE_NOISE_64[(y as usize % 64) * 64 + x as usize % 64] as u32;
    let scaled = 2 * luma as u32 * steps * 256 + (2 * mask + 1) * 255;
    let quant = (scaled / 130560).min(steps);
    (quant * 255 / steps) as u8
}
pub fn blue_noise(input: &Surface, levels: u32, amount: f32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    for (y, row) in out
        .pixels_mut()
        .chunks_exact_mut(input.width() as usize)
        .enumerate()
    {
        for (x, pixel) in row.iter_mut().enumerate() {
            let source = *pixel;
            let mono = blue_noise_channel(
                luma_byte(source.r, source.g, source.b),
                x as u32,
                y as u32,
                levels,
            );
            *pixel = Rgba8::new(
                blend_byte(source.r, mono, amount_byte),
                blend_byte(source.g, mono, amount_byte),
                blend_byte(source.b, mono, amount_byte),
                source.a,
            );
        }
    }
    out
}

pub fn blue_noise_with_color(input: &Surface, levels: u32, amount: f32, color: bool) -> Surface {
    if !color {
        return blue_noise(input, levels, amount);
    }
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    for (y, row) in out
        .pixels_mut()
        .chunks_exact_mut(input.width() as usize)
        .enumerate()
    {
        for (x, pixel) in row.iter_mut().enumerate() {
            let p = *pixel;
            let r = blue_noise_channel(p.r, x as u32, y as u32, levels);
            let g = blue_noise_channel(p.g, x as u32, y as u32, levels);
            let b = blue_noise_channel(p.b, x as u32, y as u32, levels);
            *pixel = Rgba8::new(
                blend_byte(p.r, r, amount_byte),
                blend_byte(p.g, g, amount_byte),
                blend_byte(p.b, b, amount_byte),
                p.a,
            );
        }
    }
    out
}

/// Shift each cell by one hash offset. Alpha stays on the destination pixel.
pub fn block_shift(input: &Surface, cell: u32, amount: u32, seed: u32) -> Surface {
    let amount = sanitize_block_amount(amount);
    let mut out = input.clone();
    if amount == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = block_delta(x, y, cell, amount, seed);
            let sample = sample_clamped(src, width, height, x as i32 + dx, y as i32 + dy);
            let index = y as usize * width as usize + x as usize;
            out.pixels_mut()[index] = Rgba8::new(sample.r, sample.g, sample.b, src[index].a);
        }
    }
    out
}

/// Tint shadows and highlights. Alpha stays on the destination pixel.
pub fn split_tone(
    input: &Surface,
    shadow_r: u8,
    shadow_g: u8,
    shadow_b: u8,
    highlight_r: u8,
    highlight_g: u8,
    highlight_b: u8,
    amount: f32,
) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    for pixel in out.pixels_mut() {
        let luma = luma_byte(pixel.r, pixel.g, pixel.b);
        *pixel = blend_rgb(
            *pixel,
            [
                split_tone_channel(pixel.r, shadow_r, highlight_r, luma),
                split_tone_channel(pixel.g, shadow_g, highlight_g, luma),
                split_tone_channel(pixel.b, shadow_b, highlight_b, luma),
            ],
            amount_byte,
        );
    }
    out
}

/// Bleach bypass. Alpha stays on the destination pixel.
pub fn bleach_bypass(input: &Surface, amount: f32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    for pixel in out.pixels_mut() {
        let luma = luma_byte(pixel.r, pixel.g, pixel.b);
        *pixel = blend_rgb(
            *pixel,
            [
                bleach_channel(pixel.r, luma),
                bleach_channel(pixel.g, luma),
                bleach_channel(pixel.b, luma),
            ],
            amount_byte,
        );
    }
    out
}

/// Cyanotype. Alpha stays on the destination pixel.
pub fn cyanotype(input: &Surface, amount: f32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    for pixel in out.pixels_mut() {
        *pixel = blend_rgb(
            *pixel,
            cyanotype_rgb(luma_byte(pixel.r, pixel.g, pixel.b)),
            amount_byte,
        );
    }
    out
}

/// Cool neon colour grade with saturated chroma, blue/cyan shadows, strong
/// white highlights and optional bright-pass bloom. Alpha is byte-exact.
pub fn neonfy(
    input: &Surface,
    strength: f32,
    whiteness: f32,
    neonization: f32,
    cool_tint: f32,
    glow_amount: f32,
) -> Surface {
    let strength = sanitize_blend_amount(strength);
    let whiteness = sanitize_blend_amount(whiteness);
    let neonization = sanitize_neonfy_extended(neonization);
    let cool_tint = sanitize_blend_amount(cool_tint);
    let glow_amount = sanitize_neonfy_extended(glow_amount);
    let mut out = input.clone();
    if strength <= 0.0 || input.is_empty() {
        return out;
    }
    let chroma_scale = 1.0 + 2.2 * neonization;
    let contrast = 1.0 + 0.55 * whiteness;
    let smoothstep = |value: f32| {
        let t = value.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    for pixel in out.pixels_mut() {
        let original = *pixel;
        let r = f32::from(original.r) / 255.0;
        let g = f32::from(original.g) / 255.0;
        let b = f32::from(original.b) / 255.0;
        let luma = LUMA_RED * r + LUMA_GREEN * g + LUMA_BLUE * b;
        let shadow = (1.0 - luma) * (1.0 - luma);
        let highlight = smoothstep((luma - 0.55) / 0.45);
        let midtone = (1.0 - (2.0 * luma - 1.0).abs()) * cool_tint;

        let mut nr = luma + (r - luma) * chroma_scale;
        let mut ng = luma + (g - luma) * chroma_scale;
        let mut nb = luma + (b - luma) * chroma_scale;
        nr = (nr - 0.45) * contrast + 0.45;
        ng = (ng - 0.45) * contrast + 0.45;
        nb = (nb - 0.45) * contrast + 0.45;

        nr -= shadow * 0.08 * cool_tint;
        ng += shadow * 0.04 * cool_tint + midtone * 0.08;
        nb += shadow * 0.30 * cool_tint + midtone * 0.12;
        let white = highlight * whiteness * 0.55;
        nr += white;
        ng += white;
        nb += white;

        *pixel = Rgba8::from_f32([
            r + (nr - r) * strength,
            g + (ng - g) * strength,
            b + (nb - b) * strength,
            f32::from(original.a) / 255.0,
        ])
        .with_alpha(original.a);
    }
    if glow_amount > 0.0 {
        let radius = 2.0 + glow_amount * 8.0;
        return neonfy_bloom(out, radius, glow_amount * strength * 1.4);
    }
    out
}

fn sanitize_neonfy_extended(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, NEONFY_EXTENDED_MAX)
    } else {
        0.0
    }
}

fn neonfy_bloom(input: Surface, radius: f32, intensity: f32) -> Surface {
    if input.width() < 8 || input.height() < 8 {
        return glow(&input, radius, intensity);
    }
    let width = input.width() as usize;
    let height = input.height() as usize;
    let small_width = input.width().div_ceil(4) as usize;
    let small_height = input.height().div_ceil(4) as usize;
    let mut small = Surface::transparent(small_width as u32, small_height as u32);
    let source = input.pixels();
    let small_pixels = small.pixels_mut();
    for sy in 0..small_height {
        let y0 = (sy * 4).min(height);
        let y1 = (y0 + 4).min(height);
        for sx in 0..small_width {
            let x0 = (sx * 4).min(width);
            let x1 = (x0 + 4).min(width);
            let mut sum = [0u32; 3];
            for row in source[y0 * width..y1 * width].chunks_exact(width) {
                for pixel in &row[x0..x1] {
                    sum[0] += u32::from(pixel.r);
                    sum[1] += u32::from(pixel.g);
                    sum[2] += u32::from(pixel.b);
                }
            }
            let count = ((x1 - x0) * (y1 - y0)) as u32;
            small_pixels[sy * small_width + sx] = Rgba8::opaque(
                (sum[0] / count) as u8,
                (sum[1] / count) as u8,
                (sum[2] / count) as u8,
            );
        }
    }
    let blurred = gaussian_blur(&small, (radius / 4.0).max(0.4));
    let axis_map = |output: usize, source: usize| {
        (0..output)
            .map(|index| {
                let position = ((index as f32 + 0.5) * source as f32 / output as f32 - 0.5)
                    .clamp(0.0, source as f32 - 1.0);
                let first = position.floor() as usize;
                let second = (first + 1).min(source - 1);
                (first, second, position - first as f32)
            })
            .collect::<Vec<_>>()
    };
    let x_map = axis_map(width, small_width);
    let y_map = axis_map(height, small_height);
    let mut out = input;
    let blurred_pixels = blurred.pixels();
    let destination = out.pixels_mut();
    for (y, &(y0, y1, ty)) in y_map.iter().enumerate() {
        let top = &blurred_pixels[y0 * small_width..(y0 + 1) * small_width];
        let bottom = &blurred_pixels[y1 * small_width..(y1 + 1) * small_width];
        for (x, &(x0, x1, tx)) in x_map.iter().enumerate() {
            let pixel = &mut destination[y * width + x];
            let original = *pixel;
            let [r, g, b, _] = original.to_f32();
            let sample = |channel: fn(Rgba8) -> u8| {
                let a = channel(top[x0]) as f32;
                let b = channel(top[x1]) as f32;
                let c = channel(bottom[x0]) as f32;
                let d = channel(bottom[x1]) as f32;
                ((a + (b - a) * tx) + ((c + (d - c) * tx) - (a + (b - a) * tx)) * ty) / 255.0
            };
            let channel = |base: f32, blurred: f32| {
                let screen = (blurred * intensity).clamp(0.0, 1.0);
                (1.0 - (1.0 - base) * (1.0 - screen)).clamp(0.0, 1.0)
            };
            *pixel = Rgba8::from_f32([
                channel(r, sample(|pixel| pixel.r)),
                channel(g, sample(|pixel| pixel.g)),
                channel(b, sample(|pixel| pixel.b)),
                1.0,
            ])
            .with_alpha(original.a);
        }
    }
    out
}

/// Night vision. Alpha stays on the destination pixel.
pub fn night_vision(input: &Surface, amount: f32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * width as usize + x as usize;
            let pixel = input.pixels()[index];
            out.pixels_mut()[index] = blend_rgb(
                pixel,
                night_rgb(luma_byte(pixel.r, pixel.g, pixel.b), y),
                amount_byte,
            );
        }
    }
    out
}

/// Blend toward the false-color ramp. Alpha stays on the destination pixel.
pub fn thermal(input: &Surface, amount: f32) -> Surface {
    let amount_byte = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount_byte == 0 || input.is_empty() {
        return out;
    }
    for pixel in out.pixels_mut() {
        let mapped = thermal_rgb(luma_byte(pixel.r, pixel.g, pixel.b));
        *pixel = Rgba8::new(
            blend_byte(pixel.r, mapped[0], amount_byte),
            blend_byte(pixel.g, mapped[1], amount_byte),
            blend_byte(pixel.b, mapped[2], amount_byte),
            pixel.a,
        );
    }
    out
}

/// Apply `spec` to `input`. The result has the same dimensions; an empty
/// surface yields an empty surface of the same size.
///
/// Pointwise specs run through [`apply_effect_pixel`]; [`EffectSpec::GaussianBlur`]
/// dispatches to the separable [`gaussian_blur`] convolution.
pub fn apply_effect(input: &Surface, spec: &EffectSpec) -> Surface {
    match spec.sanitized() {
        EffectSpec::GaussianBlur { radius } => return gaussian_blur(input, radius),
        EffectSpec::Levels {
            black,
            white,
            gamma,
        } => return apply_lut(input, &levels_lut(black, white, gamma)),
        EffectSpec::Posterize { levels } => return apply_lut(input, &posterize_lut(levels)),
        EffectSpec::Pixelate { size } => return pixelate(input, size),
        EffectSpec::EdgeDetect { strength } => return edge_detect(input, strength),
        EffectSpec::Noise { amount, monochrome } => return noise(input, amount, monochrome),
        EffectSpec::Sharpen { amount } => return sharpen(input, amount),
        EffectSpec::Emboss { amount } => return emboss(input, amount),
        EffectSpec::Curves { points } => return apply_lut(input, &curves_lut(points)),
        EffectSpec::Glow { radius, intensity } => return glow(input, radius, intensity),
        EffectSpec::OilPaint { brush_size } => return oil_paint(input, brush_size),
        EffectSpec::MotionBlur { distance, angle } => {
            return motion_blur(input, distance, angle);
        }
        EffectSpec::PencilSketch { strength } => return pencil_sketch(input, strength),
        EffectSpec::HueSaturation {
            hue,
            saturation,
            lightness,
        } => return hue_saturation(input, hue, saturation, lightness),
        EffectSpec::Exposure { amount } => return exposure(input, amount),
        EffectSpec::TemperatureTint { temperature, tint } => {
            return temperature_tint(input, temperature, tint);
        }
        EffectSpec::Desaturate { amount } => return desaturate(input, amount),
        EffectSpec::InvertAlpha => return invert_alpha(input),
        EffectSpec::AutoLevel => return auto_level(input),
        EffectSpec::Vignette { amount, radius } => return vignette(input, amount, radius),
        EffectSpec::InkSketch { strength } => return ink_sketch(input, strength),
        EffectSpec::Clouds { scale, seed } => return clouds(input, scale, seed),
        EffectSpec::DropShadow {
            offset_x,
            offset_y,
            radius,
            opacity,
            color,
        } => {
            return drop_shadow(input, offset_x, offset_y, radius, opacity, color);
        }
        EffectSpec::Outline { width, color } => return outline(input, width, color),
        EffectSpec::SharpenLaplacian { amount } => return sharpen_laplacian(input, amount),
        EffectSpec::DirectionalEmboss { angle, strength } => {
            return directional_emboss(input, angle, strength);
        }
        EffectSpec::RadialBlur { angle_degrees } => {
            return radial_blur(input, angle_degrees);
        }
        EffectSpec::ZoomBlur { amount } => return zoom_blur(input, amount),
        EffectSpec::Bulge { amount } => return bulge(input, amount),
        EffectSpec::Twist { angle_degrees } => return twist(input, angle_degrees),
        EffectSpec::BlackAndWhite { red, green, blue } => {
            return black_and_white(input, red, green, blue);
        }
        EffectSpec::MedianBlur { radius } => return median_blur(input, radius),
        EffectSpec::SurfaceBlur { radius, threshold } => {
            return surface_blur(input, radius, threshold);
        }
        EffectSpec::RedEyeRemoval { amount } => return red_eye_removal(input, amount),
        EffectSpec::FragmentBlur {
            fragments,
            distance,
            rotation_degrees,
        } => {
            return fragment_blur(input, fragments, distance, rotation_degrees);
        }
        EffectSpec::Tile {
            tile_size,
            intensity,
            rotation_degrees,
        } => {
            return tile(input, tile_size, intensity, rotation_degrees);
        }
        EffectSpec::ColorBalance {
            cyan_red,
            magenta_green,
            yellow_blue,
        } => {
            return color_balance(input, cyan_red, magenta_green, yellow_blue);
        }
        EffectSpec::HighlightsShadows {
            highlights,
            shadows,
        } => {
            return highlights_shadows(input, highlights, shadows);
        }
        EffectSpec::JuliaFractal {
            zoom,
            angle_degrees,
            iterations,
        } => {
            return julia_fractal(input, zoom, angle_degrees, iterations);
        }
        EffectSpec::Mandelbrot {
            zoom,
            center_x,
            center_y,
        } => {
            return mandelbrot(input, zoom, center_x, center_y);
        }
        EffectSpec::Lens { amount } => return lens(input, amount),
        EffectSpec::Dents { scale, depth } => return dents(input, scale, depth),
        EffectSpec::Bevel {
            angle_degrees,
            strength,
        } => return bevel(input, angle_degrees, strength),
        EffectSpec::PolarInversion { amount } => return polar_inversion(input, amount),
        EffectSpec::Soften { amount } => return soften(input, amount),
        EffectSpec::ReduceNoise { radius, strength } => {
            return reduce_noise(input, radius, strength);
        }
        EffectSpec::Scanlines { spacing, strength } => return scanlines(input, spacing, strength),
        EffectSpec::ChromaticAberration { offset } => {
            return chromatic_aberration(input, offset);
        }
        EffectSpec::FrostedGlass { radius, seed } => return frosted_glass(input, radius, seed),
        EffectSpec::Wave {
            wavelength,
            amplitude,
        } => return wave(input, wavelength, amplitude),
        EffectSpec::Kaleidoscope { tile, amount } => return kaleidoscope(input, tile, amount),
        EffectSpec::Halftone { cell, strength } => return halftone(input, cell, strength),
        EffectSpec::Duotone {
            shadow_r,
            shadow_g,
            shadow_b,
            highlight_r,
            highlight_g,
            highlight_b,
            amount,
        } => {
            return duotone(
                input,
                shadow_r,
                shadow_g,
                shadow_b,
                highlight_r,
                highlight_g,
                highlight_b,
                amount,
            );
        }
        EffectSpec::Slice { band, amount, seed } => return slice(input, band, amount, seed),
        EffectSpec::Thermal { amount } => return thermal(input, amount),
        EffectSpec::Mirror { axis, amount } => return mirror(input, axis, amount),
        EffectSpec::Offset { dx, dy } => return offset(input, dx, dy),
        EffectSpec::Shear { amount } => return shear(input, amount),
        EffectSpec::Ripple {
            wavelength,
            amplitude,
        } => return ripple(input, wavelength, amplitude),
        EffectSpec::Atkinson {
            threshold,
            amount,
            color,
        } => return atkinson_with_color(input, threshold, amount, color),
        EffectSpec::FloydSteinberg {
            threshold,
            amount,
            color,
        } => {
            return floyd_steinberg_with_color(input, threshold, amount, color);
        }
        EffectSpec::PaletteDither {
            kernel,
            amount,
            palette,
        } => {
            return palette_dither_with_palette(input, kernel, amount, palette);
        }
        EffectSpec::BlueNoise {
            levels,
            amount,
            color,
        } => return blue_noise_with_color(input, levels, amount, color),
        EffectSpec::Bayer { levels, amount } => return bayer(input, levels, amount),
        EffectSpec::BlockShift { cell, amount, seed } => {
            return block_shift(input, cell, amount, seed);
        }
        EffectSpec::SplitTone {
            shadow_r,
            shadow_g,
            shadow_b,
            highlight_r,
            highlight_g,
            highlight_b,
            amount,
        } => {
            return split_tone(
                input,
                shadow_r,
                shadow_g,
                shadow_b,
                highlight_r,
                highlight_g,
                highlight_b,
                amount,
            );
        }
        EffectSpec::BleachBypass { amount } => return bleach_bypass(input, amount),
        EffectSpec::Cyanotype { amount } => return cyanotype(input, amount),
        EffectSpec::NightVision { amount } => return night_vision(input, amount),
        EffectSpec::XdogInk {
            sigma,
            tau,
            epsilon,
            phi,
            paper,
        } => return crate::lineart::xdog_ink(input, sigma, tau, epsilon, phi, paper),
        EffectSpec::SobelLines {
            strength,
            threshold,
            paper,
        } => return crate::lineart::sobel_lines(input, strength, threshold, paper),
        EffectSpec::Hatching {
            angle,
            spacing,
            thickness,
            density,
            cross,
        } => {
            return crate::lineart::hatching(input, angle, spacing, thickness, density, cross);
        }
        EffectSpec::Contour { levels, thickness } => {
            return crate::lineart::contour(input, levels, thickness);
        }
        EffectSpec::GradientMap {
            positions,
            colors,
            amount,
        } => {
            return crate::recolor_effects::gradient_map(input, positions, colors, amount);
        }
        EffectSpec::OklchTint {
            hue,
            chroma,
            neutral_threshold,
            strength,
            neutrals_only,
        } => {
            return crate::recolor_effects::oklch_tint(
                input,
                hue,
                chroma,
                neutral_threshold,
                strength,
                neutrals_only,
            );
        }
        EffectSpec::PaletteMap {
            colors,
            softness,
            strength,
            preserve_luminance,
        } => {
            return crate::recolor_effects::palette_map(
                input,
                colors,
                softness,
                strength,
                preserve_luminance,
            );
        }
        EffectSpec::ColorTransfer {
            moments,
            preserve_luminance,
            strength,
        } => {
            return crate::recolor_effects::color_transfer(
                input,
                moments,
                preserve_luminance,
                strength,
            );
        }
        EffectSpec::HistogramMatch {
            target_quantiles,
            preserve_luminance,
            strength,
        } => {
            return crate::recolor_effects::histogram_match(
                input,
                target_quantiles,
                preserve_luminance,
                strength,
            );
        }
        EffectSpec::CubeLut {
            size,
            table,
            domain_min,
            domain_max,
            strength,
        } => {
            return crate::cube_lut::apply_cube_lut(
                input, size, &table, domain_min, domain_max, strength,
            );
        }
        EffectSpec::SelectiveChroma {
            source_hue,
            hue_width,
            target_hue,
            chroma_scale,
            neutral_threshold,
            strength,
        } => {
            return crate::recolor_effects::selective_chroma(
                input,
                source_hue,
                hue_width,
                target_hue,
                chroma_scale,
                neutral_threshold,
                strength,
            );
        }
        EffectSpec::Neonfy {
            strength,
            whiteness,
            neonization,
            cool_tint,
            glow,
        } => return neonfy(input, strength, whiteness, neonization, cool_tint, glow),
        EffectSpec::HighlightStreak {
            length,
            threshold,
            decay,
            axis,
        } => {
            return crate::glitch_effects::highlight_streak(input, length, threshold, decay, axis);
        }
        EffectSpec::PixelSort {
            lo,
            hi,
            direction,
            mode,
            amount,
        } => {
            return crate::glitch_effects::pixel_sort(input, lo, hi, direction, mode, amount);
        }
        EffectSpec::TrackingTear {
            band,
            chance,
            amount,
            bar,
            skew,
            wrap,
            seed,
        } => {
            return crate::glitch_effects::tracking_tear(
                input, band, chance, amount, bar, skew, wrap, seed,
            );
        }
        EffectSpec::RgbSplit {
            rx,
            ry,
            gx,
            gy,
            bx,
            by,
        } => {
            return crate::glitch_effects::rgb_split(input, rx, ry, gx, gy, bx, by);
        }
        EffectSpec::ChromaBleed { radius, subsample } => {
            return crate::glitch_effects::chroma_bleed(input, radius, subsample);
        }
        EffectSpec::EchoTrail {
            dx,
            dy,
            count,
            decay,
        } => {
            return crate::glitch_effects::echo_trail(input, dx, dy, count, decay);
        }
        EffectSpec::EdgeDisplace {
            amount,
            threshold,
            max_shift,
            axis,
        } => {
            return crate::glitch_effects::edge_displace(input, amount, threshold, max_shift, axis);
        }
        EffectSpec::MacroblockCopy {
            cell,
            chance,
            amount,
            seed,
        } => {
            return crate::glitch_effects::macroblock_copy(input, cell, chance, amount, seed);
        }
        EffectSpec::BitCrush {
            shift_r,
            shift_g,
            shift_b,
            mask,
            xor_x,
            xor_y,
            amount,
        } => {
            return crate::glitch_effects::bit_crush(
                input, shift_r, shift_g, shift_b, mask, xor_x, xor_y, amount,
            );
        }
        EffectSpec::SignalDropout {
            chance,
            max_bars,
            max_width,
            mode,
            seed,
            axis,
        } => {
            return crate::glitch_effects::signal_dropout_axis(
                input, chance, max_bars, max_width, mode, seed, axis,
            );
        }
        _ => {}
    }
    let mut out = input.clone();
    let sanitized = spec.sanitized();
    for pixel in out.pixels_mut() {
        *pixel = apply_effect_pixel_sanitized(*pixel, &sanitized);
    }
    out
}

/// Apply a per-channel lookup table; alpha is copied unchanged.
fn apply_lut(input: &Surface, lut: &[u8; 256]) -> Surface {
    let mut out = input.clone();
    for pixel in out.pixels_mut() {
        *pixel = Rgba8::new(
            lut[pixel.r as usize],
            lut[pixel.g as usize],
            lut[pixel.b as usize],
            pixel.a,
        );
    }
    out
}

/// Compose `effected` over `base`, weighted by `selection` coverage.
///
/// * `selection = None` means "no mask": `effected` replaces `base` pixel by
///   pixel (matching how [`crate::brush::paint_line`] treats an absent
///   selection).
/// * `Some(mask)`: coverage 0 keeps the original pixel, coverage 255 takes the
///   effected pixel, intermediate coverage blends linearly per RGBA channel
///   (straight-alpha lerp; effects preserve alpha, so no fringes appear).
/// * The output always has `base`'s dimensions. Pixels present in `base` but
///   missing in `effected` stay original.
pub fn apply_masked(base: &Surface, effected: &Surface, selection: Option<&Selection>) -> Surface {
    let mut out = base.clone();
    let width = base.width() as usize;
    if width == 0 || base.height() == 0 {
        return out;
    }
    match selection {
        None => {
            for (index, dst) in out.pixels_mut().iter_mut().enumerate() {
                if let Some(src) = effected.pixels().get(index) {
                    *dst = *src;
                }
            }
        }
        Some(mask) => {
            for (index, dst) in out.pixels_mut().iter_mut().enumerate() {
                let coverage =
                    mask.coverage(Point::new((index % width) as i32, (index / width) as i32));
                if coverage == 0 {
                    continue;
                }
                if let Some(src) =
                    effected.get(Point::new((index % width) as i32, (index / width) as i32))
                {
                    *dst = dst.lerp(src, f32::from(coverage) / 255.0);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{Rect, Size};

    fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
        Rgba8::new(r, g, b, a)
    }

    fn surface_of(pixels: &[Rgba8]) -> Surface {
        Surface::from_pixels(pixels.len() as u32, 1, pixels.to_vec()).expect("valid surface")
    }

    #[test]
    fn labels_and_display_are_stable() {
        assert_eq!(EffectSpec::Invert.label(), "Invert");
        assert_eq!(EffectSpec::Grayscale.label(), "Grayscale");
        assert_eq!(EffectSpec::Sepia.label(), "Sepia");
        assert_eq!(
            EffectSpec::BrightnessContrast {
                brightness: 0.0,
                contrast: 0.0
            }
            .label(),
            "Brightness/Contrast"
        );
        assert_eq!(
            EffectSpec::GaussianBlur { radius: 3.0 }.label(),
            "Gaussian Blur"
        );
        assert_eq!(
            EffectSpec::Curves {
                points: CURVES_IDENTITY
            }
            .label(),
            "Curves"
        );
        assert_eq!(
            EffectSpec::Glow {
                radius: 4.0,
                intensity: 1.0
            }
            .label(),
            "Glow"
        );
        assert_eq!(
            EffectSpec::Levels {
                black: 0.0,
                white: 1.0,
                gamma: 1.0
            }
            .label(),
            "Levels"
        );
        assert_eq!(EffectSpec::Posterize { levels: 8 }.label(), "Posterize");
        let spec = EffectSpec::Sepia;
        assert_eq!(format!("{spec}"), "Sepia");
    }

    #[test]
    fn mode_ids_are_stable_and_roundtrip() {
        assert_eq!(EffectSpec::COUNT, EffectSpec::ALL.len());
        for (index, spec) in EffectSpec::ALL.into_iter().enumerate() {
            assert_eq!(spec.mode_id(), index as u32);
            assert_eq!(EffectSpec::from_mode_id(index as u32), Some(spec));
        }
        assert_eq!(EffectSpec::from_mode_id(99), None);
        // A BrightnessContrast spec keeps its id regardless of parameters.
        let bc = EffectSpec::BrightnessContrast {
            brightness: 0.4,
            contrast: -0.2,
        };
        assert_eq!(bc.mode_id(), 2);
        assert_eq!(EffectSpec::from_mode_id(2), Some(EffectSpec::ALL[2]));
        // GaussianBlur keeps id 4 and round-trips with a neutral radius.
        let blur = EffectSpec::GaussianBlur { radius: 12.0 };
        assert_eq!(blur.mode_id(), 4);
        assert_eq!(
            EffectSpec::from_mode_id(4),
            Some(EffectSpec::GaussianBlur { radius: 0.0 })
        );
        assert_eq!(
            EffectSpec::Levels {
                black: 0.0,
                white: 1.0,
                gamma: 1.0
            }
            .mode_id(),
            5
        );
        assert_eq!(EffectSpec::Posterize { levels: 8 }.mode_id(), 6);
        assert_eq!(
            EffectSpec::from_mode_id(5),
            Some(EffectSpec::Levels {
                black: 0.0,
                white: 1.0,
                gamma: 1.0
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(6),
            Some(EffectSpec::Posterize { levels: 8 })
        );
        assert_eq!(EffectSpec::Pixelate { size: 8 }.mode_id(), 7);
        assert_eq!(
            EffectSpec::from_mode_id(7),
            Some(EffectSpec::Pixelate { size: 8 })
        );
        assert_eq!(EffectSpec::EdgeDetect { strength: 1.0 }.mode_id(), 8);
        assert_eq!(
            EffectSpec::from_mode_id(8),
            Some(EffectSpec::EdgeDetect { strength: 1.0 })
        );
        assert_eq!(EffectSpec::Threshold { level: 0.5 }.mode_id(), 9);
        assert_eq!(
            EffectSpec::from_mode_id(9),
            Some(EffectSpec::Threshold { level: 0.5 })
        );
        assert_eq!(
            EffectSpec::Noise {
                amount: 0.25,
                monochrome: true
            }
            .mode_id(),
            10
        );
        assert_eq!(
            EffectSpec::from_mode_id(10),
            Some(EffectSpec::Noise {
                amount: 0.25,
                monochrome: false
            })
        );
        assert_eq!(EffectSpec::Sharpen { amount: 1.0 }.mode_id(), 11);
        assert_eq!(
            EffectSpec::from_mode_id(11),
            Some(EffectSpec::Sharpen { amount: 1.0 })
        );
        assert_eq!(EffectSpec::Emboss { amount: 1.0 }.mode_id(), 12);
        assert_eq!(
            EffectSpec::from_mode_id(12),
            Some(EffectSpec::Emboss { amount: 1.0 })
        );
        assert_eq!(
            EffectSpec::Curves {
                points: CURVES_IDENTITY
            }
            .mode_id(),
            13
        );
        assert_eq!(
            EffectSpec::from_mode_id(13),
            Some(EffectSpec::Curves {
                points: CURVES_IDENTITY
            })
        );
        assert_eq!(
            EffectSpec::Glow {
                radius: 8.0,
                intensity: 1.0
            }
            .mode_id(),
            14
        );
        assert_eq!(
            EffectSpec::from_mode_id(14),
            Some(EffectSpec::Glow {
                radius: 8.0,
                intensity: 1.0
            })
        );
    }

    #[test]
    fn serde_roundtrip_for_every_variant() {
        let specs = [
            EffectSpec::Invert,
            EffectSpec::Grayscale,
            EffectSpec::Sepia,
            EffectSpec::BrightnessContrast {
                brightness: -0.25,
                contrast: 0.75,
            },
            EffectSpec::GaussianBlur { radius: 3.0 },
            EffectSpec::Levels {
                black: 0.1,
                white: 0.9,
                gamma: 2.2,
            },
            EffectSpec::Posterize { levels: 5 },
            EffectSpec::Pixelate { size: 6 },
            EffectSpec::EdgeDetect { strength: 2.5 },
            EffectSpec::Threshold { level: 0.7 },
            EffectSpec::Noise {
                amount: 0.3,
                monochrome: true,
            },
            EffectSpec::Sharpen { amount: 1.5 },
            EffectSpec::Emboss { amount: 1.2 },
            EffectSpec::Curves {
                points: [0, 32, 128, 224, 255],
            },
            EffectSpec::Glow {
                radius: 5.0,
                intensity: 2.5,
            },
            EffectSpec::OilPaint { brush_size: 4 },
            EffectSpec::MotionBlur {
                distance: 5.0,
                angle: 30.0,
            },
            EffectSpec::PencilSketch { strength: 2.0 },
            EffectSpec::HueSaturation {
                hue: 30.0,
                saturation: 0.25,
                lightness: -0.1,
            },
            EffectSpec::Exposure { amount: 1.25 },
            EffectSpec::TemperatureTint {
                temperature: 0.4,
                tint: -0.2,
            },
            EffectSpec::Desaturate { amount: 0.75 },
            EffectSpec::InvertAlpha,
            EffectSpec::AutoLevel,
            EffectSpec::Vignette {
                amount: 0.3,
                radius: 0.7,
            },
            EffectSpec::InkSketch { strength: 1.5 },
            EffectSpec::Clouds {
                scale: 32.0,
                seed: 7,
            },
            EffectSpec::DropShadow {
                offset_x: 3,
                offset_y: -2,
                radius: 5.0,
                opacity: 0.75,
                color: Rgba8::new(10, 20, 30, 200),
            },
            EffectSpec::Outline {
                width: 4,
                color: Rgba8::new(1, 2, 3, 4),
            },
            EffectSpec::SharpenLaplacian { amount: 2.5 },
            EffectSpec::DirectionalEmboss {
                angle: 120.0,
                strength: 3.0,
            },
            EffectSpec::RadialBlur {
                angle_degrees: 30.0,
            },
            EffectSpec::ZoomBlur { amount: 0.4 },
            EffectSpec::Bulge { amount: -0.25 },
            EffectSpec::Twist {
                angle_degrees: -45.0,
            },
            EffectSpec::BlackAndWhite {
                red: 0.5,
                green: 0.25,
                blue: 2.0,
            },
            EffectSpec::MedianBlur { radius: 3 },
            EffectSpec::SurfaceBlur {
                radius: 2,
                threshold: 40,
            },
            EffectSpec::RedEyeRemoval { amount: 0.75 },
            EffectSpec::FragmentBlur {
                fragments: 6,
                distance: 12.5,
                rotation_degrees: 90.0,
            },
            EffectSpec::Tile {
                tile_size: 64,
                intensity: -4.0,
                rotation_degrees: -15.0,
            },
            EffectSpec::ColorBalance {
                cyan_red: 0.5,
                magenta_green: -0.25,
                yellow_blue: 0.75,
            },
            EffectSpec::HighlightsShadows {
                highlights: 0.5,
                shadows: -0.25,
            },
            EffectSpec::JuliaFractal {
                zoom: 2.5,
                angle_degrees: 120.0,
                iterations: 200,
            },
            EffectSpec::Mandelbrot {
                zoom: 0.5,
                center_x: -1.25,
                center_y: 0.75,
            },
            EffectSpec::Lens { amount: -0.5 },
            EffectSpec::Dents {
                scale: 64.0,
                depth: 12.0,
            },
            EffectSpec::Bevel {
                angle_degrees: 120.0,
                strength: 1.5,
            },
            EffectSpec::PolarInversion { amount: -2.5 },
            EffectSpec::Soften { amount: 0.25 },
            EffectSpec::ReduceNoise {
                radius: 3,
                strength: 0.75,
            },
        ];
        for spec in specs {
            let json = serde_json::to_string(&spec).unwrap();
            let back: EffectSpec = serde_json::from_str(&json).unwrap();
            assert_eq!(back, spec, "json: {json}");
        }
        assert_eq!(
            serde_json::to_string(&EffectSpec::Sepia).unwrap(),
            "\"sepia\""
        );
        assert_eq!(
            serde_json::to_string(&EffectSpec::BrightnessContrast {
                brightness: 0.5,
                contrast: -0.5
            })
            .unwrap(),
            "{\"brightness_contrast\":{\"brightness\":0.5,\"contrast\":-0.5}}"
        );
        assert!(EffectSpec::default().is_identity());
    }

    #[test]
    fn invert_flips_rgb_and_keeps_alpha() {
        assert_eq!(
            apply_effect_pixel(pixel(10, 20, 30, 255), &EffectSpec::Invert),
            pixel(245, 235, 225, 255)
        );
        // Semi-transparent pixels keep their alpha exactly.
        assert_eq!(
            apply_effect_pixel(pixel(0, 0, 0, 77), &EffectSpec::Invert),
            pixel(255, 255, 255, 77)
        );
        // Fully transparent pixels stay invisible (alpha 0) even though the
        // hidden RGB is inverted too.
        let out = apply_effect_pixel(Rgba8::TRANSPARENT, &EffectSpec::Invert);
        assert_eq!(out.a, 0);
        assert_eq!((out.r, out.g, out.b), (255, 255, 255));
    }

    #[test]
    fn invert_is_its_own_inverse() {
        for value in [0u8, 1, 63, 128, 200, 255] {
            let source = pixel(value, 255 - value, value / 2, 200);
            let twice = apply_effect_pixel(
                apply_effect_pixel(source, &EffectSpec::Invert),
                &EffectSpec::Invert,
            );
            let diff = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
            assert!(diff(twice.r, source.r) <= 1);
            assert!(diff(twice.g, source.g) <= 1);
            assert!(diff(twice.b, source.b) <= 1);
            assert_eq!(twice.a, source.a);
        }
    }

    #[test]
    fn grayscale_uses_rec601_luma() {
        let red = apply_effect_pixel(pixel(255, 0, 0, 255), &EffectSpec::Grayscale);
        let expected = (0.299f32 * 255.0).round() as u8; // 76
        assert_eq!((red.r, red.g, red.b), (expected, expected, expected));
        // Pure white/black are fixed points; grey stays grey.
        assert_eq!(
            apply_effect_pixel(Rgba8::WHITE, &EffectSpec::Grayscale),
            Rgba8::WHITE
        );
        assert_eq!(
            apply_effect_pixel(Rgba8::BLACK, &EffectSpec::Grayscale),
            Rgba8::BLACK
        );
        let grey = apply_effect_pixel(pixel(128, 128, 128, 33), &EffectSpec::Grayscale);
        assert!((127..=128).contains(&grey.r));
        assert_eq!(grey.a, 33);
    }

    #[test]
    fn grayscale_of_primaries_matches_luma_coefficients() {
        let cases = [
            ((255, 0, 0), 0.299f32 * 255.0),
            ((0, 255, 0), 0.587f32 * 255.0),
            ((0, 0, 255), 0.114f32 * 255.0),
        ];
        for ((r, g, b), expected) in cases {
            let out = apply_effect_pixel(pixel(r, g, b, 255), &EffectSpec::Grayscale);
            let diff = (f32::from(out.r) - expected).abs();
            assert!(
                diff <= 1.0,
                "channel {r},{g},{b}: got {} expected {expected}",
                out.r
            );
            assert_eq!(out.r, out.g);
            assert_eq!(out.g, out.b);
        }
    }

    #[test]
    fn sepia_matches_reference_matrix() {
        assert_eq!(
            apply_effect_pixel(Rgba8::BLACK, &EffectSpec::Sepia),
            Rgba8::BLACK
        );
        let white = apply_effect_pixel(Rgba8::WHITE, &EffectSpec::Sepia);
        assert_eq!((white.r, white.g, white.b), (255, 255, 239));
        assert_eq!(white.a, 255);

        let out = apply_effect_pixel(pixel(200, 100, 50, 128), &EffectSpec::Sepia);
        let [r, g, b, _] = pixel(200, 100, 50, 0).to_f32();
        let expect = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        assert_eq!(out.r, expect(0.393 * r + 0.769 * g + 0.189 * b));
        assert_eq!(out.g, expect(0.349 * r + 0.686 * g + 0.168 * b));
        assert_eq!(out.b, expect(0.272 * r + 0.534 * g + 0.131 * b));
        assert_eq!(out.a, 128);
    }

    #[test]
    fn brightness_contrast_zero_is_identity() {
        for value in [0u8, 1, 64, 128, 192, 254, 255] {
            let source = pixel(value, 255 - value, value / 2, 111);
            let out = apply_effect_pixel(
                source,
                &EffectSpec::BrightnessContrast {
                    brightness: 0.0,
                    contrast: 0.0,
                },
            );
            let diff = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
            assert!(diff(out.r, source.r) <= 1 || value == 128);
            assert!(diff(out.g, source.g) <= 1);
            assert_eq!(out.a, source.a);
        }
    }

    #[test]
    fn brightness_offsets_towards_black_or_white() {
        let mid = pixel(128, 128, 128, 255);
        let brighter = apply_effect_pixel(
            mid,
            &EffectSpec::BrightnessContrast {
                brightness: 0.25,
                contrast: 0.0,
            },
        );
        assert!(brighter.r > mid.r);
        let darker = apply_effect_pixel(
            mid,
            &EffectSpec::BrightnessContrast {
                brightness: -0.25,
                contrast: 0.0,
            },
        );
        assert!(darker.r < mid.r);

        // Full swing saturates to white/black.
        let full = EffectSpec::BrightnessContrast {
            brightness: 1.0,
            contrast: 0.0,
        };
        assert_eq!(apply_effect_pixel(mid, &full), Rgba8::WHITE);
        let none = EffectSpec::BrightnessContrast {
            brightness: -1.0,
            contrast: 0.0,
        };
        assert_eq!(apply_effect_pixel(mid, &none), Rgba8::BLACK);
    }

    #[test]
    fn contrast_pushes_away_from_mid_grey() {
        let spec = EffectSpec::BrightnessContrast {
            brightness: 0.0,
            contrast: 1.0,
        };
        // 25% grey becomes darker, 75% grey becomes brighter.
        let dark = apply_effect_pixel(pixel(64, 64, 64, 255), &spec);
        let bright = apply_effect_pixel(pixel(192, 192, 192, 255), &spec);
        assert!(dark.r < 64, "got {}", dark.r);
        assert!(bright.r > 192, "got {}", bright.r);
        // Mid grey (127.5 in normalized space) stays put within 1 LSB; 128
        // rounds up to 129 because the exact result is 128.5.
        let mid = apply_effect_pixel(pixel(128, 128, 128, 255), &spec).r;
        assert!(
            (128..=129).contains(&mid),
            "mid grey fixed point, got {mid}"
        );

        // Minimum contrast flattens to 50 % grey.
        let flat = EffectSpec::BrightnessContrast {
            brightness: 0.0,
            contrast: -1.0,
        };
        let out = apply_effect_pixel(pixel(10, 200, 90, 255), &flat);
        assert!((127..=128).contains(&out.r));
        assert!((127..=128).contains(&out.g));
        assert!((127..=128).contains(&out.b));
    }

    #[test]
    fn brightness_contrast_parameters_are_clamped() {
        let saturating = EffectSpec::BrightnessContrast {
            brightness: 5.0,
            contrast: 0.0,
        };
        assert_eq!(
            apply_effect_pixel(pixel(0, 0, 0, 255), &saturating),
            Rgba8::WHITE
        );
        assert_eq!(
            saturating.sanitized(),
            EffectSpec::BrightnessContrast {
                brightness: 1.0,
                contrast: 0.0
            }
        );

        let negative = EffectSpec::BrightnessContrast {
            brightness: -7.0,
            contrast: 12.0,
        };
        assert_eq!(
            negative.sanitized(),
            EffectSpec::BrightnessContrast {
                brightness: -1.0,
                contrast: 1.0
            }
        );

        // Contrast -1 dominates: everything becomes 0.5 + brightness.
        let flat = EffectSpec::BrightnessContrast {
            brightness: 0.0,
            contrast: -5.0,
        };
        let out = apply_effect_pixel(pixel(0, 255, 30, 255), &flat);
        assert!((127..=128).contains(&out.r));
        assert!((127..=128).contains(&out.g));
        assert!((127..=128).contains(&out.b));
    }

    #[test]
    fn nan_and_infinity_parameters_are_sanitized() {
        let nan = EffectSpec::BrightnessContrast {
            brightness: f32::NAN,
            contrast: f32::NAN,
        };
        assert_eq!(
            nan.sanitized(),
            EffectSpec::BrightnessContrast {
                brightness: 0.0,
                contrast: 0.0
            }
        );
        assert!(nan.is_identity());
        // NaN must not poison pixels: output equals identity within rounding.
        let source = pixel(10, 20, 30, 200);
        let out = apply_effect_pixel(source, &nan);
        assert_eq!((out.r, out.g, out.b), (10, 20, 30));
        assert_eq!(out.a, 200);

        let inf = EffectSpec::BrightnessContrast {
            brightness: f32::INFINITY,
            contrast: f32::NEG_INFINITY,
        };
        assert_eq!(
            inf.sanitized(),
            EffectSpec::BrightnessContrast {
                brightness: 1.0,
                contrast: -1.0
            }
        );
        let out = apply_effect_pixel(source, &inf);
        // brightness 1 saturates, contrast -1 flattens, then +1 clamps to white.
        assert_eq!((out.r, out.g, out.b), (255, 255, 255));
    }

    #[test]
    fn apply_effect_preserves_dimensions_alpha_and_leaves_input_untouched() {
        let input = surface_of(&[
            pixel(1, 2, 3, 0),
            pixel(4, 5, 6, 1),
            pixel(7, 8, 9, 128),
            pixel(10, 11, 12, 255),
        ]);
        let before = input.clone();
        for spec in [
            EffectSpec::Invert,
            EffectSpec::Grayscale,
            EffectSpec::Sepia,
            EffectSpec::BrightnessContrast {
                brightness: 0.2,
                contrast: -0.3,
            },
            EffectSpec::Levels {
                black: 0.1,
                white: 0.9,
                gamma: 2.0,
            },
            EffectSpec::Posterize { levels: 4 },
            EffectSpec::Pixelate { size: 3 },
            EffectSpec::EdgeDetect { strength: 1.5 },
            EffectSpec::Threshold { level: 0.5 },
            EffectSpec::Noise {
                amount: 0.3,
                monochrome: false,
            },
            EffectSpec::Sharpen { amount: 1.0 },
            EffectSpec::Emboss { amount: 1.0 },
            EffectSpec::Curves {
                points: [0, 32, 128, 224, 255],
            },
            EffectSpec::Glow {
                radius: 6.0,
                intensity: 1.5,
            },
            EffectSpec::OilPaint { brush_size: 2 },
            EffectSpec::MotionBlur {
                distance: 3.0,
                angle: 45.0,
            },
            EffectSpec::PencilSketch { strength: 1.5 },
            EffectSpec::HueSaturation {
                hue: 45.0,
                saturation: 0.3,
                lightness: 0.2,
            },
            EffectSpec::Exposure { amount: -0.5 },
            EffectSpec::TemperatureTint {
                temperature: -0.3,
                tint: 0.6,
            },
            EffectSpec::Desaturate { amount: 0.4 },
            EffectSpec::AutoLevel,
            EffectSpec::Vignette {
                amount: 0.6,
                radius: 0.25,
            },
            EffectSpec::SharpenLaplacian { amount: 1.0 },
            EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength: 1.0,
            },
            EffectSpec::InkSketch { strength: 2.0 },
            EffectSpec::Clouds {
                scale: 48.0,
                seed: 3,
            },
        ] {
            let out = apply_effect(&input, &spec);
            assert_eq!(out.size(), input.size());
            for (src, dst) in input.pixels().iter().zip(out.pixels()) {
                assert_eq!(src.a, dst.a, "{spec:?} changed alpha");
            }
        }
        assert_eq!(input, before, "input surface must not be mutated");
    }

    #[test]
    fn apply_effect_handles_empty_surfaces() {
        for (w, h) in [(0, 0), (0, 5), (5, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(&empty, &EffectSpec::Invert);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
            let masked = apply_masked(&empty, &empty, None);
            assert_eq!(masked.size(), empty.size());
        }
    }

    #[test]
    fn masked_without_selection_applies_everywhere() {
        let base = surface_of(&[pixel(1, 2, 3, 255), pixel(4, 5, 6, 255)]);
        let effected = surface_of(&[pixel(10, 20, 30, 255), pixel(40, 50, 60, 255)]);
        assert_eq!(apply_masked(&base, &effected, None), effected);
    }

    #[test]
    fn masked_with_full_selection_equals_effected() {
        let base = Surface::new(4, 4, Rgba8::BLACK);
        let effected = Surface::new(4, 4, Rgba8::WHITE);
        let full = Selection::full(4, 4);
        assert_eq!(apply_masked(&base, &effected, Some(&full)), effected);
    }

    #[test]
    fn masked_with_empty_selection_keeps_original() {
        let base = Surface::new(4, 4, Rgba8::BLACK);
        let effected = Surface::new(4, 4, Rgba8::WHITE);
        let empty = Selection::empty(4, 4);
        assert_eq!(apply_masked(&base, &effected, Some(&empty)), base);
    }

    #[test]
    fn masked_blends_exactly_at_the_selection_edge() {
        let base = Surface::new(4, 1, Rgba8::BLACK);
        let effected = Surface::new(4, 1, Rgba8::WHITE);
        let selection = Selection::rectangle(4, 1, Rect::new(1, 0, 2, 1));
        let out = apply_masked(&base, &effected, Some(&selection));
        assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::BLACK));
        assert_eq!(out.get(Point::new(1, 0)), Some(Rgba8::WHITE));
        assert_eq!(out.get(Point::new(2, 0)), Some(Rgba8::WHITE));
        assert_eq!(out.get(Point::new(3, 0)), Some(Rgba8::BLACK));
    }

    #[test]
    fn masked_uses_fractional_coverage_for_soft_edges() {
        let base = Surface::new(1, 1, Rgba8::BLACK);
        let effected = Surface::new(1, 1, Rgba8::WHITE);
        let mut selection = Selection::empty(1, 1);
        assert!(selection.set_coverage(Point::new(0, 0), 128));
        let out = apply_masked(&base, &effected, Some(&selection));
        let p = out.get(Point::new(0, 0)).unwrap();
        for channel in [p.r, p.g, p.b] {
            assert!((126..=129).contains(&channel), "got {p:?}");
        }
        assert_eq!(p.a, 255);

        // 25 % and 75 % coverage stay ordered.
        for (coverage, expected) in [(64u8, 64i32), (192u8, 192i32)] {
            assert!(selection.set_coverage(Point::new(0, 0), coverage));
            let out = apply_masked(&base, &effected, Some(&selection));
            let got = i32::from(out.get(Point::new(0, 0)).unwrap().r);
            assert!(
                (got - expected).abs() <= 1,
                "coverage {coverage}: got {got}"
            );
        }
    }

    #[test]
    fn masked_edge_anti_aliasing_from_ellipse_selection() {
        let base = Surface::new(16, 16, Rgba8::BLACK);
        let effected = Surface::new(16, 16, Rgba8::WHITE);
        let selection = Selection::ellipse(16, 16, Rect::new(0, 0, 16, 16));
        let out = apply_masked(&base, &effected, Some(&selection));
        // Centre is fully effected, corners stay original.
        assert_eq!(out.get(Point::new(8, 8)), Some(Rgba8::WHITE));
        assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::BLACK));
        // Some pixel on the soft edge is a partial mix (neither pure colour).
        let has_partial = out.pixels().iter().any(|p| p.r > 0 && p.r < 255);
        assert!(has_partial, "ellipse edge must produce partial coverage");
    }

    #[test]
    fn masked_keeps_base_pixels_missing_from_effected() {
        let base = Surface::new(2, 2, Rgba8::BLACK);
        let effected = Surface::new(1, 1, Rgba8::WHITE);
        let out = apply_masked(&base, &effected, None);
        assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::WHITE));
        assert_eq!(out.get(Point::new(1, 1)), Some(Rgba8::BLACK));
    }

    #[test]
    fn masked_accepts_selection_smaller_than_surface() {
        let base = Surface::new(4, 4, Rgba8::BLACK);
        let effected = Surface::new(4, 4, Rgba8::WHITE);
        let selection = Selection::full(2, 2);
        let out = apply_masked(&base, &effected, Some(&selection));
        assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::WHITE));
        // Out-of-mask coordinates report zero coverage.
        assert_eq!(out.get(Point::new(3, 3)), Some(Rgba8::BLACK));
    }

    #[test]
    fn masker_end_to_end_through_apply_effect() {
        let base = Surface::new(4, 1, Rgba8::opaque(10, 20, 30));
        let effected = apply_effect(&base, &EffectSpec::Invert);
        let selection = Selection::rectangle(4, 1, Rect::new(2, 0, 2, 1));
        let out = apply_masked(&base, &effected, Some(&selection));
        assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::opaque(10, 20, 30)));
        assert_eq!(
            out.get(Point::new(2, 0)),
            Some(Rgba8::opaque(245, 235, 225))
        );
        assert_eq!(
            out.get(Point::new(3, 0)),
            Some(Rgba8::opaque(245, 235, 225))
        );
    }

    #[test]
    fn identity_detection() {
        assert!(!EffectSpec::Invert.is_identity());
        assert!(!EffectSpec::Grayscale.is_identity());
        assert!(!EffectSpec::Sepia.is_identity());
        assert!(
            EffectSpec::BrightnessContrast {
                brightness: 0.0,
                contrast: 0.0
            }
            .is_identity()
        );
        assert!(
            !EffectSpec::BrightnessContrast {
                brightness: 0.0,
                contrast: 0.1
            }
            .is_identity()
        );
        assert!(
            !EffectSpec::BrightnessContrast {
                brightness: -0.1,
                contrast: 0.0
            }
            .is_identity()
        );
        // Gaussian blur: radius <= 0 (and NaN, which sanitizes to 0) is identity.
        assert!(EffectSpec::GaussianBlur { radius: 0.0 }.is_identity());
        assert!(EffectSpec::GaussianBlur { radius: -3.0 }.is_identity());
        assert!(EffectSpec::GaussianBlur { radius: f32::NAN }.is_identity());
        assert!(!EffectSpec::GaussianBlur { radius: 0.5 }.is_identity());
        assert!(!EffectSpec::GaussianBlur { radius: 8.0 }.is_identity());
        // Levels is identity exactly at the neutral 0/1/1 point.
        assert!(
            EffectSpec::Levels {
                black: 0.0,
                white: 1.0,
                gamma: 1.0
            }
            .is_identity()
        );
        assert!(
            !EffectSpec::Levels {
                black: 0.1,
                white: 1.0,
                gamma: 1.0
            }
            .is_identity()
        );
        assert!(
            !EffectSpec::Levels {
                black: 0.0,
                white: 0.9,
                gamma: 1.0
            }
            .is_identity()
        );
        assert!(
            !EffectSpec::Levels {
                black: 0.0,
                white: 1.0,
                gamma: 2.0
            }
            .is_identity()
        );
        // Posterize always quantizes: never an identity.
        assert!(!EffectSpec::Posterize { levels: 8 }.is_identity());
        assert!(
            !EffectSpec::Posterize {
                levels: POSTERIZE_MAX_LEVELS
            }
            .is_identity()
        );
    }

    // -----------------------------------------------------------------------
    // Gaussian blur: kernel generation, convolution, borders, alpha
    // -----------------------------------------------------------------------

    /// Independent, non-separable 2-D reference built straight from the
    /// documented formula. Uses the same normalized taps but a double loop, so
    /// it cross-checks the optimized separable implementation.
    fn reference_blur(input: &Surface, radius: f32) -> Vec<[f32; 3]> {
        let kernel = gaussian_kernel(radius);
        let r = kernel.len() as i32 - 1;
        let width = input.width() as i32;
        let height = input.height() as i32;
        let clamp = |v: i32, max: i32| v.clamp(0, max);
        let mut out = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                let mut acc = [0.0f32; 3];
                for ky in -r..=r {
                    for kx in -r..=r {
                        let weight =
                            kernel[kx.unsigned_abs() as usize] * kernel[ky.unsigned_abs() as usize];
                        let p = input
                            .get(Point::new(
                                clamp(x + kx, width - 1),
                                clamp(y + ky, height - 1),
                            ))
                            .unwrap()
                            .to_f32();
                        acc[0] += p[0] * weight;
                        acc[1] += p[1] * weight;
                        acc[2] += p[2] * weight;
                    }
                }
                out.push(acc);
            }
        }
        out
    }

    #[test]
    fn gaussian_radius_and_sigma_follow_the_contract() {
        assert_eq!(MAX_GAUSSIAN_RADIUS, 64.0);
        assert_eq!(gaussian_radius(0.0), 0);
        assert_eq!(gaussian_radius(0.4), 0);
        assert_eq!(gaussian_radius(0.5), 1);
        assert_eq!(gaussian_radius(1.0), 1);
        assert_eq!(gaussian_radius(2.4), 2);
        assert_eq!(gaussian_radius(2.5), 3);
        assert_eq!(gaussian_radius(64.0), 64);
        assert_eq!(gaussian_radius(1000.0), 64, "radius is clamped to 64");
        assert_eq!(gaussian_radius(f32::NAN), 0);
        assert_eq!(gaussian_radius(f32::INFINITY), 64);
        assert_eq!(gaussian_radius(-5.0), 0);

        // Sigma is based on the sanitized real radius, not the rounded kernel.
        assert_eq!(gaussian_sigma(2.5), 1.25);
        assert_eq!(gaussian_sigma(1.0), 0.5);
        assert_eq!(gaussian_sigma(0.0), 0.5);
        assert_eq!(gaussian_sigma(f32::NAN), 0.5);
        assert_eq!(gaussian_sigma(1000.0), 32.0);
        assert_eq!(sanitize_gaussian_radius(f32::NEG_INFINITY), 0.0);
        assert_eq!(sanitize_gaussian_radius(f32::INFINITY), 64.0);
        assert_eq!(sanitize_gaussian_radius(f32::NAN), 0.0);
    }

    #[test]
    fn gaussian_kernel_is_symmetric_normalized_and_bounded() {
        for radius in [
            0.0f32,
            0.5,
            1.0,
            2.0,
            2.5,
            5.0,
            12.0,
            64.0,
            f32::NAN,
            f32::INFINITY,
        ] {
            let kernel = gaussian_kernel(radius);
            assert_eq!(kernel.len(), gaussian_radius(radius) + 1);
            assert!(kernel.iter().all(|w| w.is_finite() && *w >= 0.0));
            // w[0] is the largest tap and the taps decrease monotonically.
            for pair in kernel.windows(2) {
                assert!(
                    pair[0] >= pair[1],
                    "kernel not monotonic for radius {radius}"
                );
            }
            let sum = kernel[0] + 2.0 * kernel[1..].iter().sum::<f32>();
            assert!(
                (sum - 1.0).abs() <= 1e-6,
                "kernel for radius {radius} sums to {sum}"
            );
        }
        assert_eq!(gaussian_kernel(0.0), vec![1.0]);
    }

    #[test]
    fn blur_impulse_matches_hand_computed_kernel() {
        // Opaque black surface with a single white pixel in the middle.
        let mut input = Surface::new(9, 9, Rgba8::BLACK);
        assert!(input.set(Point::new(4, 4), Rgba8::WHITE));
        let kernel = gaussian_kernel(1.0);
        let out = apply_effect(&input, &EffectSpec::GaussianBlur { radius: 1.0 });
        let expected = |dx: i32, dy: i32| {
            let weight = kernel[dx.unsigned_abs() as usize] * kernel[dy.unsigned_abs() as usize];
            (weight * 255.0).round() as u8
        };
        // Centre is w0^2, direct neighbours are w0*w1, diagonal is w1^2.
        assert_eq!(out.get(Point::new(4, 4)).unwrap().r, expected(0, 0));
        assert_eq!(out.get(Point::new(5, 4)).unwrap().r, expected(1, 0));
        assert_eq!(out.get(Point::new(3, 4)).unwrap().r, expected(-1, 0));
        assert_eq!(out.get(Point::new(5, 5)).unwrap().r, expected(1, 1));
        // Outside the kernel radius stays black.
        assert_eq!(out.get(Point::new(7, 4)).unwrap().r, 0);
        assert_eq!(out.get(Point::new(4, 7)).unwrap().r, 0);
        // Every channel behaves the same for a neutral impulse.
        let centre = out.get(Point::new(4, 4)).unwrap();
        assert_eq!(
            (centre.r, centre.g, centre.b),
            (expected(0, 0), expected(0, 0), expected(0, 0))
        );
    }

    #[test]
    fn separable_blur_matches_independent_2d_reference() {
        // Deterministic pattern to exercise all channels.
        let mut input = Surface::transparent(11, 7);
        for y in 0..7 {
            for x in 0..11 {
                let v = (x * 37 + y * 59) % 256;
                input.set(
                    Point::new(x, y),
                    Rgba8::opaque(v as u8, (255 - v) as u8, ((v * 3) % 256) as u8),
                );
            }
        }
        for radius in [0.5f32, 1.0, 2.0, 2.5, 5.0] {
            let out = gaussian_blur(&input, radius);
            let reference = reference_blur(&input, radius);
            for (index, (pixel, reference)) in out.pixels().iter().zip(reference.iter()).enumerate()
            {
                let got = pixel.to_f32();
                for channel in 0..3 {
                    let diff = (got[channel] - reference[channel]).abs() * 255.0;
                    assert!(
                        diff <= 1.0,
                        "radius {radius}, pixel {index}, channel {channel}: got {} want {}",
                        got[channel] * 255.0,
                        reference[channel] * 255.0
                    );
                }
            }
        }
    }

    #[test]
    fn blur_preserves_alpha_byte_exactly() {
        let mut input = Surface::transparent(6, 5);
        for y in 0..5 {
            for x in 0..6 {
                input.set(
                    Point::new(x, y),
                    Rgba8::new((x * 40) as u8, (y * 50) as u8, 90, (x * 30 + y * 7) as u8),
                );
            }
        }
        for radius in [1.0f32, 2.5, 8.0] {
            let out = gaussian_blur(&input, radius);
            for (src, dst) in input.pixels().iter().zip(out.pixels()) {
                assert_eq!(src.a, dst.a, "radius {radius} changed alpha");
            }
        }
        // Fully transparent pixels stay invisible and their alpha stays 0.
        let transparent = Surface::transparent(4, 4);
        let out = gaussian_blur(&transparent, 3.0);
        assert!(out.pixels().iter().all(|p| p.a == 0));
    }

    #[test]
    fn blur_clamps_at_edges() {
        // A uniform opaque surface must stay uniform with edge-repeat clamping,
        // including at the corners where the kernel samples duplicate edges.
        let input = Surface::new(6, 5, Rgba8::opaque(100, 150, 200));
        for radius in [1.0f32, 3.0, 12.0] {
            let out = gaussian_blur(&input, radius);
            for (index, pixel) in out.pixels().iter().enumerate() {
                let [r, g, b, _] = pixel.to_f32();
                assert!(
                    (r - 100.0 / 255.0).abs() * 255.0 <= 1.0,
                    "radius {radius}, pixel {index} red drifted: {pixel:?}"
                );
                assert!((g - 150.0 / 255.0).abs() * 255.0 <= 1.0);
                assert!((b - 200.0 / 255.0).abs() * 255.0 <= 1.0);
                assert_eq!(pixel.a, 255);
            }
        }

        // Impulse at the top-left corner. Edge-repeat duplicates the corner
        // sample, so the corner pixel receives more than the w0^2 share; the
        // independent 2-D reference must agree exactly.
        let mut corner = Surface::new(7, 7, Rgba8::BLACK);
        assert!(corner.set(Point::new(0, 0), Rgba8::WHITE));
        let out = gaussian_blur(&corner, 1.0);
        let reference = reference_blur(&corner, 1.0);
        let expected_corner = (reference[0][0] * 255.0).round() as u8;
        assert_eq!(out.get(Point::new(0, 0)).unwrap().r, expected_corner);
        assert!(
            expected_corner > 158,
            "edge-repeat must raise corner energy"
        );
        assert_eq!(out.get(Point::new(7 - 1, 7 - 1)).unwrap().r, 0);
    }

    #[test]
    fn blur_zero_nan_negative_and_infinite_radius() {
        let input = {
            let mut s = Surface::transparent(5, 4);
            assert!(s.set(Point::new(2, 2), Rgba8::opaque(10, 20, 30)));
            s
        };
        // radius 0 and NaN (sanitized to 0) are byte-exact identities.
        assert_eq!(
            apply_effect(&input, &EffectSpec::GaussianBlur { radius: 0.0 }),
            input
        );
        assert_eq!(
            apply_effect(&input, &EffectSpec::GaussianBlur { radius: f32::NAN }),
            input
        );
        assert_eq!(
            apply_effect(&input, &EffectSpec::GaussianBlur { radius: -5.0 }),
            input
        );
        // Sanitizing clamps into range; +Inf saturates to 64 and still runs.
        assert_eq!(
            EffectSpec::GaussianBlur {
                radius: f32::INFINITY
            }
            .sanitized(),
            EffectSpec::GaussianBlur { radius: 64.0 }
        );
        assert_eq!(
            EffectSpec::GaussianBlur { radius: -2.5 }.sanitized(),
            EffectSpec::GaussianBlur { radius: 0.0 }
        );
        let out = apply_effect(
            &input,
            &EffectSpec::GaussianBlur {
                radius: f32::INFINITY,
            },
        );
        assert_eq!(out.size(), input.size());
        assert_eq!(out.get(Point::new(2, 2)).unwrap().a, 255);
    }

    #[test]
    fn blur_large_radius_runs_and_normalizes() {
        // 64x64 surface, radius 64: maximum kernel size, must not panic and the
        // result of a uniform colour must stay that colour (normalized kernel).
        let input = Surface::new(64, 64, Rgba8::opaque(255, 128, 0));
        let out = gaussian_blur(&input, 64.0);
        assert_eq!(out.size(), Size::new(64, 64));
        for (index, pixel) in out.pixels().iter().enumerate() {
            let [r, g, b, a] = pixel.to_f32();
            assert!(
                (r - 1.0).abs() <= 1.0 / 255.0,
                "pixel {index} red {pixel:?}"
            );
            assert!((g - 128.0 / 255.0).abs() <= 1.5 / 255.0);
            assert!(b <= 1.5 / 255.0);
            assert_eq!(a, 1.0);
        }
        // 1x1 and 1xN surfaces clamp every tap to the same pixel.
        let single = Surface::new(1, 1, Rgba8::opaque(12, 34, 56));
        assert_eq!(gaussian_blur(&single, 9.0), single);
        let column = Surface::new(1, 5, Rgba8::opaque(12, 34, 56));
        assert_eq!(gaussian_blur(&column, 4.0), column);
    }

    #[test]
    fn blur_handles_empty_surfaces_and_masked_composition() {
        for (w, h) in [(0, 0), (0, 5), (5, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(&empty, &EffectSpec::GaussianBlur { radius: 3.0 });
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }

        // Blur is not pointwise: the single-pixel helper leaves the pixel
        // untouched, while apply_effect performs the convolution.
        let pixel = Rgba8::opaque(10, 20, 30);
        assert_eq!(
            apply_effect_pixel(pixel, &EffectSpec::GaussianBlur { radius: 2.0 }),
            pixel
        );

        // Masked composition of a blur respects the selection edge.
        let base = Surface::new(8, 1, Rgba8::BLACK);
        let blurred = gaussian_blur(&Surface::new(8, 1, Rgba8::WHITE), 2.0);
        let selection = Selection::rectangle(8, 1, Rect::new(4, 0, 4, 1));
        let out = apply_masked(&base, &blurred, Some(&selection));
        assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::BLACK));
        assert!(out.get(Point::new(4, 0)).unwrap().r > 0);
        assert_eq!(out.get(Point::new(5, 0)), Some(Rgba8::WHITE));
    }
    // -----------------------------------------------------------------------
    // Levels and Posterize
    // -----------------------------------------------------------------------

    fn channel_pixel(value: u8) -> Rgba8 {
        Rgba8::new(value, value, value, 255)
    }

    #[test]
    fn levels_neutral_is_byte_exact_identity() {
        let neutral = EffectSpec::Levels {
            black: 0.0,
            white: 1.0,
            gamma: 1.0,
        };
        let input = surface_of(&[
            pixel(0, 0, 0, 0),
            pixel(10, 20, 30, 1),
            pixel(64, 128, 192, 128),
            pixel(255, 255, 255, 255),
        ]);
        assert_eq!(apply_effect(&input, &neutral), input);
        for value in [0u8, 1, 63, 128, 200, 255] {
            assert_eq!(
                apply_effect_pixel(channel_pixel(value), &neutral),
                channel_pixel(value)
            );
        }
    }

    #[test]
    fn levels_black_white_points_and_gamma_curve() {
        let spec = EffectSpec::Levels {
            black: 0.2,
            white: 0.8,
            gamma: 1.0,
        };
        assert_eq!(apply_effect_pixel(channel_pixel(0), &spec).r, 0);
        assert_eq!(apply_effect_pixel(channel_pixel(51), &spec).r, 0);
        let mid = apply_effect_pixel(channel_pixel(128), &spec).r;
        assert!((128..=129).contains(&mid), "mid tone mapping: {mid}");
        assert_eq!(apply_effect_pixel(channel_pixel(204), &spec).r, 255);
        assert_eq!(apply_effect_pixel(channel_pixel(255), &spec).r, 255);

        // gamma = 2 brightens midtones (sqrt), gamma = 0.5 darkens them.
        let bright = EffectSpec::Levels {
            black: 0.0,
            white: 1.0,
            gamma: 2.0,
        };
        let out = apply_effect_pixel(channel_pixel(128), &bright).r;
        assert!((180..=181).contains(&out), "gamma 2 mapping: {out}");
        let dark = EffectSpec::Levels {
            black: 0.0,
            white: 1.0,
            gamma: 0.5,
        };
        let out = apply_effect_pixel(channel_pixel(128), &dark).r;
        assert!((64..=65).contains(&out), "gamma 0.5 mapping: {out}");

        // RGB channels are treated independently.
        let coloured = apply_effect_pixel(pixel(51, 128, 255, 77), &spec);
        assert_eq!(coloured.r, 0);
        assert!((coloured.g as i32 - 128).abs() <= 1);
        assert_eq!(coloured.b, 255);
        assert_eq!(coloured.a, 77, "alpha must be preserved exactly");
    }

    #[test]
    fn levels_reversed_black_white_is_swapped_and_sanitized() {
        let (black, white, gamma) = sanitize_levels(0.8, 0.2, 1.0);
        assert_eq!((black, white, gamma), (0.2, 0.8, 1.0));
        let reversed = EffectSpec::Levels {
            black: 0.8,
            white: 0.2,
            gamma: 1.0,
        };
        assert_eq!(
            reversed.sanitized(),
            EffectSpec::Levels {
                black: 0.2,
                white: 0.8,
                gamma: 1.0
            }
        );
        assert_eq!(
            apply_effect_pixel(channel_pixel(128), &reversed),
            apply_effect_pixel(
                channel_pixel(128),
                &EffectSpec::Levels {
                    black: 0.2,
                    white: 0.8,
                    gamma: 1.0
                }
            )
        );

        // Equal points must not divide by zero; the span is forced positive.
        let (black, white, _) = sanitize_levels(0.5, 0.5, 1.0);
        assert!(white - black >= MIN_LEVELS_SPAN);
        let degenerate = EffectSpec::Levels {
            black: 0.5,
            white: 0.5,
            gamma: 1.0,
        };
        let below = apply_effect_pixel(channel_pixel(0), &degenerate).r;
        let above = apply_effect_pixel(channel_pixel(255), &degenerate).r;
        assert_eq!((below, above), (0, 255));

        // gamma and black/white are clamped, NaN falls back to neutral.
        assert_eq!(sanitize_levels(0.0, 1.0, f32::NAN).2, 1.0);
        assert_eq!(sanitize_levels(0.0, 1.0, 0.01).2, LEVELS_GAMMA_MIN);
        assert_eq!(sanitize_levels(0.0, 1.0, 100.0).2, LEVELS_GAMMA_MAX);
        assert_eq!(sanitize_levels(-5.0, 5.0, 1.0), (0.0, 1.0, 1.0));
        assert_eq!(
            sanitize_levels(f32::NAN, f32::NAN, f32::INFINITY),
            (0.0, 1.0, LEVELS_GAMMA_MAX)
        );
        assert_eq!(
            sanitize_levels(f32::NEG_INFINITY, 0.5, f32::NEG_INFINITY),
            (0.0, 0.5, LEVELS_GAMMA_MIN)
        );
    }

    #[test]
    fn posterize_quantizes_to_the_requested_band_count() {
        let spec = EffectSpec::Posterize { levels: 4 };
        assert_eq!(apply_effect_pixel(channel_pixel(0), &spec).r, 0);
        assert_eq!(apply_effect_pixel(channel_pixel(64), &spec).r, 85);
        assert_eq!(apply_effect_pixel(channel_pixel(127), &spec).r, 85);
        assert_eq!(apply_effect_pixel(channel_pixel(128), &spec).r, 170);
        assert_eq!(apply_effect_pixel(channel_pixel(255), &spec).r, 255);

        // Two bands: hard threshold at 50 %.
        let two = EffectSpec::Posterize { levels: 2 };
        assert_eq!(apply_effect_pixel(channel_pixel(127), &two).r, 0);
        assert_eq!(apply_effect_pixel(channel_pixel(128), &two).r, 255);
        assert_eq!(apply_effect_pixel(channel_pixel(255), &two).r, 255);

        // Alpha and per-channel independence.
        let out = apply_effect_pixel(pixel(0, 255, 64, 3), &spec);
        assert_eq!((out.r, out.g, out.b), (0, 255, 85));
        assert_eq!(out.a, 3);
    }

    #[test]
    fn posterize_levels_are_clamped_and_luts_match_apply_effect() {
        assert_eq!(sanitize_posterize_levels(0), POSTERIZE_MIN_LEVELS);
        assert_eq!(sanitize_posterize_levels(1), POSTERIZE_MIN_LEVELS);
        assert_eq!(sanitize_posterize_levels(8), 8);
        assert_eq!(sanitize_posterize_levels(100), POSTERIZE_MAX_LEVELS);
        assert_eq!(sanitize_posterize_levels(u32::MAX), POSTERIZE_MAX_LEVELS);
        assert_eq!(POSTERIZE_DEFAULT_LEVELS, 8);

        // levels out of range behave exactly like the clamped version.
        assert_eq!(
            apply_effect(
                &surface_of(&[pixel(10, 20, 30, 40)]),
                &EffectSpec::Posterize { levels: 1 }
            ),
            apply_effect(
                &surface_of(&[pixel(10, 20, 30, 40)]),
                &EffectSpec::Posterize { levels: 2 }
            )
        );

        // LUT and apply_effect must agree for every possible input byte.
        let specs = [
            EffectSpec::Levels {
                black: 0.15,
                white: 0.85,
                gamma: 2.4,
            },
            EffectSpec::Levels {
                black: 0.0,
                white: 1.0,
                gamma: 0.5,
            },
            EffectSpec::Posterize { levels: 2 },
            EffectSpec::Posterize { levels: 5 },
            EffectSpec::Posterize { levels: 32 },
        ];
        for spec in specs {
            let lut = match spec {
                EffectSpec::Levels {
                    black,
                    white,
                    gamma,
                } => levels_lut(black, white, gamma),
                EffectSpec::Posterize { levels } => posterize_lut(levels),
                _ => unreachable!(),
            };
            for value in 0u8..=255 {
                let source = channel_pixel(value);
                let applied = apply_effect(&surface_of(&[source]), &spec)
                    .get(Point::new(0, 0))
                    .unwrap();
                assert_eq!(applied.r, lut[value as usize], "{spec:?} value {value}");
                assert_eq!(applied.a, 255);
                assert_eq!(
                    apply_effect_pixel(source, &spec),
                    Rgba8::new(
                        lut[value as usize],
                        lut[value as usize],
                        lut[value as usize],
                        255
                    )
                );
            }
        }
    }

    #[test]
    fn levels_and_posterize_keep_alpha_and_handle_empty_surfaces() {
        let input = surface_of(&[
            pixel(1, 2, 3, 0),
            pixel(4, 5, 6, 1),
            pixel(7, 8, 9, 128),
            pixel(10, 11, 12, 255),
        ]);
        for spec in [
            EffectSpec::Levels {
                black: 0.2,
                white: 0.8,
                gamma: 1.5,
            },
            EffectSpec::Posterize { levels: 3 },
        ] {
            let out = apply_effect(&input, &spec);
            for (src, dst) in input.pixels().iter().zip(out.pixels()) {
                assert_eq!(src.a, dst.a, "{spec:?} changed alpha");
            }
        }
        for (w, h) in [(0, 0), (0, 4), (4, 0)] {
            let empty = Surface::transparent(w, h);
            for spec in [
                EffectSpec::Levels {
                    black: 0.1,
                    white: 0.9,
                    gamma: 2.0,
                },
                EffectSpec::Posterize { levels: 6 },
            ] {
                let out = apply_effect(&empty, &spec);
                assert_eq!(out.size(), empty.size());
                assert!(out.pixels().is_empty());
            }
        }
    }

    #[test]
    fn levels_serde_representation_is_stable() {
        let levels = EffectSpec::Levels {
            black: 0.1,
            white: 0.9,
            gamma: 2.0,
        };
        let json = serde_json::to_string(&levels).unwrap();
        assert_eq!(
            json,
            "{\"levels\":{\"black\":0.1,\"white\":0.9,\"gamma\":2.0}}"
        );
        assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), levels);
        let posterize = EffectSpec::Posterize { levels: 6 };
        assert_eq!(
            serde_json::to_string(&posterize).unwrap(),
            "{\"posterize\":{\"levels\":6}}"
        );
        assert_eq!(
            serde_json::from_str::<EffectSpec>("{\"posterize\":{\"levels\":6}}").unwrap(),
            posterize
        );
    }
    // -----------------------------------------------------------------------
    // Pixelate, EdgeDetect, Threshold
    // -----------------------------------------------------------------------

    fn gray_surface(width: u32, height: u32, value: impl Fn(u32, u32) -> u8) -> Surface {
        let mut surface = Surface::transparent(width, height);
        for y in 0..height {
            for x in 0..width {
                let v = value(x, y);
                surface.set(Point::new(x as i32, y as i32), Rgba8::opaque(v, v, v));
            }
        }
        surface
    }

    #[test]
    fn pixelate_averages_blocks_and_preserves_alpha_per_pixel() {
        // 4x2 grayscale: value = x * 10 + row * 40.
        let mut surface = Surface::transparent(4, 2);
        for y in 0..2u32 {
            for x in 0..4u32 {
                let v = (x * 10 + y * 40) as u8;
                let alpha = (x + y * 4) as u8 * 10;
                surface.set(Point::new(x as i32, y as i32), Rgba8::new(v, v, v, alpha));
            }
        }
        let out = apply_effect(&surface, &EffectSpec::Pixelate { size: 2 });
        // Block 0: 0,10,40,50 -> 25; block 1: 20,30,60,70 -> 45.
        for (x, y, expected) in [
            (0, 0, 25u8),
            (1, 0, 25),
            (0, 1, 25),
            (1, 1, 25),
            (2, 0, 45),
            (3, 0, 45),
            (2, 1, 45),
            (3, 1, 45),
        ] {
            let pixel = out.get(Point::new(x, y)).unwrap();
            assert_eq!(pixel.r, expected, "block pixel ({x},{y})");
            assert_eq!(pixel.g, expected);
            assert_eq!(pixel.b, expected);
            // Alpha stays the source pixel alpha (not averaged).
            let source_alpha = surface.get(Point::new(x, y)).unwrap().a;
            assert_eq!(pixel.a, source_alpha, "alpha at ({x},{y})");
        }
    }

    #[test]
    fn pixelate_clips_edge_blocks_to_existing_pixels() {
        // 5x3, value = x * 10 + y; the last column / row blocks are partial.
        let surface = gray_surface(5, 3, |x, y| (x * 10 + y) as u8);
        let out = apply_effect(&surface, &EffectSpec::Pixelate { size: 2 });
        // Block at x = 4 (single column), y rows 0..1: mean(40, 41) = 40.5
        // (f32 rounding may land on either neighbour).
        for y in 0..2 {
            let value = out.get(Point::new(4, y)).unwrap().r;
            assert!((40..=41).contains(&value), "partial column value {value}");
        }
        // Block at x 0..1, y = 2 (single row): values 2 and 12 -> mean 7.
        for x in 0..2 {
            assert_eq!(out.get(Point::new(x, 2)).unwrap().r, 7);
        }
        // Corner block is a single pixel: unchanged.
        assert_eq!(out.get(Point::new(4, 2)).unwrap().r, 42);
        // Interior block x 2..3 / y 0..1: 20, 30, 21, 31 -> mean 25.5.
        for (x, y) in [(2, 0), (3, 0), (2, 1), (3, 1)] {
            let value = out.get(Point::new(x, y)).unwrap().r;
            assert!((25..=26).contains(&value), "interior value {value}");
        }
    }

    #[test]
    fn pixelate_sanitizes_size_and_identity_sizes_are_byte_exact() {
        assert_eq!(sanitize_pixelate_size(0), 1);
        assert_eq!(sanitize_pixelate_size(1), 1);
        assert_eq!(sanitize_pixelate_size(2), 2);
        assert_eq!(sanitize_pixelate_size(63), 63);
        assert_eq!(sanitize_pixelate_size(64), 64);
        assert_eq!(sanitize_pixelate_size(65), 64);
        assert_eq!(sanitize_pixelate_size(u32::MAX), 64);
        assert_eq!(PIXELATE_MAX_SIZE, 64);
        assert!(EffectSpec::Pixelate { size: 0 }.is_identity());
        assert!(EffectSpec::Pixelate { size: 1 }.is_identity());
        assert!(EffectSpec::Pixelate { size: 0 }.sanitized() == EffectSpec::Pixelate { size: 1 });

        let surface = surface_of(&[pixel(10, 20, 30, 40), pixel(50, 60, 70, 80)]);
        for size in [0u32, 1] {
            let spec = EffectSpec::Pixelate { size };
            assert_eq!(apply_effect(&surface, &spec), surface, "size {size}");
            assert_eq!(
                apply_effect_pixel(pixel(1, 2, 3, 4), &spec),
                pixel(1, 2, 3, 4)
            );
        }

        // size above the maximum clamps to one 64x64 block: whole-image mean.
        let surface = gray_surface(5, 5, |x, y| (x + y * 5) as u8);
        let out = apply_effect(&surface, &EffectSpec::Pixelate { size: 1000 });
        assert_eq!(out.get(Point::new(0, 0)).unwrap().r, 12);
        assert_eq!(out.get(Point::new(4, 4)).unwrap().r, 12);
        assert!(out.pixels().iter().all(|p| p.a == 255));
    }

    #[test]
    fn pixelate_handles_empty_surfaces() {
        for (w, h) in [(0, 0), (0, 4), (4, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(&empty, &EffectSpec::Pixelate { size: 4 });
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn edge_detect_flat_images_stay_black_and_keep_alpha() {
        let surface = Surface::new(5, 4, Rgba8::new(100, 150, 200, 77));
        let out = apply_effect(&surface, &EffectSpec::EdgeDetect { strength: 1.0 });
        for pixel in out.pixels() {
            assert_eq!((pixel.r, pixel.g, pixel.b), (0, 0, 0));
            assert_eq!(pixel.a, 77, "alpha must be byte-identical");
        }
    }

    #[test]
    fn edge_detect_vertical_step_produces_white_boundary() {
        // 4x2: left half black, right half white.
        let mut surface = Surface::new(4, 2, Rgba8::BLACK);
        for y in 0..2 {
            surface.set(Point::new(2, y), Rgba8::WHITE);
            surface.set(Point::new(3, y), Rgba8::WHITE);
        }
        // Vary alpha to verify per-pixel alpha preservation.
        surface.set(Point::new(1, 0), Rgba8::new(0, 0, 0, 10));
        surface.set(Point::new(2, 0), Rgba8::new(255, 255, 255, 20));
        let out = apply_effect(&surface, &EffectSpec::EdgeDetect { strength: 1.0 });
        assert_eq!(out.get(Point::new(0, 1)).unwrap().r, 0);
        assert_eq!(out.get(Point::new(3, 1)).unwrap().r, 0);
        // Sobel magnitude 4 / 4 = 1 at both step columns.
        assert_eq!(out.get(Point::new(1, 1)).unwrap().r, 255);
        assert_eq!(out.get(Point::new(2, 1)).unwrap().r, 255);
        assert_eq!(out.get(Point::new(1, 0)).unwrap().a, 10);
        assert_eq!(out.get(Point::new(2, 0)).unwrap().a, 20);
        assert_eq!(out.get(Point::new(0, 0)).unwrap().a, 255);
    }

    #[test]
    fn edge_detect_strength_scales_and_sanitizes() {
        let mut surface = Surface::new(4, 1, Rgba8::BLACK);
        surface.set(Point::new(2, 0), Rgba8::WHITE);
        surface.set(Point::new(3, 0), Rgba8::WHITE);
        let half = apply_effect(&surface, &EffectSpec::EdgeDetect { strength: 0.5 });
        assert_eq!(
            half.get(Point::new(1, 0)).unwrap().r,
            128,
            "1.0 * 0.5 -> 128"
        );
        let zero = apply_effect(&surface, &EffectSpec::EdgeDetect { strength: 0.0 });
        assert!(
            zero.pixels().iter().all(|p| p.r == 0),
            "strength 0 is black"
        );
        let strong = apply_effect(&surface, &EffectSpec::EdgeDetect { strength: 4.0 });
        assert_eq!(strong.get(Point::new(1, 0)).unwrap().r, 255);

        assert_eq!(sanitize_edge_strength(f32::NAN), 1.0);
        assert_eq!(sanitize_edge_strength(f32::INFINITY), EDGE_STRENGTH_MAX);
        assert_eq!(sanitize_edge_strength(f32::NEG_INFINITY), 0.0);
        assert_eq!(sanitize_edge_strength(-5.0), 0.0);
        assert_eq!(sanitize_edge_strength(10.0), EDGE_STRENGTH_MAX);
        assert_eq!(
            EffectSpec::EdgeDetect { strength: f32::NAN }.sanitized(),
            EffectSpec::EdgeDetect { strength: 1.0 }
        );
        assert!(!EffectSpec::EdgeDetect { strength: 0.0 }.is_identity());
    }

    #[test]
    fn edge_detect_uses_edge_repeat_at_borders() {
        // 2x1 black|white: both border pixels see a magnitude of 1 with repeat.
        let surface = surface_of(&[Rgba8::BLACK, Rgba8::WHITE]);
        let out = apply_effect(&surface, &EffectSpec::EdgeDetect { strength: 1.0 });
        assert_eq!(out.get(Point::new(0, 0)).unwrap().r, 255);
        assert_eq!(out.get(Point::new(1, 0)).unwrap().r, 255);

        // A single pixel has no gradient.
        let single = surface_of(&[Rgba8::WHITE]);
        let out = apply_effect(&single, &EffectSpec::EdgeDetect { strength: 4.0 });
        assert_eq!(out.get(Point::new(0, 0)).unwrap().r, 0);
        assert_eq!(out.get(Point::new(0, 0)).unwrap().a, 255);
    }

    #[test]
    fn edge_detect_handles_empty_surfaces() {
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(&empty, &EffectSpec::EdgeDetect { strength: 2.0 });
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        // Not pointwise: single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &EffectSpec::EdgeDetect { strength: 1.0 }),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn threshold_splits_at_the_rec601_luma() {
        let spec = EffectSpec::Threshold { level: 0.5 };
        assert_eq!(apply_effect_pixel(Rgba8::BLACK, &spec), Rgba8::BLACK);
        assert_eq!(apply_effect_pixel(Rgba8::WHITE, &spec), Rgba8::WHITE);
        // 128 grey has luma 0.50196 -> white, 127 is below 0.5 -> black.
        let light = apply_effect_pixel(pixel(128, 128, 128, 55), &spec);
        assert_eq!((light.r, light.g, light.b), (255, 255, 255));
        assert_eq!(light.a, 55);
        let dark = apply_effect_pixel(pixel(127, 127, 127, 55), &spec);
        assert_eq!((dark.r, dark.g, dark.b), (0, 0, 0));
        assert_eq!(dark.a, 55);
        // Primary colour luma: green 0.587 -> white, blue 0.114 -> black.
        assert_eq!(apply_effect_pixel(Rgba8::GREEN, &spec).r, 255);
        assert_eq!(apply_effect_pixel(Rgba8::BLUE, &spec).r, 0);
        assert_eq!(apply_effect_pixel(Rgba8::RED, &spec).r, 0);
    }

    #[test]
    fn threshold_level_limits_and_sanitizing() {
        // level 0: every pixel (even black) is white.
        let all_white = EffectSpec::Threshold { level: 0.0 };
        assert_eq!(apply_effect_pixel(Rgba8::BLACK, &all_white), Rgba8::WHITE);
        assert_eq!(apply_effect_pixel(Rgba8::TRANSPARENT, &all_white).a, 0);
        // level 1: only luma exactly 1.0 survives (pure white).
        let all_black = EffectSpec::Threshold { level: 1.0 };
        assert_eq!(apply_effect_pixel(Rgba8::WHITE, &all_black), Rgba8::WHITE);
        assert_eq!(
            apply_effect_pixel(pixel(254, 254, 254, 255), &all_black),
            Rgba8::BLACK
        );
        assert_eq!(apply_effect_pixel(Rgba8::BLACK, &all_black), Rgba8::BLACK);

        assert_eq!(sanitize_threshold_level(f32::NAN), 0.5);
        assert_eq!(sanitize_threshold_level(f32::INFINITY), 1.0);
        assert_eq!(sanitize_threshold_level(f32::NEG_INFINITY), 0.0);
        assert_eq!(sanitize_threshold_level(-3.0), 0.0);
        assert_eq!(sanitize_threshold_level(7.0), 1.0);
        assert_eq!(
            EffectSpec::Threshold { level: f32::NAN }.sanitized(),
            EffectSpec::Threshold { level: 0.5 }
        );
        assert!(!EffectSpec::Threshold { level: 0.5 }.is_identity());
        assert!(!EffectSpec::Threshold { level: 0.0 }.is_identity());

        assert_eq!(threshold_luma(0.5, 0.5), 1.0);
        assert_eq!(threshold_luma(0.499, 0.5), 0.0);
        assert_eq!(threshold_luma(f32::NAN, 0.5), 0.0);
        assert_eq!(threshold_luma(0.75, f32::NAN), 1.0);
    }

    #[test]
    fn threshold_preserves_alpha_and_empty_surfaces() {
        let input = surface_of(&[
            pixel(0, 0, 0, 0),
            pixel(0, 0, 0, 1),
            pixel(200, 200, 200, 128),
            pixel(255, 255, 255, 255),
        ]);
        let out = apply_effect(&input, &EffectSpec::Threshold { level: 0.5 });
        for (src, dst) in input.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a, "alpha must be preserved");
            assert!(dst.r == 0 || dst.r == 255);
            assert_eq!(dst.r, dst.g);
            assert_eq!(dst.g, dst.b);
        }
        for (w, h) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(&empty, &EffectSpec::Threshold { level: 0.5 });
            assert_eq!(out.size(), empty.size());
        }
    }

    #[test]
    fn new_effect_labels_and_serde_are_stable() {
        assert_eq!(EffectSpec::Pixelate { size: 8 }.label(), "Pixelate");
        assert_eq!(
            EffectSpec::EdgeDetect { strength: 1.0 }.label(),
            "Edge Detect"
        );
        assert_eq!(EffectSpec::Threshold { level: 0.5 }.label(), "Threshold");
        assert_eq!(
            serde_json::to_string(&EffectSpec::Pixelate { size: 8 }).unwrap(),
            "{\"pixelate\":{\"size\":8}}"
        );
        assert_eq!(
            serde_json::to_string(&EffectSpec::Threshold { level: 0.5 }).unwrap(),
            "{\"threshold\":{\"level\":0.5}}"
        );
        assert_eq!(
            serde_json::to_string(&EffectSpec::EdgeDetect { strength: 1.5 }).unwrap(),
            "{\"edge_detect\":{\"strength\":1.5}}"
        );
        for spec in [
            EffectSpec::Pixelate { size: 8 },
            EffectSpec::EdgeDetect { strength: 1.0 },
            EffectSpec::Threshold { level: 0.5 },
            EffectSpec::Noise {
                amount: 0.3,
                monochrome: false,
            },
            EffectSpec::Sharpen { amount: 1.0 },
            EffectSpec::Emboss { amount: 1.0 },
            EffectSpec::Curves {
                points: [0, 32, 128, 224, 255],
            },
            EffectSpec::Glow {
                radius: 6.0,
                intensity: 1.5,
            },
            EffectSpec::OilPaint { brush_size: 2 },
            EffectSpec::MotionBlur {
                distance: 3.0,
                angle: 45.0,
            },
            EffectSpec::PencilSketch { strength: 1.5 },
            EffectSpec::HueSaturation {
                hue: 45.0,
                saturation: 0.3,
                lightness: 0.2,
            },
            EffectSpec::Exposure { amount: -0.5 },
            EffectSpec::TemperatureTint {
                temperature: -0.3,
                tint: 0.6,
            },
            EffectSpec::Desaturate { amount: 0.4 },
            EffectSpec::AutoLevel,
            EffectSpec::Vignette {
                amount: 0.6,
                radius: 0.25,
            },
            EffectSpec::SharpenLaplacian { amount: 1.0 },
            EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength: 1.0,
            },
            EffectSpec::InkSketch { strength: 2.0 },
            EffectSpec::Clouds {
                scale: 48.0,
                seed: 3,
            },
        ] {
            let json = serde_json::to_string(&spec).unwrap();
            assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), spec);
        }
    }
    // -----------------------------------------------------------------------
    // Noise, Sharpen, Emboss
    // -----------------------------------------------------------------------

    fn noise_surface(width: u32, height: u32) -> Surface {
        let mut surface = Surface::transparent(width, height);
        for y in 0..height {
            for x in 0..width {
                surface.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::opaque((x * 17) as u8, (y * 23) as u8, 128),
                );
            }
        }
        surface
    }

    #[test]
    fn noise_hash_is_frozen_for_the_wgsl_port() {
        // These exact values are the GPU contract; changing the hash is a
        // breaking change for GPU/CPU parity.
        assert_eq!(noise_hash(0, 0, 0), 2_800_241_655);
        assert_eq!(noise_hash(1, 0, 0), 1_284_862_383);
        assert_eq!(noise_hash(0, 1, 0), 1_581_460_143);
        assert_eq!(noise_hash(3, 7, 0), 3_320_702_556);
        assert_eq!(noise_hash(3, 7, 1), 1_266_543_325);
        assert_eq!(noise_hash(3, 7, 2), 1_019_087_654);
        assert_eq!(noise_hash(255, 255, 0), 8_477_725);
        assert_eq!(NOISE_SEED_MONO, 0);

        // `noise_unit` is the top 24 bits divided by 2^24, so it is exact and
        // always in [0, 1).
        assert!((noise_unit(0, 0, 0) - 10_938_443.0 / 16_777_216.0).abs() < 1e-9);
        for x in 0..16u32 {
            for y in 0..16u32 {
                for seed in 0..3u32 {
                    let unit = noise_unit(x, y, seed);
                    assert!((0.0..1.0).contains(&unit), "unit {unit} at {x},{y},{seed}");
                }
            }
        }
    }

    #[test]
    fn noise_is_deterministic_and_monochrome_or_coloured() {
        let surface = noise_surface(8, 6);
        let first = noise(&surface, 0.75, false);
        let second = noise(&surface, 0.75, false);
        assert_eq!(first, second, "noise must be deterministic");

        // Mid-grey input, so no channel clamps: monochrome shifts all three
        // channels by the same amount, coloured noise does not.
        let grey = Surface::new(8, 6, Rgba8::opaque(128, 128, 128));
        let mono = noise(&grey, 0.75, true);
        for (src, dst) in grey.pixels().iter().zip(mono.pixels()) {
            let delta = |a: u8, b: u8| i32::from(b) - i32::from(a);
            assert_eq!(delta(src.r, dst.r), delta(src.g, dst.g), "mono delta R/G");
            assert_eq!(delta(src.g, dst.g), delta(src.b, dst.b), "mono delta G/B");
        }
        let coloured = noise(&grey, 0.75, false);
        assert!(
            grey.pixels()
                .iter()
                .zip(coloured.pixels())
                .any(|(src, dst)| {
                    let delta = |a: u8, b: u8| i32::from(b) - i32::from(a);
                    delta(src.r, dst.r) != delta(src.g, dst.g)
                }),
            "coloured noise must decorrelate the channels"
        );

        // Absolute coordinates: (1,0) and (0,1) hash differently.
        assert_ne!(noise_hash(1, 0, 0), noise_hash(0, 1, 0));
        // Mid-grey avoids the clamp so the coordinate difference is visible.
        let grey = Rgba8::opaque(128, 128, 128);
        let wide = Surface::from_pixels(2, 1, vec![grey; 2]).unwrap();
        let tall = Surface::from_pixels(1, 2, vec![grey; 2]).unwrap();
        let wide_out = noise(&wide, 1.0, true);
        let tall_out = noise(&tall, 1.0, true);
        assert_eq!(
            wide_out.pixels()[0].r,
            tall_out.pixels()[0].r,
            "both are (0,0)"
        );
        assert_ne!(wide_out.pixels()[1].r, tall_out.pixels()[1].r, "x=1 vs y=1");
    }

    #[test]
    fn noise_amount_zero_is_identity_and_amount_one_stays_bounded() {
        let surface = noise_surface(5, 4);
        assert_eq!(
            apply_effect(
                &surface,
                &EffectSpec::Noise {
                    amount: 0.0,
                    monochrome: false
                }
            ),
            surface
        );
        assert!(
            EffectSpec::Noise {
                amount: 0.0,
                monochrome: true
            }
            .is_identity()
        );
        assert!(
            EffectSpec::Noise {
                amount: f32::NAN,
                monochrome: true
            }
            .is_identity()
        );
        assert_eq!(sanitize_noise_amount(f32::NAN), 0.0);
        assert_eq!(sanitize_noise_amount(-2.0), 0.0);
        assert_eq!(sanitize_noise_amount(2.0), 1.0);

        // Black + amount 1: c + (n - 0.5) is in [0, 0.5), never above 127.
        let black = Surface::new(16, 16, Rgba8::BLACK);
        let out = noise(&black, 1.0, false);
        assert!(
            out.pixels()
                .iter()
                .all(|p| p.r <= 127 && p.g <= 127 && p.b <= 127)
        );
        assert!(
            out.pixels().iter().any(|p| p.r > 0),
            "noise must brighten some pixels"
        );
        assert!(
            out.pixels().iter().any(|p| p.r == 0),
            "noise must darken some pixels"
        );
        assert!(out.pixels().iter().all(|p| p.a == 255));
    }

    #[test]
    fn noise_preserves_alpha_and_handles_empty_surfaces() {
        let mut surface = Surface::transparent(4, 3);
        for y in 0..3 {
            for x in 0..4 {
                surface.set(
                    Point::new(x, y),
                    Rgba8::new(200, 100, 50, (x * 20 + y * 7) as u8),
                );
            }
        }
        for monochrome in [false, true] {
            let out = noise(&surface, 0.5, monochrome);
            for (src, dst) in surface.pixels().iter().zip(out.pixels()) {
                assert_eq!(src.a, dst.a, "alpha must be byte-identical");
            }
        }
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(
                &empty,
                &EffectSpec::Noise {
                    amount: 0.5,
                    monochrome: false,
                },
            );
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        // Noise is not pointwise (it needs x/y): the pixel helper is identity.
        assert_eq!(
            apply_effect_pixel(
                pixel(1, 2, 3, 4),
                &EffectSpec::Noise {
                    amount: 1.0,
                    monochrome: false
                }
            ),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn sharpen_flat_images_are_unchanged_for_every_amount() {
        let surface = Surface::new(6, 5, Rgba8::new(100, 150, 200, 77));
        for amount in [0.0f32, 0.5, 1.0, 2.0] {
            let out = apply_effect(&surface, &EffectSpec::Sharpen { amount });
            assert_eq!(out, surface, "flat image, amount {amount}");
        }
        assert_eq!(
            apply_effect(&surface, &EffectSpec::Sharpen { amount: 0.0 }),
            surface
        );
        assert!(EffectSpec::Sharpen { amount: 0.0 }.is_identity());
        assert!(!EffectSpec::Sharpen { amount: 0.5 }.is_identity());
        assert_eq!(sanitize_sharpen_amount(f32::NAN), 1.0);
        assert_eq!(sanitize_sharpen_amount(-1.0), 0.0);
        assert_eq!(sanitize_sharpen_amount(5.0), SHARPEN_AMOUNT_MAX);
    }

    #[test]
    fn sharpen_increases_contrast_at_edges() {
        // 4x1 with a soft step 64|64|192|192.
        let surface = surface_of(&[
            Rgba8::opaque(64, 64, 64),
            Rgba8::opaque(64, 64, 64),
            Rgba8::opaque(192, 192, 192),
            Rgba8::opaque(192, 192, 192),
        ]);
        let out = apply_effect(&surface, &EffectSpec::Sharpen { amount: 1.0 });
        let values: Vec<u8> = out.pixels().iter().map(|p| p.r).collect();
        assert_eq!(values, vec![64, 0, 255, 192]);

        // Half amount: blend halfway towards the sharpened value.
        let half = apply_effect(&surface, &EffectSpec::Sharpen { amount: 0.5 });
        let low = half.pixels()[1].r;
        let high = half.pixels()[2].r;
        assert!((31..=33).contains(&low), "half blend dark side {low}");
        assert!((223..=225).contains(&high), "half blend bright side {high}");

        // Alpha stays byte-identical and the rows are independent.
        let mut alpha_surface = Surface::transparent(2, 1);
        alpha_surface.set(Point::new(0, 0), Rgba8::new(10, 20, 30, 11));
        alpha_surface.set(Point::new(1, 0), Rgba8::new(40, 50, 60, 22));
        let out = apply_effect(&alpha_surface, &EffectSpec::Sharpen { amount: 2.0 });
        assert_eq!(out.pixels()[0].a, 11);
        assert_eq!(out.pixels()[1].a, 22);
    }

    #[test]
    fn sharpen_handles_empty_surfaces_and_is_not_pointwise() {
        for (w, h) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(&empty, &EffectSpec::Sharpen { amount: 1.0 });
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &EffectSpec::Sharpen { amount: 2.0 }),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn emboss_flat_images_map_to_the_centered_grey() {
        // Flat L: conv = L (kernel sums to 1), g = clamp(L + 0.5).
        let black = Surface::new(3, 3, Rgba8::BLACK);
        let out = apply_effect(&black, &EffectSpec::Emboss { amount: 1.0 });
        assert_eq!(out.get(Point::new(1, 1)).unwrap().r, 128);

        let grey = Surface::new(3, 3, Rgba8::opaque(64, 64, 64));
        let out = apply_effect(&grey, &EffectSpec::Emboss { amount: 1.0 });
        let value = out.get(Point::new(1, 1)).unwrap().r;
        assert!((191..=192).contains(&value), "flat 64 -> {value}");

        let white = Surface::new(3, 3, Rgba8::WHITE);
        let out = apply_effect(&white, &EffectSpec::Emboss { amount: 1.0 });
        assert_eq!(out.get(Point::new(1, 1)).unwrap(), Rgba8::WHITE);
    }

    #[test]
    fn emboss_relief_is_position_dependent_and_alpha_is_preserved() {
        // 4x3, identical rows with column luma pattern 0, 26, 0, 26.
        let mut surface = Surface::transparent(4, 3);
        for y in 0..3 {
            for x in 0..4 {
                let value = if x % 2 == 1 { 26 } else { 0 };
                surface.set(
                    Point::new(x, y),
                    Rgba8::new(value, value, value, (x * 10) as u8),
                );
            }
        }
        let out = apply_effect(&surface, &EffectSpec::Emboss { amount: 1.0 });
        // g = clamp(conv + 0.5) with conv = -3 L(x-1) + L(x) + 3 L(x+1).
        let values: Vec<u8> = (0..4)
            .map(|x| out.get(Point::new(x, 1)).unwrap().r)
            .collect();
        let reds: Vec<u8> = values.clone();
        assert_eq!(reds, values, "RGB must be grey");
        // L = 26/255; conv = -3 L(x-1) + L(x) + 3 L(x+1).
        // x0 3L+0.5, x1 L+0.5, x2 0.5, x3 L+3L+0.5.
        assert!((205..=207).contains(&values[0]), "x0 {values:?}");
        assert!((153..=155).contains(&values[1]), "x1 {values:?}");
        assert!((127..=128).contains(&values[2]), "x2 {values:?}");
        assert!((231..=233).contains(&values[3]), "x3 {values:?}");
        for (src, dst) in surface.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a, "alpha must be byte-identical");
        }
    }

    #[test]
    fn emboss_amount_zero_identity_and_sanitizing() {
        let surface = noise_surface(4, 3);
        assert_eq!(
            apply_effect(&surface, &EffectSpec::Emboss { amount: 0.0 }),
            surface
        );
        assert!(EffectSpec::Emboss { amount: 0.0 }.is_identity());
        assert!(!EffectSpec::Emboss { amount: 0.5 }.is_identity());
        assert_eq!(sanitize_emboss_amount(f32::NAN), 1.0);
        assert_eq!(sanitize_emboss_amount(f32::INFINITY), EMBOSS_AMOUNT_MAX);
        assert_eq!(sanitize_emboss_amount(-1.0), 0.0);
        assert_eq!(sanitize_emboss_amount(9.0), EMBOSS_AMOUNT_MAX);

        // Half amount blends between the original and the grey relief.
        let grey = Surface::new(2, 2, Rgba8::opaque(64, 64, 64));
        let half = apply_effect(&grey, &EffectSpec::Emboss { amount: 0.5 });
        let value = half.get(Point::new(0, 0)).unwrap().r;
        // c = 64, g = ~191.5 -> 64 + (191.5-64)*0.5 = 127.75 -> 128.
        assert!((127..=129).contains(&value), "half emboss {value}");

        for (w, h) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(&empty, &EffectSpec::Emboss { amount: 1.0 });
            assert_eq!(out.size(), empty.size());
        }
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &EffectSpec::Emboss { amount: 2.0 }),
            pixel(1, 2, 3, 4)
        );
    }
    // -----------------------------------------------------------------------
    // Curves
    // -----------------------------------------------------------------------

    fn curves_spec(points: [u8; 5]) -> EffectSpec {
        EffectSpec::Curves { points }
    }

    #[test]
    fn curves_metadata_mode_and_serde() {
        assert_eq!(CURVES_IDENTITY, [0, 64, 128, 192, 255]);
        assert_eq!(CURVE_KNOTS, [0, 64, 128, 192, 255]);
        assert_eq!(curves_spec(CURVES_IDENTITY).label(), "Curves");
        assert_eq!(curves_spec(CURVES_IDENTITY).mode_id(), 13);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(13),
            Some(curves_spec(CURVES_IDENTITY))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert!(curves_spec(CURVES_IDENTITY).is_identity());
        assert!(!curves_spec([0, 32, 128, 224, 255]).is_identity());
        // `sanitized` is a no-op: five u8 control points are always valid.
        let custom = curves_spec([0, 32, 128, 224, 255]);
        assert_eq!(custom.sanitized(), custom);

        let json = serde_json::to_string(&custom).unwrap();
        assert_eq!(json, "{\"curves\":{\"points\":[0,32,128,224,255]}}");
        assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), custom);
    }

    #[test]
    fn curves_identity_lut_is_the_identity_mapping() {
        let lut = curves_lut(CURVES_IDENTITY);
        for value in 0..=255u8 {
            assert_eq!(lut[value as usize], value, "identity LUT at {value}");
            assert_eq!(curve_channel(value, CURVES_IDENTITY), value);
        }
        // Applying the identity curve is byte-exact and a no-op for the UI.
        let ramp: Vec<Rgba8> = (0..=255u8)
            .map(|v| Rgba8::new(v, 255 - v, v / 2, 255))
            .collect();
        let surface = Surface::from_pixels(256, 1, ramp.clone()).unwrap();
        assert_eq!(
            apply_effect(&surface, &curves_spec(CURVES_IDENTITY)),
            surface
        );
        assert!(curves_spec(CURVES_IDENTITY).is_identity());
        for pixel in ramp.iter().take(16) {
            assert_eq!(
                apply_effect_pixel(*pixel, &curves_spec(CURVES_IDENTITY)),
                *pixel
            );
        }
    }

    #[test]
    fn curves_piecewise_linear_interpolation_matches_the_formula() {
        // Brightening curve, checked at knots and midpoints.
        let points = [0, 80, 160, 220, 255];
        let expected = [
            (0u8, 0u8),
            (32, 40), // mid of 0..64: 0 + 80 * 0.5
            (64, 80),
            (96, 120), // mid of 64..128: 80 + 80 * 0.5
            (128, 160),
            (160, 190), // mid of 128..192: 160 + 60 * 0.5
            (192, 220),
            (224, 238), // 32/63 of 220..255: 220 + 35 * 32/63 ~= 237.78
            (255, 255),
        ];
        for (input, output) in expected {
            assert_eq!(curve_channel(input, points), output, "curve at x={input}");
        }

        // Classic S-curve: darkens shadows and brightens highlights.
        let s_curve = [0, 32, 128, 224, 255];
        let expected = [
            (32u8, 16u8),
            (64, 32),
            (96, 80),
            (128, 128),
            (160, 176),
            (192, 224),
            (255, 255),
        ];
        for (input, output) in expected {
            assert_eq!(curve_channel(input, s_curve), output, "S-curve x={input}");
        }
    }

    #[test]
    fn curves_endpoints_clamp_and_inverted_curves_work() {
        // Constant curves clamp to the single control value everywhere.
        assert!(curves_lut([255; 5]).iter().all(|&v| v == 255));
        assert!(curves_lut([0; 5]).iter().all(|&v| v == 0));
        assert!(curves_lut([42; 5]).iter().all(|&v| v == 42));

        // Inverted curve: 255 - x.
        let inverted = [255, 192, 128, 64, 0];
        assert_eq!(curve_channel(0, inverted), 255);
        assert_eq!(curve_channel(64, inverted), 192);
        assert_eq!(curve_channel(128, inverted), 128);
        assert_eq!(curve_channel(192, inverted), 64);
        assert_eq!(curve_channel(255, inverted), 0);
        assert_eq!(curve_channel(32, inverted), 224); // round(223.5) half away

        // Non-monotonic control points are allowed and stay in range.
        let zigzag = [0, 255, 0, 255, 0];
        let lut = curves_lut(zigzag);
        assert_eq!(curve_channel(32, zigzag), 128);
        assert_eq!(curve_channel(96, zigzag), 128);
        assert_eq!(lut[64], 255);
        assert_eq!(lut[128], 0);
        assert_eq!(lut[192], 255);
        assert_eq!(lut[255], 0);
    }

    #[test]
    fn curves_lut_matches_curve_channel_and_applies_to_rgb_only() {
        let points = [0, 32, 128, 224, 255];
        let lut = curves_lut(points);
        for value in 0..=255u8 {
            assert_eq!(lut[value as usize], curve_channel(value, points));
        }
        // A single pixel uses each channel's own LUT entry; alpha is unchanged.
        let pixel = Rgba8::new(10, 64, 200, 77);
        let out = apply_effect_pixel(pixel, &curves_spec(points));
        assert_eq!(
            (out.r, out.g, out.b, out.a),
            (lut[10], lut[64], lut[200], 77)
        );
        // Full surface: every channel maps through the LUT.
        let surface = Surface::from_pixels(
            3,
            1,
            vec![
                Rgba8::new(0, 64, 128, 0),
                Rgba8::new(10, 128, 200, 1),
                Rgba8::new(255, 0, 32, 255),
            ],
        )
        .unwrap();
        let out = apply_effect(&surface, &curves_spec(points));
        for (src, dst) in surface.pixels().iter().zip(out.pixels()) {
            assert_eq!(dst.r, lut[src.r as usize]);
            assert_eq!(dst.g, lut[src.g as usize]);
            assert_eq!(dst.b, lut[src.b as usize]);
            assert_eq!(dst.a, src.a, "alpha must be byte-identical");
        }
    }

    #[test]
    fn curves_handle_empty_surfaces_and_alpha_exactly() {
        for (w, h) in [(0, 0), (0, 5), (5, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(&empty, &curves_spec([0, 32, 128, 224, 255]));
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        let surface = Surface::from_pixels(
            4,
            1,
            vec![
                Rgba8::new(1, 2, 3, 0),
                Rgba8::new(4, 5, 6, 1),
                Rgba8::new(7, 8, 9, 128),
                Rgba8::new(10, 11, 12, 255),
            ],
        )
        .unwrap();
        let out = apply_effect(&surface, &curves_spec([0, 80, 160, 220, 255]));
        for (src, dst) in surface.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
    }
    // -----------------------------------------------------------------------
    // Glow
    // -----------------------------------------------------------------------

    fn glow_alpha_at(surface: &Surface, x: i32, y: i32) -> u8 {
        surface.get(Point::new(x, y)).map_or(0, |p| p.a)
    }

    #[test]
    fn glow_metadata_sanitizing_and_serde() {
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::Glow {
                radius: 4.0,
                intensity: 1.0
            }
            .label(),
            "Glow"
        );
        assert_eq!(
            EffectSpec::Glow {
                radius: 4.0,
                intensity: 1.0
            }
            .mode_id(),
            14
        );
        assert_eq!(
            EffectSpec::from_mode_id(14),
            Some(EffectSpec::Glow {
                radius: GLOW_RADIUS_DEFAULT,
                intensity: GLOW_INTENSITY_DEFAULT
            })
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);

        // Sanitizing: radius [0,64] NaN->0, intensity [0,4] NaN->1.
        assert_eq!(
            EffectSpec::Glow {
                radius: f32::NAN,
                intensity: f32::NAN
            }
            .sanitized(),
            EffectSpec::Glow {
                radius: 0.0,
                intensity: 1.0
            }
        );
        assert_eq!(
            EffectSpec::Glow {
                radius: f32::INFINITY,
                intensity: 100.0
            }
            .sanitized(),
            EffectSpec::Glow {
                radius: MAX_GAUSSIAN_RADIUS,
                intensity: GLOW_INTENSITY_MAX
            }
        );
        assert_eq!(
            EffectSpec::Glow {
                radius: -5.0,
                intensity: -2.0
            }
            .sanitized(),
            EffectSpec::Glow {
                radius: 0.0,
                intensity: 0.0
            }
        );
        assert_eq!(sanitize_glow_intensity(f32::NAN), 1.0);
        assert_eq!(sanitize_glow_intensity(f32::NEG_INFINITY), 0.0);
        assert_eq!(sanitize_glow_intensity(2.5), 2.5);

        let spec = EffectSpec::Glow {
            radius: 6.5,
            intensity: 1.25,
        };
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(json, "{\"glow\":{\"radius\":6.5,\"intensity\":1.25}}");
        assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), spec);
    }

    #[test]
    fn glow_identity_cases_are_byte_exact() {
        let surface = noise_surface(5, 4);
        for spec in [
            EffectSpec::Glow {
                radius: 0.0,
                intensity: 2.0,
            },
            EffectSpec::Glow {
                radius: f32::NAN,
                intensity: 1.0,
            },
            EffectSpec::Glow {
                radius: 8.0,
                intensity: 0.0,
            },
        ] {
            assert!(spec.is_identity(), "{spec:?}");
            assert_eq!(apply_effect(&surface, &spec), surface, "{spec:?}");
        }
        assert!(
            !EffectSpec::Glow {
                radius: 1.0,
                intensity: 1.0
            }
            .is_identity()
        );
        // Glow is not pointwise: the single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(
                pixel(1, 2, 3, 4),
                &EffectSpec::Glow {
                    radius: 3.0,
                    intensity: 1.0
                }
            ),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn glow_flat_images_follow_the_screen_formula() {
        // Flat 51 grey (c = 0.2): blur equals the source, so the result is the
        // screen blend of c with c * intensity.
        let flat = Surface::new(5, 5, Rgba8::opaque(51, 51, 51));
        let one = apply_effect(
            &flat,
            &EffectSpec::Glow {
                radius: 5.0,
                intensity: 1.0,
            },
        );
        let value = one.get(Point::new(2, 2)).unwrap().r;
        assert!(
            (91..=92).contains(&value),
            "intensity 1 -> 0.36*255, got {value}"
        );

        let two = apply_effect(
            &flat,
            &EffectSpec::Glow {
                radius: 5.0,
                intensity: 2.0,
            },
        );
        let value = two.get(Point::new(2, 2)).unwrap().r;
        assert!(
            (132..=133).contains(&value),
            "intensity 2 -> 0.52*255, got {value}"
        );

        // Black stays black, white saturates to white.
        let black = Surface::new(3, 3, Rgba8::BLACK);
        let out = apply_effect(
            &black,
            &EffectSpec::Glow {
                radius: 4.0,
                intensity: 4.0,
            },
        );
        assert!(out.pixels().iter().all(|p| p.r == 0));
        let white = Surface::new(3, 3, Rgba8::WHITE);
        let out = apply_effect(
            &white,
            &EffectSpec::Glow {
                radius: 4.0,
                intensity: 1.0,
            },
        );
        assert!(out.pixels().iter().all(|p| *p == Rgba8::WHITE));
    }

    #[test]
    fn glow_spreads_from_a_bright_impulse_and_is_symmetric() {
        let mut surface = Surface::new(9, 9, Rgba8::BLACK);
        surface
            .set(Point::new(4, 4), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let out = apply_effect(
            &surface,
            &EffectSpec::Glow {
                radius: 1.0,
                intensity: 1.0,
            },
        );
        // The white centre stays white.
        assert_eq!(out.get(Point::new(4, 4)).unwrap(), Rgba8::WHITE);
        // Neighbours receive a screen of the blurred value (w0*w1*255).
        let neighbour = out.get(Point::new(5, 4)).unwrap().r;
        assert!((20..=22).contains(&neighbour), "glow neighbour {neighbour}");
        assert_eq!(out.get(Point::new(3, 4)).unwrap().r, neighbour);
        assert_eq!(out.get(Point::new(4, 3)).unwrap().r, neighbour);
        assert_eq!(out.get(Point::new(4, 5)).unwrap().r, neighbour);
        // Outside the kernel radius stays black.
        assert_eq!(out.get(Point::new(6, 4)).unwrap().r, 0);
        assert_eq!(glow_alpha_at(&out, 6, 4), 255);
    }

    #[test]
    fn glow_radius_and_intensity_scale_the_spread() {
        let mut surface = Surface::new(15, 15, Rgba8::BLACK);
        surface
            .set(Point::new(7, 7), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let small = apply_effect(
            &surface,
            &EffectSpec::Glow {
                radius: 1.0,
                intensity: 1.0,
            },
        );
        let large = apply_effect(
            &surface,
            &EffectSpec::Glow {
                radius: 4.0,
                intensity: 1.0,
            },
        );
        // Three pixels away the small radius no longer reaches.
        assert_eq!(small.get(Point::new(10, 7)).unwrap().r, 0);
        assert!(large.get(Point::new(10, 7)).unwrap().r > 0);

        // Higher intensity brightens the same neighbour monotonically.
        let mut previous = 0u8;
        for intensity in [0.5f32, 1.0, 2.0, 4.0] {
            let out = apply_effect(
                &surface,
                &EffectSpec::Glow {
                    radius: 2.0,
                    intensity,
                },
            );
            let value = out.get(Point::new(8, 7)).unwrap().r;
            assert!(
                value >= previous,
                "intensity {intensity}: {value} < {previous}"
            );
            previous = value;
        }
        // The highest intensity is clearly brighter than the lowest one.
        let weak = apply_effect(
            &surface,
            &EffectSpec::Glow {
                radius: 2.0,
                intensity: 0.5,
            },
        );
        let strong = apply_effect(
            &surface,
            &EffectSpec::Glow {
                radius: 2.0,
                intensity: 4.0,
            },
        );
        assert!(strong.get(Point::new(8, 7)).unwrap().r > weak.get(Point::new(8, 7)).unwrap().r);
    }

    #[test]
    fn glow_preserves_alpha_and_handles_empty_surfaces() {
        let mut surface = Surface::transparent(5, 4);
        for y in 0..4 {
            for x in 0..5 {
                surface.set(
                    Point::new(x, y),
                    Rgba8::new(200, 100, 50, (x * 20 + y * 3) as u8),
                );
            }
        }
        let out = apply_effect(
            &surface,
            &EffectSpec::Glow {
                radius: 3.0,
                intensity: 2.0,
            },
        );
        for (src, dst) in surface.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a, "alpha must be byte-identical");
        }
        // A fully transparent surface stays transparent.
        let empty = Surface::transparent(4, 4);
        let out = apply_effect(
            &empty,
            &EffectSpec::Glow {
                radius: 8.0,
                intensity: 4.0,
            },
        );
        assert!(out.pixels().iter().all(|p| p.a == 0));

        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(
                &empty,
                &EffectSpec::Glow {
                    radius: 2.0,
                    intensity: 1.0,
                },
            );
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }
    // -----------------------------------------------------------------------
    // Oil Paint (Kuwahara)
    // -----------------------------------------------------------------------

    fn oil_alpha_at(surface: &Surface, x: i32, y: i32) -> u8 {
        surface.get(Point::new(x, y)).map_or(0, |p| p.a)
    }

    fn reference_oil_paint(input: &Surface, brush_size: u32) -> Surface {
        // Independent f64 reference of the Kuwahara spec (edge repeat, four
        // overlapping quadrants, lowest luma population variance wins).
        let radius = brush_size.clamp(1, 8) as i64;
        let width = input.width() as i64;
        let height = input.height() as i64;
        let mut out = input.clone();
        for y in 0..height {
            for x in 0..width {
                let mut best: Option<(f64, [f64; 3])> = None;
                for quadrant in 0..4 {
                    let (x0, x1, y0, y1) = match quadrant {
                        0 => (x - radius, x, y - radius, y),
                        1 => (x, x + radius, y - radius, y),
                        2 => (x - radius, x, y, y + radius),
                        _ => (x, x + radius, y, y + radius),
                    };
                    let (mut sum, mut sum_sq, mut rgb) = (0.0f64, 0.0f64, [0.0f64; 3]);
                    let mut count = 0.0f64;
                    for sy in y0..=y1 {
                        for sx in x0..=x1 {
                            let px = sx.clamp(0, width - 1) as usize;
                            let py = sy.clamp(0, height - 1) as usize;
                            let pixel = input.pixels()[py * width as usize + px].to_f32();
                            let luma = 0.299f64 * f64::from(pixel[0])
                                + 0.587f64 * f64::from(pixel[1])
                                + 0.114f64 * f64::from(pixel[2]);
                            sum += luma;
                            sum_sq += luma * luma;
                            for channel in 0..3 {
                                rgb[channel] += f64::from(pixel[channel]);
                            }
                            count += 1.0;
                        }
                    }
                    let mean = sum / count;
                    let variance = (sum_sq / count - mean * mean).max(0.0);
                    if best.is_none_or(|(best_variance, _)| {
                        variance < best_variance - f64::from(OIL_PAINT_VARIANCE_EPSILON)
                    }) {
                        best = Some((variance, [rgb[0] / count, rgb[1] / count, rgb[2] / count]));
                    }
                }
                let (_, mean) = best.unwrap();
                let alpha = input.pixels()[(y * width + x) as usize].a;
                out.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::new(
                        (mean[0] * 255.0).round() as u8,
                        (mean[1] * 255.0).round() as u8,
                        (mean[2] * 255.0).round() as u8,
                        alpha,
                    ),
                );
            }
        }
        out
    }

    fn oil_surface(width: u32, height: u32, seed: u32) -> Surface {
        let mut surface = Surface::transparent(width, height);
        for y in 0..height {
            for x in 0..width {
                let hash = (x * 31 + y * 17 + seed).wrapping_mul(2654435761);
                surface.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::new(
                        (hash & 0xFF) as u8,
                        ((hash >> 8) & 0xFF) as u8,
                        ((hash >> 16) & 0xFF) as u8,
                        ((hash >> 24) & 0xFF) as u8,
                    ),
                );
            }
        }
        surface
    }

    #[test]
    fn oil_paint_metadata_mode_and_serde() {
        assert_eq!(EffectSpec::OilPaint { brush_size: 3 }.label(), "Oil Paint");
        assert_eq!(
            EffectSpec::MotionBlur {
                distance: 8.0,
                angle: 0.0
            }
            .label(),
            "Motion Blur"
        );
        assert_eq!(
            EffectSpec::PencilSketch { strength: 1.0 }.label(),
            "Pencil Sketch"
        );
        assert_eq!(
            EffectSpec::HueSaturation {
                hue: 0.0,
                saturation: 0.0,
                lightness: 0.0
            }
            .label(),
            "Hue/Saturation"
        );
        assert_eq!(EffectSpec::Exposure { amount: 1.0 }.label(), "Exposure");
        assert_eq!(
            EffectSpec::TemperatureTint {
                temperature: 0.5,
                tint: -0.5
            }
            .label(),
            "Temperature/Tint"
        );
        assert_eq!(EffectSpec::Desaturate { amount: 0.5 }.label(), "Desaturate");
        assert_eq!(EffectSpec::InvertAlpha.label(), "Invert Alpha");
        assert_eq!(EffectSpec::AutoLevel.label(), "Auto Level");
        assert_eq!(
            EffectSpec::Vignette {
                amount: 0.5,
                radius: 0.5
            }
            .label(),
            "Vignette"
        );
        assert_eq!(
            EffectSpec::InkSketch { strength: 1.0 }.label(),
            "Ink Sketch"
        );
        assert_eq!(
            EffectSpec::Clouds {
                scale: 64.0,
                seed: 1
            }
            .label(),
            "Clouds"
        );
        assert_eq!(
            EffectSpec::DropShadow {
                offset_x: 4,
                offset_y: 4,
                radius: 6.0,
                opacity: 0.5,
                color: Rgba8::BLACK
            }
            .label(),
            "Drop Shadow"
        );
        assert_eq!(
            EffectSpec::Outline {
                width: 3,
                color: Rgba8::BLACK
            }
            .label(),
            "Outline"
        );
        assert_eq!(
            EffectSpec::SharpenLaplacian { amount: 1.0 }.label(),
            "Sharpen (Laplacian)"
        );
        assert_eq!(
            EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength: 1.0
            }
            .label(),
            "Emboss (Directional)"
        );
        assert_eq!(
            EffectSpec::RadialBlur {
                angle_degrees: 15.0
            }
            .label(),
            "Radial Blur"
        );
        assert_eq!(EffectSpec::ZoomBlur { amount: 0.1 }.label(), "Zoom Blur");
        assert_eq!(EffectSpec::OilPaint { brush_size: 3 }.mode_id(), 15);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(15),
            Some(EffectSpec::OilPaint { brush_size: 3 })
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(OIL_PAINT_MIN_BRUSH_SIZE, 1);
        assert_eq!(OIL_PAINT_MAX_BRUSH_SIZE, 8);
        assert_eq!(OIL_PAINT_DEFAULT_BRUSH_SIZE, 3);
        // Sanitizing clamps into 1..=8.
        assert_eq!(
            EffectSpec::OilPaint { brush_size: 0 }.sanitized(),
            EffectSpec::OilPaint { brush_size: 1 }
        );
        assert_eq!(
            EffectSpec::OilPaint { brush_size: 100 }.sanitized(),
            EffectSpec::OilPaint { brush_size: 8 }
        );
        assert_eq!(
            EffectSpec::OilPaint { brush_size: 5 }.sanitized(),
            EffectSpec::OilPaint { brush_size: 5 }
        );
        // Kuwahara is never a parameter-level identity.
        assert!(!EffectSpec::OilPaint { brush_size: 0 }.is_identity());
        assert!(!EffectSpec::OilPaint { brush_size: 1 }.is_identity());

        let spec = EffectSpec::OilPaint { brush_size: 4 };
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(json, "{\"oil_paint\":{\"brush_size\":4}}");
        assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), spec);
    }

    #[test]
    fn oil_paint_leaves_flat_images_unchanged() {
        for color in [
            Rgba8::new(0, 0, 0, 0),
            Rgba8::opaque(64, 128, 192),
            Rgba8::WHITE,
            Rgba8::new(200, 100, 50, 77),
        ] {
            let surface = Surface::new(9, 7, color);
            for brush_size in [1u32, 3, 8] {
                let out = oil_paint(&surface, brush_size);
                assert_eq!(out, surface, "flat {color:?}, brush {brush_size}");
            }
        }
    }

    #[test]
    fn oil_paint_smooths_an_impulse_and_keeps_hard_edges() {
        // Single bright impulse on black: every quadrant includes the centre, so
        // the winning RGB mean is 255 / quadrant_pixels.
        let mut impulse = Surface::new(9, 9, Rgba8::BLACK);
        impulse
            .set(Point::new(4, 4), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let out = oil_paint(&impulse, 2);
        let centre = out.get(Point::new(4, 4)).unwrap();
        // Quadrant has (2+1)^2 = 9 pixels, mean red = 255/9 = 28.33 -> 28.
        assert!((27..=29).contains(&centre.r), "impulse centre {centre:?}");
        assert_eq!(centre.a, 255);
        // Far-away pixels were already uniform and stay black.
        assert_eq!(out.get(Point::new(0, 0)).unwrap(), Rgba8::BLACK);

        // A vertical black/white edge is preserved: uniform quadrants win.
        let mut edge = Surface::new(9, 9, Rgba8::WHITE);
        for y in 0..9 {
            for x in 0..4 {
                edge.set(Point::new(x, y), Rgba8::BLACK);
            }
        }
        let out = oil_paint(&edge, 2);
        for y in 0..9 {
            assert_eq!(out.get(Point::new(0, y)).unwrap(), Rgba8::BLACK);
            assert_eq!(out.get(Point::new(8, y)).unwrap(), Rgba8::WHITE);
        }
        assert_eq!(out.get(Point::new(3, 4)).unwrap(), Rgba8::BLACK);
        assert_eq!(out.get(Point::new(5, 4)).unwrap(), Rgba8::WHITE);
    }

    #[test]
    fn oil_paint_matches_an_independent_quadrant_reference() {
        for (width, height) in [(5u32, 4u32), (11, 7), (1, 9), (9, 1)] {
            let input = oil_surface(width, height, 7);
            for brush_size in [1u32, 2, 4, 8] {
                let out = oil_paint(&input, brush_size);
                let reference = reference_oil_paint(&input, brush_size);
                for (index, (actual, expected)) in
                    out.pixels().iter().zip(reference.pixels()).enumerate()
                {
                    let diff = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
                    assert!(
                        diff(actual.r, expected.r) <= 1
                            && diff(actual.g, expected.g) <= 1
                            && diff(actual.b, expected.b) <= 1,
                        "brush {brush_size} size {width}x{height} pixel {index}: \
                         {actual:?} vs {expected:?}"
                    );
                    assert_eq!(actual.a, expected.a);
                }
            }
        }
    }

    #[test]
    fn oil_paint_preserves_alpha_and_handles_edges_and_degenerate_inputs() {
        let input = oil_surface(7, 5, 3);
        for brush_size in [1u32, 3, 8] {
            let out = oil_paint(&input, brush_size);
            for (src, dst) in input.pixels().iter().zip(out.pixels()) {
                assert_eq!(src.a, dst.a, "alpha must be byte-identical");
            }
        }
        // Clamping: out-of-range sizes behave like the clamped values.
        assert_eq!(oil_paint(&input, 0), oil_paint(&input, 1));
        assert_eq!(oil_paint(&input, 100), oil_paint(&input, 8));

        // 1x1 and empty surfaces are safe.
        let single = Surface::new(1, 1, Rgba8::opaque(10, 20, 30));
        assert_eq!(oil_paint(&single, 8), single);
        for (w, h) in [(0, 0), (0, 4), (4, 0)] {
            let empty = Surface::transparent(w, h);
            let out = oil_paint(&empty, 3);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
            let out = apply_effect(&empty, &EffectSpec::OilPaint { brush_size: 3 });
            assert_eq!(out.size(), empty.size());
        }
        // Not pointwise: the single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &EffectSpec::OilPaint { brush_size: 3 }),
            pixel(1, 2, 3, 4)
        );
        // Alpha stays correct through apply_effect on a mixed-alpha surface.
        let out = apply_effect(&input, &EffectSpec::OilPaint { brush_size: 2 });
        for (src, dst) in input.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
            assert_eq!(
                oil_alpha_at(&out, 3, 2),
                out.get(Point::new(3, 2)).unwrap().a
            );
        }
    }
    // -----------------------------------------------------------------------
    // Motion Blur and Pencil Sketch
    // -----------------------------------------------------------------------

    fn mb_alpha_at(surface: &Surface, x: i32, y: i32) -> u8 {
        surface.get(Point::new(x, y)).map_or(0, |p| p.a)
    }

    #[test]
    fn motion_blur_metadata_mode_and_serde() {
        assert_eq!(
            EffectSpec::MotionBlur {
                distance: 8.0,
                angle: 0.0
            }
            .label(),
            "Motion Blur"
        );
        assert_eq!(
            EffectSpec::MotionBlur {
                distance: 8.0,
                angle: 0.0
            }
            .mode_id(),
            16
        );
        assert_eq!(
            EffectSpec::PencilSketch { strength: 1.0 }.label(),
            "Pencil Sketch"
        );
        assert_eq!(
            EffectSpec::HueSaturation {
                hue: 0.0,
                saturation: 0.0,
                lightness: 0.0
            }
            .label(),
            "Hue/Saturation"
        );
        assert_eq!(EffectSpec::Exposure { amount: 1.0 }.label(), "Exposure");
        assert_eq!(
            EffectSpec::TemperatureTint {
                temperature: 0.5,
                tint: -0.5
            }
            .label(),
            "Temperature/Tint"
        );
        assert_eq!(EffectSpec::Desaturate { amount: 0.5 }.label(), "Desaturate");
        assert_eq!(EffectSpec::InvertAlpha.label(), "Invert Alpha");
        assert_eq!(EffectSpec::AutoLevel.label(), "Auto Level");
        assert_eq!(
            EffectSpec::Vignette {
                amount: 0.5,
                radius: 0.5
            }
            .label(),
            "Vignette"
        );
        assert_eq!(
            EffectSpec::InkSketch { strength: 1.0 }.label(),
            "Ink Sketch"
        );
        assert_eq!(
            EffectSpec::Clouds {
                scale: 64.0,
                seed: 1
            }
            .label(),
            "Clouds"
        );
        assert_eq!(
            EffectSpec::DropShadow {
                offset_x: 4,
                offset_y: 4,
                radius: 6.0,
                opacity: 0.5,
                color: Rgba8::BLACK
            }
            .label(),
            "Drop Shadow"
        );
        assert_eq!(
            EffectSpec::Outline {
                width: 3,
                color: Rgba8::BLACK
            }
            .label(),
            "Outline"
        );
        assert_eq!(
            EffectSpec::SharpenLaplacian { amount: 1.0 }.label(),
            "Sharpen (Laplacian)"
        );
        assert_eq!(
            EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength: 1.0
            }
            .label(),
            "Emboss (Directional)"
        );
        assert_eq!(
            EffectSpec::RadialBlur {
                angle_degrees: 15.0
            }
            .label(),
            "Radial Blur"
        );
        assert_eq!(EffectSpec::ZoomBlur { amount: 0.1 }.label(), "Zoom Blur");
        assert_eq!(EffectSpec::PencilSketch { strength: 1.0 }.mode_id(), 17);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(16),
            Some(EffectSpec::MotionBlur {
                distance: MOTION_BLUR_DEFAULT_DISTANCE,
                angle: MOTION_BLUR_DEFAULT_ANGLE
            })
        );
        assert_eq!(
            EffectSpec::from_mode_id(17),
            Some(EffectSpec::PencilSketch {
                strength: PENCIL_SKETCH_DEFAULT_STRENGTH
            })
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);

        // Sanitizing: distance [0,64] NaN->0, angle finite as-is NaN/Inf->0,
        // strength [0,4] NaN->1.
        assert_eq!(sanitize_motion_blur_distance(f32::NAN), 0.0);
        assert_eq!(sanitize_motion_blur_distance(-3.0), 0.0);
        assert_eq!(sanitize_motion_blur_distance(f32::INFINITY), 64.0);
        assert_eq!(sanitize_motion_blur_angle(f32::NAN), 0.0);
        assert_eq!(sanitize_motion_blur_angle(f32::INFINITY), 0.0);
        assert_eq!(sanitize_motion_blur_angle(-45.0), -45.0);
        assert_eq!(sanitize_pencil_sketch_strength(f32::NAN), 1.0);
        assert_eq!(sanitize_pencil_sketch_strength(-1.0), 0.0);
        assert_eq!(sanitize_pencil_sketch_strength(9.0), 4.0);

        let blur = EffectSpec::MotionBlur {
            distance: 5.0,
            angle: 30.0,
        };
        let json = serde_json::to_string(&blur).unwrap();
        assert_eq!(json, "{\"motion_blur\":{\"distance\":5.0,\"angle\":30.0}}");
        assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), blur);
        let sketch = EffectSpec::PencilSketch { strength: 2.0 };
        let json = serde_json::to_string(&sketch).unwrap();
        assert_eq!(json, "{\"pencil_sketch\":{\"strength\":2.0}}");
        assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), sketch);
    }

    #[test]
    fn motion_blur_identity_cases_are_byte_exact() {
        let surface = oil_surface(6, 5, 11);
        for spec in [
            EffectSpec::MotionBlur {
                distance: 0.0,
                angle: 30.0,
            },
            EffectSpec::MotionBlur {
                distance: 0.4,
                angle: 30.0,
            },
            EffectSpec::MotionBlur {
                distance: f32::NAN,
                angle: 30.0,
            },
            EffectSpec::MotionBlur {
                distance: -2.0,
                angle: 30.0,
            },
        ] {
            assert!(spec.is_identity(), "{spec:?}");
            assert_eq!(apply_effect(&surface, &spec), surface, "{spec:?}");
        }
        assert!(
            !EffectSpec::MotionBlur {
                distance: 0.5,
                angle: 30.0
            }
            .is_identity()
        );
        // Not pointwise: the single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(
                pixel(1, 2, 3, 4),
                &EffectSpec::MotionBlur {
                    distance: 4.0,
                    angle: 0.0
                }
            ),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn motion_blur_averages_taps_along_the_direction() {
        // 7x1 black with a white impulse at x=3, horizontal blur d=2.
        let mut surface = Surface::new(7, 1, Rgba8::BLACK);
        surface
            .set(Point::new(3, 0), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let out = apply_effect(
            &surface,
            &EffectSpec::MotionBlur {
                distance: 2.0,
                angle: 0.0,
            },
        );
        let values: Vec<u8> = out.pixels().iter().map(|p| p.r).collect();
        // 5 taps, exactly one of them hits the impulse.
        assert_eq!(values, vec![0, 51, 51, 51, 51, 51, 0]);
        for pixel in out.pixels() {
            assert_eq!(pixel.a, 255);
        }

        // Vertical (angle 90) behaves the same on a column.
        let mut column = Surface::new(1, 7, Rgba8::BLACK);
        column
            .set(Point::new(0, 3), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let out = apply_effect(
            &column,
            &EffectSpec::MotionBlur {
                distance: 2.0,
                angle: 90.0,
            },
        );
        let values: Vec<u8> = out.pixels().iter().map(|p| p.r).collect();
        assert_eq!(values, vec![0, 51, 51, 51, 51, 51, 0]);
    }

    #[test]
    fn motion_blur_45_degrees_counts_rounded_taps() {
        // 45°: offsets for d=2 are (-1,-1), (-1,-1), (0,0), (1,1), (1,1).
        let mut surface = Surface::new(5, 5, Rgba8::BLACK);
        surface
            .set(Point::new(2, 2), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let out = apply_effect(
            &surface,
            &EffectSpec::MotionBlur {
                distance: 2.0,
                angle: 45.0,
            },
        );
        // Centre samples the impulse once; one diagonal diagonal neighbour
        // samples it twice (duplicate rounded offsets count).
        assert_eq!(out.get(Point::new(2, 2)).unwrap().r, 51);
        assert_eq!(out.get(Point::new(3, 3)).unwrap().r, 102);
        assert_eq!(out.get(Point::new(1, 1)).unwrap().r, 102);
    }

    #[test]
    fn motion_blur_clamps_distance_and_uses_edge_repeat() {
        let mut surface = Surface::new(5, 1, Rgba8::BLACK);
        surface
            .set(Point::new(2, 0), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        // Out-of-range distance clamps to 64.
        assert_eq!(
            motion_blur(&surface, 1000.0, 0.0),
            motion_blur(&surface, 64.0, 0.0)
        );

        // Impulse at the border: edge-repeat counts the clamped taps.
        let mut border = Surface::new(5, 1, Rgba8::BLACK);
        border
            .set(Point::new(0, 0), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let out = apply_effect(
            &border,
            &EffectSpec::MotionBlur {
                distance: 2.0,
                angle: 0.0,
            },
        );
        // x=0 taps: -2,-1,0 clamp to 0 (3 times the impulse), then x=1,2.
        assert_eq!(out.get(Point::new(0, 0)).unwrap().r, 153);
        // x=1 sees the impulse twice via the two clamped taps, x=2 once.
        assert_eq!(out.get(Point::new(1, 0)).unwrap().r, 102);
        assert_eq!(out.get(Point::new(2, 0)).unwrap().r, 51);
        assert_eq!(out.get(Point::new(3, 0)).unwrap().r, 0);
        assert_eq!(out.get(Point::new(4, 0)).unwrap().r, 0);
    }

    #[test]
    fn motion_blur_alpha_and_flat_images() {
        let mut surface = Surface::transparent(5, 4);
        for y in 0..4 {
            for x in 0..5 {
                surface.set(
                    Point::new(x, y),
                    Rgba8::new(200, 100, 50, (x * 20 + y * 3) as u8),
                );
            }
        }
        let out = apply_effect(
            &surface,
            &EffectSpec::MotionBlur {
                distance: 3.0,
                angle: 30.0,
            },
        );
        for (src, dst) in surface.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a, "alpha must be byte-identical");
        }

        // Flat image: averaging identical pixels keeps the color (+/-1 LSB).
        let flat = Surface::new(6, 3, Rgba8::new(64, 128, 192, 77));
        let out = apply_effect(
            &flat,
            &EffectSpec::MotionBlur {
                distance: 4.0,
                angle: 33.0,
            },
        );
        for (src, dst) in flat.pixels().iter().zip(out.pixels()) {
            let diff = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
            assert!(diff(src.r, dst.r) <= 1 && diff(src.g, dst.g) <= 1);
            assert!(diff(src.b, dst.b) <= 1);
            assert_eq!(src.a, dst.a);
        }

        for (w, h) in [(0, 0), (0, 4), (4, 0)] {
            let empty = Surface::transparent(w, h);
            let out = motion_blur(&empty, 4.0, 10.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn pencil_sketch_metadata_and_strength_bounds() {
        assert_eq!(
            EffectSpec::PencilSketch { strength: 1.0 }.label(),
            "Pencil Sketch"
        );
        assert_eq!(
            EffectSpec::HueSaturation {
                hue: 0.0,
                saturation: 0.0,
                lightness: 0.0
            }
            .label(),
            "Hue/Saturation"
        );
        assert_eq!(EffectSpec::Exposure { amount: 1.0 }.label(), "Exposure");
        assert_eq!(
            EffectSpec::TemperatureTint {
                temperature: 0.5,
                tint: -0.5
            }
            .label(),
            "Temperature/Tint"
        );
        assert_eq!(EffectSpec::Desaturate { amount: 0.5 }.label(), "Desaturate");
        assert_eq!(EffectSpec::InvertAlpha.label(), "Invert Alpha");
        assert_eq!(EffectSpec::AutoLevel.label(), "Auto Level");
        assert_eq!(
            EffectSpec::Vignette {
                amount: 0.5,
                radius: 0.5
            }
            .label(),
            "Vignette"
        );
        assert_eq!(
            EffectSpec::InkSketch { strength: 1.0 }.label(),
            "Ink Sketch"
        );
        assert_eq!(
            EffectSpec::Clouds {
                scale: 64.0,
                seed: 1
            }
            .label(),
            "Clouds"
        );
        assert_eq!(
            EffectSpec::DropShadow {
                offset_x: 4,
                offset_y: 4,
                radius: 6.0,
                opacity: 0.5,
                color: Rgba8::BLACK
            }
            .label(),
            "Drop Shadow"
        );
        assert_eq!(
            EffectSpec::Outline {
                width: 3,
                color: Rgba8::BLACK
            }
            .label(),
            "Outline"
        );
        assert_eq!(
            EffectSpec::SharpenLaplacian { amount: 1.0 }.label(),
            "Sharpen (Laplacian)"
        );
        assert_eq!(
            EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength: 1.0
            }
            .label(),
            "Emboss (Directional)"
        );
        assert_eq!(
            EffectSpec::RadialBlur {
                angle_degrees: 15.0
            }
            .label(),
            "Radial Blur"
        );
        assert_eq!(EffectSpec::ZoomBlur { amount: 0.1 }.label(), "Zoom Blur");
        assert_eq!(EffectSpec::PencilSketch { strength: 1.0 }.mode_id(), 17);
        assert!(!EffectSpec::PencilSketch { strength: 0.0 }.is_identity());
        assert!(!EffectSpec::PencilSketch { strength: 4.0 }.is_identity());
        assert_eq!(
            EffectSpec::PencilSketch { strength: f32::NAN }.sanitized(),
            EffectSpec::PencilSketch { strength: 1.0 }
        );
        assert_eq!(
            EffectSpec::PencilSketch { strength: -2.0 }.sanitized(),
            EffectSpec::PencilSketch { strength: 0.0 }
        );
        assert_eq!(
            EffectSpec::PencilSketch { strength: 9.0 }.sanitized(),
            EffectSpec::PencilSketch {
                strength: PENCIL_SKETCH_STRENGTH_MAX
            }
        );
        // Not pointwise: the single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(
                pixel(1, 2, 3, 4),
                &EffectSpec::PencilSketch { strength: 2.0 }
            ),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn pencil_sketch_flat_images_become_white_and_edges_dark() {
        // Flat image -> no gradient -> white paper.
        for color in [Rgba8::BLACK, Rgba8::opaque(128, 64, 32), Rgba8::WHITE] {
            let flat = Surface::new(4, 4, color.with_alpha(200));
            let out = apply_effect(&flat, &EffectSpec::PencilSketch { strength: 4.0 });
            for pixel in out.pixels() {
                assert_eq!((pixel.r, pixel.g, pixel.b), (255, 255, 255));
                assert_eq!(pixel.a, 200);
            }
        }

        // 4x2: left black, right white -> vertical edge at x=1/2.
        let mut surface = Surface::new(4, 2, Rgba8::BLACK);
        for y in 0..2 {
            surface.set(Point::new(2, y), Rgba8::WHITE);
            surface.set(Point::new(3, y), Rgba8::WHITE);
        }
        surface.set(Point::new(1, 0), Rgba8::new(0, 0, 0, 10));
        surface.set(Point::new(2, 0), Rgba8::new(255, 255, 255, 20));
        let full = apply_effect(&surface, &EffectSpec::PencilSketch { strength: 1.0 });
        assert_eq!(
            full.get(Point::new(0, 1)).unwrap().r,
            255,
            "flat side is paper"
        );
        assert_eq!(full.get(Point::new(3, 1)).unwrap().r, 255);
        assert_eq!(
            full.get(Point::new(1, 1)).unwrap().r,
            0,
            "edge line is black"
        );
        assert_eq!(full.get(Point::new(2, 1)).unwrap().r, 0);
        assert_eq!(full.get(Point::new(1, 0)).unwrap().a, 10);
        assert_eq!(full.get(Point::new(2, 0)).unwrap().a, 20);

        // Half strength: edge value 1 - 0.5 = 0.5 -> 128.
        let half = apply_effect(&surface, &EffectSpec::PencilSketch { strength: 0.5 });
        let edge = half.get(Point::new(1, 1)).unwrap().r;
        assert!((127..=128).contains(&edge), "half-strength edge {edge}");
        // Strength 0 is all white (not the identity).
        let off = apply_effect(&surface, &EffectSpec::PencilSketch { strength: 0.0 });
        assert!(off.pixels().iter().all(|p| p.r == 255));
        assert_ne!(off, surface);
    }

    #[test]
    fn pencil_sketch_handles_small_and_empty_surfaces() {
        let single = Surface::new(1, 1, Rgba8::opaque(10, 20, 30));
        let out = apply_effect(&single, &EffectSpec::PencilSketch { strength: 2.0 });
        assert_eq!(out.get(Point::new(0, 0)).unwrap(), Rgba8::WHITE);
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = pencil_sketch(&empty, 1.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        assert_eq!(pencil_sketch(&single, 1.0).size(), single.size());
        assert_eq!(mb_alpha_at(&single, 0, 0), 255);
    }
    // -----------------------------------------------------------------------
    // Hue / Saturation
    // -----------------------------------------------------------------------

    fn hue_sat_spec(hue: f32, saturation: f32, lightness: f32) -> EffectSpec {
        EffectSpec::HueSaturation {
            hue,
            saturation,
            lightness,
        }
    }

    fn hue_alpha_at(surface: &Surface, x: i32, y: i32) -> u8 {
        surface.get(Point::new(x, y)).map_or(0, |p| p.a)
    }

    #[test]
    fn hue_saturation_metadata_mode_and_serde() {
        assert_eq!(hue_sat_spec(0.0, 0.0, 0.0).label(), "Hue/Saturation");
        assert_eq!(hue_sat_spec(0.0, 0.0, 0.0).mode_id(), 18);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(18),
            Some(hue_sat_spec(0.0, 0.0, 0.0))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(HUE_SATURATION_HUE_LIMIT, 180.0);

        // Sanitizing: hue [-180,180] NaN->0; saturation/lightness [-1,1] NaN->0.
        assert_eq!(sanitize_hue(f32::NAN), 0.0);
        assert_eq!(sanitize_hue(1000.0), 180.0);
        assert_eq!(sanitize_hue(-1000.0), -180.0);
        assert_eq!(
            hue_sat_spec(30.0, 5.0, -5.0).sanitized(),
            hue_sat_spec(30.0, 1.0, -1.0)
        );
        assert_eq!(
            hue_sat_spec(f32::NAN, f32::NAN, f32::NAN).sanitized(),
            hue_sat_spec(0.0, 0.0, 0.0)
        );

        // Identity is exactly the all-zero triple.
        assert!(hue_sat_spec(0.0, 0.0, 0.0).is_identity());
        assert!(hue_sat_spec(-0.0, 0.0, 0.0).is_identity());
        assert!(!hue_sat_spec(1.0, 0.0, 0.0).is_identity());
        assert!(!hue_sat_spec(0.0, 0.1, 0.0).is_identity());
        assert!(!hue_sat_spec(0.0, 0.0, -0.1).is_identity());

        let spec = hue_sat_spec(30.0, 0.5, -0.25);
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(
            json,
            "{\"hue_saturation\":{\"hue\":30.0,\"saturation\":0.5,\"lightness\":-0.25}}"
        );
        assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), spec);
    }

    #[test]
    fn hue_saturation_identity_is_byte_exact() {
        let surface = oil_surface(7, 5, 21);
        let identity = hue_sat_spec(0.0, 0.0, 0.0);
        assert_eq!(apply_effect(&surface, &identity), surface);
        for pixel in surface.pixels().iter().take(8) {
            assert_eq!(apply_effect_pixel(*pixel, &identity), *pixel);
        }
        // Sanitized NaN parameters become the identity.
        assert_eq!(
            apply_effect(&surface, &hue_sat_spec(f32::NAN, f32::NAN, f32::NAN)),
            surface
        );
    }

    #[test]
    fn hue_rotation_cycles_the_primary_colors() {
        let red = Surface::from_pixels(1, 1, vec![Rgba8::RED]).unwrap();
        let green = Surface::from_pixels(1, 1, vec![Rgba8::GREEN]).unwrap();
        let blue = Surface::from_pixels(1, 1, vec![Rgba8::BLUE]).unwrap();

        let out = hue_saturation(&red, 120.0, 0.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert!(
            (out.g as i32 - 255).abs() <= 1 && out.r <= 1 && out.b <= 1,
            "red+120 {out:?}"
        );
        let out = hue_saturation(&green, 120.0, 0.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert!(
            (out.b as i32 - 255).abs() <= 1 && out.r <= 1 && out.g <= 1,
            "green+120 {out:?}"
        );
        // Blue 240° + 120° wraps to 0° = red.
        let out = hue_saturation(&blue, 120.0, 0.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert!(
            (out.r as i32 - 255).abs() <= 1 && out.g <= 1 && out.b <= 1,
            "blue+120 {out:?}"
        );
        // Negative rotation is supported as well.
        let out = hue_saturation(&red, -120.0, 0.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert!(
            (out.b as i32 - 255).abs() <= 1 && out.r <= 1 && out.g <= 1,
            "red-120 {out:?}"
        );
        // 180° on green (120°) yields magenta-ish (300°).
        let out = hue_saturation(&green, 180.0, 0.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert!(out.r > 250 && out.b > 250 && out.g < 5, "green+180 {out:?}");
        // Hue-only changes leave grey untouched.
        let grey = Surface::new(3, 2, Rgba8::opaque(128, 128, 128));
        assert_eq!(hue_saturation(&grey, 90.0, 0.0, 0.0), grey);
    }

    #[test]
    fn saturation_adds_and_grey_tints_towards_hue_zero() {
        // Fully desaturated red becomes 50 % grey.
        let red = Surface::from_pixels(1, 1, vec![Rgba8::RED]).unwrap();
        let out = hue_saturation(&red, 0.0, -1.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert!((out.r as i32 - 128).abs() <= 1, "desaturated red {out:?}");
        assert_eq!((out.r, out.g, out.b).0, (out.r, out.g, out.b).1);
        assert_eq!(out.g, out.b);

        // A muted color becomes less saturated with -0.5.
        let muted = Surface::from_pixels(1, 1, vec![Rgba8::opaque(200, 100, 50)]).unwrap();
        let before = muted.get(Point::new(0, 0)).unwrap();
        let after = hue_saturation(&muted, 0.0, -0.5, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        let spread = |p: Rgba8| i32::from(p.r.max(p.g).max(p.b)) - i32::from(p.r.min(p.g).min(p.b));
        assert!(spread(after) < spread(before), "less saturated {after:?}");

        // Grey has hue 0; adding saturation tints it towards red (HSL semantics).
        let grey = Surface::new(2, 2, Rgba8::opaque(128, 128, 128));
        let tinted = hue_saturation(&grey, 0.0, 0.5, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert!(
            tinted.r > tinted.g && tinted.g == tinted.b,
            "grey tint {tinted:?}"
        );
    }

    #[test]
    fn lightness_adds_and_clamps() {
        let red = Surface::from_pixels(1, 1, vec![Rgba8::RED]).unwrap();
        let white = hue_saturation(&red, 0.0, 0.0, 0.5)
            .get(Point::new(0, 0))
            .unwrap();
        assert!(
            (white.r as i32 - 255).abs() <= 1 && white.g > 250 && white.b > 250,
            "light +0.5 {white:?}"
        );
        let black = hue_saturation(&red, 0.0, 0.0, -0.5)
            .get(Point::new(0, 0))
            .unwrap();
        assert!(
            black.r <= 1 && black.g <= 1 && black.b <= 1,
            "light -0.5 {black:?}"
        );

        let grey = Surface::new(1, 1, Rgba8::opaque(128, 128, 128));
        let brighter = hue_saturation(&grey, 0.0, 0.0, 0.2)
            .get(Point::new(0, 0))
            .unwrap();
        assert!(brighter.r > 128, "brighter {brighter:?}");
        let darker = hue_saturation(&grey, 0.0, 0.0, -0.5)
            .get(Point::new(0, 0))
            .unwrap();
        assert!(darker.r < 128, "darker {darker:?}");
    }

    #[test]
    fn hue_saturation_preserves_alpha_and_handles_empty_surfaces() {
        let mut surface = Surface::transparent(5, 4);
        for y in 0..4 {
            for x in 0..5 {
                surface.set(
                    Point::new(x, y),
                    Rgba8::new(200, 100, 50, (x * 20 + y * 3) as u8),
                );
            }
        }
        let out = apply_effect(&surface, &hue_sat_spec(45.0, 0.3, -0.2));
        for (src, dst) in surface.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a, "alpha must be byte-identical");
        }
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = hue_saturation(&empty, 30.0, 0.5, 0.5);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        // Pointwise: the single-pixel helper agrees with the surface version.
        let pixel = Rgba8::new(200, 100, 50, 77);
        let expected = hue_saturation(
            &Surface::from_pixels(1, 1, vec![pixel]).unwrap(),
            45.0,
            0.3,
            -0.2,
        )
        .get(Point::new(0, 0))
        .unwrap();
        assert_eq!(
            apply_effect_pixel(pixel, &hue_sat_spec(45.0, 0.3, -0.2)),
            expected
        );
        assert_eq!(hue_alpha_at(&out, 0, 0), 0);
    }

    #[test]
    fn hue_beyond_the_clamp_is_sanitized_not_wrapped() {
        // `sanitize_hue` clamps to [-180, 180]; +240 therefore behaves like +180
        // (red -> cyan), it does NOT wrap to blue (+240 would be blue only with
        // an unwrapped hue).
        assert_eq!(sanitize_hue(240.0), 180.0);
        let red = Surface::from_pixels(1, 1, vec![Rgba8::RED]).unwrap();
        let clamped = hue_saturation(&red, 240.0, 0.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        let direct = hue_saturation(&red, 180.0, 0.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!(clamped, direct, "+240 clamps to +180");
        assert!(
            direct.r <= 1 && direct.g > 250 && direct.b > 250,
            "red+180 is cyan {direct:?}"
        );
    }

    #[test]
    fn hsl_roundtrip_and_grey_reference_values() {
        // Pure grey conversions.
        assert_eq!(rgb_to_hsl(0.5, 0.5, 0.5), [0.0, 0.0, 0.5]);
        assert_eq!(rgb_to_hsl(0.0, 0.0, 0.0), [0.0, 0.0, 0.0]);
        assert_eq!(rgb_to_hsl(1.0, 1.0, 1.0), [0.0, 0.0, 1.0]);
        assert_eq!(hsl_to_rgb(123.0, 0.0, 0.5), [0.5, 0.5, 0.5]);
        // Primaries map to the expected hue degrees / saturation.
        let [h, s, l] = rgb_to_hsl(1.0, 0.0, 0.0);
        assert!((h - 0.0).abs() <= 1e-4 && (s - 1.0).abs() <= 1e-4 && (l - 0.5).abs() <= 1e-4);
        let [h, _, _] = rgb_to_hsl(0.0, 1.0, 0.0);
        assert!((h - 120.0).abs() <= 1e-4, "green hue {h}");
        let [h, _, _] = rgb_to_hsl(0.0, 0.0, 1.0);
        assert!((h - 240.0).abs() <= 1e-4, "blue hue {h}");
        // Roundtrip stays close for a few colours.
        for (r, g, b) in [(0.2f32, 0.4, 0.8), (0.9, 0.3, 0.1), (0.33, 0.33, 0.33)] {
            let [h, s, l] = rgb_to_hsl(r, g, b);
            let [rr, gg, bb] = hsl_to_rgb(h, s, l);
            assert!((rr - r).abs() <= 2e-3 && (gg - g).abs() <= 2e-3 && (bb - b).abs() <= 2e-3);
        }
    }
    // -----------------------------------------------------------------------
    // Exposure / Temperature-Tint / Desaturate / Invert Alpha
    // -----------------------------------------------------------------------

    fn color_spec_alpha_at(surface: &Surface, x: i32, y: i32) -> u8 {
        surface.get(Point::new(x, y)).map_or(0, |p| p.a)
    }

    #[test]
    fn color_pack_metadata_modes_and_serde() {
        assert_eq!(EffectSpec::Exposure { amount: 1.0 }.label(), "Exposure");
        assert_eq!(
            EffectSpec::TemperatureTint {
                temperature: 0.5,
                tint: -0.5
            }
            .label(),
            "Temperature/Tint"
        );
        assert_eq!(EffectSpec::Desaturate { amount: 0.5 }.label(), "Desaturate");
        assert_eq!(EffectSpec::InvertAlpha.label(), "Invert Alpha");
        assert_eq!(EffectSpec::AutoLevel.label(), "Auto Level");
        assert_eq!(
            EffectSpec::Vignette {
                amount: 0.5,
                radius: 0.5
            }
            .label(),
            "Vignette"
        );
        assert_eq!(
            EffectSpec::InkSketch { strength: 1.0 }.label(),
            "Ink Sketch"
        );
        assert_eq!(
            EffectSpec::Clouds {
                scale: 64.0,
                seed: 1
            }
            .label(),
            "Clouds"
        );
        assert_eq!(
            EffectSpec::DropShadow {
                offset_x: 4,
                offset_y: 4,
                radius: 6.0,
                opacity: 0.5,
                color: Rgba8::BLACK
            }
            .label(),
            "Drop Shadow"
        );
        assert_eq!(
            EffectSpec::Outline {
                width: 3,
                color: Rgba8::BLACK
            }
            .label(),
            "Outline"
        );
        assert_eq!(
            EffectSpec::SharpenLaplacian { amount: 1.0 }.label(),
            "Sharpen (Laplacian)"
        );
        assert_eq!(
            EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength: 1.0
            }
            .label(),
            "Emboss (Directional)"
        );
        assert_eq!(
            EffectSpec::RadialBlur {
                angle_degrees: 15.0
            }
            .label(),
            "Radial Blur"
        );
        assert_eq!(EffectSpec::ZoomBlur { amount: 0.1 }.label(), "Zoom Blur");
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(EXPOSURE_AMOUNT_MAX, 5.0);
        assert_eq!(TEMPERATURE_TINT_MAX, 1.0);

        for (id, spec) in [
            (19u32, EffectSpec::Exposure { amount: 0.0 }),
            (
                20,
                EffectSpec::TemperatureTint {
                    temperature: 0.0,
                    tint: 0.0,
                },
            ),
            (21, EffectSpec::Desaturate { amount: 0.0 }),
            (22, EffectSpec::InvertAlpha),
        ] {
            assert_eq!(spec.mode_id(), id);
            assert_eq!(EffectSpec::from_mode_id(id), Some(spec));
        }
        assert_eq!(EffectSpec::from_mode_id(99), None);

        // Sanitizing / clamping.
        assert_eq!(sanitize_exposure_amount(f32::NAN), 0.0);
        assert_eq!(sanitize_exposure_amount(100.0), 5.0);
        assert_eq!(sanitize_exposure_amount(-100.0), -5.0);
        assert_eq!(sanitize_temperature_tint(f32::NAN), 0.0);
        assert_eq!(sanitize_temperature_tint(2.0), 1.0);
        assert_eq!(sanitize_temperature_tint(-2.0), -1.0);
        assert_eq!(sanitize_desaturate_amount(f32::NAN), 0.0);
        assert_eq!(sanitize_desaturate_amount(-1.0), 0.0);
        assert_eq!(sanitize_desaturate_amount(2.0), 1.0);
        assert_eq!(
            EffectSpec::Exposure { amount: f32::NAN }.sanitized(),
            EffectSpec::Exposure { amount: 0.0 }
        );
        assert_eq!(
            EffectSpec::TemperatureTint {
                temperature: 7.0,
                tint: -7.0
            }
            .sanitized(),
            EffectSpec::TemperatureTint {
                temperature: 1.0,
                tint: -1.0
            }
        );
        assert_eq!(
            EffectSpec::Desaturate { amount: -3.0 }.sanitized(),
            EffectSpec::Desaturate { amount: 0.0 }
        );

        // Identity rules.
        assert!(EffectSpec::Exposure { amount: 0.0 }.is_identity());
        assert!(!EffectSpec::Exposure { amount: 0.01 }.is_identity());
        assert!(
            EffectSpec::TemperatureTint {
                temperature: 0.0,
                tint: 0.0
            }
            .is_identity()
        );
        assert!(
            !EffectSpec::TemperatureTint {
                temperature: 0.0,
                tint: 0.01
            }
            .is_identity()
        );
        assert!(EffectSpec::Desaturate { amount: 0.0 }.is_identity());
        assert!(!EffectSpec::Desaturate { amount: 0.01 }.is_identity());
        assert!(!EffectSpec::InvertAlpha.is_identity());

        // Stable serde names.
        assert_eq!(
            serde_json::to_string(&EffectSpec::Exposure { amount: 1.5 }).unwrap(),
            "{\"exposure\":{\"amount\":1.5}}"
        );
        assert_eq!(
            serde_json::to_string(&EffectSpec::TemperatureTint {
                temperature: 0.25,
                tint: -0.5
            })
            .unwrap(),
            "{\"temperature_tint\":{\"temperature\":0.25,\"tint\":-0.5}}"
        );
        assert_eq!(
            serde_json::to_string(&EffectSpec::Desaturate { amount: 0.5 }).unwrap(),
            "{\"desaturate\":{\"amount\":0.5}}"
        );
        assert_eq!(
            serde_json::to_string(&EffectSpec::InvertAlpha).unwrap(),
            "\"invert_alpha\""
        );
        for spec in [
            EffectSpec::Exposure { amount: -2.5 },
            EffectSpec::TemperatureTint {
                temperature: -1.0,
                tint: 1.0,
            },
            EffectSpec::Desaturate { amount: 1.0 },
            EffectSpec::InvertAlpha,
        ] {
            let json = serde_json::to_string(&spec).unwrap();
            assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), spec);
        }
    }

    #[test]
    fn exposure_scales_channels_by_powers_of_two() {
        let pixel = Rgba8::new(100, 200, 50, 77);
        let surface = Surface::from_pixels(1, 1, vec![pixel]).unwrap();
        // amount 0 is byte-exact identity.
        let pattern = oil_surface(5, 4, 3);
        assert_eq!(
            apply_effect(&pattern, &EffectSpec::Exposure { amount: 0.0 }),
            pattern
        );

        let doubled = apply_effect(&surface, &EffectSpec::Exposure { amount: 1.0 });
        assert_eq!(
            doubled.get(Point::new(0, 0)).unwrap(),
            Rgba8::new(200, 255, 100, 77)
        );
        let halved = apply_effect(&surface, &EffectSpec::Exposure { amount: -1.0 });
        assert_eq!(
            halved.get(Point::new(0, 0)).unwrap(),
            Rgba8::new(50, 100, 25, 77)
        );
        // Large amounts saturate / crush to black.
        let bright = apply_effect(&surface, &EffectSpec::Exposure { amount: 5.0 });
        assert_eq!(
            bright.get(Point::new(0, 0)).unwrap(),
            Rgba8::new(255, 255, 255, 77)
        );
        let dark = apply_effect(&surface, &EffectSpec::Exposure { amount: -5.0 });
        assert_eq!(dark.get(Point::new(0, 0)).unwrap(), Rgba8::new(3, 6, 2, 77));
        // Clamp: out-of-range amounts behave like the bounds.
        assert_eq!(
            exposure(&surface, 100.0),
            exposure(&surface, EXPOSURE_AMOUNT_MAX)
        );
        assert_eq!(
            exposure(&surface, -100.0),
            exposure(&surface, -EXPOSURE_AMOUNT_MAX)
        );
        // NaN is the identity.
        assert_eq!(
            apply_effect(&pattern, &EffectSpec::Exposure { amount: f32::NAN }),
            pattern
        );
        // Alpha preserved on every pixel.
        for (src, dst) in pattern
            .pixels()
            .iter()
            .zip(apply_effect(&pattern, &EffectSpec::Exposure { amount: 0.75 }).pixels())
        {
            assert_eq!(src.a, dst.a);
        }
    }

    #[test]
    fn temperature_tint_warms_cools_and_tints() {
        let pixel = Rgba8::opaque(100, 128, 200);
        let surface = Surface::from_pixels(1, 1, vec![pixel]).unwrap();
        let warm = apply_effect(
            &surface,
            &EffectSpec::TemperatureTint {
                temperature: 1.0,
                tint: 0.0,
            },
        );
        assert_eq!(
            warm.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(130, 128, 140)
        );
        let cool = apply_effect(
            &surface,
            &EffectSpec::TemperatureTint {
                temperature: -1.0,
                tint: 0.0,
            },
        );
        // b = 200 * 1.3 = 260 clamps to 255.
        assert_eq!(
            cool.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(70, 128, 255)
        );
        let green = apply_effect(
            &surface,
            &EffectSpec::TemperatureTint {
                temperature: 0.0,
                tint: 1.0,
            },
        );
        assert_eq!(
            green.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(100, 166, 200)
        );
        let combined = apply_effect(
            &surface,
            &EffectSpec::TemperatureTint {
                temperature: 1.0,
                tint: 1.0,
            },
        );
        assert_eq!(
            combined.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(130, 166, 140)
        );

        // Identity and clamping.
        let pattern = oil_surface(5, 4, 9);
        assert_eq!(
            apply_effect(
                &pattern,
                &EffectSpec::TemperatureTint {
                    temperature: 0.0,
                    tint: 0.0
                }
            ),
            pattern
        );
        assert_eq!(
            temperature_tint(&surface, 100.0, -100.0),
            temperature_tint(&surface, 1.0, -1.0)
        );
        // Alpha preserved.
        let alpha_pattern = oil_surface(6, 3, 13);
        let out = apply_effect(
            &alpha_pattern,
            &EffectSpec::TemperatureTint {
                temperature: 0.5,
                tint: -0.25,
            },
        );
        for (src, dst) in alpha_pattern.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
    }

    #[test]
    fn desaturate_blends_towards_rec601_luma() {
        let pixel = Rgba8::opaque(200, 100, 50);
        let surface = Surface::from_pixels(1, 1, vec![pixel]).unwrap();
        // Rec.601 luma = 124.2 -> 124 for full desaturation.
        let grey = apply_effect(&surface, &EffectSpec::Desaturate { amount: 1.0 });
        assert_eq!(
            grey.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(124, 124, 124)
        );
        let half = apply_effect(&surface, &EffectSpec::Desaturate { amount: 0.5 });
        let half = half.get(Point::new(0, 0)).unwrap();
        assert!((161..=163).contains(&half.r), "{half:?}");
        assert!((111..=113).contains(&half.g), "{half:?}");
        assert!((86..=88).contains(&half.b), "{half:?}");
        // amount 0 is byte-exact identity.
        let pattern = oil_surface(5, 4, 17);
        assert_eq!(
            apply_effect(&pattern, &EffectSpec::Desaturate { amount: 0.0 }),
            pattern
        );
        // Clamping and NaN.
        assert_eq!(desaturate(&surface, 5.0), desaturate(&surface, 1.0));
        assert_eq!(
            apply_effect(&surface, &EffectSpec::Desaturate { amount: f32::NAN }),
            surface
        );
        // Greyscale input stays greyscale; alpha preserved.
        let mut mixed = oil_surface(5, 3, 23);
        for y in 0..3 {
            for x in 0..5 {
                mixed.set(
                    Point::new(x, y),
                    Rgba8::new(90, 90, 90, (x * 40 + y * 10) as u8),
                );
            }
        }
        let out = apply_effect(&mixed, &EffectSpec::Desaturate { amount: 1.0 });
        for (src, dst) in mixed.pixels().iter().zip(out.pixels()) {
            assert_eq!((dst.r, dst.g, dst.b), (90, 90, 90));
            assert_eq!(src.a, dst.a);
        }
    }

    #[test]
    fn invert_alpha_swaps_transparency_and_keeps_rgb() {
        let surface = Surface::from_pixels(
            4,
            1,
            vec![
                Rgba8::new(10, 20, 30, 0),
                Rgba8::new(40, 50, 60, 128),
                Rgba8::new(70, 80, 90, 255),
                Rgba8::new(200, 100, 50, 1),
            ],
        )
        .unwrap();
        let out = apply_effect(&surface, &EffectSpec::InvertAlpha);
        for (src, dst) in surface.pixels().iter().zip(out.pixels()) {
            assert_eq!(
                (dst.r, dst.g, dst.b),
                (src.r, src.g, src.b),
                "RGB unchanged"
            );
            assert_eq!(dst.a, 255 - src.a, "alpha inverted");
        }
        assert_eq!(out.get(Point::new(0, 0)).unwrap().a, 255);
        assert_eq!(out.get(Point::new(1, 0)).unwrap().a, 127);
        assert_eq!(out.get(Point::new(2, 0)).unwrap().a, 0);
        assert_eq!(out.get(Point::new(3, 0)).unwrap().a, 254);
        // Involution and never-identity.
        assert_eq!(invert_alpha(&out), surface);
        assert!(!EffectSpec::InvertAlpha.is_identity());
        assert_eq!(
            apply_effect(&surface, &EffectSpec::InvertAlpha),
            invert_alpha(&surface)
        );
        // Non-pointwise helper keeps RGB for the alpha-only effect.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &EffectSpec::InvertAlpha),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn color_pack_handles_empty_surfaces() {
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            for spec in [
                EffectSpec::Exposure { amount: 1.0 },
                EffectSpec::TemperatureTint {
                    temperature: 1.0,
                    tint: 1.0,
                },
                EffectSpec::Desaturate { amount: 1.0 },
                EffectSpec::InvertAlpha,
            ] {
                let out = apply_effect(&empty, &spec);
                assert_eq!(out.size(), empty.size(), "{spec:?}");
                assert!(out.pixels().is_empty(), "{spec:?}");
            }
        }
        // 1x1 sanity for all four helpers.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(exposure(&single, 0.0), single);
        assert_eq!(temperature_tint(&single, 0.0, 0.0), single);
        assert_eq!(desaturate(&single, 0.0), single);
        assert_eq!(invert_alpha(&single).get(Point::new(0, 0)).unwrap().a, 178);
        assert_eq!(color_spec_alpha_at(&single, 0, 0), 77);
    }
    // -----------------------------------------------------------------------
    // Auto Level
    // -----------------------------------------------------------------------

    #[test]
    fn auto_level_metadata_mode_and_serde() {
        assert_eq!(EffectSpec::AutoLevel.label(), "Auto Level");
        assert_eq!(
            EffectSpec::Vignette {
                amount: 0.5,
                radius: 0.5
            }
            .label(),
            "Vignette"
        );
        assert_eq!(
            EffectSpec::InkSketch { strength: 1.0 }.label(),
            "Ink Sketch"
        );
        assert_eq!(
            EffectSpec::Clouds {
                scale: 64.0,
                seed: 1
            }
            .label(),
            "Clouds"
        );
        assert_eq!(
            EffectSpec::DropShadow {
                offset_x: 4,
                offset_y: 4,
                radius: 6.0,
                opacity: 0.5,
                color: Rgba8::BLACK
            }
            .label(),
            "Drop Shadow"
        );
        assert_eq!(
            EffectSpec::Outline {
                width: 3,
                color: Rgba8::BLACK
            }
            .label(),
            "Outline"
        );
        assert_eq!(
            EffectSpec::SharpenLaplacian { amount: 1.0 }.label(),
            "Sharpen (Laplacian)"
        );
        assert_eq!(
            EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength: 1.0
            }
            .label(),
            "Emboss (Directional)"
        );
        assert_eq!(
            EffectSpec::RadialBlur {
                angle_degrees: 15.0
            }
            .label(),
            "Radial Blur"
        );
        assert_eq!(EffectSpec::ZoomBlur { amount: 0.1 }.label(), "Zoom Blur");
        assert_eq!(EffectSpec::AutoLevel.mode_id(), 23);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(EffectSpec::from_mode_id(23), Some(EffectSpec::AutoLevel));
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert!(!EffectSpec::AutoLevel.is_identity());
        assert_eq!(EffectSpec::AutoLevel.sanitized(), EffectSpec::AutoLevel);
        assert_eq!(AUTO_LEVEL_MIN_SPAN, 1.0 / 255.0);
        assert_eq!(
            serde_json::to_string(&EffectSpec::AutoLevel).unwrap(),
            "\"auto_level\""
        );
        // Not pointwise: the single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &EffectSpec::AutoLevel),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn auto_level_channel_stats_report_normalized_min_max() {
        let surface = Surface::from_pixels(
            3,
            1,
            vec![
                Rgba8::new(10, 0, 50, 0),
                Rgba8::new(100, 128, 50, 128),
                Rgba8::new(200, 255, 50, 255),
            ],
        )
        .unwrap();
        let stats = auto_level_channel_stats(&surface);
        assert_eq!(
            stats,
            [
                (10.0 / 255.0, 200.0 / 255.0),
                (0.0, 1.0),
                (50.0 / 255.0, 50.0 / 255.0)
            ]
        );
        // Empty surfaces report the neutral full range.
        assert_eq!(
            auto_level_channel_stats(&Surface::transparent(0, 0)),
            [(0.0, 1.0); 3]
        );
        // Single pixel: min == max for every channel.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(7, 9, 11, 200)]).unwrap();
        assert_eq!(
            auto_level_channel_stats(&single),
            [
                (7.0 / 255.0, 7.0 / 255.0),
                (9.0 / 255.0, 9.0 / 255.0),
                (11.0 / 255.0, 11.0 / 255.0)
            ]
        );
    }

    #[test]
    fn auto_level_stretches_each_channel_to_the_full_range() {
        let surface = Surface::from_pixels(
            3,
            1,
            vec![
                Rgba8::new(10, 0, 50, 10),
                Rgba8::new(100, 128, 50, 128),
                Rgba8::new(200, 255, 50, 255),
            ],
        )
        .unwrap();
        let out = apply_effect(&surface, &EffectSpec::AutoLevel);
        assert_eq!(out, auto_level(&surface));
        assert_eq!(out.get(Point::new(0, 0)).unwrap(), Rgba8::new(0, 0, 50, 10));
        // R: (100 - 10) / (200 - 10) = 90/190 -> 121; G unchanged (full range).
        let middle = out.get(Point::new(1, 0)).unwrap();
        assert_eq!((middle.r, middle.g, middle.b), (121, 128, 50));
        assert_eq!(
            out.get(Point::new(2, 0)).unwrap(),
            Rgba8::new(255, 255, 50, 255)
        );
        // Alpha stays byte-identical.
        for (src, dst) in surface.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
    }

    #[test]
    fn auto_level_leaves_flat_and_single_span_channels_unchanged() {
        // Completely flat image: every channel has max-min == 0.
        for color in [
            Rgba8::new(0, 0, 0, 0),
            Rgba8::opaque(128, 128, 128),
            Rgba8::new(10, 200, 50, 77),
        ] {
            let flat = Surface::new(6, 4, color);
            assert_eq!(auto_level(&flat), flat, "flat {color:?}");
            assert_eq!(apply_effect(&flat, &EffectSpec::AutoLevel), flat);
        }

        // A span of exactly 1/255 is still stretched (threshold is strict `<`).
        let span = Surface::from_pixels(
            2,
            1,
            vec![Rgba8::opaque(100, 100, 100), Rgba8::opaque(101, 101, 101)],
        )
        .unwrap();
        let out = auto_level(&span);
        assert_eq!(
            out.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(0, 0, 0),
            "minimum maps to black"
        );
        assert_eq!(
            out.get(Point::new(1, 0)).unwrap(),
            Rgba8::opaque(255, 255, 255),
            "maximum maps to white"
        );
        // One channel flat, another with a span: only the span channel changes.
        let mixed = Surface::from_pixels(
            2,
            1,
            vec![Rgba8::opaque(100, 50, 7), Rgba8::opaque(200, 50, 9)],
        )
        .unwrap();
        let out = apply_effect(&mixed, &EffectSpec::AutoLevel);
        for (index, (src, dst)) in mixed.pixels().iter().zip(out.pixels()).enumerate() {
            assert_eq!(dst.g, 50, "flat green channel untouched");
            assert_eq!(dst.a, src.a);
            assert!(matches!(index, 0 | 1));
        }
        // R spans 100..200, B spans 7..9.
        assert_eq!(out.get(Point::new(0, 0)).unwrap(), Rgba8::opaque(0, 50, 0));
        assert_eq!(
            out.get(Point::new(1, 0)).unwrap(),
            Rgba8::opaque(255, 50, 255)
        );
    }

    #[test]
    fn auto_level_greyscale_and_empty_surfaces() {
        // Greyscale gradient: all three channels share min/max and stay grey.
        let gradient = Surface::from_pixels(
            3,
            1,
            vec![
                Rgba8::opaque(100, 100, 100),
                Rgba8::opaque(150, 150, 150),
                Rgba8::opaque(200, 200, 200),
            ],
        )
        .unwrap();
        let out = auto_level(&gradient);
        for (index, dst) in out.pixels().iter().enumerate() {
            assert_eq!((dst.r, dst.g, dst.b).0, (dst.r, dst.g, dst.b).1);
            assert_eq!(dst.g, dst.b);
            let expected = match index {
                0 => 0,
                1 => 128, // 0.5 * 255 = 127.5 rounds half away to 128
                _ => 255,
            };
            assert_eq!(dst.r, expected, "grey pixel {index}");
        }
        for (w, h) in [(0, 0), (0, 4), (4, 0)] {
            let empty = Surface::transparent(w, h);
            let out = auto_level(&empty);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
            let out = apply_effect(&empty, &EffectSpec::AutoLevel);
            assert_eq!(out.size(), empty.size());
        }
    }
    // -----------------------------------------------------------------------
    // Vignette
    // -----------------------------------------------------------------------

    fn vignette_spec(amount: f32, radius: f32) -> EffectSpec {
        EffectSpec::Vignette { amount, radius }
    }

    fn channel_near(actual: u8, expected: i32, tolerance: i32) -> bool {
        (i32::from(actual) - expected).abs() <= tolerance
    }

    #[test]
    fn vignette_metadata_mode_and_serde() {
        assert_eq!(vignette_spec(0.5, 0.5).label(), "Vignette");
        assert_eq!(vignette_spec(0.5, 0.5).mode_id(), 24);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(24),
            Some(vignette_spec(
                VIGNETTE_DEFAULT_AMOUNT,
                VIGNETTE_DEFAULT_RADIUS
            ))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(VIGNETTE_DEFAULT_AMOUNT, 0.5);
        assert_eq!(VIGNETTE_DEFAULT_RADIUS, 0.5);

        // Sanitizing: amount [0,1] NaN->0; radius [0,1] NaN->0.5.
        assert_eq!(sanitize_vignette_amount(f32::NAN), 0.0);
        assert_eq!(sanitize_vignette_amount(-1.0), 0.0);
        assert_eq!(sanitize_vignette_amount(2.0), 1.0);
        assert_eq!(sanitize_vignette_radius(f32::NAN), 0.5);
        assert_eq!(sanitize_vignette_radius(-1.0), 0.0);
        assert_eq!(sanitize_vignette_radius(2.0), 1.0);
        assert_eq!(
            vignette_spec(f32::NAN, f32::NAN).sanitized(),
            vignette_spec(0.0, 0.5)
        );
        assert_eq!(
            vignette_spec(7.0, -7.0).sanitized(),
            vignette_spec(1.0, 0.0)
        );

        // Identity is exactly amount 0 (radius is irrelevant then).
        assert!(vignette_spec(0.0, 0.0).is_identity());
        assert!(vignette_spec(0.0, 1.0).is_identity());
        assert!(vignette_spec(f32::NAN, 0.5).is_identity());
        assert!(!vignette_spec(0.01, 0.5).is_identity());

        // Vignette factor: 1 in the centre, smoothly lower towards the corners.
        assert_eq!(vignette_factor(0, 0, 1, 1, 1.0, 0.0), 1.0);
        assert!((vignette_factor(4, 4, 9, 9, 0.0, 0.0) - 1.0).abs() <= 1e-6);

        let spec = vignette_spec(0.3, 0.7);
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(json, "{\"vignette\":{\"amount\":0.3,\"radius\":0.7}}");
        assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), spec);
    }

    #[test]
    fn vignette_darkens_corners_and_keeps_the_centre() {
        let surface = Surface::new(9, 9, Rgba8::WHITE);
        let out = apply_effect(&surface, &vignette_spec(1.0, 0.0));
        assert_eq!(out, vignette(&surface, 1.0, 0.0));
        // Centre pixel is untouched.
        assert_eq!(out.get(Point::new(4, 4)).unwrap().r, 255);
        // Corners: d = sqrt(2)*(4.5/9)/0.7071 = 0.8889 -> factor 0.0343 -> ~9.
        for (x, y) in [(0, 0), (8, 0), (0, 8), (8, 8)] {
            let value = out.get(Point::new(x, y)).unwrap().r;
            assert!(channel_near(value, 9, 1), "corner ({x},{y}) = {value}");
        }
        // Mid edge: d = 0.6285 -> factor 0.3114 -> ~79.
        let edge = out.get(Point::new(4, 0)).unwrap().r;
        assert!(channel_near(edge, 79, 1), "mid edge = {edge}");
        // Symmetry across both axes.
        for y in 0..9 {
            for x in 0..9 {
                assert_eq!(
                    out.get(Point::new(x, y)),
                    out.get(Point::new(8 - x, y)),
                    "horizontal symmetry at ({x},{y})"
                );
                assert_eq!(
                    out.get(Point::new(x, y)),
                    out.get(Point::new(x, 8 - y)),
                    "vertical symmetry at ({x},{y})"
                );
            }
        }
    }

    #[test]
    fn vignette_radius_and_amount_scale_the_falloff() {
        let surface = Surface::new(9, 9, Rgba8::WHITE);
        let tight = apply_effect(&surface, &vignette_spec(1.0, 0.0));
        let wide = apply_effect(&surface, &vignette_spec(1.0, 0.5));
        // A larger radius moves the darkening further out, so the corner brightens.
        assert!(wide.get(Point::new(0, 0)).unwrap().r > tight.get(Point::new(0, 0)).unwrap().r);
        // radius 0.5, amount 1: corner ~32, mid edge ~213, centre 255.
        assert!(channel_near(wide.get(Point::new(0, 0)).unwrap().r, 32, 1));
        assert!(channel_near(wide.get(Point::new(4, 0)).unwrap().r, 213, 1));
        assert_eq!(wide.get(Point::new(4, 4)).unwrap().r, 255);
        // radius 1 only affects the ideal corners (never reached by pixel centres):
        // the whole image stays unchanged.
        let corner_only = apply_effect(&surface, &vignette_spec(1.0, 1.0));
        assert_eq!(corner_only, surface);
        // Half amount: corner ~132 (half the falloff).
        let half = apply_effect(&surface, &vignette_spec(0.5, 0.0));
        assert!(channel_near(half.get(Point::new(0, 0)).unwrap().r, 132, 1));
        // amount 0 is byte-exact identity for any radius.
        let pattern = oil_surface(7, 5, 31);
        assert_eq!(apply_effect(&pattern, &vignette_spec(0.0, 0.0)), pattern);
        assert_eq!(apply_effect(&pattern, &vignette_spec(0.0, 0.75)), pattern);
    }

    #[test]
    fn vignette_clamps_parameters_and_preserves_alpha() {
        let surface = Surface::new(9, 9, Rgba8::WHITE);
        assert_eq!(vignette(&surface, 5.0, 0.0), vignette(&surface, 1.0, 0.0));
        assert_eq!(vignette(&surface, 1.0, -5.0), vignette(&surface, 1.0, 0.0));
        assert_eq!(vignette(&surface, 1.0, 5.0), vignette(&surface, 1.0, 1.0));
        assert_eq!(
            vignette(&surface, 1.0, f32::NAN),
            vignette(&surface, 1.0, 0.5)
        );
        let negative = apply_effect(&surface, &vignette_spec(-3.0, 0.5));
        assert_eq!(negative, surface, "clamped amount 0 is the identity");
        // NaN amount -> 0 -> identity.
        assert_eq!(
            apply_effect(&surface, &vignette_spec(f32::NAN, 0.3)),
            surface
        );

        // Alpha is copied byte-identically; RGB scaling keeps the hue ratio.
        let mut pattern = Surface::transparent(7, 5);
        for y in 0..5 {
            for x in 0..7 {
                pattern.set(
                    Point::new(x, y),
                    Rgba8::new(200, 100, 50, (x * 20 + y * 10) as u8),
                );
            }
        }
        let out = apply_effect(&pattern, &vignette_spec(1.0, 0.2));
        for (y, src_row) in pattern.pixels().chunks(7).enumerate() {
            for (x, src) in src_row.iter().enumerate() {
                let dst = out.get(Point::new(x as i32, y as i32)).unwrap();
                assert_eq!(src.a, dst.a, "alpha must be byte-identical");
                let factor = f64::from(vignette_factor(x as u32, y as u32, 7, 5, 1.0, 0.2));
                let expected_r = (f64::from(src.r) * factor).round();
                let expected_g = (f64::from(src.g) * factor).round();
                let expected_b = (f64::from(src.b) * factor).round();
                assert!(
                    channel_near(dst.r, expected_r as i32, 1),
                    "({x},{y}) r {dst:?}"
                );
                assert!(
                    channel_near(dst.g, expected_g as i32, 1),
                    "({x},{y}) g {dst:?}"
                );
                assert!(
                    channel_near(dst.b, expected_b as i32, 1),
                    "({x},{y}) b {dst:?}"
                );
            }
        }
    }

    #[test]
    fn vignette_handles_small_and_empty_surfaces() {
        // 1x1: centre pixel has d = 0 -> factor 1 -> unchanged.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(apply_effect(&single, &vignette_spec(1.0, 0.0)), single);
        // 2x2: all four pixels are corners, so all are darkened symmetrically.
        let tiny = Surface::new(2, 2, Rgba8::WHITE);
        let out = apply_effect(&tiny, &vignette_spec(1.0, 0.0));
        let values: Vec<u8> = out.pixels().iter().map(|p| p.r).collect();
        assert!(
            values.iter().all(|v| *v == values[0]),
            "symmetric 2x2: {values:?}"
        );
        assert!(values[0] < 255);
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = vignette(&empty, 1.0, 0.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        // Not pointwise: the single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &vignette_spec(1.0, 0.0)),
            pixel(1, 2, 3, 4)
        );
    }
    // -----------------------------------------------------------------------
    // Ink Sketch and Clouds
    // -----------------------------------------------------------------------

    fn ink_sketch_spec(strength: f32) -> EffectSpec {
        EffectSpec::InkSketch { strength }
    }

    fn clouds_spec(scale: f32, seed: u32) -> EffectSpec {
        EffectSpec::Clouds { scale, seed }
    }

    #[test]
    fn ink_sketch_metadata_mode_and_serde() {
        assert_eq!(ink_sketch_spec(1.0).label(), "Ink Sketch");
        assert_eq!(ink_sketch_spec(1.0).mode_id(), 25);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(25),
            Some(ink_sketch_spec(INK_SKETCH_DEFAULT_STRENGTH))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(INK_SKETCH_DEFAULT_STRENGTH, 1.0);
        // Sanitizing: [0,4], NaN -> 1.
        assert_eq!(sanitize_ink_sketch_strength(f32::NAN), 1.0);
        assert_eq!(sanitize_ink_sketch_strength(-3.0), 0.0);
        assert_eq!(sanitize_ink_sketch_strength(9.0), 4.0);
        assert_eq!(sanitize_ink_sketch_strength(2.5), 2.5);
        // Identity only for strength <= 0.
        assert!(ink_sketch_spec(0.0).is_identity());
        assert!(ink_sketch_spec(-1.0).is_identity());
        assert!(!ink_sketch_spec(0.01).is_identity());
        assert!(!ink_sketch_spec(f32::NAN).is_identity());
        let json = serde_json::to_string(&ink_sketch_spec(1.5)).unwrap();
        assert_eq!(json, "{\"ink_sketch\":{\"strength\":1.5}}");
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            ink_sketch_spec(1.5)
        );
        // Not pointwise: the single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &ink_sketch_spec(2.0)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn ink_sketch_flat_and_edge_behaviour() {
        // Flat images have no gradient -> byte-exact identity, unlike PencilSketch.
        for color in [Rgba8::BLACK, Rgba8::opaque(200, 100, 50), Rgba8::WHITE] {
            let flat = Surface::new(5, 4, color);
            for strength in [0.5f32, 1.0, 4.0] {
                assert_eq!(
                    ink_sketch(&flat, strength),
                    flat,
                    "flat {color:?} strength {strength}"
                );
            }
        }

        // 4x2: columns 0-1 red, columns 2-3 white. The edge darkens to black,
        // the flat sides keep their colour.
        let mut surface = Surface::new(4, 2, Rgba8::opaque(255, 0, 0));
        for y in 0..2 {
            surface.set(Point::new(2, y), Rgba8::WHITE);
            surface.set(Point::new(3, y), Rgba8::WHITE);
        }
        let out = apply_effect(&surface, &ink_sketch_spec(1.0));
        assert_eq!(out, ink_sketch(&surface, 1.0));
        assert_eq!(out.get(Point::new(0, 1)).unwrap(), Rgba8::opaque(255, 0, 0));
        assert_eq!(out.get(Point::new(3, 1)).unwrap(), Rgba8::WHITE);
        // The red/white step has luma 0.299 -> 1.0, so the Sobel magnitude is
        // 2.804/4 = 0.701 and both edge pixels become `c * (1 - 0.701)`.
        let left_edge = out.get(Point::new(1, 1)).unwrap();
        let right_edge = out.get(Point::new(2, 1)).unwrap();
        assert_eq!(left_edge.a, 255);
        assert!(
            (75..=77).contains(&left_edge.r),
            "edge column 1: {left_edge:?}"
        );
        assert!(
            (75..=77).contains(&right_edge.r),
            "edge column 2: {right_edge:?}"
        );
        assert_eq!(left_edge.g, 0);
        assert_eq!(right_edge.g, right_edge.r);
        // Half strength: edge 0.3505 -> factor 0.6495.
        let half = ink_sketch(&surface, 0.5);
        let left_half = half.get(Point::new(1, 1)).unwrap().r;
        let right_half = half.get(Point::new(2, 1)).unwrap().r;
        assert!((164..=168).contains(&left_half), "half edge {left_half}");
        assert!((164..=168).contains(&right_half), "half edge {right_half}");
        // strength 0 is byte-exact identity; NaN -> 1; clamps saturate.
        let pattern = oil_surface(6, 5, 41);
        assert_eq!(ink_sketch(&pattern, 0.0), pattern);
        assert_eq!(
            apply_effect(&pattern, &ink_sketch_spec(f32::NAN)),
            apply_effect(&pattern, &ink_sketch_spec(1.0))
        );
        assert_eq!(ink_sketch(&pattern, 100.0), ink_sketch(&pattern, 4.0));
        assert_eq!(ink_sketch(&pattern, -100.0), pattern);
        // Alpha byte-identical on a mixed-alpha surface.
        let mixed = oil_surface(6, 4, 17);
        let out = apply_effect(&mixed, &ink_sketch_spec(2.0));
        for (src, dst) in mixed.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
    }

    #[test]
    fn clouds_metadata_scale_clamping_and_serde() {
        assert_eq!(clouds_spec(64.0, 0).label(), "Clouds");
        assert_eq!(clouds_spec(64.0, 0).mode_id(), 26);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(26),
            Some(clouds_spec(CLOUDS_DEFAULT_SCALE, 0))
        );
        assert_eq!(CLOUDS_DEFAULT_SCALE, 64.0);
        assert_eq!(CLOUDS_MIN_SCALE, 4.0);
        assert_eq!(CLOUDS_MAX_SCALE, 256.0);
        assert_eq!(CLOUDS_OCTAVES, 4);
        // Sanitizing: [4,256], NaN -> 64.
        assert_eq!(sanitize_clouds_scale(f32::NAN), 64.0);
        assert_eq!(sanitize_clouds_scale(0.0), 4.0);
        assert_eq!(sanitize_clouds_scale(3.9), 4.0);
        assert_eq!(sanitize_clouds_scale(1000.0), 256.0);
        assert_eq!(sanitize_clouds_scale(32.0), 32.0);
        assert_eq!(clouds_spec(f32::NAN, 9).sanitized(), clouds_spec(64.0, 9));
        assert!(!clouds_spec(64.0, 0).is_identity());
        let json = serde_json::to_string(&clouds_spec(32.0, 7)).unwrap();
        assert_eq!(json, "{\"clouds\":{\"scale\":32.0,\"seed\":7}}");
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            clouds_spec(32.0, 7)
        );
        // Not pointwise: the single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &clouds_spec(64.0, 0)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn clouds_hash_matches_the_documented_reference_values() {
        // Fixed reference values for the documented wrapping hash; a change here
        // breaks every saved/reproducible clouds rendering.
        assert_eq!(clouds_hash(0, 0, 0), 2_746_606_380);
        assert_eq!(clouds_hash(1, 0, 0), 2_210_810_838);
        assert_eq!(clouds_hash(0, 1, 0), 2_331_552_950);
        assert_eq!(clouds_hash(1, 1, 0), 729_280_060);
        assert_eq!(clouds_hash(0, 0, 7), 50_413_781);
        // Negative lattice coordinates go through the documented `as u32` cast.
        assert_eq!(clouds_hash(-1, 0, 0), 1_758_743_162);
        // Determinism and range of the fBm value and the scale sanitizer.
        for (x, y) in [(0u32, 0u32), (1, 0), (0, 1), (1, 1), (37, 91), (256, 128)] {
            let first = clouds_value(x, y, 64.0, 0);
            assert_eq!(first, clouds_value(x, y, 64.0, 0));
            assert!((0.0..=1.0).contains(&first), "value {first}");
            assert_eq!(clouds_value(x, y, f32::NAN, 0), clouds_value(x, y, 64.0, 0));
            assert_eq!(clouds_value(x, y, 0.0, 0), clouds_value(x, y, 4.0, 0));
        }
    }

    #[test]
    fn clouds_are_deterministic_grayscale_and_alpha_preserving() {
        let input = oil_surface(9, 7, 5);
        let a = apply_effect(&input, &clouds_spec(64.0, 42));
        assert_eq!(a, clouds(&input, 64.0, 42));
        // Deterministic per seed/scale, different keys give different images.
        assert_eq!(a, apply_effect(&input, &clouds_spec(64.0, 42)));
        assert_ne!(a, apply_effect(&input, &clouds_spec(64.0, 43)));
        assert_ne!(a, apply_effect(&input, &clouds_spec(32.0, 42)));
        // Greyscale output, alpha byte-identical to the input.
        for (src, dst) in input.pixels().iter().zip(a.pixels()) {
            assert_eq!((dst.r, dst.g, dst.b).0, (dst.r, dst.g, dst.b).1);
            assert_eq!(dst.g, dst.b);
            assert_eq!(src.a, dst.a, "alpha must be byte-identical");
        }
        // Output RGB does not depend on the input RGB (only the alpha survives).
        let mut other = Surface::new(9, 7, Rgba8::BLACK);
        for y in 0..7 {
            for x in 0..9 {
                let alpha = input.get(Point::new(x, y)).unwrap().a;
                other.set(Point::new(x, y), Rgba8::new(0, 0, 0, alpha));
            }
        }
        let b = clouds(&other, 64.0, 42);
        for (left, right) in a.pixels().iter().zip(b.pixels()) {
            assert_eq!((left.r, left.g, left.b), (right.r, right.g, right.b));
            assert_eq!(left.a, right.a);
        }
        // Clamps: 1000 behaves like 256, 0 like 4.
        assert_eq!(clouds(&input, 1000.0, 3), clouds(&input, 256.0, 3));
        assert_eq!(clouds(&input, 0.0, 3), clouds(&input, 4.0, 3));
        // 1x1 and empty surfaces are safe.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(1, 2, 3, 77)]).unwrap();
        let out = clouds(&single, 64.0, 1);
        assert_eq!(out.get(Point::new(0, 0)).unwrap().a, 77);
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = clouds(&empty, 64.0, 0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }
    // -----------------------------------------------------------------------
    // Drop Shadow
    // -----------------------------------------------------------------------

    fn drop_shadow_spec(
        offset_x: i32,
        offset_y: i32,
        radius: f32,
        opacity: f32,
        color: Rgba8,
    ) -> EffectSpec {
        EffectSpec::DropShadow {
            offset_x,
            offset_y,
            radius,
            opacity,
            color,
        }
    }

    #[test]
    fn drop_shadow_metadata_mode_and_serde() {
        assert_eq!(
            drop_shadow_spec(4, 4, 6.0, 0.5, Rgba8::BLACK).label(),
            "Drop Shadow"
        );
        assert_eq!(drop_shadow_spec(0, 0, 0.0, 0.0, Rgba8::BLACK).mode_id(), 27);
        assert_eq!(EffectSpec::COUNT, 99);
        let defaults = EffectSpec::DropShadow {
            offset_x: DROP_SHADOW_DEFAULT_OFFSET,
            offset_y: DROP_SHADOW_DEFAULT_OFFSET,
            radius: DROP_SHADOW_DEFAULT_RADIUS,
            opacity: DROP_SHADOW_DEFAULT_OPACITY,
            color: Rgba8::BLACK,
        };
        assert_eq!(EffectSpec::from_mode_id(27), Some(defaults));
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(DROP_SHADOW_MAX_OFFSET, 4096);

        // Sanitizing: offsets [-4096,4096]; radius [0,64] NaN->0;
        // opacity [0,1] NaN->1.
        assert_eq!(sanitize_drop_shadow_offset(100_000), 4096);
        assert_eq!(sanitize_drop_shadow_offset(-100_000), -4096);
        assert_eq!(sanitize_drop_shadow_offset(-7), -7);
        assert_eq!(sanitize_drop_shadow_opacity(f32::NAN), 1.0);
        assert_eq!(sanitize_drop_shadow_opacity(-3.0), 0.0);
        assert_eq!(sanitize_drop_shadow_opacity(9.0), 1.0);
        assert_eq!(
            drop_shadow_spec(99_999, -99_999, 1000.0, 5.0, Rgba8::RED).sanitized(),
            drop_shadow_spec(4096, -4096, 64.0, 1.0, Rgba8::RED)
        );
        let nan = drop_shadow_spec(0, 0, f32::NAN, f32::NAN, Rgba8::BLACK);
        let sanitized = nan.sanitized();
        assert_eq!(sanitized, drop_shadow_spec(0, 0, 0.0, 1.0, Rgba8::BLACK));

        // Identity: radius < 0.5 && opacity <= 0.
        assert!(drop_shadow_spec(0, 0, 0.4, 0.0, Rgba8::BLACK).is_identity());
        assert!(drop_shadow_spec(5, -5, 0.0, -1.0, Rgba8::RED).is_identity());
        assert!(!drop_shadow_spec(0, 0, 0.4, 0.1, Rgba8::BLACK).is_identity());
        assert!(!drop_shadow_spec(0, 0, 2.0, 0.0, Rgba8::BLACK).is_identity());

        let spec = drop_shadow_spec(3, -2, 5.0, 0.75, Rgba8::new(10, 20, 30, 200));
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(
            json,
            "{\"drop_shadow\":{\"offset_x\":3,\"offset_y\":-2,\"radius\":5.0,\"opacity\":0.75,\
             \"color\":{\"r\":10,\"g\":20,\"b\":30,\"a\":200}}}"
        );
        assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), spec);
        // Not pointwise: the single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &spec),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn drop_shadow_identity_is_byte_exact() {
        let pattern = oil_surface(7, 5, 61);
        for spec in [
            drop_shadow_spec(0, 0, 0.0, 0.0, Rgba8::BLACK),
            drop_shadow_spec(5, -3, 0.4, 0.0, Rgba8::RED),
            drop_shadow_spec(-4, 2, 0.0, -2.0, Rgba8::new(1, 2, 3, 4)),
        ] {
            assert!(spec.is_identity());
            assert_eq!(apply_effect(&pattern, &spec), pattern, "{spec:?}");
        }
        // Opacity 0 with a blur radius still yields the plain source (all shadow
        // contributions are zero, so the source is copied byte-exactly).
        let no_shadow = apply_effect(&pattern, &drop_shadow_spec(3, 2, 4.0, 0.0, Rgba8::BLACK));
        assert_eq!(no_shadow, pattern);
    }

    #[test]
    fn drop_shadow_shifts_the_alpha_mask_by_the_offset() {
        // 7x7 transparent with a single opaque white pixel at (2,2).
        let mut surface = Surface::transparent(7, 7);
        surface
            .set(Point::new(2, 2), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let out = apply_effect(&surface, &drop_shadow_spec(2, 1, 0.0, 1.0, Rgba8::BLACK));
        assert_eq!(out, drop_shadow(&surface, 2, 1, 0.0, 1.0, Rgba8::BLACK));
        // Source pixel untouched (source is opaque and painted over the shadow).
        assert_eq!(out.get(Point::new(2, 2)).unwrap(), Rgba8::WHITE);
        // Sharp shadow at (2+2, 2+1).
        let shadow = out.get(Point::new(4, 3)).unwrap();
        assert_eq!(shadow, Rgba8::new(0, 0, 0, 255), "sharp shadow at offset");
        // Nothing else changed.
        for y in 0..7 {
            for x in 0..7 {
                if (x, y) != (2, 2) && (x, y) != (4, 3) {
                    assert_eq!(
                        out.get(Point::new(x, y)).unwrap().a,
                        0,
                        "unexpected alpha at ({x},{y})"
                    );
                }
            }
        }
    }

    #[test]
    fn drop_shadow_radius_blurs_the_shadow() {
        let mut surface = Surface::transparent(9, 9);
        surface
            .set(Point::new(4, 4), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let sharp = apply_effect(&surface, &drop_shadow_spec(0, 0, 0.0, 1.0, Rgba8::BLACK));
        let blurred = apply_effect(&surface, &drop_shadow_spec(0, 0, 2.0, 1.0, Rgba8::BLACK));
        assert_eq!(
            blurred.get(Point::new(4, 4)).unwrap().a,
            sharp.get(Point::new(4, 4)).unwrap().a
        );
        // The blurred shadow covers multiple pixels around the centre.
        let sharp_count = sharp.pixels().iter().filter(|p| p.a > 0).count();
        let blurred_count = blurred.pixels().iter().filter(|p| p.a > 0).count();
        assert!(
            blurred_count > sharp_count,
            "{blurred_count} > {sharp_count}"
        );
        assert_eq!(
            blurred.get(Point::new(5, 4)).unwrap().a,
            sharp
                .get(Point::new(5, 4))
                .unwrap()
                .a
                .max(blurred.get(Point::new(5, 4)).unwrap().a)
        );
        assert!(blurred.get(Point::new(5, 4)).unwrap().a > 0);
        assert!(blurred.get(Point::new(6, 4)).unwrap().a > 0);
        // The source pixel stays white.
        assert_eq!(blurred.get(Point::new(4, 4)).unwrap(), Rgba8::WHITE);
    }

    #[test]
    fn drop_shadow_scales_with_opacity_and_colour_alpha() {
        let mut surface = Surface::transparent(9, 9);
        surface
            .set(Point::new(4, 4), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        // Sharp shadow at (5,5): opacity 0.5 -> alpha 128.
        let half = apply_effect(&surface, &drop_shadow_spec(1, 1, 0.0, 0.5, Rgba8::BLACK));
        let shadow = half.get(Point::new(5, 5)).unwrap();
        assert!((127..=128).contains(&shadow.a), "half shadow {shadow:?}");
        // Colour alpha also scales the shadow (0.5 * 128/255).
        let coloured = apply_effect(
            &surface,
            &drop_shadow_spec(1, 1, 0.0, 0.5, Rgba8::new(255, 0, 0, 128)),
        );
        let shadow = coloured.get(Point::new(5, 5)).unwrap();
        assert!((63..=65).contains(&shadow.a), "colour alpha {shadow:?}");
        assert_eq!((shadow.r, shadow.g, shadow.b), (255, 0, 0));
        // Opaque coloured shadow keeps the shadow colour.
        let red = apply_effect(&surface, &drop_shadow_spec(1, 1, 0.0, 1.0, Rgba8::RED));
        assert_eq!(red.get(Point::new(5, 5)).unwrap(), Rgba8::RED);
    }

    #[test]
    fn drop_shadow_flat_and_transparent_images_are_unchanged() {
        // Fully opaque flat image: the shadow is completely hidden underneath.
        let opaque = Surface::new(6, 5, Rgba8::opaque(64, 128, 192));
        for spec in [
            drop_shadow_spec(3, 2, 0.0, 1.0, Rgba8::BLACK),
            drop_shadow_spec(-4, -3, 8.0, 0.75, Rgba8::RED),
        ] {
            assert_eq!(apply_effect(&opaque, &spec), opaque, "{spec:?}");
        }
        // Fully transparent image: the alpha mask is empty -> no shadow at all.
        let transparent = Surface::transparent(6, 5);
        for spec in [
            drop_shadow_spec(1, 1, 0.0, 1.0, Rgba8::BLACK),
            drop_shadow_spec(2, -2, 4.0, 0.8, Rgba8::RED),
        ] {
            assert_eq!(apply_effect(&transparent, &spec), transparent, "{spec:?}");
        }
    }

    #[test]
    fn drop_shadow_composes_semi_transparent_source_over_the_shadow() {
        // 1 opaque 50%-alpha colour pixel, shadow directly underneath.
        let mut surface = Surface::transparent(3, 3);
        surface
            .set(Point::new(1, 1), Rgba8::new(200, 100, 50, 128))
            .then_some(())
            .unwrap();
        let out = apply_effect(&surface, &drop_shadow_spec(0, 0, 0.0, 1.0, Rgba8::BLACK));
        let centre = out.get(Point::new(1, 1)).unwrap();
        // source (a=0.502) over black shadow (a=0.502): out.a = 0.502+0.502*0.498
        // = 0.752 -> 192; rgb = 0.502*cs/0.752.
        assert!((191..=192).contains(&centre.a), "composed alpha {centre:?}");
        assert!((133..=135).contains(&centre.r), "composed red {centre:?}");
        assert!((66..=68).contains(&centre.g), "composed green {centre:?}");
        assert!((33..=34).contains(&centre.b), "composed blue {centre:?}");
    }

    #[test]
    fn drop_shadow_handles_clamps_and_zero_sizes() {
        let pattern = oil_surface(5, 4, 71);
        assert_eq!(
            drop_shadow(&pattern, 99_999, -99_999, 4.0, 1.0, Rgba8::BLACK),
            drop_shadow(&pattern, 4096, -4096, 4.0, 1.0, Rgba8::BLACK),
            "offsets clamp"
        );
        assert_eq!(
            drop_shadow(&pattern, 0, 0, 1000.0, 1.0, Rgba8::BLACK),
            drop_shadow(&pattern, 0, 0, 64.0, 1.0, Rgba8::BLACK),
            "radius clamps"
        );
        assert_eq!(
            drop_shadow(&pattern, 0, 0, 4.0, 9.0, Rgba8::BLACK),
            drop_shadow(&pattern, 0, 0, 4.0, 1.0, Rgba8::BLACK),
            "opacity clamps"
        );
        // 1x1: opaque stays opaque/unchanged, transparent stays transparent.
        let opaque = Surface::from_pixels(1, 1, vec![Rgba8::RED]).unwrap();
        assert_eq!(drop_shadow(&opaque, 1, 1, 3.0, 1.0, Rgba8::BLACK), opaque);
        let transparent = Surface::transparent(1, 1);
        assert_eq!(
            drop_shadow(&transparent, 1, 1, 3.0, 1.0, Rgba8::BLACK),
            transparent
        );
        for (w, h) in [(0, 0), (0, 4), (4, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(&empty, &drop_shadow_spec(2, 2, 3.0, 1.0, Rgba8::BLACK));
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }
    // -----------------------------------------------------------------------
    // Outline
    // -----------------------------------------------------------------------

    fn outline_spec(width: u32, color: Rgba8) -> EffectSpec {
        EffectSpec::Outline { width, color }
    }

    #[test]
    fn outline_metadata_mode_and_serde() {
        assert_eq!(outline_spec(3, Rgba8::BLACK).label(), "Outline");
        assert_eq!(outline_spec(3, Rgba8::BLACK).mode_id(), 28);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(28),
            Some(outline_spec(OUTLINE_DEFAULT_WIDTH, Rgba8::BLACK))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(OUTLINE_MIN_WIDTH, 1);
        assert_eq!(OUTLINE_MAX_WIDTH, 64);
        assert_eq!(OUTLINE_DEFAULT_WIDTH, 3);
        // Sanitizing: [1,64], 0 -> 1.
        assert_eq!(sanitize_outline_width(0), 1);
        assert_eq!(sanitize_outline_width(1), 1);
        assert_eq!(sanitize_outline_width(1000), 64);
        assert_eq!(
            outline_spec(0, Rgba8::RED).sanitized(),
            outline_spec(1, Rgba8::RED)
        );
        assert_eq!(
            outline_spec(500, Rgba8::RED).sanitized(),
            outline_spec(64, Rgba8::RED)
        );
        // Never a parameter-level identity.
        assert!(!outline_spec(0, Rgba8::BLACK).is_identity());
        assert!(!outline_spec(64, Rgba8::TRANSPARENT).is_identity());

        let spec = outline_spec(4, Rgba8::new(1, 2, 3, 4));
        let json = serde_json::to_string(&spec).unwrap();
        assert_eq!(
            json,
            "{\"outline\":{\"width\":4,\"color\":{\"r\":1,\"g\":2,\"b\":3,\"a\":4}}}"
        );
        assert_eq!(serde_json::from_str::<EffectSpec>(&json).unwrap(), spec);
        // Not pointwise: the single-pixel helper is the identity.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &spec),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn outline_flat_and_transparent_images_are_unchanged() {
        let opaque = Surface::new(6, 5, Rgba8::opaque(64, 128, 192));
        let out = apply_effect(&opaque, &outline_spec(4, Rgba8::RED));
        assert_eq!(out, opaque, "outline hidden under opaque flat source");
        let transparent = Surface::transparent(6, 5);
        let out = apply_effect(&transparent, &outline_spec(4, Rgba8::RED));
        assert_eq!(out, transparent, "empty alpha mask has no outline");
    }

    #[test]
    fn outline_wraps_a_single_pixel_with_a_circular_disk() {
        let mut surface = Surface::transparent(7, 7);
        surface
            .set(Point::new(3, 3), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let out = apply_effect(&surface, &outline_spec(1, Rgba8::RED));
        assert_eq!(out, outline(&surface, 1, Rgba8::RED));
        // Source pixel stays white.
        assert_eq!(out.get(Point::new(3, 3)).unwrap(), Rgba8::WHITE);
        // Radius 1 disk (squared distance <= 1): 4-neighbours are outlined.
        for (x, y) in [(2, 3), (4, 3), (3, 2), (3, 4)] {
            assert_eq!(
                out.get(Point::new(x, y)).unwrap(),
                Rgba8::RED,
                "outline at ({x},{y})"
            );
        }
        // Diagonal neighbours are outside the circle (distance² == 2).
        for (x, y) in [(2, 2), (4, 2), (2, 4), (4, 4)] {
            assert_eq!(
                out.get(Point::new(x, y)).unwrap().a,
                0,
                "no outline at ({x},{y})"
            );
        }
        assert_eq!(out.get(Point::new(0, 0)).unwrap().a, 0);
    }

    #[test]
    fn outline_width_scales_the_disk() {
        let mut surface = Surface::transparent(9, 9);
        surface
            .set(Point::new(4, 4), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let narrow = apply_effect(&surface, &outline_spec(1, Rgba8::RED));
        let wide = apply_effect(&surface, &outline_spec(3, Rgba8::RED));
        // Radius 1 does not reach (5,4)... it does (distance 1); use (5,5).
        assert_eq!(narrow.get(Point::new(5, 5)).unwrap().a, 0);
        // Radius 3 covers (5,5) (distance² == 2) and (7,4) (distance == 3).
        assert_eq!(wide.get(Point::new(5, 5)).unwrap(), Rgba8::RED);
        assert_eq!(wide.get(Point::new(7, 4)).unwrap(), Rgba8::RED);
        // ... but not (7,5) (distance² == 10 > 9).
        assert_eq!(wide.get(Point::new(7, 5)).unwrap().a, 0);
        // Wider outline has more covered pixels.
        let count = |surface: &Surface| surface.pixels().iter().filter(|p| p.a > 0).count();
        assert!(count(&wide) > count(&narrow));
        // width 0 is clamped to 1.
        assert_eq!(
            outline(&surface, 0, Rgba8::RED),
            outline(&surface, 1, Rgba8::RED)
        );
        // width 1000 is clamped to 64.
        assert_eq!(
            outline(&surface, 1000, Rgba8::RED),
            outline(&surface, 64, Rgba8::RED)
        );
    }

    #[test]
    fn outline_uses_colour_and_colour_alpha() {
        let mut surface = Surface::transparent(5, 5);
        surface
            .set(Point::new(2, 2), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let green = apply_effect(&surface, &outline_spec(1, Rgba8::new(0, 255, 0, 128)));
        let edge = green.get(Point::new(2, 3)).unwrap();
        assert_eq!((edge.r, edge.g, edge.b), (0, 255, 0));
        assert!((127..=128).contains(&edge.a), "colour alpha {edge:?}");
        // Fully transparent colour -> no outline at all (source unchanged).
        assert_eq!(
            apply_effect(&surface, &outline_spec(2, Rgba8::TRANSPARENT)),
            surface
        );
    }

    #[test]
    fn outline_composes_source_over_the_outline() {
        // 50 % alpha white source over an opaque red outline.
        let mut surface = Surface::transparent(5, 5);
        surface
            .set(Point::new(2, 2), Rgba8::new(255, 255, 255, 128))
            .then_some(())
            .unwrap();
        let out = apply_effect(&surface, &outline_spec(1, Rgba8::RED));
        // The outline alpha at the source pixel equals the (dilated) source alpha
        // 0.502, so the composition is source 0.502 over outline 0.502:
        // out.a = 0.752 -> 192, red saturates, green/blue = 0.502/0.752.
        let centre = out.get(Point::new(2, 2)).unwrap();
        assert!((191..=192).contains(&centre.a), "composed alpha {centre:?}");
        assert_eq!(centre.r, 255);
        assert!((169..=171).contains(&centre.g), "composed green {centre:?}");
        assert_eq!(centre.g, centre.b);
    }

    #[test]
    fn outline_handles_small_and_empty_surfaces() {
        let opaque = Surface::from_pixels(1, 1, vec![Rgba8::RED]).unwrap();
        assert_eq!(
            apply_effect(&opaque, &outline_spec(3, Rgba8::BLACK)),
            opaque,
            "1x1 opaque source covers its own outline"
        );
        let transparent = Surface::transparent(1, 1);
        assert_eq!(
            apply_effect(&transparent, &outline_spec(3, Rgba8::BLACK)),
            transparent
        );
        for (w, h) in [(0, 0), (0, 4), (4, 0)] {
            let empty = Surface::transparent(w, h);
            let out = apply_effect(&empty, &outline_spec(3, Rgba8::BLACK));
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }
    // -----------------------------------------------------------------------
    // Sharpen (Laplacian) and Directional Emboss
    // -----------------------------------------------------------------------

    fn laplacian_spec(amount: f32) -> EffectSpec {
        EffectSpec::SharpenLaplacian { amount }
    }

    fn directional_spec(angle: f32, strength: f32) -> EffectSpec {
        EffectSpec::DirectionalEmboss { angle, strength }
    }

    #[test]
    fn laplacian_sharpen_metadata_mode_and_serde() {
        assert_eq!(laplacian_spec(1.0).label(), "Sharpen (Laplacian)");
        assert_eq!(laplacian_spec(1.0).mode_id(), 29);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(29),
            Some(laplacian_spec(LAPLACIAN_SHARPEN_DEFAULT_AMOUNT))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(LAPLACIAN_SHARPEN_AMOUNT_MAX, 10.0);
        // Sanitizing: [0,10], NaN -> 0.
        assert_eq!(sanitize_laplacian_sharpen_amount(f32::NAN), 0.0);
        assert_eq!(sanitize_laplacian_sharpen_amount(-3.0), 0.0);
        assert_eq!(sanitize_laplacian_sharpen_amount(100.0), 10.0);
        assert_eq!(sanitize_laplacian_sharpen_amount(2.5), 2.5);
        assert_eq!(laplacian_spec(100.0).sanitized(), laplacian_spec(10.0));
        // Identity only at amount <= 0.
        assert!(laplacian_spec(0.0).is_identity());
        assert!(laplacian_spec(-1.0).is_identity());
        assert!(!laplacian_spec(0.01).is_identity());
        assert_eq!(
            serde_json::to_string(&laplacian_spec(2.5)).unwrap(),
            "{\"sharpen_laplacian\":{\"amount\":2.5}}"
        );
        // The old 3x3 Sharpen (mode 11) is untouched.
        assert_eq!(EffectSpec::Sharpen { amount: 1.0 }.mode_id(), 11);
        assert_eq!(
            serde_json::to_string(&EffectSpec::Sharpen { amount: 1.0 }).unwrap(),
            "{\"sharpen\":{\"amount\":1.0}}"
        );
        assert!(!laplacian_spec(2.0).is_identity());
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &laplacian_spec(1.0)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn laplacian_sharpen_flat_and_impulse_behaviour() {
        // Flat images have a zero Laplacian and stay byte-exact.
        for color in [
            Rgba8::BLACK,
            Rgba8::opaque(128, 128, 128),
            Rgba8::opaque(200, 100, 50),
        ] {
            let flat = Surface::new(5, 4, color);
            for amount in [0.5f32, 1.0, 10.0] {
                assert_eq!(
                    sharpen_laplacian(&flat, amount),
                    flat,
                    "flat {color:?} amount {amount}"
                );
            }
        }

        // 5x5 mid-grey with a white centre.
        let mut surface = Surface::new(5, 5, Rgba8::opaque(128, 128, 128));
        surface
            .set(Point::new(2, 2), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let out = apply_effect(&surface, &laplacian_spec(1.0));
        assert_eq!(out, sharpen_laplacian(&surface, 1.0));
        // Centre: L = 4*1 - 4*(128/255) = 1.992 -> clamps to white.
        assert_eq!(out.get(Point::new(2, 2)).unwrap(), Rgba8::WHITE);
        // Direct neighbour: L = 4*(128/255) - (1 + 3*(128/255)) = -0.498
        // -> c' = 128/255 - 0.498 = 0.004 -> 1.
        let neighbour = out.get(Point::new(2, 1)).unwrap().r;
        assert!(neighbour <= 2, "neighbour {neighbour}");
        // Half amount leaves a light ring; double amount clamps to black.
        let half = sharpen_laplacian(&surface, 0.5)
            .get(Point::new(2, 1))
            .unwrap()
            .r;
        assert!((64..=66).contains(&half), "half amount neighbour {half}");
        let double = sharpen_laplacian(&surface, 2.0)
            .get(Point::new(2, 1))
            .unwrap()
            .r;
        assert_eq!(double, 0);
        // Distant pixels have a zero Laplacian and stay unchanged.
        assert_eq!(
            out.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(128, 128, 128)
        );
        // Alpha byte-identical.
        let pattern = oil_surface(6, 4, 91);
        let out = apply_effect(&pattern, &laplacian_spec(3.0));
        for (src, dst) in pattern.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
        // Clamps and zero sizes.
        assert_eq!(
            sharpen_laplacian(&pattern, 100.0),
            sharpen_laplacian(&pattern, 10.0)
        );
        assert_eq!(sharpen_laplacian(&pattern, -1.0), pattern);
        assert_eq!(sharpen_laplacian(&pattern, f32::NAN), pattern);
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = sharpen_laplacian(&empty, 2.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        let single = Surface::from_pixels(1, 1, vec![Rgba8::opaque(10, 20, 30)]).unwrap();
        assert_eq!(sharpen_laplacian(&single, 5.0), single);
    }

    #[test]
    fn directional_emboss_metadata_mode_and_serde() {
        assert_eq!(directional_spec(45.0, 1.0).label(), "Emboss (Directional)");
        assert_eq!(directional_spec(45.0, 1.0).mode_id(), 30);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(30),
            Some(directional_spec(
                DIRECTIONAL_EMBOSS_DEFAULT_ANGLE,
                DIRECTIONAL_EMBOSS_DEFAULT_STRENGTH
            ))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(DIRECTIONAL_EMBOSS_ANGLE_MAX, 360.0);
        assert_eq!(DIRECTIONAL_EMBOSS_STRENGTH_MAX, 10.0);
        // Sanitizing: angle [0,360] NaN->45; strength [0,10] NaN->1.
        assert_eq!(sanitize_directional_emboss_angle(f32::NAN), 45.0);
        assert_eq!(sanitize_directional_emboss_angle(-10.0), 0.0);
        assert_eq!(sanitize_directional_emboss_angle(720.0), 360.0);
        assert_eq!(sanitize_directional_emboss_strength(f32::NAN), 1.0);
        assert_eq!(sanitize_directional_emboss_strength(-2.0), 0.0);
        assert_eq!(sanitize_directional_emboss_strength(100.0), 10.0);
        // Never an identity (strength 0 = flat grey).
        assert!(!directional_spec(45.0, 0.0).is_identity());
        assert!(!directional_spec(0.0, 1.0).is_identity());
        let json = serde_json::to_string(&directional_spec(120.0, 3.0)).unwrap();
        assert_eq!(
            json,
            "{\"directional_emboss\":{\"angle\":120.0,\"strength\":3.0}}"
        );
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            directional_spec(120.0, 3.0)
        );
        // The old 3x3 Emboss (mode 12) is untouched.
        assert_eq!(EffectSpec::Emboss { amount: 1.0 }.mode_id(), 12);
        assert_eq!(
            serde_json::to_string(&EffectSpec::Emboss { amount: 1.0 }).unwrap(),
            "{\"emboss\":{\"amount\":1.0}}"
        );
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &directional_spec(45.0, 1.0)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn directional_emboss_flat_images_become_grey_128() {
        for color in [Rgba8::BLACK, Rgba8::WHITE, Rgba8::opaque(200, 100, 50)] {
            let flat = Surface::new(4, 3, color);
            for (angle, strength) in [(0.0f32, 1.0f32), (45.0, 10.0), (270.0, 0.0)] {
                let out = apply_effect(&flat, &directional_spec(angle, strength));
                for pixel in out.pixels() {
                    assert_eq!(
                        (pixel.r, pixel.g, pixel.b),
                        (128, 128, 128),
                        "flat {color:?} angle {angle} strength {strength}"
                    );
                    assert_eq!(pixel.a, 255);
                }
            }
        }
        // Strength 0 is always flat grey 128, regardless of the input.
        let pattern = oil_surface(5, 4, 13);
        let out = apply_effect(&pattern, &directional_spec(123.0, 0.0));
        assert!(
            out.pixels()
                .iter()
                .all(|pixel| (pixel.r, pixel.g, pixel.b) == (128, 128, 128))
        );
    }

    #[test]
    fn directional_emboss_samples_along_positive_and_negative_direction() {
        // Grey ramp 0,64,128,192,255 along x. angle 0 -> offset (1,0),
        // v = 128 + (L(x-1) - L(x+1)).
        let ramp = Surface::from_pixels(
            5,
            1,
            [0u8, 64, 128, 192, 255]
                .into_iter()
                .map(|value| Rgba8::opaque(value, value, value))
                .collect(),
        )
        .unwrap();
        let horizontal = apply_effect(&ramp, &directional_spec(0.0, 1.0));
        let row: Vec<u8> = horizontal.pixels().iter().map(|p| p.r).collect();
        // x=0: L(-1)->edge 0, L(1)=64 -> 64
        // x=1: 0-128 -> 0 ; x=2: 64-192 -> 0 ; x=3: 128-255 -> 1
        // x=4: 192 - edge 255 -> 65
        assert_eq!(row, vec![64, 0, 0, 1, 65]);
        // angle 180 flips the sign: v = 128 + (L(x+1) - L(x-1)).
        let flipped = apply_effect(&ramp, &directional_spec(180.0, 1.0));
        let row: Vec<u8> = flipped.pixels().iter().map(|p| p.r).collect();
        assert_eq!(row, vec![192, 255, 255, 255, 191]);
        // angle 90 samples vertically; a horizontal ramp has no vertical
        // difference except at the clamped edges -> flat 128.
        let vertical = apply_effect(&ramp, &directional_spec(90.0, 1.0));
        assert!(vertical.pixels().iter().all(|p| p.r == 128));
        // Strength scales the difference around 128 (3x1 ramp 100,110,120).
        let small = Surface::from_pixels(
            3,
            1,
            [100u8, 110, 120]
                .into_iter()
                .map(|value| Rgba8::opaque(value, value, value))
                .collect(),
        )
        .unwrap();
        let centre = |strength: f32| {
            apply_effect(&small, &directional_spec(0.0, strength))
                .get(Point::new(1, 0))
                .unwrap()
                .r
        };
        assert_eq!(centre(1.0), 108);
        assert_eq!(centre(0.5), 118);
        assert_eq!(centre(2.0), 88);
        // Alpha byte-identical.
        let pattern = oil_surface(6, 4, 23);
        let out = apply_effect(&pattern, &directional_spec(45.0, 2.0));
        for (src, dst) in pattern.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
        // Empty (transparent) alpha stays transparent, 0 sizes are safe.
        let transparent = Surface::transparent(4, 4);
        let out = apply_effect(&transparent, &directional_spec(45.0, 1.0));
        assert!(out.pixels().iter().all(|p| p.a == 0));
        for (w, h) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Surface::transparent(w, h);
            let out = directional_emboss(&empty, 45.0, 1.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        // 1x1: no neighbours -> grey 128 with the source alpha.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        let out = apply_effect(&single, &directional_spec(45.0, 1.0));
        assert_eq!(
            out.get(Point::new(0, 0)).unwrap(),
            Rgba8::new(128, 128, 128, 77)
        );
    }
    // -----------------------------------------------------------------------
    // Radial Blur and Zoom Blur
    // -----------------------------------------------------------------------

    fn radial_spec(angle_degrees: f32) -> EffectSpec {
        EffectSpec::RadialBlur { angle_degrees }
    }

    fn zoom_spec(amount: f32) -> EffectSpec {
        EffectSpec::ZoomBlur { amount }
    }

    /// Independent reference: 16 nearest-neighbour samples averaged over RGBA.
    /// f32 mirror of the sampler: nearest neighbour with `f32::round` (the
    /// nearest-neighbour tie behaviour depends on f32 arithmetic, so an f64
    /// reference would legitimately pick different pixels at exact .5
    /// coordinates; this reference validates the indexing/averaging instead).
    fn reference_blur_samples(
        input: &Surface,
        samples: impl Fn(u32, u32, f32) -> (f32, f32),
    ) -> Surface {
        let width = input.width();
        let height = input.height();
        let mut out = input.clone();
        let last = (BLUR_SAMPLE_COUNT - 1) as f32;
        for y in 0..height {
            for x in 0..width {
                let mut sum = [0.0f32; 4];
                for step in 0..BLUR_SAMPLE_COUNT as usize {
                    let (fx, fy) = samples(x, y, step as f32 / last);
                    let sx = ((fx + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, width as i64 - 1)
                        as usize;
                    let sy = ((fy + NEAREST_SAMPLE_BIAS).round() as i64).clamp(0, height as i64 - 1)
                        as usize;
                    let pixel = input.pixels()[sy * width as usize + sx].to_f32();
                    for channel in 0..4 {
                        sum[channel] += pixel[channel];
                    }
                }
                out.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::from_f32([sum[0] / 16.0, sum[1] / 16.0, sum[2] / 16.0, sum[3] / 16.0]),
                );
            }
        }
        out
    }

    #[test]
    fn radial_zoom_blur_metadata_modes_and_serde() {
        assert_eq!(radial_spec(15.0).label(), "Radial Blur");
        assert_eq!(radial_spec(15.0).mode_id(), 31);
        assert_eq!(zoom_spec(0.1).label(), "Zoom Blur");
        assert_eq!(zoom_spec(0.1).mode_id(), 32);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(31),
            Some(radial_spec(RADIAL_BLUR_DEFAULT_ANGLE))
        );
        assert_eq!(
            EffectSpec::from_mode_id(32),
            Some(zoom_spec(ZOOM_BLUR_DEFAULT_AMOUNT))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(BLUR_SAMPLE_COUNT, 16);
        assert_eq!(RADIAL_BLUR_ANGLE_MAX, 360.0);
        assert_eq!(ZOOM_BLUR_AMOUNT_MAX, 1.0);

        // Sanitizing.
        assert_eq!(sanitize_radial_blur_angle(f32::NAN), 15.0);
        assert_eq!(sanitize_radial_blur_angle(-3.0), 0.0);
        assert_eq!(sanitize_radial_blur_angle(1000.0), 360.0);
        assert_eq!(sanitize_zoom_blur_amount(f32::NAN), 0.1);
        assert_eq!(sanitize_zoom_blur_amount(-1.0), 0.0);
        assert_eq!(sanitize_zoom_blur_amount(5.0), 1.0);
        assert_eq!(radial_spec(1000.0).sanitized(), radial_spec(360.0));
        assert_eq!(zoom_spec(-4.0).sanitized(), zoom_spec(0.0));

        // Identity rules.
        assert!(radial_spec(0.0).is_identity());
        assert!(radial_spec(-1.0).is_identity());
        assert!(!radial_spec(0.1).is_identity());
        assert!(!radial_spec(f32::NAN).is_identity());
        assert!(zoom_spec(0.0).is_identity());
        assert!(zoom_spec(-1.0).is_identity());
        assert!(!zoom_spec(0.1).is_identity());
        assert!(!zoom_spec(f32::NAN).is_identity());

        // Stable serde names and fields.
        assert_eq!(
            serde_json::to_string(&radial_spec(30.0)).unwrap(),
            "{\"radial_blur\":{\"angle_degrees\":30.0}}"
        );
        assert_eq!(
            serde_json::to_string(&zoom_spec(0.4)).unwrap(),
            "{\"zoom_blur\":{\"amount\":0.4}}"
        );
        let json = serde_json::to_string(&radial_spec(30.0)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            radial_spec(30.0)
        );
        // Not pointwise.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &radial_spec(30.0)),
            pixel(1, 2, 3, 4)
        );
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &zoom_spec(0.4)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn radial_zoom_blur_identity_is_byte_exact() {
        let pattern = oil_surface(7, 5, 51);
        for spec in [
            radial_spec(0.0),
            radial_spec(-5.0),
            zoom_spec(0.0),
            zoom_spec(-2.0),
        ] {
            assert!(spec.is_identity(), "{spec:?}");
            assert_eq!(apply_effect(&pattern, &spec), pattern);
        }
        assert_eq!(
            apply_effect(&pattern, &radial_spec(f32::NAN)),
            radial_blur(&pattern, 15.0)
        );
        assert_eq!(
            apply_effect(&pattern, &zoom_spec(f32::NAN)),
            zoom_blur(&pattern, 0.1)
        );
    }

    #[test]
    fn radial_zoom_blur_flat_and_single_pixel_images() {
        // Flat opaque images average identical samples.
        for color in [Rgba8::WHITE, Rgba8::opaque(128, 64, 32)] {
            let flat = Surface::new(5, 4, color);
            assert_eq!(radial_blur(&flat, 360.0), flat);
            assert_eq!(zoom_blur(&flat, 1.0), flat);
        }
        // Flat transparent image stays transparent.
        let transparent = Surface::transparent(5, 4);
        assert_eq!(radial_blur(&transparent, 90.0), transparent);
        assert_eq!(zoom_blur(&transparent, 0.5), transparent);
        // 1x1: every sample is the same pixel.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(radial_blur(&single, 180.0), single);
        assert_eq!(zoom_blur(&single, 1.0), single);
        // Centre pixels never move (radius vector is zero).
        let mut pattern = oil_surface(9, 9, 3);
        let centre = Point::new(4, 4);
        pattern.set(centre, Rgba8::opaque(1, 2, 3));
        let original_centre = Rgba8::opaque(1, 2, 3);
        assert_eq!(
            radial_blur(&pattern, 90.0).get(centre).unwrap(),
            original_centre
        );
        assert_eq!(
            zoom_blur(&pattern, 1.0).get(centre).unwrap(),
            original_centre
        );
        let _ = original_centre;
    }

    #[test]
    fn radial_zoom_blur_samples_match_an_independent_reference() {
        // Odd dimensions keep the centre on an integer pixel, which avoids the
        // nearest-neighbour tie ambiguity at exact half coordinates (f32 vs f64
        // trig would otherwise break the .5 ties differently).
        let input = oil_surface(5, 5, 97);
        let width = input.width() as f32;
        let height = input.height() as f32;
        let cx = (width - 1.0) / 2.0;
        let cy = (height - 1.0) / 2.0;

        for angle in [30.0f32, 90.0, 120.0, 200.0, 360.0] {
            let actual = radial_blur(&input, angle);
            let reference = reference_blur_samples(&input, |x, y, t| {
                let vx = x as f32 - cx;
                let vy = y as f32 - cy;
                let theta = t * angle.to_radians();
                (
                    cx + vx * theta.cos() - vy * theta.sin(),
                    cy + vx * theta.sin() + vy * theta.cos(),
                )
            });
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                let diff = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
                assert!(
                    diff(left.r, right.r) <= 1
                        && diff(left.g, right.g) <= 1
                        && diff(left.b, right.b) <= 1
                        && diff(left.a, right.a) <= 1,
                    "radial angle {angle} pixel {index}: {left:?} vs {right:?}"
                );
            }
        }

        for amount in [0.1f32, 0.25, 0.5, 0.75, 1.0] {
            let actual = zoom_blur(&input, amount);
            let reference = reference_blur_samples(&input, |x, y, t| {
                let factor = 1.0 - t * amount;
                (cx + (x as f32 - cx) * factor, cy + (y as f32 - cy) * factor)
            });
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                let diff = |a: u8, b: u8| (i32::from(a) - i32::from(b)).abs();
                assert!(
                    diff(left.r, right.r) <= 1
                        && diff(left.g, right.g) <= 1
                        && diff(left.b, right.b) <= 1
                        && diff(left.a, right.a) <= 1,
                    "zoom amount {amount} pixel {index}: {left:?} vs {right:?}"
                );
            }
        }
    }

    #[test]
    fn radial_zoom_blur_alpha_is_averaged_and_clamps_hold() {
        // Alpha is averaged (compose exception): a transparent/opaque pattern
        // produces intermediate alpha values.
        let mut pattern = Surface::transparent(5, 3);
        for y in 0..3 {
            for x in 0..5 {
                pattern.set(
                    Point::new(x, y),
                    Rgba8::new(200, 100, 50, if (x + y) % 2 == 0 { 0 } else { 255 }),
                );
            }
        }
        let blurred = zoom_blur(&pattern, 1.0);
        assert!(
            blurred.pixels().iter().any(|p| p.a > 0 && p.a < 255),
            "alpha must be averaged"
        );
        let radial = radial_blur(&pattern, 180.0);
        assert!(radial.pixels().iter().any(|p| p.a > 0 && p.a < 255));

        // Deterministic and parameter-dependent on non-flat images.
        let input = oil_surface(6, 5, 7);
        assert_eq!(radial_blur(&input, 45.0), radial_blur(&input, 45.0));
        assert_ne!(radial_blur(&input, 45.0), radial_blur(&input, 90.0));
        assert_eq!(zoom_blur(&input, 0.5), zoom_blur(&input, 0.5));
        assert_ne!(zoom_blur(&input, 0.5), zoom_blur(&input, 1.0));
        // Clamping.
        assert_eq!(radial_blur(&input, 1000.0), radial_blur(&input, 360.0));
        assert_eq!(radial_blur(&input, -1.0), input);
        assert_eq!(zoom_blur(&input, 5.0), zoom_blur(&input, 1.0));
        assert_eq!(zoom_blur(&input, -1.0), input);
        // 0 sizes are safe.
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            for surface in [radial_blur(&empty, 90.0), zoom_blur(&empty, 1.0)] {
                assert_eq!(surface.size(), empty.size());
                assert!(surface.pixels().is_empty());
            }
        }
        // apply_effect dispatch matches the helpers.
        assert_eq!(
            apply_effect(&input, &radial_spec(60.0)),
            radial_blur(&input, 60.0)
        );
        assert_eq!(
            apply_effect(&input, &zoom_spec(0.3)),
            zoom_blur(&input, 0.3)
        );
    }
    // -----------------------------------------------------------------------
    // Bulge and Twist
    // -----------------------------------------------------------------------

    fn bulge_spec(amount: f32) -> EffectSpec {
        EffectSpec::Bulge { amount }
    }

    fn twist_spec(angle_degrees: f32) -> EffectSpec {
        EffectSpec::Twist { angle_degrees }
    }

    /// f32 mirror of the distortion samplers (same centre/radius/rounding) used
    /// to validate the indexing and per-pixel mapping independently of the
    /// public helpers' loops.
    fn reference_distortion(input: &Surface, sample: impl Fn(f32, f32) -> (f32, f32)) -> Surface {
        let width = input.width();
        let height = input.height();
        let mut out = input.clone();
        for y in 0..height {
            for x in 0..width {
                let (sx, sy) = sample(x as f32, y as f32);
                out.set(
                    Point::new(x as i32, y as i32),
                    sample_nearest_clamped(input, sx, sy),
                );
            }
        }
        out
    }

    #[test]
    fn bulge_twist_metadata_modes_and_serde() {
        assert_eq!(bulge_spec(0.5).label(), "Bulge");
        assert_eq!(bulge_spec(0.5).mode_id(), 33);
        assert_eq!(twist_spec(30.0).label(), "Twist");
        assert_eq!(twist_spec(30.0).mode_id(), 34);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(33),
            Some(bulge_spec(BULGE_DEFAULT_AMOUNT))
        );
        assert_eq!(
            EffectSpec::from_mode_id(34),
            Some(twist_spec(TWIST_DEFAULT_ANGLE))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(BULGE_AMOUNT_MAX, 1.0);
        assert_eq!(TWIST_ANGLE_MAX, 360.0);
        // Sanitizing.
        assert_eq!(sanitize_bulge_amount(f32::NAN), 0.0);
        assert_eq!(sanitize_bulge_amount(-100.0), -1.0);
        assert_eq!(sanitize_bulge_amount(100.0), 1.0);
        assert_eq!(sanitize_twist_angle(f32::NAN), 30.0);
        assert_eq!(sanitize_twist_angle(-1000.0), -360.0);
        assert_eq!(sanitize_twist_angle(1000.0), 360.0);
        // Identity: only a zero parameter.
        assert!(bulge_spec(0.0).is_identity());
        assert!(!bulge_spec(0.1).is_identity());
        assert!(!bulge_spec(-0.1).is_identity());
        assert!(bulge_spec(f32::NAN).is_identity(), "NaN -> 0");
        assert!(twist_spec(0.0).is_identity());
        assert!(!twist_spec(30.0).is_identity());
        assert!(!twist_spec(f32::NAN).is_identity(), "NaN -> 30");
        // Serde.
        assert_eq!(
            serde_json::to_string(&bulge_spec(0.4)).unwrap(),
            "{\"bulge\":{\"amount\":0.4}}"
        );
        assert_eq!(
            serde_json::to_string(&twist_spec(-45.0)).unwrap(),
            "{\"twist\":{\"angle_degrees\":-45.0}}"
        );
        let json = serde_json::to_string(&bulge_spec(0.4)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            bulge_spec(0.4)
        );
        // Not pointwise.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &bulge_spec(0.4)),
            pixel(1, 2, 3, 4)
        );
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &twist_spec(45.0)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn bulge_twist_identity_is_byte_exact() {
        let pattern = oil_surface(7, 5, 55);
        for spec in [
            bulge_spec(0.0),
            bulge_spec(-0.0),
            twist_spec(0.0),
            twist_spec(-0.0),
        ] {
            assert!(spec.is_identity(), "{spec:?}");
            assert_eq!(apply_effect(&pattern, &spec), pattern);
        }
        assert_eq!(apply_effect(&pattern, &bulge_spec(f32::NAN)), pattern);
        assert_eq!(
            apply_effect(&pattern, &twist_spec(f32::NAN)),
            twist(&pattern, 30.0)
        );
    }

    #[test]
    fn bulge_twist_flat_and_centre_pixels() {
        // Flat images stay flat, regardless of the distortion.
        for color in [
            Rgba8::WHITE,
            Rgba8::opaque(64, 128, 192),
            Rgba8::TRANSPARENT,
        ] {
            let flat = Surface::new(5, 4, color);
            assert_eq!(bulge(&flat, 1.0), flat);
            assert_eq!(bulge(&flat, -1.0), flat);
            assert_eq!(twist(&flat, 360.0), flat);
        }
        // The centre pixel never moves (its radius vector is zero).
        let mut pattern = oil_surface(9, 9, 5);
        let centre = Point::new(4, 4);
        pattern.set(centre, Rgba8::opaque(1, 2, 3));
        assert_eq!(
            bulge(&pattern, 0.8).get(centre).unwrap(),
            Rgba8::opaque(1, 2, 3)
        );
        assert_eq!(
            bulge(&pattern, -0.8).get(centre).unwrap(),
            Rgba8::opaque(1, 2, 3)
        );
        assert_eq!(
            twist(&pattern, 180.0).get(centre).unwrap(),
            Rgba8::opaque(1, 2, 3)
        );
        // 1x1 and empty surfaces are safe.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(bulge(&single, 1.0), single);
        assert_eq!(twist(&single, 360.0), single);
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            for surface in [bulge(&empty, 0.5), twist(&empty, 90.0)] {
                assert_eq!(surface.size(), empty.size());
                assert!(surface.pixels().is_empty());
            }
        }
    }

    #[test]
    fn bulge_minus_one_collapses_the_interior_to_the_centre() {
        // 5x5: centre red, everything else blue. amount -1 maps every pixel with
        // r < 1 to the centre (r_src = 0); only the four corners (r == 1) keep
        // their own sample.
        let mut surface = Surface::new(5, 5, Rgba8::BLUE);
        surface
            .set(Point::new(2, 2), Rgba8::RED)
            .then_some(())
            .unwrap();
        let out = bulge(&surface, -1.0);
        for y in 0..5 {
            for x in 0..5 {
                let is_corner = (x == 0 || x == 4) && (y == 0 || y == 4);
                let pixel = out.get(Point::new(x, y)).unwrap();
                if is_corner {
                    assert_eq!(pixel, Rgba8::BLUE, "corner ({x},{y}) keeps its sample");
                } else {
                    assert_eq!(pixel, Rgba8::RED, "interior ({x},{y}) samples centre");
                }
            }
        }
        // Alpha follows the sampled pixel: the centre colour is opaque red.
        assert_eq!(out.get(Point::new(2, 2)).unwrap().a, 255);
        // A corner with a different alpha keeps its own sampled alpha.
        let mut alpha_surface = Surface::transparent(5, 5);
        alpha_surface
            .set(Point::new(2, 2), Rgba8::new(10, 20, 30, 128))
            .then_some(())
            .unwrap();
        alpha_surface
            .set(Point::new(0, 0), Rgba8::new(200, 100, 50, 255))
            .then_some(())
            .unwrap();
        let out = bulge(&alpha_surface, -1.0);
        assert_eq!(
            out.get(Point::new(1, 1)).unwrap(),
            Rgba8::new(10, 20, 30, 128)
        );
        assert_eq!(
            out.get(Point::new(0, 0)).unwrap(),
            Rgba8::new(200, 100, 50, 255)
        );
    }

    #[test]
    fn bulge_and_twist_samples_match_an_independent_mirror() {
        let input = oil_surface(6, 5, 73);
        let width = input.width() as f32;
        let height = input.height() as f32;
        let cx = (width - 1.0) / 2.0;
        let cy = (height - 1.0) / 2.0;
        let half_diag = (cx * cx + cy * cy).sqrt();

        for amount in [-1.0f32, -0.5, -0.2, 0.3, 0.7, 1.0] {
            let actual = bulge(&input, amount);
            let reference = reference_distortion(&input, |x, y| {
                let vx = x - cx;
                let vy = y - cy;
                let distance = (vx * vx + vy * vy).sqrt();
                let radius = distance / half_diag;
                let factor = if distance <= 0.0 {
                    1.0
                } else {
                    let source_radius = if amount <= -1.0 {
                        if radius < 1.0 { 0.0 } else { 1.0 }
                    } else {
                        radius.powf(1.0 / (1.0 + amount))
                    };
                    source_radius / radius
                };
                (cx + vx * factor, cy + vy * factor)
            });
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                assert_eq!(left, right, "bulge amount {amount} pixel {index}");
            }
        }

        for angle_degrees in [-360.0f32, -120.0, -45.0, 30.0, 90.0, 180.0, 360.0] {
            let actual = twist(&input, angle_degrees);
            let angle = angle_degrees.to_radians();
            let reference = reference_distortion(&input, |x, y| {
                let vx = x - cx;
                let vy = y - cy;
                let distance = (vx * vx + vy * vy).sqrt();
                let radius = (distance / half_diag).clamp(0.0, 1.0);
                let delta = angle * (1.0 - radius);
                let (sin, cos) = delta.sin_cos();
                (cx + vx * cos - vy * sin, cy + vx * sin + vy * cos)
            });
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                assert_eq!(left, right, "twist {angle_degrees} pixel {index}");
            }
        }
    }

    #[test]
    fn bulge_twist_clamp_determinism_and_corners() {
        let input = oil_surface(7, 5, 111);
        // Deterministic and parameter dependent.
        assert_eq!(bulge(&input, 0.5), bulge(&input, 0.5));
        assert_ne!(bulge(&input, 0.5), bulge(&input, 0.3));
        assert_eq!(twist(&input, 30.0), twist(&input, 30.0));
        assert_ne!(twist(&input, 30.0), twist(&input, 60.0));
        // Clamping.
        assert_eq!(bulge(&input, 99.0), bulge(&input, 1.0));
        assert_eq!(bulge(&input, -99.0), bulge(&input, -1.0));
        assert_eq!(twist(&input, 9999.0), twist(&input, 360.0));
        assert_eq!(twist(&input, -9999.0), twist(&input, -360.0));
        assert_eq!(bulge(&input, f32::NAN), input);
        assert_eq!(twist(&input, f32::NAN), twist(&input, 30.0));
        // At the four corners r == 1, so the twist leaves them unchanged.
        let twisted = twist(&input, 120.0);
        for (x, y) in [(0, 0), (6, 0), (0, 4), (6, 4)] {
            assert_eq!(
                twisted.get(Point::new(x, y)),
                input.get(Point::new(x, y)),
                "corner ({x},{y}) has r == 1"
            );
        }
        // Every pixel of the output is a valid sample (no out-of-range panic
        // even for extreme parameters) and the dimensions stay the same.
        for (amount, angle) in [(1.0f32, 360.0f32), (-1.0, -360.0), (0.99, 179.0)] {
            let bulged = bulge(&input, amount);
            let twisted = twist(&input, angle);
            assert_eq!(bulged.size(), input.size());
            assert_eq!(twisted.size(), input.size());
        }
        // apply_effect dispatch matches the helpers.
        assert_eq!(apply_effect(&input, &bulge_spec(0.4)), bulge(&input, 0.4));
        assert_eq!(
            apply_effect(&input, &twist_spec(-30.0)),
            twist(&input, -30.0)
        );
    }
    // -----------------------------------------------------------------------
    // Black & White and Median Blur
    // -----------------------------------------------------------------------

    fn bw_spec(red: f32, green: f32, blue: f32) -> EffectSpec {
        EffectSpec::BlackAndWhite { red, green, blue }
    }

    fn median_spec(radius: u32) -> EffectSpec {
        EffectSpec::MedianBlur { radius }
    }

    #[test]
    fn black_and_white_metadata_mode_and_serde() {
        assert_eq!(bw_spec(0.299, 0.587, 0.114).label(), "Black & White");
        assert_eq!(median_spec(2).label(), "Median Blur");
        assert_eq!(bw_spec(1.0, 1.0, 1.0).mode_id(), 35);
        assert_eq!(median_spec(1).mode_id(), 36);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(35),
            Some(bw_spec(
                BLACK_AND_WHITE_DEFAULT_RED,
                BLACK_AND_WHITE_DEFAULT_GREEN,
                BLACK_AND_WHITE_DEFAULT_BLUE
            ))
        );
        assert_eq!(
            EffectSpec::from_mode_id(36),
            Some(median_spec(MEDIAN_BLUR_DEFAULT_RADIUS))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(BLACK_AND_WHITE_WEIGHT_MAX, 2.0);
        assert_eq!(MEDIAN_BLUR_MIN_RADIUS, 1);
        assert_eq!(MEDIAN_BLUR_MAX_RADIUS, 5);
        assert_eq!(MEDIAN_BLUR_DEFAULT_RADIUS, 2);
        // Never parameter identities.
        assert!(!bw_spec(0.299, 0.587, 0.114).is_identity());
        assert!(!median_spec(1).is_identity());
        assert!(!median_spec(5).is_identity());

        // Sanitizing: weights [0,2], NaN -> per-channel Rec.601 defaults.
        assert_eq!(
            sanitize_black_and_white_weight(f32::NAN, BLACK_AND_WHITE_DEFAULT_RED),
            0.299
        );
        assert_eq!(sanitize_black_and_white_weight(-5.0, 0.5), 0.0);
        assert_eq!(sanitize_black_and_white_weight(5.0, 0.5), 2.0);
        assert_eq!(
            bw_spec(f32::NAN, f32::NAN, f32::NAN).sanitized(),
            bw_spec(0.299, 0.587, 0.114)
        );
        assert_eq!(sanitize_median_blur_radius(0), 1);
        assert_eq!(sanitize_median_blur_radius(3), 3);
        assert_eq!(sanitize_median_blur_radius(100), 5);
        assert_eq!(median_spec(0).sanitized(), median_spec(1));

        // Serde.
        assert_eq!(
            serde_json::to_string(&bw_spec(0.5, 0.25, 2.0)).unwrap(),
            "{\"black_and_white\":{\"red\":0.5,\"green\":0.25,\"blue\":2.0}}"
        );
        assert_eq!(
            serde_json::to_string(&median_spec(3)).unwrap(),
            "{\"median_blur\":{\"radius\":3}}"
        );
        let json = serde_json::to_string(&median_spec(3)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            median_spec(3)
        );
        // BlackAndWhite is pointwise: helper and pixel function agree.
        let pixel = Rgba8::new(200, 100, 50, 77);
        let one = Surface::from_pixels(1, 1, vec![pixel]).unwrap();
        let expected = black_and_white(&one, 0.5, 0.25, 2.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!(
            apply_effect_pixel(pixel, &bw_spec(0.5, 0.25, 2.0)),
            expected
        );
        // MedianBlur is not pointwise.
        assert_eq!(apply_effect_pixel(pixel, &median_spec(1)), pixel);
    }

    #[test]
    fn black_and_white_weighted_luminance() {
        let pixel = Rgba8::new(200, 100, 50, 77);
        let surface = Surface::from_pixels(1, 1, vec![pixel]).unwrap();
        // Default Rec.601 weights: 200*0.299 + 100*0.587 + 50*0.114 = 124.2.
        let default = black_and_white(&surface, 0.299, 0.587, 0.114)
            .get(Point::new(0, 0))
            .unwrap();
        assert!((123..=124).contains(&default.r), "default grey {default:?}");
        assert_eq!((default.r, default.g), (default.r, default.b));
        assert_eq!(default.a, 77);
        // Only red: the red channel survives.
        let red_only = black_and_white(&surface, 1.0, 0.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!((red_only.r, red_only.g, red_only.b), (200, 200, 200));
        // Weights 2/1/1: (2*200 + 100 + 50) / 4 = 137.5 -> 138.
        let weighted = black_and_white(&surface, 2.0, 1.0, 1.0)
            .get(Point::new(0, 0))
            .unwrap()
            .r;
        assert_eq!(weighted, 138);
        // Degenerate all-zero weights fall back to Rec.601.
        let fallback = black_and_white(&surface, 0.0, 0.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!((fallback.r, fallback.a), (124, 77));
        // Grey stays grey for any non-degenerate weights.
        let grey = Surface::new(3, 2, Rgba8::new(128, 128, 128, 200));
        for (red, green, blue) in [(0.299f32, 0.587, 0.114), (1.0, 0.0, 0.0), (2.0, 2.0, 2.0)] {
            let out = black_and_white(&grey, red, green, blue);
            for pixel in out.pixels() {
                assert_eq!((pixel.r, pixel.g, pixel.b), (128, 128, 128));
                assert_eq!(pixel.a, 200);
            }
        }
        // NaN weights use the per-channel defaults.
        let nan = black_and_white(&surface, f32::NAN, f32::NAN, f32::NAN)
            .get(Point::new(0, 0))
            .unwrap();
        assert!((123..=124).contains(&nan.r));
        // Clamping (100 -> 2, -1 -> 0) and alpha preservation.
        assert_eq!(
            black_and_white(&surface, 100.0, 0.0, 0.0),
            black_and_white(&surface, 2.0, 0.0, 0.0)
        );
        assert_eq!(
            black_and_white(&surface, -1.0, 0.0, 0.0),
            black_and_white(&surface, 0.0, 0.0, 0.0)
        );
        let pattern = oil_surface(5, 4, 29);
        let out = apply_effect(&pattern, &bw_spec(0.5, 0.3, 0.2));
        for (src, dst) in pattern.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
            assert_eq!(dst.r, dst.g);
            assert_eq!(dst.g, dst.b);
        }
        // 1x1 and 0 sizes.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(
            apply_effect(&single, &bw_spec(1.0, 1.0, 1.0)),
            black_and_white(&single, 1.0, 1.0, 1.0)
        );
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = black_and_white(&empty, 0.3, 0.3, 0.4);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn median_blur_removes_impulses_and_handles_flat_images() {
        // Flat image: every window is constant -> byte-exact unchanged.
        let flat = Surface::new(5, 4, Rgba8::new(64, 128, 192, 200));
        assert_eq!(median_blur(&flat, 1), flat);
        assert_eq!(median_blur(&flat, 5), flat);
        // Single white impulse on black disappears for every radius because the
        // impulse is a minority in the window.
        let mut impulse = Surface::new(5, 5, Rgba8::BLACK);
        impulse
            .set(Point::new(2, 2), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        for radius in [1u32, 2, 3] {
            let out = median_blur(&impulse, radius);
            assert_eq!(out, Surface::new(5, 5, Rgba8::BLACK), "radius {radius}");
        }
        // Alpha is copied byte-identically (RGB median only).
        let mut alpha_pattern = Surface::transparent(4, 4);
        for y in 0..4 {
            for x in 0..4 {
                alpha_pattern.set(
                    Point::new(x, y),
                    Rgba8::new((x * 40) as u8, (y * 40) as u8, 10, (x * 30 + y * 20) as u8),
                );
            }
        }
        let out = apply_effect(&alpha_pattern, &median_spec(1));
        for (src, dst) in alpha_pattern.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
        // 1x1: the only sample is the pixel itself.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(median_blur(&single, 3), single);
        // 0 sizes.
        for (w, h) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Surface::transparent(w, h);
            let out = median_blur(&empty, 2);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        // Clamps: 0 behaves like 1, huge like 5.
        let pattern = oil_surface(5, 4, 83);
        assert_eq!(median_blur(&pattern, 0), median_blur(&pattern, 1));
        assert_eq!(median_blur(&pattern, 100), median_blur(&pattern, 5));
        assert_eq!(
            apply_effect(&pattern, &median_spec(2)),
            median_blur(&pattern, 2)
        );
    }

    #[test]
    fn median_blur_is_per_channel_and_uses_edge_repeat() {
        // 3x1: R = [0,255,0], G = [255,0,0], B = [10,20,30].
        let ramp = Surface::from_pixels(
            3,
            1,
            vec![
                Rgba8::opaque(0, 255, 10),
                Rgba8::opaque(255, 0, 20),
                Rgba8::opaque(0, 0, 30),
            ],
        )
        .unwrap();
        let out = median_blur(&ramp, 1);
        // Centre (x=1): window columns 0,1,2 each repeated 3 times (edge rows).
        // R: 0*3, 255*3, 0*3 -> median 0; G: 255*3, 0*3, 0*3 -> median 0;
        // B: 10*3, 20*3, 30*3 -> median 20.
        assert_eq!(out.get(Point::new(1, 0)).unwrap(), Rgba8::opaque(0, 0, 20));
        // Left pixel (x=0): columns clamp -1->0, 0, 1 -> col0 six times, col1
        // three times: R 0*6,255*3 -> 0; G 255*6,0*3 -> 255; B 10*6,20*3 -> 10.
        assert_eq!(
            out.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(0, 255, 10)
        );
        // Corner impulse with edge-repeat: 9 samples are (0,0)x4, (1,0)x2,
        // (0,1)x2, (1,1)x1 -> 4 white / 5 black -> median black.
        let mut corner = Surface::new(3, 3, Rgba8::BLACK);
        corner
            .set(Point::new(0, 0), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        assert_eq!(
            median_blur(&corner, 1).get(Point::new(0, 0)).unwrap(),
            Rgba8::BLACK
        );
        // Radius 2 on a 5x5: two white pixels out of 25 stay a minority.
        let mut two = Surface::new(5, 5, Rgba8::BLACK);
        two.set(Point::new(1, 1), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        two.set(Point::new(3, 3), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        assert_eq!(median_blur(&two, 2), Surface::new(5, 5, Rgba8::BLACK));
        // Deterministic and radius-dependent on a noisy pattern.
        let noisy = oil_surface(6, 5, 47);
        assert_eq!(median_blur(&noisy, 1), median_blur(&noisy, 1));
        assert_ne!(median_blur(&noisy, 1), median_blur(&noisy, 2));
    }
    // -----------------------------------------------------------------------
    // Surface Blur and Red Eye Removal
    // -----------------------------------------------------------------------

    fn surface_spec(radius: u32, threshold: u8) -> EffectSpec {
        EffectSpec::SurfaceBlur { radius, threshold }
    }

    fn red_eye_spec(amount: f32) -> EffectSpec {
        EffectSpec::RedEyeRemoval { amount }
    }

    /// f32 mirror of the surface blur (same window order and luma comparison).
    fn reference_surface_blur(input: &Surface, radius: u32, threshold: u8) -> Surface {
        let radius = sanitize_surface_blur_radius(radius);
        let width = input.width() as i64;
        let height = input.height() as i64;
        let reach = i64::from(radius);
        let threshold = f32::from(threshold);
        let luma_plane: Vec<f32> = input.pixels().iter().map(|p| luma255(*p)).collect();
        let luma_at = |x: i64, y: i64| {
            let x = x.clamp(0, width - 1) as usize;
            let y = y.clamp(0, height - 1) as usize;
            luma_plane[y * width as usize + x]
        };
        let mut out = input.clone();
        for y in 0..height {
            for x in 0..width {
                let centre = luma_at(x, y);
                let mut sum = [0.0f32; 3];
                let mut count = 0.0f32;
                for dy in -reach..=reach {
                    for dx in -reach..=reach {
                        if (luma_at(x + dx, y + dy) - centre).abs() > threshold {
                            continue;
                        }
                        let sample_x = (x + dx).clamp(0, width - 1) as usize;
                        let sample_y = (y + dy).clamp(0, height - 1) as usize;
                        let [r, g, b, _] =
                            input.pixels()[sample_y * width as usize + sample_x].to_f32();
                        sum[0] += r;
                        sum[1] += g;
                        sum[2] += b;
                        count += 1.0;
                    }
                }
                let index = y as usize * width as usize + x as usize;
                let alpha = input.pixels()[index].a;
                out.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::from_f32([
                        sum[0] / count,
                        sum[1] / count,
                        sum[2] / count,
                        f32::from(alpha) / 255.0,
                    ]),
                );
            }
        }
        out
    }

    #[test]
    fn surface_red_eye_metadata_modes_and_serde() {
        assert_eq!(surface_spec(2, 32).label(), "Surface Blur");
        assert_eq!(surface_spec(2, 32).mode_id(), 37);
        assert_eq!(red_eye_spec(1.0).label(), "Red Eye Removal");
        assert_eq!(red_eye_spec(1.0).mode_id(), 38);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(37),
            Some(surface_spec(
                SURFACE_BLUR_DEFAULT_RADIUS,
                SURFACE_BLUR_DEFAULT_THRESHOLD
            ))
        );
        assert_eq!(
            EffectSpec::from_mode_id(38),
            Some(red_eye_spec(RED_EYE_DEFAULT_AMOUNT))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(SURFACE_BLUR_MIN_RADIUS, 1);
        assert_eq!(SURFACE_BLUR_MAX_RADIUS, 5);
        assert_eq!(SURFACE_BLUR_DEFAULT_RADIUS, 2);
        assert_eq!(SURFACE_BLUR_DEFAULT_THRESHOLD, 32);
        // Sanitizing.
        assert_eq!(sanitize_surface_blur_radius(0), 1);
        assert_eq!(sanitize_surface_blur_radius(3), 3);
        assert_eq!(sanitize_surface_blur_radius(100), 5);
        assert_eq!(sanitize_red_eye_amount(f32::NAN), 1.0);
        assert_eq!(sanitize_red_eye_amount(-2.0), 0.0);
        assert_eq!(sanitize_red_eye_amount(9.0), 1.0);
        assert_eq!(surface_spec(0, 0).sanitized(), surface_spec(1, 0));
        assert_eq!(red_eye_spec(-1.0).sanitized(), red_eye_spec(0.0));
        // Identity rules.
        assert!(!surface_spec(1, 0).is_identity());
        assert!(!surface_spec(5, 255).is_identity());
        assert!(red_eye_spec(0.0).is_identity());
        assert!(!red_eye_spec(0.1).is_identity());
        assert!(!red_eye_spec(f32::NAN).is_identity(), "NaN -> 1");
        // Serde.
        assert_eq!(
            serde_json::to_string(&surface_spec(2, 40)).unwrap(),
            "{\"surface_blur\":{\"radius\":2,\"threshold\":40}}"
        );
        assert_eq!(
            serde_json::to_string(&red_eye_spec(0.75)).unwrap(),
            "{\"red_eye_removal\":{\"amount\":0.75}}"
        );
        let json = serde_json::to_string(&surface_spec(2, 40)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            surface_spec(2, 40)
        );
        // Not pointwise / pointwise helper consistency.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &surface_spec(2, 32)),
            pixel(1, 2, 3, 4)
        );
        let red = Rgba8::new(200, 50, 50, 77);
        let one = Surface::from_pixels(1, 1, vec![red]).unwrap();
        assert_eq!(
            apply_effect_pixel(red, &red_eye_spec(1.0)),
            red_eye_removal(&one, 1.0).get(Point::new(0, 0)).unwrap()
        );
    }

    #[test]
    fn surface_blur_flat_images_and_threshold_zero() {
        // Flat images average identical luma neighbours -> unchanged.
        for color in [
            Rgba8::WHITE,
            Rgba8::opaque(64, 128, 192),
            Rgba8::TRANSPARENT,
        ] {
            let flat = Surface::new(5, 4, color);
            for (radius, threshold) in [(1u32, 0u8), (2, 32), (5, 255)] {
                assert_eq!(
                    surface_blur(&flat, radius, threshold),
                    flat,
                    "flat {color:?} r{radius} t{threshold}"
                );
            }
        }
        // Threshold 0 only averages identical-luma neighbours, so an image made
        // of distinct luminance regions is reproduced exactly.
        let mut edge = Surface::new(6, 2, Rgba8::BLACK);
        for y in 0..2 {
            for x in 3..6 {
                edge.set(Point::new(x, y), Rgba8::WHITE);
            }
        }
        assert_eq!(surface_blur(&edge, 1, 0), edge);
        // ... while a huge threshold blurs across the edge.
        let blurred = surface_blur(&edge, 2, 255);
        assert_ne!(blurred, edge);
        let boundary = blurred.get(Point::new(2, 0)).unwrap();
        assert!(boundary.r > 0 && boundary.r < 255, "boundary {boundary:?}");
    }

    #[test]
    fn surface_blur_radius_and_threshold_scale_the_average() {
        // White impulse on black: threshold 0 keeps it (different luma), a large
        // threshold averages the window.
        let mut impulse = Surface::new(5, 5, Rgba8::BLACK);
        impulse
            .set(Point::new(2, 2), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        assert_eq!(
            surface_blur(&impulse, 1, 0),
            impulse,
            "threshold 0 keeps the impulse"
        );
        let radius1 = surface_blur(&impulse, 1, 255)
            .get(Point::new(2, 2))
            .unwrap()
            .r;
        let radius2 = surface_blur(&impulse, 2, 255)
            .get(Point::new(2, 2))
            .unwrap()
            .r;
        // 255/9 = 28.3 -> 28; 255/25 = 10.2 -> 10.
        assert!((27..=29).contains(&radius1), "radius1 {radius1}");
        assert!((9..=11).contains(&radius2), "radius2 {radius2}");
        assert!(radius2 < radius1);
        // Threshold in between filters partially: a neighbour exactly at
        // threshold distance is included, one byte above is not.
        let mut pair = Surface::new(3, 3, Rgba8::BLACK);
        pair.set(Point::new(2, 1), Rgba8::opaque(10, 10, 10))
            .then_some(())
            .unwrap();
        let included = surface_blur(&pair, 1, 10);
        assert!(
            included.get(Point::new(1, 1)).unwrap().r > 0,
            "threshold == diff includes"
        );
        let excluded = surface_blur(&pair, 1, 9);
        assert_eq!(excluded.get(Point::new(1, 1)).unwrap(), Rgba8::BLACK);
        // Clamps and determinism.
        let pattern = oil_surface(7, 5, 33);
        assert_eq!(surface_blur(&pattern, 0, 32), surface_blur(&pattern, 1, 32));
        assert_eq!(
            surface_blur(&pattern, 100, 32),
            surface_blur(&pattern, 5, 32)
        );
        assert_eq!(surface_blur(&pattern, 2, 64), surface_blur(&pattern, 2, 64));
        // Alpha byte-identical.
        let out = apply_effect(&pattern, &surface_spec(2, 32));
        for (src, dst) in pattern.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
        // 1x1 and empty surfaces.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(surface_blur(&single, 3, 255), single);
        for (w, h) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Surface::transparent(w, h);
            let out = surface_blur(&empty, 2, 32);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn surface_blur_matches_an_independent_mirror() {
        let input = oil_surface(6, 5, 61);
        for (radius, threshold) in [(1u32, 0u8), (1, 16), (2, 40), (3, 255), (5, 8)] {
            let actual = surface_blur(&input, radius, threshold);
            let reference = reference_surface_blur(&input, radius, threshold);
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                assert_eq!(
                    left, right,
                    "surface blur r{radius} t{threshold} pixel {index}"
                );
            }
        }
        assert_eq!(
            apply_effect(&input, &surface_spec(2, 24)),
            surface_blur(&input, 2, 24)
        );
    }

    #[test]
    fn red_eye_removal_reduces_redness_only() {
        // Strong red pixel: redness = 150/255, t = 0.5153, R' ~ 123.
        let surface = Surface::from_pixels(1, 1, vec![Rgba8::new(200, 50, 50, 77)]).unwrap();
        let out = red_eye_removal(&surface, 1.0);
        let pixel = out.get(Point::new(0, 0)).unwrap();
        assert!((122..=124).contains(&pixel.r), "reduced red {pixel:?}");
        assert_eq!(
            (pixel.g, pixel.b, pixel.a),
            (50, 50, 77),
            "G/B/alpha untouched"
        );
        // Half amount halves t: R' ~ 161.
        let half = red_eye_removal(&surface, 0.5)
            .get(Point::new(0, 0))
            .unwrap()
            .r;
        assert!((160..=162).contains(&half), "half amount {half}");
        // Clamps and NaN -> 1.
        assert_eq!(
            red_eye_removal(&surface, 9.0),
            red_eye_removal(&surface, 1.0)
        );
        assert_eq!(
            red_eye_removal(&surface, f32::NAN),
            red_eye_removal(&surface, 1.0)
        );
        // amount 0 is byte-exact identity.
        let pattern = oil_surface(5, 4, 71);
        assert_eq!(apply_effect(&pattern, &red_eye_spec(0.0)), pattern);
        assert_eq!(red_eye_removal(&pattern, -2.0), pattern);

        // Non-red pixels stay untouched: grey, blue-dominant, and just below the
        // 0.15 redness threshold (38/255 = 0.149) vs just above (39/255).
        for pixel in [
            Rgba8::opaque(100, 100, 100),
            Rgba8::opaque(20, 20, 200),
            Rgba8::opaque(138, 100, 100),
        ] {
            let one = Surface::from_pixels(1, 1, vec![pixel]).unwrap();
            assert_eq!(
                red_eye_removal(&one, 1.0),
                one,
                "pixel below threshold {pixel:?}"
            );
        }
        let above = Surface::from_pixels(1, 1, vec![Rgba8::opaque(145, 100, 100)]).unwrap();
        let out = red_eye_removal(&above, 1.0);
        assert!(
            out.get(Point::new(0, 0)).unwrap().r < 145,
            "pixel above threshold changes"
        );
        // Different G/B: replacement is their average.
        let mixed = Surface::from_pixels(1, 1, vec![Rgba8::new(200, 100, 50, 200)]).unwrap();
        let out = red_eye_removal(&mixed, 1.0).get(Point::new(0, 0)).unwrap();
        assert_eq!((out.g, out.b, out.a), (100, 50, 200));
        assert!((163..=165).contains(&out.r), "mixed red {out:?}");
        // Alpha preserved on a pattern, deterministic.
        let out = apply_effect(&pattern, &red_eye_spec(0.8));
        for (src, dst) in pattern.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
        assert_eq!(
            red_eye_removal(&pattern, 0.8),
            red_eye_removal(&pattern, 0.8)
        );
        // Empty and 1x1 surfaces.
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = red_eye_removal(&empty, 1.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }
    // -----------------------------------------------------------------------
    // Fragment Blur and Tile
    // -----------------------------------------------------------------------

    fn fragment_spec(fragments: u32, distance: f32, rotation_degrees: f32) -> EffectSpec {
        EffectSpec::FragmentBlur {
            fragments,
            distance,
            rotation_degrees,
        }
    }

    fn tile_spec(tile_size: u32, intensity: f32, rotation_degrees: f32) -> EffectSpec {
        EffectSpec::Tile {
            tile_size,
            intensity,
            rotation_degrees,
        }
    }

    /// f32 mirror of the fragment blur (same sample order and averaging).
    fn reference_fragment_blur(
        input: &Surface,
        fragments: u32,
        distance: f32,
        rotation_degrees: f32,
    ) -> Surface {
        let fragments = sanitize_fragment_blur_count(fragments);
        let distance = sanitize_fragment_blur_distance(distance);
        let rotation = sanitize_fragment_blur_rotation(rotation_degrees).to_radians();
        let width = input.width();
        let height = input.height();
        let step = std::f32::consts::TAU / fragments as f32;
        let count = fragments as f32 + 1.0;
        let mut out = input.clone();
        for y in 0..height {
            for x in 0..width {
                let original = input.pixels()[y as usize * width as usize + x as usize].to_f32();
                let mut sum = original;
                for fragment in 0..fragments {
                    let angle = rotation + step * fragment as f32;
                    let (sin, cos) = angle.sin_cos();
                    let sample = sample_nearest_clamped(
                        input,
                        x as f32 + cos * distance,
                        y as f32 + sin * distance,
                    )
                    .to_f32();
                    for channel in 0..4 {
                        sum[channel] += sample[channel];
                    }
                }
                out.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::from_f32([
                        sum[0] / count,
                        sum[1] / count,
                        sum[2] / count,
                        sum[3] / count,
                    ]),
                );
            }
        }
        out
    }

    /// f32 mirror of the tile displacement.
    fn reference_tile(
        input: &Surface,
        tile_size: u32,
        intensity: f32,
        rotation_degrees: f32,
    ) -> Surface {
        let tile_size = sanitize_tile_size(tile_size);
        let intensity = sanitize_tile_intensity(intensity);
        let rotation = sanitize_tile_rotation(rotation_degrees).to_radians();
        let scale = std::f32::consts::PI / tile_size as f32;
        let (sin_theta, cos_theta) = rotation.sin_cos();
        let sign = if intensity < 0.0 { -1.0 } else { 1.0 };
        let strength = intensity * intensity / 10.0 * sign;
        let width = input.width();
        let height = input.height();
        let mut out = input.clone();
        for y in 0..height {
            for x in 0..width {
                let xf = x as f32;
                let yf = y as f32;
                let offset_x = strength * ((xf * cos_theta + yf * sin_theta) * scale).sin();
                let offset_y = strength * ((-xf * sin_theta + yf * cos_theta) * scale).sin();
                out.set(
                    Point::new(x as i32, y as i32),
                    sample_nearest_clamped(input, xf + offset_x, yf + offset_y),
                );
            }
        }
        out
    }

    #[test]
    fn fragment_tile_metadata_modes_and_serde() {
        assert_eq!(fragment_spec(8, 8.0, 0.0).label(), "Fragment Blur");
        assert_eq!(fragment_spec(8, 8.0, 0.0).mode_id(), 39);
        assert_eq!(tile_spec(40, 8.0, 30.0).label(), "Tile");
        assert_eq!(tile_spec(40, 8.0, 30.0).mode_id(), 40);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(39),
            Some(fragment_spec(
                FRAGMENT_BLUR_DEFAULT_FRAGMENTS,
                FRAGMENT_BLUR_DEFAULT_DISTANCE,
                FRAGMENT_BLUR_DEFAULT_ROTATION
            ))
        );
        assert_eq!(
            EffectSpec::from_mode_id(40),
            Some(tile_spec(
                TILE_DEFAULT_SIZE,
                TILE_DEFAULT_INTENSITY,
                TILE_DEFAULT_ROTATION
            ))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        // Sanitizing.
        assert_eq!(sanitize_fragment_blur_count(0), 2);
        assert_eq!(sanitize_fragment_blur_count(1), 2);
        assert_eq!(sanitize_fragment_blur_count(1000), 50);
        assert_eq!(sanitize_fragment_blur_distance(f32::NAN), 8.0);
        assert_eq!(sanitize_fragment_blur_distance(-3.0), 0.0);
        assert_eq!(sanitize_fragment_blur_distance(1000.0), 100.0);
        assert_eq!(sanitize_fragment_blur_rotation(f32::NAN), 0.0);
        assert_eq!(sanitize_fragment_blur_rotation(1000.0), 360.0);
        assert_eq!(sanitize_tile_size(0), 40, "0 -> default 40");
        assert_eq!(sanitize_tile_size(1), 2);
        assert_eq!(sanitize_tile_size(1000), 200);
        assert_eq!(sanitize_tile_intensity(f32::NAN), 8.0);
        assert_eq!(sanitize_tile_intensity(-100.0), -20.0);
        assert_eq!(sanitize_tile_intensity(100.0), 20.0);
        assert_eq!(sanitize_tile_rotation(f32::NAN), 30.0);
        assert_eq!(sanitize_tile_rotation(-100.0), -45.0);
        assert_eq!(sanitize_tile_rotation(100.0), 45.0);
        // Identity rules.
        assert!(fragment_spec(8, 0.0, 45.0).is_identity());
        assert!(!fragment_spec(8, 0.1, 45.0).is_identity());
        assert!(!fragment_spec(8, f32::NAN, 45.0).is_identity(), "NaN -> 8");
        assert!(tile_spec(40, 0.0, 30.0).is_identity());
        assert!(!tile_spec(40, 1.0, 30.0).is_identity());
        assert!(!tile_spec(40, f32::NAN, 30.0).is_identity(), "NaN -> 8");
        // Serde.
        assert_eq!(
            serde_json::to_string(&fragment_spec(6, 12.5, 90.0)).unwrap(),
            "{\"fragment_blur\":{\"fragments\":6,\"distance\":12.5,\"rotation_degrees\":90.0}}"
        );
        assert_eq!(
            serde_json::to_string(&tile_spec(64, -4.0, -15.0)).unwrap(),
            "{\"tile\":{\"tile_size\":64,\"intensity\":-4.0,\"rotation_degrees\":-15.0}}"
        );
        let json = serde_json::to_string(&tile_spec(64, -4.0, -15.0)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            tile_spec(64, -4.0, -15.0)
        );
        // Not pointwise: helper is the identity.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &fragment_spec(8, 8.0, 0.0)),
            pixel(1, 2, 3, 4)
        );
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &tile_spec(40, 8.0, 30.0)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn fragment_tile_identity_flat_and_small_surfaces() {
        let pattern = oil_surface(7, 5, 81);
        // Identity cases are byte-exact.
        assert_eq!(
            apply_effect(&pattern, &fragment_spec(8, 0.0, 45.0)),
            pattern
        );
        assert_eq!(apply_effect(&pattern, &tile_spec(40, 0.0, 30.0)), pattern);
        // Flat images stay unchanged for both effects.
        for color in [
            Rgba8::WHITE,
            Rgba8::opaque(64, 128, 192),
            Rgba8::TRANSPARENT,
        ] {
            let flat = Surface::new(5, 4, color);
            for (fragments, distance, rotation) in [(2u32, 8.0f32, 0.0f32), (5, 3.0, 45.0)] {
                assert_eq!(
                    fragment_blur(&flat, fragments, distance, rotation),
                    flat,
                    "fragment flat {color:?}"
                );
            }
            for (size, intensity, rotation) in [(2u32, 8.0f32, 0.0f32), (40, -12.0, 30.0)] {
                assert_eq!(
                    tile(&flat, size, intensity, rotation),
                    flat,
                    "tile flat {color:?}"
                );
            }
        }
        // 1x1 surfaces are unchanged (all samples hit the only pixel).
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(fragment_blur(&single, 5, 10.0, 45.0), single);
        assert_eq!(tile(&single, 40, 8.0, 30.0), single);
        // 0 sizes.
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            for out in [
                fragment_blur(&empty, 4, 8.0, 0.0),
                tile(&empty, 40, 8.0, 30.0),
            ] {
                assert_eq!(out.size(), empty.size());
                assert!(out.pixels().is_empty());
            }
        }
    }

    #[test]
    fn fragment_blur_averages_original_and_copies() {
        // 9x9 black with a red centre.
        let mut surface = Surface::new(9, 9, Rgba8::BLACK);
        surface
            .set(Point::new(4, 4), Rgba8::RED)
            .then_some(())
            .unwrap();
        // 2 fragments at rotation 0: offsets (+2,0) and (-2,0) -> both black.
        let two = fragment_blur(&surface, 2, 2.0, 0.0);
        assert_eq!(two, apply_effect(&surface, &fragment_spec(2, 2.0, 0.0)));
        assert_eq!(
            two.get(Point::new(4, 4)).unwrap(),
            Rgba8::new(85, 0, 0, 255),
            "255/3 = 85"
        );
        // 4 fragments: offsets at 0/90/180/270 degrees -> four black neighbours.
        let four = fragment_blur(&surface, 4, 2.0, 0.0);
        assert_eq!(
            four.get(Point::new(4, 4)).unwrap(),
            Rgba8::new(51, 0, 0, 255),
            "255/5 = 51"
        );
        // Distance and rotation change the sampled pixels.
        let pattern = oil_surface(9, 7, 13);
        assert_ne!(
            fragment_blur(&pattern, 6, 2.0, 0.0),
            fragment_blur(&pattern, 6, 4.0, 0.0)
        );
        assert_ne!(
            fragment_blur(&pattern, 6, 3.0, 0.0),
            fragment_blur(&pattern, 6, 3.0, 45.0)
        );
        assert_eq!(
            fragment_blur(&pattern, 6, 3.0, 30.0),
            fragment_blur(&pattern, 6, 3.0, 30.0)
        );
        // Fragment count influences the average (clamped 0 -> 2, 1000 -> 50).
        assert_eq!(
            fragment_blur(&pattern, 0, 3.0, 15.0),
            fragment_blur(&pattern, 2, 3.0, 15.0)
        );
        assert_eq!(
            fragment_blur(&pattern, 1000, 3.0, 15.0),
            fragment_blur(&pattern, 50, 3.0, 15.0)
        );
        assert_eq!(
            fragment_blur(&pattern, 5, 1000.0, 15.0),
            fragment_blur(&pattern, 5, 100.0, 15.0)
        );
        assert_eq!(
            fragment_blur(&pattern, 5, 3.0, f32::NAN),
            fragment_blur(&pattern, 5, 3.0, 0.0)
        );
        assert_eq!(
            fragment_blur(&pattern, 5, 3.0, 1000.0),
            fragment_blur(&pattern, 5, 3.0, 360.0)
        );
        // Alpha is averaged (compose exception).
        let mut alpha_pattern = Surface::transparent(5, 5);
        for y in 0..5 {
            for x in 0..5 {
                alpha_pattern.set(
                    Point::new(x, y),
                    Rgba8::new(200, 100, 50, if (x + y) % 2 == 0 { 0 } else { 255 }),
                );
            }
        }
        let out = fragment_blur(&alpha_pattern, 4, 2.0, 0.0);
        assert!(
            out.pixels().iter().any(|p| p.a > 0 && p.a < 255),
            "alpha is averaged"
        );
    }

    #[test]
    fn fragment_blur_matches_an_independent_mirror() {
        let input = oil_surface(6, 5, 29);
        for (fragments, distance, rotation) in [
            (2u32, 4.5f32, 30.0f32),
            (3, 2.0, 0.0),
            (5, 7.25, 120.0),
            (8, 1.0, 200.0),
            (50, 3.0, 359.0),
        ] {
            let actual = fragment_blur(&input, fragments, distance, rotation);
            let reference = reference_fragment_blur(&input, fragments, distance, rotation);
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                assert_eq!(
                    left, right,
                    "fragment {fragments} d{distance} r{rotation} pixel {index}"
                );
            }
        }
    }

    #[test]
    fn tile_displacement_matches_the_pinta_formula() {
        let input = oil_surface(7, 5, 37);
        // Reference mirror and parameter sensitivity.
        for (size, intensity, rotation) in [
            (40u32, 8.0f32, 30.0f32),
            (10, 8.0, 0.0),
            (2, 20.0, 0.0),
            (64, -12.0, -15.0),
            (200, 0.5, 45.0),
        ] {
            let actual = tile(&input, size, intensity, rotation);
            let reference = reference_tile(&input, size, intensity, rotation);
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                assert_eq!(
                    left, right,
                    "tile size{size} i{intensity} r{rotation} pixel {index}"
                );
            }
        }
        // Positive vs negative intensity displace in opposite directions.
        let positive = tile(&input, 40, 8.0, 0.0);
        let negative = tile(&input, 40, -8.0, 0.0);
        assert_ne!(positive, negative);
        // Rotation and tile size change the result; determinism holds.
        assert_ne!(tile(&input, 40, 8.0, 0.0), tile(&input, 40, 8.0, 30.0));
        assert_ne!(tile(&input, 40, 8.0, 0.0), tile(&input, 20, 8.0, 0.0));
        assert_eq!(tile(&input, 40, 8.0, 30.0), tile(&input, 40, 8.0, 30.0));
        // Clamps: tile 0 == default 40, 1000 == 200; intensity NaN == 8;
        // rotation 100 == 45.
        assert_eq!(tile(&input, 0, 8.0, 30.0), tile(&input, 40, 8.0, 30.0));
        assert_eq!(tile(&input, 1000, 8.0, 30.0), tile(&input, 200, 8.0, 30.0));
        assert_eq!(
            tile(&input, 40, f32::NAN, 30.0),
            tile(&input, 40, 8.0, 30.0)
        );
        assert_eq!(tile(&input, 40, 100.0, 30.0), tile(&input, 40, 20.0, 30.0));
        assert_eq!(tile(&input, 40, 8.0, f32::NAN), tile(&input, 40, 8.0, 30.0));
        assert_eq!(tile(&input, 40, 8.0, 100.0), tile(&input, 40, 8.0, 45.0));
        // The sampled alpha is written (nearest sampling can move alpha).
        let mut alpha_pattern = Surface::transparent(6, 6);
        for y in 0..6 {
            for x in 0..6 {
                alpha_pattern.set(
                    Point::new(x, y),
                    Rgba8::new((x * 30) as u8, (y * 30) as u8, 10, (x * 40) as u8),
                );
            }
        }
        let out = tile(&alpha_pattern, 10, 8.0, 20.0);
        assert_eq!(out.size(), alpha_pattern.size());
        assert_ne!(out, alpha_pattern);
        // Dispatch matches the helper.
        assert_eq!(
            apply_effect(&input, &tile_spec(40, 8.0, 30.0)),
            tile(&input, 40, 8.0, 30.0)
        );
    }
    // -----------------------------------------------------------------------
    // Color Balance and Highlights & Shadows
    // -----------------------------------------------------------------------

    fn balance_spec(cyan_red: f32, magenta_green: f32, yellow_blue: f32) -> EffectSpec {
        EffectSpec::ColorBalance {
            cyan_red,
            magenta_green,
            yellow_blue,
        }
    }

    fn highlights_spec(highlights: f32, shadows: f32) -> EffectSpec {
        EffectSpec::HighlightsShadows {
            highlights,
            shadows,
        }
    }

    #[test]
    fn color_balance_metadata_mode_and_serde() {
        assert_eq!(balance_spec(0.1, 0.2, -0.3).label(), "Color Balance");
        assert_eq!(balance_spec(0.1, 0.2, -0.3).mode_id(), 41);
        assert_eq!(highlights_spec(0.1, -0.2).label(), "Highlights & Shadows");
        assert_eq!(highlights_spec(0.1, -0.2).mode_id(), 42);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(41),
            Some(balance_spec(0.0, 0.0, 0.0))
        );
        assert_eq!(
            EffectSpec::from_mode_id(42),
            Some(highlights_spec(0.0, 0.0))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        // Sanitizing: [-1, 1], NaN -> 0 (both effects).
        assert_eq!(
            balance_spec(f32::NAN, 5.0, -5.0).sanitized(),
            balance_spec(0.0, 1.0, -1.0)
        );
        assert_eq!(
            highlights_spec(f32::NAN, f32::NAN).sanitized(),
            highlights_spec(0.0, 0.0)
        );
        // Identity: all components zero (NaN -> 0 is identity too).
        assert!(balance_spec(0.0, 0.0, 0.0).is_identity());
        assert!(balance_spec(f32::NAN, 0.0, 0.0).is_identity());
        assert!(!balance_spec(0.0, 0.1, 0.0).is_identity());
        assert!(highlights_spec(0.0, 0.0).is_identity());
        assert!(highlights_spec(f32::NAN, f32::NAN).is_identity());
        assert!(!highlights_spec(0.1, 0.0).is_identity());
        // Serde.
        assert_eq!(
            serde_json::to_string(&balance_spec(0.5, -0.25, 0.75)).unwrap(),
            "{\"color_balance\":{\"cyan_red\":0.5,\"magenta_green\":-0.25,\"yellow_blue\":0.75}}"
        );
        assert_eq!(
            serde_json::to_string(&highlights_spec(0.5, -0.25)).unwrap(),
            "{\"highlights_shadows\":{\"highlights\":0.5,\"shadows\":-0.25}}"
        );
        let json = serde_json::to_string(&balance_spec(0.5, -0.25, 0.75)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            balance_spec(0.5, -0.25, 0.75)
        );
        // Pointwise helpers agree with apply_effect_pixel.
        let pixel = Rgba8::new(200, 100, 50, 77);
        let one = Surface::from_pixels(1, 1, vec![pixel]).unwrap();
        assert_eq!(
            apply_effect_pixel(pixel, &balance_spec(0.5, -0.25, 0.75)),
            color_balance(&one, 0.5, -0.25, 0.75)
                .get(Point::new(0, 0))
                .unwrap()
        );
        assert_eq!(
            apply_effect_pixel(pixel, &highlights_spec(0.5, -0.25)),
            highlights_shadows(&one, 0.5, -0.25)
                .get(Point::new(0, 0))
                .unwrap()
        );
    }

    #[test]
    fn color_balance_adds_per_channel_offsets() {
        // Black + full positive components: +0.2 per channel -> 51.
        let black = Surface::new(3, 2, Rgba8::BLACK);
        let red = color_balance(&black, 1.0, 0.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!((red.r, red.g, red.b), (51, 0, 0));
        let green = color_balance(&black, 0.0, 1.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!((green.r, green.g, green.b), (0, 51, 0));
        let blue = color_balance(&black, 0.0, 0.0, 1.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!((blue.r, blue.g, blue.b), (0, 0, 51));
        // Mid grey 128 -> 179 / 77 for +1 / -1.
        let grey = Surface::new(2, 2, Rgba8::opaque(128, 128, 128));
        let brighter = color_balance(&grey, 1.0, 1.0, 1.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!((brighter.r, brighter.g, brighter.b), (179, 179, 179));
        let darker = color_balance(&grey, -1.0, -1.0, -1.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!((darker.r, darker.g, darker.b), (77, 77, 77));
        // Clamping: white + positive stays white, black - negative stays black.
        let white = Surface::new(2, 2, Rgba8::WHITE);
        let out = color_balance(&white, 1.0, 1.0, 1.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!(out, Rgba8::WHITE);
        let out = color_balance(&black, -1.0, -1.0, -1.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!(out, Rgba8::BLACK);
        // Alpha preserved, identity byte-exact.
        let pattern = oil_surface(6, 4, 19);
        let out = apply_effect(&pattern, &balance_spec(0.5, -0.25, 0.75));
        for (src, dst) in pattern.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
        assert_eq!(
            apply_effect(&pattern, &balance_spec(0.0, 0.0, 0.0)),
            pattern
        );
        // Clamps and NaN.
        assert_eq!(
            color_balance(&pattern, 9.0, 0.0, 0.0),
            color_balance(&pattern, 1.0, 0.0, 0.0)
        );
        assert_eq!(
            apply_effect(&pattern, &balance_spec(f32::NAN, f32::NAN, f32::NAN)),
            pattern
        );
        // 1x1 and 0 sizes.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(
            apply_effect(&single, &balance_spec(0.5, 0.5, 0.5)),
            color_balance(&single, 0.5, 0.5, 0.5)
        );
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = color_balance(&empty, 0.5, 0.5, 0.5);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn highlights_shadows_use_rec601_luma() {
        // Black: shadows lift by +0.5 -> 128; highlights barely affect it.
        let black = Surface::from_pixels(1, 1, vec![Rgba8::BLACK]).unwrap();
        let lifted = highlights_shadows(&black, 0.0, 1.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!((lifted.r, lifted.g, lifted.b), (128, 128, 128));
        let untouched = highlights_shadows(&black, 1.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!(untouched, Rgba8::BLACK);
        // White: highlights darken by -0.5 -> 128; shadows leave it alone.
        let white = Surface::from_pixels(1, 1, vec![Rgba8::WHITE]).unwrap();
        let darker = highlights_shadows(&white, 1.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!((darker.r, darker.g, darker.b), (128, 128, 128));
        let untouched = highlights_shadows(&white, 0.0, 1.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!(untouched, Rgba8::WHITE);
        // Mid grey: luma 0.50196 -> shadows +1 gives ~160, highlights +1 ~96.
        let grey = Surface::from_pixels(1, 1, vec![Rgba8::opaque(128, 128, 128)]).unwrap();
        let lifted = highlights_shadows(&grey, 0.0, 1.0)
            .get(Point::new(0, 0))
            .unwrap()
            .r;
        let damped = highlights_shadows(&grey, 1.0, 0.0)
            .get(Point::new(0, 0))
            .unwrap()
            .r;
        assert!((159..=161).contains(&lifted), "shadows grey {lifted}");
        assert!((95..=97).contains(&damped), "highlights grey {damped}");
        // The delta is applied uniformly to R/G/B (preserves the channel ratios
        // only additively).
        let colour = Surface::from_pixels(1, 1, vec![Rgba8::opaque(200, 100, 50)]).unwrap();
        let out = highlights_shadows(&colour, 0.0, 1.0)
            .get(Point::new(0, 0))
            .unwrap();
        assert_eq!(out.r.wrapping_sub(200), out.g.wrapping_sub(100));
        assert_eq!(out.g.wrapping_sub(100), out.b.wrapping_sub(50));
        // Alpha preserved, identity byte-exact, clamps and NaN.
        let pattern = oil_surface(6, 4, 23);
        let out = apply_effect(&pattern, &highlights_spec(0.5, -0.25));
        for (src, dst) in pattern.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a);
        }
        assert_eq!(apply_effect(&pattern, &highlights_spec(0.0, 0.0)), pattern);
        assert_eq!(
            apply_effect(&pattern, &highlights_spec(f32::NAN, f32::NAN)),
            pattern
        );
        assert_eq!(
            highlights_shadows(&pattern, 9.0, 0.0),
            highlights_shadows(&pattern, 1.0, 0.0)
        );
        // 1x1 and 0 sizes.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(
            apply_effect(&single, &highlights_spec(0.5, 0.5)),
            highlights_shadows(&single, 0.5, 0.5)
        );
        for (w, h) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Surface::transparent(w, h);
            let out = highlights_shadows(&empty, 0.5, -0.5);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn highlights_shadows_scale_with_luma_non_linearly() {
        // Grayscale ramp 0, 64, 128, 192, 255: shadows lift dark tones more than
        // bright ones; highlights dampen bright tones more than dark ones.
        let ramp = Surface::from_pixels(
            5,
            1,
            [0u8, 64, 128, 192, 255]
                .into_iter()
                .map(|value| Rgba8::opaque(value, value, value))
                .collect(),
        )
        .unwrap();
        let lifted = highlights_shadows(&ramp, 0.0, 1.0);
        let diffs: Vec<i32> = lifted
            .pixels()
            .iter()
            .enumerate()
            .map(|(index, pixel)| i32::from(pixel.r) - i32::from([0u8, 64, 128, 192, 255][index]))
            .collect();
        assert!(diffs[0] > diffs[1] && diffs[1] > diffs[2], "{diffs:?}");
        assert!(diffs[2] > 0);
        assert!(diffs[4] < 5, "bright is barely lifted: {diffs:?}");
        let damped = highlights_shadows(&ramp, 1.0, 0.0);
        let diffs: Vec<i32> = damped
            .pixels()
            .iter()
            .enumerate()
            .map(|(index, pixel)| i32::from(pixel.r) - i32::from([0u8, 64, 128, 192, 255][index]))
            .collect();
        assert!(diffs[3] < diffs[2] && diffs[2] < diffs[1], "{diffs:?}");
        assert!(diffs[3] < 0);
        assert!(diffs[0] == 0, "black is not damped: {diffs:?}");
        // Combined parameters partially cancel on mid tones.
        let combined = highlights_shadows(&ramp, 1.0, 1.0);
        assert_eq!(combined.size(), ramp.size());
    }
    // -----------------------------------------------------------------------
    // Julia Fractal and Mandelbrot
    // -----------------------------------------------------------------------

    fn julia_spec(zoom: f32, angle_degrees: f32, iterations: u32) -> EffectSpec {
        EffectSpec::JuliaFractal {
            zoom,
            angle_degrees,
            iterations,
        }
    }

    fn mandelbrot_spec(zoom: f32, center_x: f32, center_y: f32) -> EffectSpec {
        EffectSpec::Mandelbrot {
            zoom,
            center_x,
            center_y,
        }
    }

    #[test]
    fn fractal_metadata_modes_and_serde() {
        assert_eq!(julia_spec(1.0, 45.0, 64).label(), "Julia Fractal");
        assert_eq!(julia_spec(1.0, 45.0, 64).mode_id(), 43);
        assert_eq!(mandelbrot_spec(1.0, -0.5, 0.0).label(), "Mandelbrot");
        assert_eq!(mandelbrot_spec(1.0, -0.5, 0.0).mode_id(), 44);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(43),
            Some(julia_spec(
                FRACTAL_DEFAULT_ZOOM,
                JULIA_DEFAULT_ANGLE,
                JULIA_DEFAULT_ITERATIONS
            ))
        );
        assert_eq!(
            EffectSpec::from_mode_id(44),
            Some(mandelbrot_spec(
                FRACTAL_DEFAULT_ZOOM,
                MANDELBROT_DEFAULT_CENTER_X,
                MANDELBROT_DEFAULT_CENTER_Y
            ))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        // Sanitizing.
        assert_eq!(sanitize_fractal_zoom(f32::NAN), 1.0);
        assert_eq!(sanitize_fractal_zoom(0.0), 0.1);
        assert_eq!(sanitize_fractal_zoom(100.0), 8.0);
        assert_eq!(sanitize_julia_angle(f32::NAN), 45.0);
        assert_eq!(sanitize_julia_angle(1000.0), 360.0);
        assert_eq!(sanitize_julia_iterations(0), 64);
        assert_eq!(sanitize_julia_iterations(1), 16);
        assert_eq!(sanitize_julia_iterations(1000), 256);
        assert_eq!(sanitize_mandelbrot_center_x(f32::NAN), -0.5);
        assert_eq!(sanitize_mandelbrot_center_y(f32::NAN), 0.0);
        assert_eq!(sanitize_mandelbrot_center_x(-100.0), -2.5);
        assert_eq!(sanitize_mandelbrot_center_y(100.0), 2.5);
        // `sanitized()` clamps the fractal specs as well.
        assert_eq!(
            julia_spec(f32::NAN, f32::NAN, 0).sanitized(),
            julia_spec(
                FRACTAL_DEFAULT_ZOOM,
                JULIA_DEFAULT_ANGLE,
                JULIA_DEFAULT_ITERATIONS
            )
        );
        assert_eq!(
            julia_spec(100.0, 1000.0, 1000).sanitized(),
            julia_spec(FRACTAL_MAX_ZOOM, 360.0, JULIA_MAX_ITERATIONS)
        );
        assert_eq!(
            mandelbrot_spec(f32::NAN, f32::NAN, f32::NAN).sanitized(),
            mandelbrot_spec(
                FRACTAL_DEFAULT_ZOOM,
                MANDELBROT_DEFAULT_CENTER_X,
                MANDELBROT_DEFAULT_CENTER_Y
            )
        );
        assert_eq!(
            mandelbrot_spec(-5.0, 100.0, -100.0).sanitized(),
            mandelbrot_spec(FRACTAL_MIN_ZOOM, 2.5, -2.5)
        );
        // Never parameter identities.
        assert!(!julia_spec(1.0, 45.0, 64).is_identity());
        assert!(!mandelbrot_spec(1.0, -0.5, 0.0).is_identity());
        // Serde.
        assert_eq!(
            serde_json::to_string(&julia_spec(2.5, 120.0, 200)).unwrap(),
            "{\"julia_fractal\":{\"zoom\":2.5,\"angle_degrees\":120.0,\"iterations\":200}}"
        );
        assert_eq!(
            serde_json::to_string(&mandelbrot_spec(0.5, -1.25, 0.75)).unwrap(),
            "{\"mandelbrot\":{\"zoom\":0.5,\"center_x\":-1.25,\"center_y\":0.75}}"
        );
        let json = serde_json::to_string(&julia_spec(2.5, 120.0, 200)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            julia_spec(2.5, 120.0, 200)
        );
        // Not pointwise.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &julia_spec(1.0, 45.0, 64)),
            pixel(1, 2, 3, 4)
        );
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &mandelbrot_spec(1.0, -0.5, 0.0)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn mandelbrot_known_escape_points() {
        // A 1x1 surface makes `c` exactly the requested centre.
        let probe = |center_x: f32, center_y: f32| {
            let input = Surface::new(1, 1, Rgba8::WHITE);
            mandelbrot(&input, 1.0, center_x, center_y)
                .get(Point::new(0, 0))
                .unwrap()
                .r
        };
        // Inside the set -> never escapes -> grey 255 (128/128 * 255).
        assert_eq!(probe(-0.5, 0.0), 255);
        assert_eq!(probe(0.0, 0.0), 255);
        // z=2 is a fixed point of z^2 - 2, so it never escapes either.
        assert_eq!(probe(-2.0, 0.0), 255);
        // c=2.5 escapes on the first iteration -> 1/128*255 = 1.99 -> 2.
        assert_eq!(probe(2.5, 0.0), 2);
        // c=1.5: z1=1.5, z2=3.75 -> escape on the second iteration -> 2/128*255 = 4.
        assert_eq!(probe(1.5, 0.0), 4);
        // c=0.5: escapes on the fifth iteration -> 5/128*255 = 9.96 -> 10.
        assert_eq!(probe(0.5, 0.0), 10);
        // Clamps: zoom and centre are sanitized identically inside the helper.
        assert_eq!(
            mandelbrot(&Surface::new(1, 1, Rgba8::WHITE), 100.0, 0.5, 0.0),
            mandelbrot(&Surface::new(1, 1, Rgba8::WHITE), 8.0, 0.5, 0.0)
        );
        assert_eq!(
            mandelbrot(&Surface::new(1, 1, Rgba8::WHITE), f32::NAN, 0.5, 0.0),
            mandelbrot(&Surface::new(1, 1, Rgba8::WHITE), 1.0, 0.5, 0.0)
        );
    }

    #[test]
    fn julia_center_mapping_and_parameters() {
        // The centre pixel always maps to z0 = 0, independent of zoom.
        let mut input = Surface::new(9, 7, Rgba8::WHITE);
        input
            .set(Point::new(4, 3), Rgba8::WHITE)
            .then_some(())
            .unwrap();
        let centre = Point::new(4, 3);
        let a = julia_fractal(&input, 1.0, 30.0, 64);
        let b = julia_fractal(&input, 4.0, 30.0, 64);
        assert_eq!(
            a.get(centre),
            b.get(centre),
            "centre z0 = 0 regardless of zoom"
        );
        // Zoom and angle change the off-centre pixels.
        assert_ne!(a, b);
        let c = julia_fractal(&input, 1.0, 120.0, 64);
        assert_ne!(a, c);
        // Determinism and grey output.
        assert_eq!(julia_fractal(&input, 1.0, 30.0, 64), a);
        for pixel in a.pixels() {
            assert_eq!(pixel.r, pixel.g);
            assert_eq!(pixel.g, pixel.b);
        }
        // Iteration count changes the grey levels but stays in range.
        for iterations in [16u32, 64, 256] {
            let out = julia_fractal(&input, 1.0, 30.0, iterations);
            assert_eq!(out.size(), input.size());
        }
        assert_ne!(
            julia_fractal(&input, 1.0, 30.0, 16),
            julia_fractal(&input, 1.0, 30.0, 256)
        );
        // Clamps.
        assert_eq!(
            julia_fractal(&input, 100.0, 30.0, 64),
            julia_fractal(&input, 8.0, 30.0, 64)
        );
        assert_eq!(
            julia_fractal(&input, 1.0, f32::NAN, 64),
            julia_fractal(&input, 1.0, 45.0, 64)
        );
        assert_eq!(
            julia_fractal(&input, 1.0, 30.0, 0),
            julia_fractal(&input, 1.0, 30.0, 64)
        );
    }

    #[test]
    fn fractal_alpha_determinism_and_input_independence() {
        // Alpha is copied from the source pixel; input RGB is irrelevant.
        let mut alpha_input = Surface::transparent(6, 5);
        for y in 0..5 {
            for x in 0..6 {
                alpha_input.set(
                    Point::new(x, y),
                    Rgba8::new((x * 30) as u8, (y * 40) as u8, 10, (x * 20 + y * 10) as u8),
                );
            }
        }
        let mut black_input = Surface::new(6, 5, Rgba8::BLACK);
        for y in 0..5 {
            for x in 0..6 {
                black_input.set(
                    Point::new(x, y),
                    Rgba8::new(0, 0, 0, alpha_input.get(Point::new(x, y)).unwrap().a),
                );
            }
        }
        let a = julia_fractal(&alpha_input, 1.5, 60.0, 64);
        let b = julia_fractal(&black_input, 1.5, 60.0, 64);
        for (index, (left, right)) in a.pixels().iter().zip(b.pixels()).enumerate() {
            assert_eq!(
                (left.r, left.g, left.b),
                (right.r, right.g, right.b),
                "pixel {index}"
            );
            assert_eq!(left.a, right.a);
        }
        for (src, dst) in alpha_input.pixels().iter().zip(a.pixels()) {
            assert_eq!(src.a, dst.a, "alpha byte-identical");
        }
        // Mandelbrot too, and deterministic.
        let m1 = mandelbrot(&alpha_input, 1.0, -0.5, 0.0);
        let m2 = mandelbrot(&black_input, 1.0, -0.5, 0.0);
        for (left, right) in m1.pixels().iter().zip(m2.pixels()) {
            assert_eq!((left.r, left.g, left.b), (right.r, right.g, right.b));
        }
        for (src, dst) in alpha_input.pixels().iter().zip(m1.pixels()) {
            assert_eq!(src.a, dst.a);
        }
        assert_eq!(mandelbrot(&alpha_input, 1.0, -0.5, 0.0), m1);
        // Dispatch matches the helpers; empty surfaces are safe.
        assert_eq!(apply_effect(&alpha_input, &julia_spec(1.5, 60.0, 64)), a);
        assert_eq!(
            apply_effect(&alpha_input, &mandelbrot_spec(1.0, -0.5, 0.0)),
            m1
        );
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = julia_fractal(&empty, 1.0, 45.0, 64);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
            let out = mandelbrot(&empty, 1.0, -0.5, 0.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
        // 1x1 surfaces are deterministic.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        let out = julia_fractal(&single, 1.0, 45.0, 64);
        assert_eq!(out.get(Point::new(0, 0)).unwrap().a, 77);
        assert_eq!(julia_fractal(&single, 1.0, 45.0, 64), out);
    }

    // -----------------------------------------------------------------------
    // Lens and Dents
    // -----------------------------------------------------------------------

    fn lens_spec(amount: f32) -> EffectSpec {
        EffectSpec::Lens { amount }
    }

    fn dents_spec(scale: f32, depth: f32) -> EffectSpec {
        EffectSpec::Dents { scale, depth }
    }

    /// f32 mirror of the lens inverse radial mapping.
    fn reference_lens(input: &Surface, amount: f32) -> Surface {
        let amount = sanitize_lens_amount(amount);
        let width = input.width();
        let height = input.height();
        let mut out = input.clone();
        if input.is_empty() || amount == 0.0 || (width <= 1 && height <= 1) {
            return out;
        }
        let centre_x = (width as f32 - 1.0) / 2.0;
        let centre_y = (height as f32 - 1.0) / 2.0;
        let half_diag = (centre_x * centre_x + centre_y * centre_y).sqrt();
        for y in 0..height {
            for x in 0..width {
                let vx = x as f32 - centre_x;
                let vy = y as f32 - centre_y;
                let radius = (vx * vx + vy * vy).sqrt() / half_diag;
                let factor = if radius <= 0.0 {
                    1.0
                } else {
                    (radius / (1.0 + amount * (1.0 - radius))) / radius
                };
                out.set(
                    Point::new(x as i32, y as i32),
                    sample_nearest_clamped(input, centre_x + vx * factor, centre_y + vy * factor),
                );
            }
        }
        out
    }

    /// f32 mirror of the dents Clouds-noise displacement.
    fn reference_dents(input: &Surface, scale: f32, depth: f32) -> Surface {
        let scale = sanitize_dents_scale(scale);
        let depth = sanitize_dents_depth(depth);
        let width = input.width();
        let height = input.height();
        let mut out = input.clone();
        for y in 0..height {
            for x in 0..width {
                let noise_x = clouds_value(x, y, scale, DENTS_SEED_X);
                let noise_y = clouds_value(x, y, scale, DENTS_SEED_Y);
                let offset_x = depth * (noise_x - 0.5);
                let offset_y = depth * (noise_y - 0.5);
                out.set(
                    Point::new(x as i32, y as i32),
                    sample_nearest_clamped(input, x as f32 + offset_x, y as f32 + offset_y),
                );
            }
        }
        out
    }

    #[test]
    fn lens_dents_metadata_modes_and_serde() {
        assert_eq!(lens_spec(0.5).label(), "Lens");
        assert_eq!(lens_spec(0.5).mode_id(), 45);
        assert_eq!(dents_spec(32.0, 4.0).label(), "Dents");
        assert_eq!(dents_spec(32.0, 4.0).mode_id(), 46);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(45),
            Some(EffectSpec::Lens { amount: 0.0 })
        );
        assert_eq!(
            EffectSpec::from_mode_id(46),
            Some(dents_spec(DENTS_DEFAULT_SCALE, DENTS_DEFAULT_DEPTH))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        // Sanitizing.
        assert_eq!(sanitize_lens_amount(f32::NAN), 0.0);
        assert_eq!(sanitize_lens_amount(-100.0), -1.0);
        assert_eq!(sanitize_lens_amount(100.0), 1.0);
        assert_eq!(sanitize_dents_scale(f32::NAN), 32.0);
        assert_eq!(sanitize_dents_scale(0.0), 4.0);
        assert_eq!(sanitize_dents_scale(1000.0), 256.0);
        assert_eq!(sanitize_dents_depth(f32::NAN), 4.0);
        assert_eq!(sanitize_dents_depth(-5.0), 0.0);
        assert_eq!(sanitize_dents_depth(100.0), 32.0);
        // Identity rules.
        assert!(lens_spec(0.0).is_identity());
        assert!(!lens_spec(0.1).is_identity());
        assert!(lens_spec(f32::NAN).is_identity(), "NaN -> 0");
        assert!(dents_spec(32.0, 0.0).is_identity());
        assert!(!dents_spec(32.0, 0.1).is_identity());
        assert!(!dents_spec(32.0, f32::NAN).is_identity(), "NaN -> 4");
        // Serde.
        assert_eq!(
            serde_json::to_string(&lens_spec(-0.5)).unwrap(),
            "{\"lens\":{\"amount\":-0.5}}"
        );
        assert_eq!(
            serde_json::to_string(&dents_spec(64.0, 12.0)).unwrap(),
            "{\"dents\":{\"scale\":64.0,\"depth\":12.0}}"
        );
        let json = serde_json::to_string(&dents_spec(64.0, 12.0)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            dents_spec(64.0, 12.0)
        );
        // Not pointwise.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &lens_spec(0.5)),
            pixel(1, 2, 3, 4)
        );
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &dents_spec(32.0, 4.0)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn lens_identity_flat_center_and_corners() {
        let pattern = oil_surface(9, 7, 43);
        // Identity is byte-exact.
        assert_eq!(apply_effect(&pattern, &lens_spec(0.0)), pattern);
        assert_eq!(apply_effect(&pattern, &lens_spec(f32::NAN)), pattern);
        // Flat images stay flat (all samples hit the same colour).
        let flat = Surface::new(8, 6, Rgba8::opaque(40, 80, 120));
        for amount in [-1.0f32, -0.5, 0.25, 0.5, 1.0] {
            assert_eq!(lens(&flat, amount), flat, "flat amount {amount}");
        }
        // The centre and the four corners are fixed points of the mapping.
        let centre = Point::new(4, 3);
        for amount in [-1.0f32, -0.3, 0.5, 1.0] {
            let out = lens(&pattern, amount);
            assert_eq!(
                out.get(centre),
                pattern.get(centre),
                "centre amount {amount}"
            );
            for corner in [
                Point::new(0, 0),
                Point::new(8, 0),
                Point::new(0, 6),
                Point::new(8, 6),
            ] {
                assert_eq!(
                    out.get(corner),
                    pattern.get(corner),
                    "corner {corner:?} amount {amount}"
                );
            }
        }
        // Positive and negative strengths distort differently.
        assert_ne!(lens(&pattern, 1.0), lens(&pattern, -1.0));
        assert_ne!(lens(&pattern, 0.5), lens(&pattern, 1.0));
        assert_eq!(lens(&pattern, 0.5), lens(&pattern, 0.5));
        // Clamps.
        assert_eq!(lens(&pattern, 100.0), lens(&pattern, 1.0));
        assert_eq!(lens(&pattern, -100.0), lens(&pattern, -1.0));
        // 1x1 and empty surfaces.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(lens(&single, 1.0), single);
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = lens(&empty, 1.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn lens_matches_an_independent_mirror_and_samples_alpha() {
        let input = oil_surface(7, 5, 47);
        for amount in [-1.0f32, -0.75, -0.25, 0.25, 0.6, 1.0] {
            let actual = lens(&input, amount);
            let reference = reference_lens(&input, amount);
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                assert_eq!(left, right, "lens amount {amount} pixel {index}");
            }
        }
        // RGB and alpha are sampled together (distortion moves alpha edges).
        let mut alpha_input = Surface::transparent(9, 9);
        for y in 0..9 {
            for x in 0..9 {
                alpha_input.set(
                    Point::new(x, y),
                    Rgba8::new(
                        (x * 20) as u8,
                        (y * 20) as u8,
                        30,
                        if x < 4 { 0 } else { 255 },
                    ),
                );
            }
        }
        let out = lens(&alpha_input, 0.8);
        assert_ne!(out, alpha_input);
        assert!(out.pixels().iter().any(|p| p.a == 0));
        assert!(out.pixels().iter().any(|p| p.a == 255));
        assert_eq!(apply_effect(&alpha_input, &lens_spec(0.8)), out);
    }

    #[test]
    fn dents_identity_flat_and_parameters() {
        let pattern = oil_surface(9, 7, 53);
        // Identity is byte-exact; NaN depth -> 4 is NOT an identity.
        assert_eq!(apply_effect(&pattern, &dents_spec(32.0, 0.0)), pattern);
        assert_ne!(apply_effect(&pattern, &dents_spec(32.0, f32::NAN)), pattern);
        // Flat images stay flat (nearest sampling of a flat surface).
        let flat = Surface::new(8, 6, Rgba8::opaque(40, 80, 120));
        for depth in [1.0f32, 4.0, 16.0, 32.0] {
            assert_eq!(dents(&flat, 32.0, depth), flat, "flat depth {depth}");
        }
        // Depth and scale change the result; determinism holds.
        assert_ne!(dents(&pattern, 32.0, 4.0), pattern);
        assert_ne!(dents(&pattern, 32.0, 4.0), dents(&pattern, 32.0, 8.0));
        assert_ne!(dents(&pattern, 32.0, 8.0), dents(&pattern, 64.0, 8.0));
        assert_eq!(dents(&pattern, 32.0, 8.0), dents(&pattern, 32.0, 8.0));
        // Clamps.
        assert_eq!(dents(&pattern, 0.0, 4.0), dents(&pattern, 4.0, 4.0));
        assert_eq!(dents(&pattern, 1000.0, 4.0), dents(&pattern, 256.0, 4.0));
        assert_eq!(dents(&pattern, f32::NAN, 4.0), dents(&pattern, 32.0, 4.0));
        assert_eq!(dents(&pattern, 32.0, 100.0), dents(&pattern, 32.0, 32.0));
        assert_eq!(dents(&pattern, 32.0, -5.0), pattern);
        // 1x1 and empty surfaces are unchanged (the only sample is clamped).
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(dents(&single, 32.0, 32.0), single);
        for (w, h) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Surface::transparent(w, h);
            let out = dents(&empty, 32.0, 4.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn dents_matches_an_independent_mirror_and_samples_alpha() {
        let input = oil_surface(8, 6, 59);
        for (scale, depth) in [
            (4.0f32, 4.0f32),
            (16.0, 8.0),
            (32.0, 16.0),
            (64.0, 32.0),
            (256.0, 2.0),
        ] {
            let actual = dents(&input, scale, depth);
            let reference = reference_dents(&input, scale, depth);
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                assert_eq!(left, right, "dents s{scale} d{depth} pixel {index}");
            }
        }
        // The two Clouds noises differ, so the displacement is two-dimensional.
        assert_ne!(DENTS_SEED_X, DENTS_SEED_Y);
        let mut different = false;
        for y in 0..6 {
            for x in 0..8 {
                if clouds_value(x, y, 32.0, DENTS_SEED_X) != clouds_value(x, y, 32.0, DENTS_SEED_Y)
                {
                    different = true;
                }
            }
        }
        assert!(different, "seeds produce different noise");
        // Alpha is sampled (nearest sampling can move alpha edges).
        let mut alpha_input = Surface::transparent(9, 9);
        for y in 0..9 {
            for x in 0..9 {
                alpha_input.set(
                    Point::new(x, y),
                    Rgba8::new(
                        (x * 20) as u8,
                        (y * 20) as u8,
                        30,
                        if x < 4 { 0 } else { 255 },
                    ),
                );
            }
        }
        let out = dents(&alpha_input, 8.0, 16.0);
        assert_ne!(out, alpha_input);
        assert_eq!(apply_effect(&alpha_input, &dents_spec(8.0, 16.0)), out);
    }

    // -----------------------------------------------------------------------
    // Bevel
    // -----------------------------------------------------------------------

    fn bevel_spec(angle_degrees: f32, strength: f32) -> EffectSpec {
        EffectSpec::Bevel {
            angle_degrees,
            strength,
        }
    }

    fn alpha_split_surface() -> Surface {
        // 6x4, RGB mid-grey everywhere, left half opaque, right half transparent.
        let mut surface = Surface::new(6, 4, Rgba8::opaque(100, 100, 100));
        for y in 0..4 {
            for x in 3..6 {
                surface.set(Point::new(x, y), Rgba8::new(100, 100, 100, 0));
            }
        }
        surface
    }

    #[test]
    fn bevel_metadata_modes_and_serde() {
        assert_eq!(bevel_spec(45.0, 0.5).label(), "Bevel");
        assert_eq!(bevel_spec(45.0, 0.5).mode_id(), 47);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(47),
            Some(bevel_spec(BEVEL_DEFAULT_ANGLE, BEVEL_DEFAULT_STRENGTH))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        // Sanitizing.
        assert_eq!(sanitize_bevel_angle(f32::NAN), 45.0);
        assert_eq!(sanitize_bevel_angle(-10.0), 0.0);
        assert_eq!(sanitize_bevel_angle(1000.0), 360.0);
        assert_eq!(sanitize_bevel_strength(f32::NAN), 0.5);
        assert_eq!(sanitize_bevel_strength(-1.0), 0.0);
        assert_eq!(sanitize_bevel_strength(100.0), 2.0);
        // Identity rules.
        assert!(bevel_spec(45.0, 0.0).is_identity());
        assert!(!bevel_spec(45.0, 0.1).is_identity());
        assert!(!bevel_spec(45.0, f32::NAN).is_identity(), "NaN -> 0.5");
        // Serde.
        assert_eq!(
            serde_json::to_string(&bevel_spec(120.0, 1.5)).unwrap(),
            "{\"bevel\":{\"angle_degrees\":120.0,\"strength\":1.5}}"
        );
        let json = serde_json::to_string(&bevel_spec(120.0, 1.5)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            bevel_spec(120.0, 1.5)
        );
        // Not pointwise.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &bevel_spec(45.0, 1.0)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn bevel_flat_and_constant_alpha_are_unchanged() {
        // Full opaque image: no alpha gradient -> no change.
        let mut opaque = Surface::new(7, 5, Rgba8::opaque(0, 0, 0));
        for y in 0..5 {
            for x in 0..7 {
                opaque.set(
                    Point::new(x, y),
                    Rgba8::opaque((x * 37) as u8, (y * 53) as u8, ((x + y) * 19) as u8),
                );
            }
        }
        for angle in [0.0f32, 45.0, 90.0, 360.0] {
            for strength in [0.5f32, 1.0, 2.0] {
                assert_eq!(
                    bevel(&opaque, angle, strength),
                    opaque,
                    "opaque angle {angle} strength {strength}"
                );
            }
        }
        // Constant semi-transparent alpha: no gradient either.
        let mut translucent = Surface::new(5, 5, Rgba8::new(80, 120, 160, 128));
        assert_eq!(bevel(&translucent, 45.0, 1.0), translucent);
        // Full transparent surface: RGB cannot change visibly through a zero
        // gradient; alpha stays 0.
        translucent = Surface::new(5, 5, Rgba8::new(80, 120, 160, 0));
        assert_eq!(bevel(&translucent, 45.0, 1.0), translucent);
        // Identity strength 0 is byte-exact.
        let surface = alpha_split_surface();
        assert_eq!(bevel(&surface, 45.0, 0.0), surface);
    }

    #[test]
    fn bevel_edge_lighting_directions() {
        let surface = alpha_split_surface();
        // angle 0 (light from +x): the alpha step decreases towards +x, so
        // gx < 0 and both columns of the transition brighten (the transparent
        // pixel is still written, its alpha stays 0).
        let out = bevel(&surface, 0.0, 1.0);
        assert_eq!(
            out.get(Point::new(2, 1)).unwrap(),
            Rgba8::new(255, 255, 255, 255),
            "opaque side brightened"
        );
        assert_eq!(
            out.get(Point::new(3, 1)).unwrap(),
            Rgba8::new(255, 255, 255, 0),
            "transparent side brightened too, alpha kept"
        );
        // Reversed alpha step (transparent left, opaque right) darkens instead.
        let mut reversed = Surface::new(6, 4, Rgba8::new(100, 100, 100, 0));
        for y in 0..4 {
            for x in 3..6 {
                reversed.set(Point::new(x, y), Rgba8::opaque(100, 100, 100));
            }
        }
        let dark = bevel(&reversed, 0.0, 1.0);
        assert_eq!(
            dark.get(Point::new(2, 1)).unwrap(),
            Rgba8::new(0, 0, 0, 0),
            "darkened on the transparent side"
        );
        assert_eq!(
            dark.get(Point::new(3, 1)).unwrap(),
            Rgba8::new(0, 0, 0, 255),
            "darkened on the opaque side"
        );
        // Interior pixels stay unchanged (no gradient).
        assert_eq!(
            out.get(Point::new(0, 1)).unwrap(),
            Rgba8::opaque(100, 100, 100)
        );
        assert_eq!(
            out.get(Point::new(5, 1)).unwrap(),
            Rgba8::new(100, 100, 100, 0)
        );
        // angle 180 flips the light: the deltas are negated.
        let flipped = bevel(&surface, 180.0, 1.0);
        assert_eq!(
            flipped.get(Point::new(2, 1)).unwrap(),
            Rgba8::new(0, 0, 0, 255)
        );
        assert_eq!(
            flipped.get(Point::new(3, 1)).unwrap(),
            Rgba8::new(0, 0, 0, 0)
        );
        // angle 90 (light along +y) does nothing to a vertical edge.
        let perpendicular = bevel(&surface, 90.0, 1.0);
        assert_eq!(perpendicular, surface);
        // A horizontal edge responds to angle 90 but not to angle 0.
        let mut horizontal = Surface::new(4, 6, Rgba8::opaque(100, 100, 100));
        for y in 3..6 {
            for x in 0..4 {
                horizontal.set(Point::new(x, y), Rgba8::new(100, 100, 100, 0));
            }
        }
        assert_eq!(bevel(&horizontal, 0.0, 1.0), horizontal);
        let out = bevel(&horizontal, 90.0, 1.0);
        assert_ne!(out, horizontal);
        // Alpha is byte-identical in every case.
        let same_alpha = |out: &Surface, src: &Surface| {
            for (source, destination) in src.pixels().iter().zip(out.pixels()) {
                assert_eq!(source.a, destination.a);
            }
        };
        same_alpha(&bevel(&surface, 45.0, 2.0), &surface);
        same_alpha(&flipped, &surface);
        same_alpha(&perpendicular, &surface);
        same_alpha(&bevel(&horizontal, 90.0, 1.0), &horizontal);
    }

    #[test]
    fn bevel_strength_scales_the_delta() {
        // Low-contrast alpha edge: opaque 255 next to translucent 128.
        let mut soft = Surface::new(4, 3, Rgba8::opaque(0, 0, 0));
        for y in 0..3 {
            for x in 2..4 {
                soft.set(Point::new(x, y), Rgba8::new(0, 0, 0, 128));
            }
        }
        let one = bevel(&soft, 0.0, 1.0).get(Point::new(1, 1)).unwrap();
        let two = bevel(&soft, 0.0, 2.0).get(Point::new(1, 1)).unwrap();
        assert!(one.r > 0, "strength 1 brightens {one:?}");
        assert!(
            two.r > one.r,
            "strength 2 doubles the delta {two:?} vs {one:?}"
        );
        assert_eq!(one.a, 255);
        // NaN strength uses the 0.5 default; angle clamps.
        let surface = alpha_split_surface();
        assert_eq!(bevel(&surface, 45.0, f32::NAN), bevel(&surface, 45.0, 0.5));
        assert_eq!(bevel(&surface, 1000.0, 0.5), bevel(&surface, 360.0, 0.5));
        assert_eq!(bevel(&surface, f32::NAN, 0.5), bevel(&surface, 45.0, 0.5));
        // Continuous strength: 0.5 is exactly half the delta of 1.0.
        let half = bevel(&soft, 0.0, 0.5).get(Point::new(1, 1)).unwrap();
        assert!((i32::from(one.r) - 2 * i32::from(half.r)).abs() <= 2);
    }

    #[test]
    fn bevel_matches_an_independent_mirror_and_edge_cases() {
        let input = oil_surface(7, 6, 97);
        for (angle, strength) in [
            (0.0f32, 0.5f32),
            (45.0, 1.0),
            (120.0, 2.0),
            (270.0, 0.75),
            (360.0, 1.5),
        ] {
            let actual = bevel(&input, angle, strength);
            let reference = reference_bevel(&input, angle, strength);
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                assert_eq!(left, right, "bevel {angle}/{strength} pixel {index}");
            }
        }
        assert_eq!(
            apply_effect(&input, &bevel_spec(45.0, 1.0)),
            bevel(&input, 45.0, 1.0)
        );
        // 1x1 and empty surfaces.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(bevel(&single, 45.0, 1.0), single);
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = bevel(&empty, 45.0, 1.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    /// f32 mirror of the Bevel alpha-Sobel lighting.
    fn reference_bevel(input: &Surface, angle_degrees: f32, strength: f32) -> Surface {
        let angle = sanitize_bevel_angle(angle_degrees);
        let strength = sanitize_bevel_strength(strength);
        let width = i64::from(input.width());
        let height = i64::from(input.height());
        let mut out = input.clone();
        if strength == 0.0 {
            return out;
        }
        let (sin, cos) = angle.to_radians().sin_cos();
        let alpha_at = |x: i64, y: i64| -> f32 {
            let x = x.clamp(0, width - 1) as usize;
            let y = y.clamp(0, height - 1) as usize;
            f32::from(input.pixels()[y * width as usize + x].a) / 255.0
        };
        for y in 0..height {
            for x in 0..width {
                let gx = -alpha_at(x - 1, y - 1) + alpha_at(x + 1, y - 1)
                    - 2.0 * alpha_at(x - 1, y)
                    + 2.0 * alpha_at(x + 1, y)
                    - alpha_at(x - 1, y + 1)
                    + alpha_at(x + 1, y + 1);
                let gy =
                    -alpha_at(x - 1, y - 1) - 2.0 * alpha_at(x, y - 1) - alpha_at(x + 1, y - 1)
                        + alpha_at(x - 1, y + 1)
                        + 2.0 * alpha_at(x, y + 1)
                        + alpha_at(x + 1, y + 1);
                let delta = strength * (-(gx * cos + gy * sin) / 4.0) * 255.0;
                let index = y as usize * width as usize + x as usize;
                let [r, g, b, _] = input.pixels()[index].to_f32();
                let alpha = input.pixels()[index].a;
                out.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::from_f32([
                        r + delta / 255.0,
                        g + delta / 255.0,
                        b + delta / 255.0,
                        f32::from(alpha) / 255.0,
                    ])
                    .with_alpha(alpha),
                );
            }
        }
        out
    }

    // -----------------------------------------------------------------------
    // Polar inversion and Soften
    // -----------------------------------------------------------------------

    fn polar_spec(amount: f32) -> EffectSpec {
        EffectSpec::PolarInversion { amount }
    }

    fn soften_spec(amount: f32) -> EffectSpec {
        EffectSpec::Soften { amount }
    }

    /// f32 mirror of the polar inversion mapping.
    fn reference_polar_inversion(input: &Surface, amount: f32) -> Surface {
        let amount = sanitize_polar_inversion_amount(amount);
        let width = input.width();
        let height = input.height();
        let mut out = input.clone();
        if input.is_empty() || amount == 0.0 || (width <= 1 && height <= 1) {
            return out;
        }
        let centre_x = (width as f32 - 1.0) / 2.0;
        let centre_y = (height as f32 - 1.0) / 2.0;
        let radius2 = centre_x * centre_x + centre_y * centre_y;
        for y in 0..height {
            for x in 0..width {
                let dx = x as f32 - centre_x;
                let dy = y as f32 - centre_y;
                let inverted = radius2 / (dx * dx + dy * dy).max(POLAR_INVERSION_EPSILON);
                let factor = 1.0 + (inverted - 1.0) * amount;
                out.set(
                    Point::new(x as i32, y as i32),
                    sample_nearest_clamped(input, centre_x + dx * factor, centre_y + dy * factor),
                );
            }
        }
        out
    }

    fn radial_pattern(width: u32, height: u32) -> Surface {
        // Colour depends only on the squared distance from the centre.
        let centre_x = (width as f32 - 1.0) / 2.0;
        let centre_y = (height as f32 - 1.0) / 2.0;
        let mut surface = Surface::transparent(width, height);
        for y in 0..height {
            for x in 0..width {
                let dx = x as f32 - centre_x;
                let dy = y as f32 - centre_y;
                let d = (dx * dx + dy * dy) as u32;
                surface.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::new((d * 17) as u8, (d * 31) as u8, (d * 53) as u8, 200),
                );
            }
        }
        surface
    }

    #[test]
    fn polar_soften_metadata_modes_and_serde() {
        assert_eq!(polar_spec(1.0).label(), "Polar Inversion");
        assert_eq!(polar_spec(1.0).mode_id(), 48);
        assert_eq!(soften_spec(0.5).label(), "Soften");
        assert_eq!(soften_spec(0.5).mode_id(), 49);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(EffectSpec::from_mode_id(48), Some(polar_spec(0.0)));
        assert_eq!(EffectSpec::from_mode_id(49), Some(soften_spec(0.0)));
        assert_eq!(EffectSpec::from_mode_id(99), None);
        // Sanitizing.
        assert_eq!(sanitize_polar_inversion_amount(f32::NAN), 0.0);
        assert_eq!(sanitize_polar_inversion_amount(-100.0), -4.0);
        assert_eq!(sanitize_polar_inversion_amount(100.0), 4.0);
        assert_eq!(sanitize_soften_amount(f32::NAN), 0.0);
        assert_eq!(sanitize_soften_amount(-1.0), 0.0);
        assert_eq!(sanitize_soften_amount(100.0), 1.0);
        // Identity rules.
        assert!(polar_spec(0.0).is_identity());
        assert!(!polar_spec(0.1).is_identity());
        assert!(polar_spec(f32::NAN).is_identity());
        assert!(soften_spec(0.0).is_identity());
        assert!(!soften_spec(0.1).is_identity());
        assert!(soften_spec(f32::NAN).is_identity());
        // Serde.
        assert_eq!(
            serde_json::to_string(&polar_spec(-2.5)).unwrap(),
            "{\"polar_inversion\":{\"amount\":-2.5}}"
        );
        assert_eq!(
            serde_json::to_string(&soften_spec(0.25)).unwrap(),
            "{\"soften\":{\"amount\":0.25}}"
        );
        let json = serde_json::to_string(&soften_spec(0.25)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            soften_spec(0.25)
        );
        // Not pointwise.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &polar_spec(1.0)),
            pixel(1, 2, 3, 4)
        );
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &soften_spec(0.5)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn polar_inversion_identity_flat_center_and_corners() {
        let pattern = oil_surface(9, 7, 101);
        // Identity byte-exact.
        assert_eq!(apply_effect(&pattern, &polar_spec(0.0)), pattern);
        assert_eq!(apply_effect(&pattern, &polar_spec(f32::NAN)), pattern);
        // Flat images stay flat.
        let flat = Surface::new(7, 5, Rgba8::opaque(40, 80, 120));
        for amount in [-4.0f32, -1.0, 1.0, 4.0] {
            assert_eq!(polar_inversion(&flat, amount), flat, "flat amount {amount}");
        }
        // Centre and corners are fixed points of the mapping.
        let centre = Point::new(4, 3);
        for amount in [-4.0f32, -1.0, 0.5, 1.0, 4.0] {
            let out = polar_inversion(&pattern, amount);
            assert_eq!(
                out.get(centre),
                pattern.get(centre),
                "centre amount {amount}"
            );
            for corner in [
                Point::new(0, 0),
                Point::new(8, 0),
                Point::new(0, 6),
                Point::new(8, 6),
            ] {
                assert_eq!(
                    out.get(corner),
                    pattern.get(corner),
                    "corner {corner:?} amount {amount}"
                );
            }
        }
        // Positive and negative amounts differ, clamps and determinism hold.
        assert_ne!(
            polar_inversion(&pattern, 1.0),
            polar_inversion(&pattern, -1.0)
        );
        assert_eq!(
            polar_inversion(&pattern, 1.0),
            polar_inversion(&pattern, 1.0)
        );
        assert_eq!(
            polar_inversion(&pattern, 100.0),
            polar_inversion(&pattern, 4.0)
        );
        assert_eq!(
            polar_inversion(&pattern, -100.0),
            polar_inversion(&pattern, -4.0)
        );
        // 1x1 / empty surfaces.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(polar_inversion(&single, 4.0), single);
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = polar_inversion(&empty, 2.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn polar_inversion_matches_its_mirror_and_keeps_radial_symmetry() {
        let input = oil_surface(8, 6, 103);
        for amount in [-4.0f32, -2.5, -0.5, 0.25, 1.0, 2.0, 4.0] {
            let actual = polar_inversion(&input, amount);
            let reference = reference_polar_inversion(&input, amount);
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                assert_eq!(left, right, "polar amount {amount} pixel {index}");
            }
        }
        // A radially symmetric input stays radially symmetric: points with the
        // same squared distance from the centre keep the same output.
        let radial = radial_pattern(9, 9);
        let out = polar_inversion(&radial, 1.0);
        for y in 0..9 {
            for x in 0..9 {
                // 90-degree rotation about the centre (4, 4).
                let rotated = (8 - y) * 9 + x;
                let original = y * 9 + x;
                assert_eq!(
                    out.pixels()[original],
                    out.pixels()[rotated],
                    "radial symmetry ({x},{y})"
                );
            }
        }
        // RGBA is sampled together (alpha moves with the sampled pixel).
        let mut alpha_input = Surface::transparent(9, 9);
        for y in 0..9 {
            for x in 0..9 {
                alpha_input.set(
                    Point::new(x, y),
                    Rgba8::new(
                        (x * 20) as u8,
                        (y * 20) as u8,
                        30,
                        if x < 4 { 0 } else { 255 },
                    ),
                );
            }
        }
        let out = polar_inversion(&alpha_input, 1.0);
        assert_ne!(out, alpha_input);
        assert!(out.pixels().iter().any(|p| p.a == 0));
        assert!(out.pixels().iter().any(|p| p.a == 255));
    }

    #[test]
    fn soften_uses_the_gaussian_kernel_radius_amount_times_eight() {
        let input = oil_surface(7, 5, 107);
        // Exact radius mapping: amount * 8, same kernel/edge-repeat as the
        // existing Gaussian blur.
        for amount in [0.125f32, 0.25, 0.5, 0.75, 1.0] {
            assert_eq!(
                soften(&input, amount),
                gaussian_blur(&input, amount * 8.0),
                "amount {amount}"
            );
        }
        // Identity and NaN identity.
        assert_eq!(apply_effect(&input, &soften_spec(0.0)), input);
        assert_eq!(apply_effect(&input, &soften_spec(f32::NAN)), input);
        // Small amounts whose kernel radius rounds to 0 are no-ops.
        assert_eq!(soften(&input, 0.05), input);
        // Flat images stay flat.
        let flat = Surface::new(6, 4, Rgba8::opaque(40, 80, 120));
        assert_eq!(soften(&flat, 1.0), flat);
        // Clamps: amount > 1 behaves like 1; deterministic.
        assert_eq!(soften(&input, 100.0), soften(&input, 1.0));
        assert_eq!(soften(&input, 0.5), soften(&input, 0.5));
        // 1x1 / empty surfaces.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(soften(&single, 1.0), single);
        for (w, h) in [(0, 0), (0, 2), (2, 0)] {
            let empty = Surface::transparent(w, h);
            let out = soften(&empty, 1.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn soften_smooths_and_preserves_alpha() {
        // 8x8 block checkerboard: radius 2 barely touches it, radius 8 smooths
        // the block edges.
        let mut checker = Surface::transparent(32, 32);
        for y in 0..32 {
            for x in 0..32 {
                let value = if ((x / 8) + (y / 8)) % 2 == 0 { 0 } else { 255 };
                checker.set(Point::new(x, y), Rgba8::opaque(value, value, value));
            }
        }
        let roughness = |surface: &Surface| -> u64 {
            let width = surface.width() as usize;
            let height = surface.height() as usize;
            let mut total = 0u64;
            for y in 0..height {
                for x in 0..width {
                    let value = u64::from(surface.pixels()[y * width + x].r);
                    if x + 1 < width {
                        total += value.abs_diff(u64::from(surface.pixels()[y * width + x + 1].r));
                    }
                    if y + 1 < height {
                        total += value.abs_diff(u64::from(surface.pixels()[(y + 1) * width + x].r));
                    }
                }
            }
            total
        };
        let light = soften(&checker, 0.25);
        let strong = soften(&checker, 1.0);
        assert!(
            roughness(&strong) < roughness(&light),
            "stronger soften is smoother"
        );
        assert!(
            roughness(&light) < roughness(&checker),
            "soften reduces roughness"
        );
        assert_ne!(strong, checker);
        // Alpha is byte-identical through the Gaussian (compose exception:
        // existing Gaussian preserves alpha).
        let mut alpha_input = Surface::transparent(9, 7);
        for y in 0..7 {
            for x in 0..9 {
                alpha_input.set(
                    Point::new(x, y),
                    Rgba8::new((x * 20) as u8, (y * 20) as u8, 30, (x * 25) as u8),
                );
            }
        }
        let softened = soften(&alpha_input, 1.0);
        for (src, dst) in alpha_input.pixels().iter().zip(softened.pixels()) {
            assert_eq!(src.a, dst.a, "alpha byte-identical");
        }
    }

    // -----------------------------------------------------------------------
    // Reduce noise
    // -----------------------------------------------------------------------

    fn reduce_spec(radius: u32, strength: f32) -> EffectSpec {
        EffectSpec::ReduceNoise { radius, strength }
    }

    /// f32 mirror of the luma-weighted noise reduction.
    fn reference_reduce_noise(input: &Surface, radius: u32, strength: f32) -> Surface {
        let radius = sanitize_reduce_noise_radius(radius);
        let strength = sanitize_reduce_noise_strength(strength);
        let width = i64::from(input.width());
        let height = i64::from(input.height());
        let reach = i64::from(radius);
        let mut out = input.clone();
        let luma_plane: Vec<f32> = input.pixels().iter().map(|p| luma255(*p)).collect();
        let luma_at = |x: i64, y: i64| {
            let x = x.clamp(0, width - 1) as usize;
            let y = y.clamp(0, height - 1) as usize;
            luma_plane[y * width as usize + x]
        };
        for y in 0..height {
            for x in 0..width {
                let centre = luma_at(x, y);
                let mut sum = [0.0f32; 3];
                let mut weights = 0.0f32;
                for dy in -reach..=reach {
                    let sample_y = (y + dy).clamp(0, height - 1) as usize;
                    for dx in -reach..=reach {
                        let sample_x = (x + dx).clamp(0, width - 1) as usize;
                        let difference = (luma_at(x + dx, y + dy) - centre).abs() / 255.0;
                        let weight = (1.0 - strength * difference).clamp(0.0, 1.0);
                        if weight <= 0.0 {
                            continue;
                        }
                        let [r, g, b, _] =
                            input.pixels()[sample_y * width as usize + sample_x].to_f32();
                        sum[0] += r * weight;
                        sum[1] += g * weight;
                        sum[2] += b * weight;
                        weights += weight;
                    }
                }
                let index = y as usize * width as usize + x as usize;
                let alpha = input.pixels()[index].a;
                out.set(
                    Point::new(x as i32, y as i32),
                    Rgba8::from_f32([
                        sum[0] / weights,
                        sum[1] / weights,
                        sum[2] / weights,
                        f32::from(alpha) / 255.0,
                    ]),
                );
            }
        }
        out
    }

    fn impulse_surface() -> Surface {
        let mut surface = Surface::new(9, 9, Rgba8::opaque(100, 100, 100));
        surface.set(Point::new(4, 4), Rgba8::opaque(200, 200, 200));
        surface
    }

    #[test]
    fn reduce_noise_metadata_modes_and_serde() {
        assert_eq!(reduce_spec(2, 0.5).label(), "Reduce Noise");
        assert_eq!(reduce_spec(2, 0.5).mode_id(), 50);
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(
            EffectSpec::from_mode_id(50),
            Some(reduce_spec(
                REDUCE_NOISE_DEFAULT_RADIUS,
                REDUCE_NOISE_DEFAULT_STRENGTH
            ))
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
        // Sanitizing.
        assert_eq!(sanitize_reduce_noise_radius(0), 1);
        assert_eq!(sanitize_reduce_noise_radius(100), 5);
        assert_eq!(sanitize_reduce_noise_strength(f32::NAN), 0.5);
        assert_eq!(sanitize_reduce_noise_strength(-1.0), 0.0);
        assert_eq!(sanitize_reduce_noise_strength(100.0), 1.0);
        // Identity rules.
        assert!(reduce_spec(2, 0.0).is_identity());
        assert!(reduce_spec(2, -1.0).is_identity());
        assert!(!reduce_spec(2, 0.1).is_identity());
        assert!(!reduce_spec(2, f32::NAN).is_identity(), "NaN -> 0.5");
        // Serde.
        assert_eq!(
            serde_json::to_string(&reduce_spec(3, 0.75)).unwrap(),
            "{\"reduce_noise\":{\"radius\":3,\"strength\":0.75}}"
        );
        let json = serde_json::to_string(&reduce_spec(3, 0.75)).unwrap();
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&json).unwrap(),
            reduce_spec(3, 0.75)
        );
        // Not pointwise.
        assert_eq!(
            apply_effect_pixel(pixel(1, 2, 3, 4), &reduce_spec(2, 0.5)),
            pixel(1, 2, 3, 4)
        );
    }

    #[test]
    fn reduce_noise_identity_flat_and_reference_values() {
        let pattern = oil_surface(9, 7, 109);
        // Identity is byte-exact.
        assert_eq!(apply_effect(&pattern, &reduce_spec(2, 0.0)), pattern);
        assert_eq!(apply_effect(&pattern, &reduce_spec(2, -5.0)), pattern);
        // Flat images stay unchanged (all weights are 1 and all colours equal).
        let flat = Surface::new(8, 6, Rgba8::opaque(40, 80, 120));
        for (radius, strength) in [(1u32, 1.0f32), (3, 0.5), (5, 0.25)] {
            assert_eq!(reduce_noise(&flat, radius, strength), flat);
        }
        // Impulse on a flat background: known weighted means.
        let impulse = impulse_surface();
        let centre = Point::new(4, 4);
        // radius 1, strength 1: (200 + 8*(1-100/255)*100) / (1 + 8*(1-100/255)) = 117.
        assert_eq!(reduce_noise(&impulse, 1, 1.0).get(centre).unwrap().r, 117);
        // radius 1, strength 0.5 -> 113.
        assert_eq!(reduce_noise(&impulse, 1, 0.5).get(centre).unwrap().r, 113);
        // radius 2, strength 1 -> 106 (more neighbours pull further to the background).
        assert_eq!(reduce_noise(&impulse, 2, 1.0).get(centre).unwrap().r, 106);
        // Bigger radius smooths the impulse more; lower strength smooths it more
        // (dissimilar neighbours get less weight at higher strength).
        let radius1_strong = reduce_noise(&impulse, 1, 1.0).get(centre).unwrap().r;
        let radius2_strong = reduce_noise(&impulse, 2, 1.0).get(centre).unwrap().r;
        assert!(radius2_strong < radius1_strong);
        let weak = reduce_noise(&impulse, 1, 0.25).get(centre).unwrap().r;
        assert!(
            weak < radius1_strong,
            "weak {weak} < strong {radius1_strong}"
        );
        // Radius clamps and NaN strength.
        assert_eq!(
            reduce_noise(&impulse, 0, 1.0),
            reduce_noise(&impulse, 1, 1.0)
        );
        assert_eq!(
            reduce_noise(&impulse, 100, 1.0),
            reduce_noise(&impulse, 5, 1.0)
        );
        assert_eq!(
            reduce_noise(&impulse, 2, f32::NAN),
            reduce_noise(&impulse, 2, 0.5)
        );
        // 1x1 / empty surfaces.
        let single = Surface::from_pixels(1, 1, vec![Rgba8::new(10, 20, 30, 77)]).unwrap();
        assert_eq!(reduce_noise(&single, 5, 1.0), single);
        for (w, h) in [(0, 0), (0, 3), (3, 0)] {
            let empty = Surface::transparent(w, h);
            let out = reduce_noise(&empty, 3, 1.0);
            assert_eq!(out.size(), empty.size());
            assert!(out.pixels().is_empty());
        }
    }

    #[test]
    fn reduce_noise_preserves_edges_and_copies_alpha() {
        // Left half black, right half white.
        let mut edge = Surface::new(9, 9, Rgba8::BLACK);
        for y in 0..9 {
            for x in 4..9 {
                edge.set(Point::new(x, y), Rgba8::WHITE);
            }
        }
        let white_side = Point::new(4, 4);
        // strength 1: opposite-luma neighbours weigh 0 -> the edge is preserved.
        assert_eq!(
            reduce_noise(&edge, 1, 1.0).get(white_side).unwrap(),
            Rgba8::WHITE
        );
        // Partial strength mixes in some black neighbours.
        let mixed = reduce_noise(&edge, 1, 0.5).get(white_side).unwrap().r;
        assert!(mixed > 170 && mixed < 255, "mixed edge {mixed}");
        // Alpha is byte-identical (RGB still filtered behind transparent pixels).
        let mut alpha_input = Surface::transparent(9, 7);
        for y in 0..7 {
            for x in 0..9 {
                alpha_input.set(
                    Point::new(x, y),
                    Rgba8::new((x * 20) as u8, (y * 20) as u8, 30, (x * 25) as u8),
                );
            }
        }
        let out = reduce_noise(&alpha_input, 2, 0.7);
        for (src, dst) in alpha_input.pixels().iter().zip(out.pixels()) {
            assert_eq!(src.a, dst.a, "alpha byte-identical");
        }
        assert_ne!(out, alpha_input);
        // Dispatch matches the helper.
        assert_eq!(apply_effect(&alpha_input, &reduce_spec(2, 0.7)), out);
    }

    #[test]
    fn reduce_noise_matches_an_independent_mirror() {
        let input = oil_surface(8, 6, 113);
        for (radius, strength) in [(1u32, 1.0f32), (1, 0.5), (2, 0.25), (3, 0.75), (5, 0.1)] {
            let actual = reduce_noise(&input, radius, strength);
            let reference = reference_reduce_noise(&input, radius, strength);
            for (index, (left, right)) in actual.pixels().iter().zip(reference.pixels()).enumerate()
            {
                assert_eq!(left, right, "reduce r{radius} s{strength} pixel {index}");
            }
        }
    }

    #[test]
    fn more_effects_keep_destination_alpha_and_integer_offsets() {
        assert_eq!(wave_offset(0, 4, 2), -2);
        assert_eq!(wave_offset(1, 4, 2), 0);
        assert_eq!(wave_offset(2, 4, 2), 2);
        assert_eq!(wave_offset(0, 4, 0), 0);
        assert_eq!(kaleido_x(0, 4), 0);
        assert_eq!(kaleido_x(3, 4), 3);
        assert_eq!(kaleido_x(4, 4), 3);
        assert_eq!(kaleido_x(5, 4), 2);
        assert_eq!(kaleido_x(7, 4), 0);
        assert_eq!(kaleido_x(8, 4), 0);
        assert!(halftone_ink(2, 2, 4, 0));
        assert!(!halftone_ink(0, 0, 4, 0));
        assert!(!halftone_ink(2, 2, 4, 255));
        assert_eq!(luma_byte(0, 0, 0), 0);
        assert_eq!(luma_byte(255, 255, 255), 255);
        assert_eq!(blend_byte(10, 200, 0), 10);
        assert_eq!(blend_byte(10, 200, 255), 200);
        assert_eq!(blend_byte(0, 255, 128), 128);
        assert_eq!(thermal_rgb(0), [0, 0, 40]);
        assert_eq!(thermal_rgb(255), [255, 255, 210]);
        assert_eq!(slice_offset(3, 8, 0, 1), 0);

        let mut input = Surface::new(8, 4, Rgba8::new(10, 20, 30, 77));
        for (index, pixel) in input.pixels_mut().iter_mut().enumerate() {
            *pixel = Rgba8::new((index * 17) as u8, (index * 9) as u8, 200, 77);
        }
        let src = input.pixels();
        let waved = wave(&input, 4, 2);
        assert!(waved.pixels().iter().all(|pixel| pixel.a == 77));
        assert_eq!(waved.pixels()[2 * 8 + 3].r, src[2 * 8 + 5].r);
        let folded = kaleidoscope(&input, 4, 1.0);
        assert!(folded.pixels().iter().all(|pixel| pixel.a == 77));
        assert_eq!(folded.pixels()[4].r, src[3].r);
        for spec in [
            EffectSpec::Wave {
                wavelength: 16,
                amplitude: 0,
            },
            EffectSpec::Kaleidoscope {
                tile: 32,
                amount: 0.0,
            },
            EffectSpec::Halftone {
                cell: 6,
                strength: 0.0,
            },
            EffectSpec::Duotone {
                shadow_r: 0,
                shadow_g: 0,
                shadow_b: 0,
                highlight_r: 255,
                highlight_g: 96,
                highlight_b: 0,
                amount: 0.0,
            },
            EffectSpec::Slice {
                band: 8,
                amount: 0,
                seed: 1,
            },
            EffectSpec::Thermal { amount: 0.0 },
        ] {
            assert!(spec.is_identity(), "{spec}");
            assert_eq!(apply_effect(&input, &spec).pixels(), input.pixels());
        }
        assert_eq!(
            EffectSpec::Wave {
                wavelength: 16,
                amplitude: 8
            }
            .mode_id(),
            57
        );
        assert_eq!(EffectSpec::from_mode_id(99), None);
    }

    #[test]
    fn added_effects_keep_identity_alpha_and_their_sample_contract() {
        let mut ramp = Surface::new(8, 4, Rgba8::TRANSPARENT);
        for (index, pixel) in ramp.pixels_mut().iter_mut().enumerate() {
            *pixel = Rgba8::new(
                (index * 29) as u8,
                (index * 47) as u8,
                180,
                (index * 13) as u8,
            );
        }
        let solar = EffectSpec::Solarize { threshold: 1.0 };
        let vibrance = EffectSpec::Vibrance { amount: 0.0 };
        let colorize = EffectSpec::Colorize {
            hue: 20.0,
            saturation: 1.0,
            amount: 0.0,
        };
        let lines = EffectSpec::Scanlines {
            spacing: 2,
            strength: 0.0,
        };
        let split = EffectSpec::ChromaticAberration { offset: 0.0 };
        let frost = EffectSpec::FrostedGlass { radius: 0, seed: 9 };
        for spec in [&solar, &vibrance, &colorize, &lines, &split, &frost] {
            assert!(spec.is_identity(), "{spec:?}");
            assert_eq!(apply_effect(&ramp, spec), ramp);
        }

        let hot = Rgba8::new(200, 40, 220, 90);
        let solarized = apply_effect_pixel(hot, &EffectSpec::Solarize { threshold: 0.5 });
        assert_eq!(solarized.r, 255 - 200);
        assert_eq!(solarized.g, 40);
        assert_eq!(solarized.b, 255 - 220);
        assert_eq!(solarized.a, 90);

        let scanned = scanlines(&ramp, 2, 1.0);
        assert_eq!(scanned.pixels()[0], ramp.pixels()[0]);
        assert_eq!(scanned.pixels()[8].r, 0);
        assert_eq!(scanned.pixels()[8].a, ramp.pixels()[8].a);

        let split = chromatic_aberration(&ramp, 2.0);
        assert_eq!(split.pixels()[3].r, ramp.pixels()[1].r);
        assert_eq!(split.pixels()[3].g, ramp.pixels()[3].g);
        assert_eq!(split.pixels()[3].b, ramp.pixels()[5].b);
        assert_eq!(split.pixels()[3].a, ramp.pixels()[3].a);
        assert_eq!(split.pixels()[0].r, ramp.pixels()[0].r);

        let frosted = frosted_glass(&ramp, 1, 3);
        for (index, (src, dst)) in ramp.pixels().iter().zip(frosted.pixels()).enumerate() {
            assert_eq!(src.a, dst.a, "alpha {index}");
        }
        assert_eq!(frosted, frosted_glass(&ramp, 1, 3));
        assert_eq!(sanitize_chromatic_offset(100.0), 32.0);
        assert_eq!(sanitize_chromatic_offset(f32::NAN), 0.0);
        assert_eq!(sanitize_frosted_radius(100), 16);
        assert_eq!(sanitize_scanline_spacing(0), 1);
    }

    #[test]
    fn ten_more_effects_keep_identity_alpha_and_their_integer_contract() {
        let mut ramp = Surface::new(8, 4, Rgba8::TRANSPARENT);
        for (index, pixel) in ramp.pixels_mut().iter_mut().enumerate() {
            *pixel = Rgba8::new(
                (index * 29) as u8,
                (index * 17) as u8,
                90,
                (index * 11) as u8,
            );
        }
        let identities = [
            EffectSpec::Mirror {
                axis: 0,
                amount: 0.0,
            },
            EffectSpec::Offset { dx: 0, dy: 0 },
            EffectSpec::Shear { amount: 0 },
            EffectSpec::Ripple {
                wavelength: 8,
                amplitude: 0,
            },
            EffectSpec::Bayer {
                levels: 4,
                amount: 0.0,
            },
            EffectSpec::BlockShift {
                cell: 4,
                amount: 0,
                seed: 3,
            },
            EffectSpec::SplitTone {
                shadow_r: 1,
                shadow_g: 2,
                shadow_b: 3,
                highlight_r: 4,
                highlight_g: 5,
                highlight_b: 6,
                amount: 0.0,
            },
            EffectSpec::BleachBypass { amount: 0.0 },
            EffectSpec::Cyanotype { amount: 0.0 },
            EffectSpec::NightVision { amount: 0.0 },
        ];
        for spec in &identities {
            assert!(spec.is_identity(), "{spec:?}");
            assert_eq!(apply_effect(&ramp, spec), ramp);
        }
        assert_eq!(EffectSpec::COUNT, 99);
        assert_eq!(EffectSpec::from_mode_id(99), None);
        assert_eq!(EffectSpec::from_mode_id(63).unwrap().mode_id(), 63);

        let mirrored = mirror(&ramp, 0, 1.0);
        assert_eq!(mirrored.pixels()[4].r, ramp.pixels()[3].r);
        assert_eq!(mirrored.pixels()[4].a, ramp.pixels()[4].a);
        assert_eq!(mirrored.pixels()[0].r, ramp.pixels()[0].r);

        let shifted = offset(&ramp, -1, 0);
        assert_eq!(shifted.pixels()[0].r, ramp.pixels()[7].r);
        assert_eq!(shifted.pixels()[0].a, ramp.pixels()[0].a);

        assert_eq!(shear_shift(16, 8), 16);
        assert_eq!(shear_shift(16, -8), -16);
        let sheared = shear(&ramp, 8);
        assert_eq!(sheared.pixels()[0].a, ramp.pixels()[0].a);

        assert_eq!(ripple_shift(0, 0, 8, 4, 8, 0), 0);
        let rippled = ripple(&ramp, 8, 4);
        assert_eq!(rippled.pixels()[1].a, ramp.pixels()[1].a);

        assert_eq!(bayer_channel(0, 0, 0, 2), 0);
        assert_eq!(bayer_channel(255, 0, 0, 2), 0);
        assert_eq!(bayer_channel(255, 1, 0, 2), 255);
        let dithered = bayer(&ramp, 4, 1.0);
        assert_eq!(dithered.pixels()[2].a, ramp.pixels()[2].a);

        assert_eq!(block_delta(0, 0, 4, 0, 1), (0, 0));
        let blocks = block_shift(&ramp, 4, 2, 1);
        assert_eq!(blocks.pixels()[3].a, ramp.pixels()[3].a);

        let mid = Rgba8::new(128, 128, 128, 40);
        let mut flat = Surface::new(1, 1, mid);
        let split = split_tone(&flat, 0, 0, 255, 255, 0, 0, 1.0);
        assert_eq!(split.pixels()[0], mid);

        flat.pixels_mut()[0] = Rgba8::new(10, 20, 30, 77);
        let bleached = bleach_bypass(&flat, 1.0);
        assert_eq!(bleached.pixels()[0].a, 77);
        let printed = cyanotype(&flat, 1.0);
        assert_eq!(printed.pixels()[0].a, 77);
        let night = night_vision(&flat, 1.0);
        assert_eq!(night.pixels()[0].a, 77);
        assert_eq!(night_rgb(200, 2)[1], 150);
        assert_eq!(night_rgb(200, 0)[1], 200);
        assert_eq!(sanitize_offset(100), 64);
        assert_eq!(sanitize_shear(-100), -32);
        assert_eq!(sanitize_bayer_levels(1), 2);
        assert_eq!(sanitize_block_cell(1), 4);
        assert_eq!(wrap_coord(-1, 8), 7);
    }

    #[test]
    fn atkinson_exact_diffusion_identity_strength_alpha_and_sanitizing() {
        let input = Surface::from_pixels(
            3,
            1,
            vec![
                Rgba8::new(120, 120, 120, 0),
                Rgba8::new(120, 120, 120, 77),
                Rgba8::new(120, 120, 120, 201),
            ],
        )
        .unwrap();
        let output = atkinson(&input, 0.5, 1.0);
        assert_eq!(output.pixels()[0], Rgba8::new(0, 0, 0, 0));
        assert_eq!(output.pixels()[1], Rgba8::new(255, 255, 255, 77));
        assert_eq!(output.pixels()[2], Rgba8::new(0, 0, 0, 201));
        assert!(
            output
                .pixels()
                .iter()
                .all(|p| p.r == p.g && p.g == p.b && (p.r == 0 || p.r == 255))
        );
        assert_eq!(atkinson(&input, 0.5, 0.0), input);
        let half = atkinson(&input, 0.5, 0.5);
        assert_eq!(half.pixels()[0].r, 59);
        assert_eq!(half.pixels()[1].r, 187);
        assert_eq!(half.pixels()[1].a, 77);
        assert!(
            EffectSpec::Atkinson {
                threshold: f32::NAN,
                amount: 1.0,
                color: false,
            }
            .sanitized()
            .is_identity()
                == false
        );
        let spec = EffectSpec::Atkinson {
            threshold: 0.5,
            amount: 1.0,
            color: false,
        };
        assert_eq!(spec.mode_id(), 95);
        assert_eq!(EffectSpec::from_mode_id(95), Some(spec));
        assert!(spec.runs_on_cpu_only());
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&serde_json::to_string(&spec).unwrap()).unwrap(),
            spec
        );
        assert!(
            EffectSpec::Atkinson {
                threshold: 0.5,
                amount: 0.0,
                color: false,
            }
            .is_identity()
        );
        let clean = EffectSpec::Atkinson {
            threshold: f32::NAN,
            amount: f32::NAN,
            color: false,
        }
        .sanitized();
        assert_eq!(clean, spec);
    }

    #[test]
    fn dither3_exact_algorithms_identity_alpha_and_metadata() {
        let input = Surface::from_pixels(
            3,
            1,
            vec![
                Rgba8::new(120, 120, 120, 0),
                Rgba8::new(120, 120, 120, 77),
                Rgba8::new(120, 120, 120, 201),
            ],
        )
        .unwrap();
        let fs = floyd_steinberg(&input, 0.5, 1.0);
        assert_eq!(fs.pixels()[0], Rgba8::new(0, 0, 0, 0));
        assert_eq!(fs.pixels()[1], Rgba8::new(255, 255, 255, 77));
        assert_eq!(fs.pixels()[2], Rgba8::new(0, 0, 0, 201));
        assert_eq!(floyd_steinberg(&input, 0.5, 0.0), input);
        assert!(
            EffectSpec::FloydSteinberg {
                threshold: 0.5,
                amount: 1.0,
                color: false,
            }
            .runs_on_cpu_only()
        );
        assert_eq!(
            EffectSpec::FloydSteinberg {
                threshold: f32::NAN,
                amount: f32::NAN,
                color: false,
            }
            .sanitized(),
            EffectSpec::from_mode_id(96).unwrap()
        );

        let one = Surface::new(1, 1, Rgba8::new(120, 120, 120, 66));
        let lab = crate::recolor_effects::rgba_to_oklab(Rgba8::new(120, 120, 120, 255));
        let colors = crate::recolor_effects::PALETTE_MAP_DEFAULT_COLORS;
        let palette = colors.map(crate::recolor_effects::rgba_to_oklab);
        let expected = (0..6)
            .min_by(|a, b| {
                let da = (lab[0] - palette[*a][0]) / 0.18;
                let db = (lab[0] - palette[*b][0]) / 0.18;
                (da * da).total_cmp(&(db * db))
            })
            .unwrap();
        let mapped = palette_dither(&one, 0, 1.0);
        assert_eq!(mapped.pixels()[0], colors[expected].with_alpha(66));
        assert_eq!(palette_dither(&one, 1, 0.0), one);
        assert_eq!(
            EffectSpec::PaletteDither {
                kernel: 9,
                amount: f32::NAN,
                palette: 0,
            }
            .sanitized(),
            EffectSpec::PaletteDither {
                kernel: 1,
                amount: 1.0,
                palette: 0,
            }
        );
        assert!(
            EffectSpec::PaletteDither {
                kernel: 0,
                amount: 1.0,
                palette: 0,
            }
            .runs_on_cpu_only()
        );

        assert_eq!(BLUE_NOISE_64[0], 231);
        assert_eq!(blue_noise_channel(100, 0, 0, 2), 255);
        assert_eq!(blue_noise_channel(100, 16, 0, 2), 0);
        let blue = blue_noise(&one, 3, 1.0);
        assert_eq!(blue.pixels()[0].a, 66);
        assert_eq!(blue_noise(&one, 2, 0.0), one);
        assert!(
            !EffectSpec::BlueNoise {
                levels: 2,
                amount: 1.0,
                color: false,
            }
            .runs_on_cpu_only()
        );
        assert_eq!(
            EffectSpec::BlueNoise {
                levels: 99,
                amount: f32::NAN,
                color: false,
            }
            .sanitized(),
            EffectSpec::BlueNoise {
                levels: 4,
                amount: 1.0,
                color: false,
            }
        );
        for spec in [
            EffectSpec::from_mode_id(96).unwrap(),
            EffectSpec::from_mode_id(97).unwrap(),
            EffectSpec::from_mode_id(98).unwrap(),
        ] {
            assert_eq!(
                serde_json::from_str::<EffectSpec>(&serde_json::to_string(&spec).unwrap()).unwrap(),
                spec
            );
            assert!(EffectSpec::from_mode_id(99).is_none());
        }
    }

    #[test]
    fn dither_color_and_extended_palette_are_backward_compatible() {
        let old_a: EffectSpec =
            serde_json::from_str(r#"{"atkinson":{"threshold":0.5,"amount":1.0}}"#).unwrap();
        let old_f: EffectSpec =
            serde_json::from_str(r#"{"floyd_steinberg":{"threshold":0.5,"amount":1.0}}"#).unwrap();
        let old_p: EffectSpec =
            serde_json::from_str(r#"{"palette_dither":{"kernel":0,"amount":1.0}}"#).unwrap();
        let old_b: EffectSpec =
            serde_json::from_str(r#"{"blue_noise":{"levels":2,"amount":1.0}}"#).unwrap();
        assert!(matches!(old_a, EffectSpec::Atkinson { color: false, .. }));
        assert!(matches!(
            old_f,
            EffectSpec::FloydSteinberg { color: false, .. }
        ));
        assert!(matches!(
            old_p,
            EffectSpec::PaletteDither { palette: 0, .. }
        ));
        assert!(matches!(old_b, EffectSpec::BlueNoise { color: false, .. }));

        let rgb = Surface::new(1, 1, Rgba8::new(100, 50, 200, 77));
        assert_eq!(
            atkinson_with_color(&rgb, 0.5, 1.0, true).pixels()[0],
            Rgba8::new(0, 0, 255, 77)
        );
        assert_eq!(
            floyd_steinberg_with_color(&rgb, 0.5, 1.0, true).pixels()[0],
            Rgba8::new(0, 0, 255, 77)
        );
        assert_eq!(atkinson_with_color(&rgb, 0.5, 0.0, true), rgb);
        assert_eq!(floyd_steinberg_with_color(&rgb, 0.5, 0.0, true), rgb);
        let mut pixels = vec![Rgba8::BLACK; 17];
        pixels[16] = Rgba8::new(100, 50, 251, 91);
        let wide = Surface::from_pixels(17, 1, pixels).unwrap();
        assert_eq!(
            blue_noise_with_color(&wide, 2, 1.0, true).pixels()[16],
            Rgba8::new(0, 0, 255, 91)
        );
        assert_eq!(blue_noise_with_color(&wide, 2, 0.0, true), wide);

        for i in 0..16 {
            for j in 0..i {
                assert_ne!(DITHER_PALETTE_EXTENDED_16[i], DITHER_PALETTE_EXTENDED_16[j]);
            }
        }
        let colored = Surface::new(1, 1, Rgba8::new(200, 40, 50, 66));
        let extended = palette_dither_with_palette(&colored, 0, 1.0, 1);
        assert!(DITHER_PALETTE_EXTENDED_16.contains(&extended.pixels()[0].with_alpha(255)));
        assert_eq!(extended.pixels()[0].a, 66);
        assert_eq!(
            palette_dither(&colored, 0, 1.0),
            palette_dither_with_palette(&colored, 0, 1.0, 0)
        );
        assert_eq!(palette_dither_with_palette(&colored, 0, 0.0, 1), colored);
        let spec = EffectSpec::PaletteDither {
            kernel: 1,
            amount: 1.0,
            palette: 1,
        };
        assert_eq!(
            serde_json::from_str::<EffectSpec>(&serde_json::to_string(&spec).unwrap()).unwrap(),
            spec
        );
        assert_eq!(
            EffectSpec::PaletteDither {
                kernel: 0,
                amount: 1.0,
                palette: 99
            }
            .sanitized(),
            EffectSpec::PaletteDither {
                kernel: 0,
                amount: 1.0,
                palette: 1
            }
        );
    }

    #[test]
    fn neonfy_default_is_cool_vivid_and_pushes_whites_without_flattening_colors() {
        let mut spec = EffectSpec::from_mode_id(84).expect("Neonfy");
        if let EffectSpec::Neonfy { glow, .. } = &mut spec {
            *glow = 0.0;
        }
        let dark = apply_effect(&Surface::new(1, 1, Rgba8::new(64, 64, 64, 90)), &spec);
        assert!(dark.pixels()[0].b > dark.pixels()[0].r + 30);
        assert!(dark.pixels()[0].b > dark.pixels()[0].g);
        assert_eq!(dark.pixels()[0].a, 90);

        let light = apply_effect(&Surface::new(1, 1, Rgba8::new(200, 200, 200, 255)), &spec);
        assert!(
            light.pixels()[0].r > 240 && light.pixels()[0].g > 240 && light.pixels()[0].b > 240
        );

        let red = apply_effect(&Surface::new(1, 1, Rgba8::new(200, 40, 30, 255)), &spec);
        assert!(red.pixels()[0].r > red.pixels()[0].g + 100);
        assert!(red.pixels()[0].r > red.pixels()[0].b + 100);
    }

    #[test]
    fn neonfy_identity_sanitizing_alpha_and_cpu_status_are_stable() {
        let input = Surface::from_pixels(
            3,
            1,
            vec![
                Rgba8::new(10, 20, 30, 0),
                Rgba8::new(100, 150, 200, 77),
                Rgba8::WHITE,
            ],
        )
        .expect("surface");
        let mut identity = EffectSpec::from_mode_id(84).expect("Neonfy");
        if let EffectSpec::Neonfy { strength, .. } = &mut identity {
            *strength = 0.0;
        }
        assert_eq!(apply_effect(&input, &identity), input);
        assert!(identity.is_identity());
        assert!(identity.runs_on_cpu_only());
        assert_eq!(identity.mode_id(), 84);

        let output = apply_effect(&input, &EffectSpec::from_mode_id(84).expect("Neonfy"));
        for (source, result) in input.pixels().iter().zip(output.pixels()) {
            assert_eq!(source.a, result.a);
        }
        let invalid = EffectSpec::Neonfy {
            strength: f32::NAN,
            whiteness: f32::INFINITY,
            neonization: -1.0,
            cool_tint: 2.0,
            glow: f32::NAN,
        }
        .sanitized();
        assert_eq!(
            invalid,
            EffectSpec::Neonfy {
                strength: 0.0,
                whiteness: 0.0,
                neonization: 0.0,
                cool_tint: 1.0,
                glow: 0.0,
            }
        );
        let extended = EffectSpec::Neonfy {
            strength: 1.0,
            whiteness: 1.0,
            neonization: 99.0,
            cool_tint: 1.0,
            glow: 99.0,
        }
        .sanitized();
        assert_eq!(
            extended,
            EffectSpec::Neonfy {
                strength: 1.0,
                whiteness: 1.0,
                neonization: NEONFY_EXTENDED_MAX,
                cool_tint: 1.0,
                glow: NEONFY_EXTENDED_MAX,
            }
        );
    }
}
