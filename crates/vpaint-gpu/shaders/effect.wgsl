// GPU pointwise effect pass for Vulkan Paint.
//
// One dispatch applies one `vpaint_core::EffectSpec` to a whole surface. The
// shader mirrors `vpaint_core::effects::apply_effect_pixel` exactly:
//
// * math runs on the stored 8-bit sRGB-encoded channels normalized to [0, 1]
//   (`textureLoad` on an `Rgba8Unorm` texture returns `value / 255`), there is
//   no linear <-> sRGB conversion,
// * the result is clamped to [0, 1] (the CPU uses `Rgba8::from_f32`, which
//   clamps as well),
// * alpha is carried over from the input pixel unchanged.
//
// Mode ids (must match `EffectParams::from_spec` in `src/engine.rs`):
// 0 Invert, 1 Grayscale (Rec. 601), 2 BrightnessContrast, 3 Sepia,
// 4 GaussianBlur (handled by blur.wgsl and never dispatched here),
// 5 Levels, 6 Posterize, 13 Curves, 18 HueSaturation.
//
// Levels, Posterize and Curves are pure per-channel u8 -> u8 maps: their
// 256-entry LUTs are computed by vpaint-core (`levels_lut` / `posterize_lut` /
// `curves_lut`) and uploaded as a read-only storage buffer. Indexing the CPU LUT
// keeps the GPU output bit-exact with the CPU reference (no `pow()`/`floor()`
// drift).

struct EffectParams {
    mode: u32,
    // Per-mode parameters, already sanitized by the CPU side:
    // mode 2: p0 = brightness, p1 = contrast
    // mode 5: p0 = black, p1 = white, p2 = gamma (informational; LUT is used)
    // mode 6: p0 = levels (informational; LUT is used)
    p0: f32,
    p1: f32,
    p2: f32,
    p3: f32,
    // AutoLevel (mode 23): p0/p1 = R (min, span), p2/p3 = G (min, span),
    // m0/m1 = B (min, span). A span of 0 leaves the channel unchanged.
    m0: f32,
    m1: f32,
    // Clouds (mode 26): the wrapping u32 lattice hash seed.
    seed: u32,
};

@group(0) @binding(0) var<uniform> params: EffectParams;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var dst_tex: texture_storage_2d<rgba8unorm, write>;
// 256 entries, each the mapped 8-bit value (0..255) for that input index.
@group(0) @binding(3) var<storage, read> lut: array<u32>;
// Fractal axis maps: [x -> (x-cx)/scale/zoom, y -> (y-cy)/scale/zoom].
@group(0) @binding(4) var<storage, read> aux: array<f32>;

// Maps one normalized 8-bit channel through the CPU LUT. The source texture is
// `Rgba8Unorm`, so the channel is exactly k / 255 and rounding recovers k.
fn lut_channel(channel: f32) -> f32 {
    let index = u32(round(clamp(channel, 0.0, 1.0) * 255.0));
    return f32(lut[index]) / 255.0;
}

// Recovers the exact CPU normalization `byte as f32 / 255.0`. The backend's
// unorm -> float conversion may differ from that by one ulp, which could flip
// the Threshold comparison at a boundary.
fn exact_channel(channel: f32) -> f32 {
    let byte = clamp(round(clamp(channel, 0.0, 1.0) * 255.0), 0.0, 255.0);
    return byte / 255.0;
}

// Deterministic wrapping u32 hash for the Noise effect; mirrors
// `vpaint_core::effects::noise_hash` exactly (u32 arithmetic wraps in WGSL).
fn noise_hash(x: u32, y: u32, seed: u32) -> u32 {
    var value = x * 0x9e3779b1u ^ y * 0x85ebca77u ^ seed * 0xc2b2ae3du ^ 0x27d4eb2fu;
    value = (value ^ 61u) ^ (value >> 16u);
    value = value + (value << 3u);
    value = value ^ (value >> 4u);
    value = value * 0x27d4eb2du;
    return value ^ (value >> 15u);
}

// Positive remainder. Must match `vpaint_core::effects::wrap_coord`.
fn wrap_coord(value: i32, size: i32) -> i32 {
    if (size <= 0) {
        return 0;
    }
    var wrapped = value % size;
    if (wrapped < 0) {
        wrapped = wrapped + size;
    }
    return wrapped;
}

// 4×4 Bayer index 0..15. Must match `BAYER4` in vpaint-core.
fn bayer4(index: u32) -> u32 {
    switch (index) {
        case 0u: { return 0u; }
        case 1u: { return 8u; }
        case 2u: { return 2u; }
        case 3u: { return 10u; }
        case 4u: { return 12u; }
        case 5u: { return 4u; }
        case 6u: { return 14u; }
        case 7u: { return 6u; }
        case 8u: { return 3u; }
        case 9u: { return 11u; }
        case 10u: { return 1u; }
        case 11u: { return 9u; }
        case 12u: { return 15u; }
        case 13u: { return 7u; }
        case 14u: { return 13u; }
        case 15u: { return 5u; }
        default: { return 0u; }
    }
}

fn bayer_channel(channel: u32, x: u32, y: u32, levels: u32) -> u32 {
    let steps = clamp(levels, 2u, 8u) - 1u;
    let bayer = bayer4((y & 3u) * 4u + (x & 3u));
    let scaled = channel * steps + bayer * 16u;
    let quant = min(scaled / 256u, steps);
    return quant * 255u / steps;
}

fn blue_noise_channel(luma: u32, x: u32, y: u32, levels: u32) -> u32 {
    let steps = clamp(levels, 2u, 4u) - 1u;
    let mask = u32(aux[(y % 64u) * 64u + x % 64u] + 0.5);
    let scaled = 2u * luma * steps * 256u + (2u * mask + 1u) * 255u;
    let quant = min(scaled / 130560u, steps);
    return quant * 255u / steps;
}

fn triangle_shift(dist: u32, period: u32, amplitude: u32) -> i32 {
    if (amplitude == 0u) {
        return 0;
    }
    let half = max(period / 2u, 1u);
    let t = dist % period;
    var tri = t;
    if (t >= half) {
        tri = period - t;
    }
    return i32(tri * 2u * amplitude / half) - i32(amplitude);
}

fn bleach_channel(channel: u32, luma: u32) -> u32 {
    let contrasted = clamp(128 + (i32(channel) - 128) * 3 / 2, 0, 255);
    return blend_byte(u32(contrasted), luma, 160u);
}

// Integer false-color ramp. Must match `vpaint_core::effects::thermal_channel`.
fn thermal_channel(luma: u32, a0: u32, a1: u32, a2: u32, a3: u32, a4: u32) -> u32 {
    if (luma <= 64u) {
        return (a0 * (64u - luma) + a1 * luma) / 64u;
    }
    if (luma <= 128u) {
        let t = luma - 64u;
        return (a1 * (64u - t) + a2 * t) / 64u;
    }
    if (luma <= 192u) {
        let t = luma - 128u;
        return (a2 * (64u - t) + a3 * t) / 64u;
    }
    let t = luma - 192u;
    return (a3 * (63u - t) + a4 * t) / 63u;
}

fn blend_byte(src: u32, other: u32, amount: u32) -> u32 {
    return (src * (255u - amount) + other * amount) / 255u;
}

fn sample_rgb_bytes(x: i32, y: i32) -> vec3<u32> {
    let s = sample_exact(x, y);
    return vec3<u32>(
        u32(round(s.r * 255.0)),
        u32(round(s.g * 255.0)),
        u32(round(s.b * 255.0)),
    );
}

fn luma3(rgb: vec3<u32>) -> u32 {
    return (299u * rgb.x + 587u * rgb.y + 114u * rgb.z) / 1000u;
}

fn screen_byte(base: u32, sample: u32, weight: u32) -> u32 {
    let scaled = sample * weight / 255u;
    return 255u - (255u - base) * (255u - scaled) / 255u;
}

fn next_weight(weight: u32, decay: u32) -> u32 {
    return weight * decay / 255u;
}

fn bytes_out(rgb: vec3<u32>) -> vec3<f32> {
    return vec3<f32>(f32(rgb.x) / 255.0, f32(rgb.y) / 255.0, f32(rgb.z) / 255.0);
}

fn restore_luma(src: vec3<u32>, blurred: vec3<u32>) -> vec3<u32> {
    let delta = i32(luma3(src)) - i32(luma3(blurred));
    return vec3<u32>(
        u32(clamp(i32(blurred.x) + delta, 0, 255)),
        u32(clamp(i32(blurred.y) + delta, 0, 255)),
        u32(clamp(i32(blurred.z) + delta, 0, 255)),
    );
}

/// Normalized noise value in [0, 1) from the top 24 bits of the hash.
fn noise_unit(x: u32, y: u32, seed: u32) -> f32 {
    return f32(noise_hash(x, y, seed) >> 8u) / 16777216.0;
}

// The CPU stores through `Rgba8::from_f32` = `round(clamp(v, 0, 1) * 255)`
// (round half away from zero); doing that explicitly avoids the backend's
// unorm-store tie handling.
fn cube_sample(r: u32, g: u32, b: u32, n: u32) -> vec3<f32> {
    let packed = lut[r + n * (g + n * b)];
    return vec3<f32>(
        f32(packed & 255u),
        f32((packed >> 8u) & 255u),
        f32((packed >> 16u) & 255u),
    );
}

fn cube_coord(input: f32, domain_min: f32, domain_max: f32, n: f32) -> f32 {
    let span = domain_max - domain_min;
    if (span > 0.0) {
        return clamp((input - domain_min) / span, 0.0, 1.0) * (n - 1.0);
    }
    return 0.0;
}

fn cube_mix(old: f32, value: f32, strength: f32) -> f32 {
    return clamp(round_half_away(old + (value - old) * strength), 0.0, 255.0);
}

fn cpu_round(value: f32) -> f32 {
    let scaled = clamp(value, 0.0, 1.0) * 255.0;
    return floor(scaled + 0.5) / 255.0;
}

// Rust's `f32::round()` (half away from zero), comparison-based so `x + 0.5`
// cannot round up in f32.
fn round_half_away(value: f32) -> f32 {
    if (value >= 0.0) {
        let base = floor(value);
        if (value - base >= 0.5) {
            return base + 1.0;
        }
        return base;
    }
    let base = ceil(value);
    if (base - value >= 0.5) {
        return base - 1.0;
    }
    return base;
}

const CLOUDS_OCTAVES: u32 = 4u;

// Wrapping u32 lattice hash of `vpaint_core::effects::clouds_hash`; WGSL u32
// arithmetic wraps modulo 2^32 exactly like Rust's `wrapping_*` calls.
fn clouds_hash(ix: i32, iy: i32, seed: u32) -> u32 {
    var h = seed ^ 0x9E3779B9u;
    h = (h + u32(ix)) * 0x85EBCA6Bu;
    h = h ^ (h >> 13u);
    h = (h + u32(iy)) * 0xC2B2AE35u;
    h = h ^ (h >> 16u);
    h = h * 0x27D4EB2Fu;
    return h ^ (h >> 15u);
}

fn clouds_unit(ix: i32, iy: i32, seed: u32) -> f32 {
    return f32(clouds_hash(ix, iy, seed)) / f32(0xFFFFFFFFu);
}

// Deterministic 4-octave value-noise fBm, mirroring
// `vpaint_core::effects::clouds_value` operation by operation.
fn clouds_value(x: u32, y: u32, scale: f32, seed: u32) -> f32 {
    var total = 0.0;
    var amplitude = 1.0;
    var amplitude_sum = 0.0;
    for (var octave: u32 = 0u; octave < CLOUDS_OCTAVES; octave = octave + 1u) {
        let frequency = f32(1u << octave) / scale;
        let sample_x = f32(x) * frequency;
        let sample_y = f32(y) * frequency;
        let lattice_x = floor(sample_x);
        let lattice_y = floor(sample_y);
        let tx = sample_x - lattice_x;
        let ty = sample_y - lattice_y;
        let u = tx * tx * (3.0 - 2.0 * tx);
        let v = ty * ty * (3.0 - 2.0 * ty);
        let ix = i32(lattice_x);
        let iy = i32(lattice_y);
        let n00 = clouds_unit(ix, iy, seed);
        let n10 = clouds_unit(ix + 1, iy, seed);
        let n01 = clouds_unit(ix, iy + 1, seed);
        let n11 = clouds_unit(ix + 1, iy + 1, seed);
        let top = n00 + (n10 - n00) * u;
        let bottom = n01 + (n11 - n01) * u;
        let value = top + (bottom - top) * v;
        total = total + value * amplitude;
        amplitude_sum = amplitude_sum + amplitude;
        amplitude = amplitude * 0.5;
    }
    return clamp(total / amplitude_sum, 0.0, 1.0);
}

// Deterministic .5 tie-break shared with the CPU distortions
// (`vpaint_core::NEAREST_SAMPLE_BIAS`), so CPU/GPU ulp drift cannot pick
// different neighbour pixels.
const NEAREST_SAMPLE_BIAS: f32 = 1e-4;

// Nearest-neighbour RGBA sample with the shared bias and edge clamping.
fn nearest_sample_rgba(coords: vec2<f32>) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(src_tex));
    let p = clamp(
        vec2<i32>(
            i32(round_half_away(coords.x + NEAREST_SAMPLE_BIAS)),
            i32(round_half_away(coords.y + NEAREST_SAMPLE_BIAS)),
        ),
        vec2<i32>(0),
        dims - vec2<i32>(1),
    );
    let raw = textureLoad(src_tex, p, 0);
    return vec4<f32>(
        exact_channel(raw.r),
        exact_channel(raw.g),
        exact_channel(raw.b),
        exact_channel(raw.a),
    );
}

// Integer clamp sample. Modes 55/56 use this so the GPU picks the same byte
// the CPU indexes, without the nearest-bias rounding of distortions.
fn sample_exact(x: i32, y: i32) -> vec4<f32> {
    let dims = vec2<i32>(textureDimensions(src_tex));
    let p = clamp(vec2<i32>(x, y), vec2<i32>(0), dims - vec2<i32>(1));
    let raw = textureLoad(src_tex, p, 0);
    return vec4<f32>(
        exact_channel(raw.r),
        exact_channel(raw.g),
        exact_channel(raw.b),
        exact_channel(raw.a),
    );
}

// `f32::EPSILON` as used by the CPU reference.
const F32_EPSILON: f32 = 1.1920929e-7;

// Rust's `f32::rem_euclid`: truncated remainder, then shift into `[0, |m|)`.
fn rem_euclid_f32(value: f32, modulus: f32) -> f32 {
    let remainder = value % modulus;
    if (remainder < 0.0) {
        return remainder + abs(modulus);
    }
    return remainder;
}

// Mirrors `vpaint_core::effects::rgb_to_hsl`: hue in degrees `[0, 360)`,
// saturation/lightness in `[0, 1]`.
fn rgb_to_hsl(rgb: vec3<f32>) -> vec3<f32> {
    let maximum = max(rgb.r, max(rgb.g, rgb.b));
    let minimum = min(rgb.r, min(rgb.g, rgb.b));
    let lightness = (maximum + minimum) / 2.0;
    let delta = maximum - minimum;
    if (delta <= F32_EPSILON) {
        return vec3<f32>(0.0, 0.0, clamp(lightness, 0.0, 1.0));
    }
    var saturation = 0.0;
    if (lightness > 0.5) {
        saturation = delta / (2.0 - maximum - minimum);
    } else {
        saturation = delta / (maximum + minimum);
    }
    var hue = 0.0;
    if (abs(maximum - rgb.r) <= F32_EPSILON) {
        hue = 60.0 * rem_euclid_f32((rgb.g - rgb.b) / delta, 6.0);
    } else if (abs(maximum - rgb.g) <= F32_EPSILON) {
        hue = 60.0 * ((rgb.b - rgb.r) / delta + 2.0);
    } else {
        hue = 60.0 * ((rgb.r - rgb.g) / delta + 4.0);
    }
    if (hue < 0.0) {
        hue = hue + 360.0;
    }
    return vec3<f32>(
        rem_euclid_f32(hue, 360.0),
        clamp(saturation, 0.0, 1.0),
        clamp(lightness, 0.0, 1.0),
    );
}

fn hsl_channel(p: f32, q: f32, t_input: f32) -> f32 {
    let t = rem_euclid_f32(t_input, 1.0);
    if (t < 1.0 / 6.0) {
        return p + (q - p) * 6.0 * t;
    }
    if (t < 0.5) {
        return q;
    }
    if (t < 2.0 / 3.0) {
        return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
    }
    return p;
}

// Mirrors `vpaint_core::effects::hsl_to_rgb`.
fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> vec3<f32> {
    let s = clamp(saturation, 0.0, 1.0);
    let l = clamp(lightness, 0.0, 1.0);
    if (s <= F32_EPSILON) {
        return vec3<f32>(l, l, l);
    }
    let h = rem_euclid_f32(hue, 360.0) / 360.0;
    var q = 0.0;
    if (l < 0.5) {
        q = l * (1.0 + s);
    } else {
        q = l + s - l * s;
    }
    let p = 2.0 * l - q;
    return vec3<f32>(
        hsl_channel(p, q, h + 1.0 / 3.0),
        hsl_channel(p, q, h),
        hsl_channel(p, q, h - 1.0 / 3.0),
    );
}

fn sample_wrap_bytes(x: i32, y: i32) -> vec3<u32> {
    let dims = textureDimensions(src_tex);
    return sample_rgb_bytes(wrap_coord(x, i32(dims.x)), wrap_coord(y, i32(dims.y)));
}

fn streak_walk(
    start: vec3<u32>,
    x: i32,
    y: i32,
    step_x: i32,
    step_y: i32,
    length: u32,
    threshold: u32,
    decay: u32,
) -> vec3<u32> {
    var acc = start;
    var weight = 255u;
    for (var step = 1u; step <= 48u; step++) {
        if (step > length) {
            break;
        }
        weight = next_weight(weight, decay);
        let sample = sample_rgb_bytes(x + step_x * i32(step), y + step_y * i32(step));
        if (luma3(sample) < threshold) {
            break;
        }
        acc = vec3<u32>(
            screen_byte(acc.x, sample.x, weight),
            screen_byte(acc.y, sample.y, weight),
            screen_byte(acc.z, sample.z, weight),
        );
    }
    return acc;
}

fn tracking_sample(x: i32, y: i32, wrap: bool) -> vec3<u32> {
    if (wrap) {
        return sample_wrap_bytes(x, y);
    }
    return sample_rgb_bytes(x, y);
}

fn tracking_tear_rgb(x: i32, y: i32) -> vec3<f32> {
    let src_rgb = sample_rgb_bytes(x, y);
    let chance = u32(params.p2);
    if (chance == 0u) {
        return bytes_out(src_rgb);
    }
    let band = max(u32(params.p0), 1u);
    let amount = u32(params.p1);
    let bar = u32(params.p3);
    let skew = i32(params.m0);
    let wrap = u32(params.m1) != 0u;
    let band_index = u32(y) / band;
    let gate = noise_hash(band_index, 0u, params.seed);
    if ((gate % 256u) >= chance) {
        return bytes_out(src_rgb);
    }
    let span = amount * 2u + 1u;
    let shift = i32(noise_hash(band_index, 1u, params.seed) % span) - i32(amount);
    let dims = textureDimensions(src_tex);
    let hold_x = i32(noise_hash(band_index, 2u, params.seed) % max(dims.x, 1u));
    let invert_bar = (noise_hash(band_index, 3u, params.seed) % 2u) == 1u;
    let local = u32(y) % band;
    let is_bar = bar > 0u && local >= band - bar;
    let shifted = x + shift;
    if (is_bar) {
        if (invert_bar) {
            let sample = tracking_sample(shifted, y, wrap);
            return bytes_out(vec3<u32>(255u - sample.x, 255u - sample.y, 255u - sample.z));
        }
        let sample = tracking_sample(hold_x, y, wrap);
        return bytes_out(sample);
    }
    let green = tracking_sample(shifted, y, wrap);
    let red = tracking_sample(shifted - skew, y, wrap);
    let blue = tracking_sample(shifted + skew, y, wrap);
    return bytes_out(vec3<u32>(red.x, green.y, blue.z));
}

fn chroma_bleed_rgb(x: i32, y: i32) -> vec3<f32> {
    let radius = min(u32(params.p0), 8u);
    let subsample = u32(params.p1);
    let src_rgb = sample_rgb_bytes(x, y);
    if (radius == 0u && subsample == 0u) {
        return bytes_out(src_rgb);
    }
    var blurred = src_rgb;
    if (subsample != 0u) {
        let dims = textureDimensions(src_tex);
        let x0 = u32(x) & ~1u;
        var x1 = x0;
        if (x0 + 1u < dims.x) {
            x1 = x0 + 1u;
        }
        let left = sample_rgb_bytes(i32(x0), y);
        if (x0 == x1) {
            blurred = left;
        } else {
            let right = sample_rgb_bytes(i32(x1), y);
            blurred = vec3<u32>((left.x + right.x) / 2u, (left.y + right.y) / 2u, (left.z + right.z) / 2u);
        }
    } else {
        var sum = vec3<u32>(0u, 0u, 0u);
        let span = i32(radius);
        for (var dx = -24; dx <= 24; dx++) {
            if (dx < -span || dx > span) {
                continue;
            }
            sum += sample_rgb_bytes(x + dx, y);
        }
        let count = radius * 2u + 1u;
        blurred = sum / count;
    }
    return bytes_out(restore_luma(src_rgb, blurred));
}

fn echo_trail_rgb(x: i32, y: i32) -> vec3<f32> {
    let dx = i32(params.p0);
    let dy = i32(params.p1);
    let count = min(u32(params.p2), 6u);
    let decay = u32(params.p3);
    let src_rgb = sample_rgb_bytes(x, y);
    if (count == 0u || decay == 0u || (dx == 0 && dy == 0)) {
        return bytes_out(src_rgb);
    }
    var acc = src_rgb;
    var weight = 255u;
    for (var step = 1u; step <= 6u; step++) {
        if (step > count) {
            break;
        }
        weight = next_weight(weight, decay);
        let sample = sample_rgb_bytes(x + dx * i32(step), y + dy * i32(step));
        acc = vec3<u32>(
            blend_byte(acc.x, sample.x, weight),
            blend_byte(acc.y, sample.y, weight),
            blend_byte(acc.z, sample.z, weight),
        );
    }
    return bytes_out(acc);
}

fn luma_at(x: i32, y: i32) -> i32 {
    return i32(luma3(sample_rgb_bytes(x, y)));
}

fn edge_displace_rgb(x: i32, y: i32) -> vec3<f32> {
    let amount = min(u32(params.p0), 16u);
    let threshold = u32(params.p1);
    let max_shift = min(u32(params.p2), 16u);
    let axis = u32(params.p3);
    let src_rgb = sample_rgb_bytes(x, y);
    if (amount == 0u || max_shift == 0u) {
        return bytes_out(src_rgb);
    }
    let l00 = luma_at(x - 1, y - 1);
    let l10 = luma_at(x, y - 1);
    let l20 = luma_at(x + 1, y - 1);
    let l01 = luma_at(x - 1, y);
    let l21 = luma_at(x + 1, y);
    let l02 = luma_at(x - 1, y + 1);
    let l12 = luma_at(x, y + 1);
    let l22 = luma_at(x + 1, y + 1);
    let gx = (l20 + 2 * l21 + l22) - (l00 + 2 * l01 + l02);
    let gy = (l02 + 2 * l12 + l22) - (l00 + 2 * l10 + l20);
    if (abs(gx) + abs(gy) < i32(threshold) * 4) {
        return bytes_out(src_rgb);
    }
    var dx = clamp((gx * i32(amount)) / 255, -i32(max_shift), i32(max_shift));
    var dy = clamp((gy * i32(amount)) / 255, -i32(max_shift), i32(max_shift));
    if (axis == 1u) {
        dy = 0;
    } else if (axis == 2u) {
        dx = 0;
    }
    return bytes_out(sample_rgb_bytes(x + dx, y + dy));
}

fn macroblock_rgb(x: i32, y: i32) -> vec3<f32> {
    let cell = max(u32(params.p0), 1u);
    let chance = u32(params.p1);
    let amount = u32(params.p2);
    let src_rgb = sample_rgb_bytes(x, y);
    if (chance == 0u || amount == 0u) {
        return bytes_out(src_rgb);
    }
    let hash = noise_hash(u32(x) / cell, u32(y) / cell, params.seed);
    if ((hash % 256u) >= chance) {
        return bytes_out(src_rgb);
    }
    let span = amount * 2u + 1u;
    let dx = i32(hash % span) - i32(amount);
    let dy = i32((hash / span) % span) - i32(amount);
    if (dx == 0 && dy == 0) {
        return bytes_out(src_rgb);
    }
    return bytes_out(sample_rgb_bytes(x + dx * i32(cell), y + dy * i32(cell)));
}

fn bit_crush_rgb(x: i32, y: i32) -> vec3<f32> {
    let amount = params.seed;
    let src_rgb = sample_rgb_bytes(x, y);
    if (amount == 0u) {
        return bytes_out(src_rgb);
    }
    let shift_r = min(u32(params.p0), 6u);
    let shift_g = min(u32(params.p1), 6u);
    let shift_b = min(u32(params.p2), 6u);
    let mask = u32(params.p3);
    let pattern = (u32(x) * u32(params.m0) + u32(y) * u32(params.m1)) & mask;
    let bent = vec3<u32>(
        ((src_rgb.x >> shift_r) << shift_r) ^ pattern,
        ((src_rgb.y >> shift_g) << shift_g) ^ pattern,
        ((src_rgb.z >> shift_b) << shift_b) ^ pattern,
    );
    return bytes_out(vec3<u32>(
        blend_byte(src_rgb.x, bent.x, amount),
        blend_byte(src_rgb.y, bent.y, amount),
        blend_byte(src_rgb.z, bent.z, amount),
    ));
}

fn signal_dropout_rgb(x: i32, y: i32) -> vec3<f32> {
    let chance = u32(params.p0);
    let src_rgb = sample_rgb_bytes(x, y);
    if (chance == 0u) {
        return bytes_out(src_rgb);
    }
    let dims = textureDimensions(src_tex);
    let vertical = u32(params.m0) != 0u;
    let line = select(u32(y), u32(x), vertical);
    let position = select(u32(x), u32(y), vertical);
    let line_length = select(dims.x, dims.y, vertical);
    if ((noise_hash(0u, line, params.seed) % 256u) >= chance) {
        return bytes_out(src_rgb);
    }
    let max_bars = max(u32(params.p1), 1u);
    let max_width = max(u32(params.p2), 1u);
    let mode = u32(params.p3);
    let bars = 1u + noise_hash(1u, line, params.seed) % max_bars;
    var hit = false;
    var start = 0u;
    for (var bar = 0u; bar < 3u; bar++) {
        if (bar >= bars) {
            break;
        }
        let bar_start = noise_hash(2u + bar, line, params.seed) % max(line_length, 1u);
        let span = 1u + noise_hash(8u + bar, line, params.seed) % max_width;
        if (position >= bar_start && position < bar_start + span && position < line_length) {
            hit = true;
            start = bar_start;
            break;
        }
    }
    if (!hit) {
        return bytes_out(src_rgb);
    }
    if (mode == 0u) {
        return bytes_out(vec3<u32>(0u, 0u, 0u));
    }
    if (mode == 1u) {
        return bytes_out(vec3<u32>(255u, 255u, 255u));
    }
    if (mode == 2u) {
        return bytes_out(vec3<u32>(255u - src_rgb.x, 255u - src_rgb.y, 255u - src_rgb.z));
    }
    let held_x = select(i32(start), x, vertical);
    let held_y = select(y, i32(start), vertical);
    return bytes_out(sample_rgb_bytes(held_x, held_y));
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let dims = textureDimensions(dst_tex);
    if (gid.x >= dims.x || gid.y >= dims.y) {
        return;
    }
    let coord = vec2<i32>(i32(gid.x), i32(gid.y));
    let src = textureLoad(src_tex, coord, 0);
    let c = src.rgb;
    var out_alpha = src.a;

    var out: vec3<f32>;
    if (params.mode == 0u) {
        // Invert: c' = 1 - c
        out = vec3<f32>(1.0) - c;
    } else if (params.mode == 1u) {
        // Grayscale: Rec. 601 luma, same coefficients as vpaint-core.
        let y = 0.299 * c.r + 0.587 * c.g + 0.114 * c.b;
        out = vec3<f32>(y, y, y);
    } else if (params.mode == 2u) {
        // Brightness/Contrast: c' = (c - 0.5) * (1 + contrast) + 0.5 + brightness
        out = (c - vec3<f32>(0.5)) * (1.0 + params.p1) + vec3<f32>(0.5)
            + vec3<f32>(params.p0);
    } else if (params.mode == 3u) {
        // Sepia matrix, same coefficients as vpaint-core.
        out = vec3<f32>(
            0.393 * c.r + 0.769 * c.g + 0.189 * c.b,
            0.349 * c.r + 0.686 * c.g + 0.168 * c.b,
            0.272 * c.r + 0.534 * c.g + 0.131 * c.b,
        );
    } else if (params.mode == 5u || params.mode == 6u || params.mode == 13u) {
        // Levels, Posterize and Curves: identical per-channel LUT path.
        out = vec3<f32>(
            lut_channel(c.r),
            lut_channel(c.g),
            lut_channel(c.b),
        );
    } else if (params.mode == 9u) {
        // Threshold: black/white split of the Rec. 601 luma at `level` (p0).
        // The CPU clamps the luma into [0, 1] before comparing.
        let level = params.p0;
        let y = 0.299 * exact_channel(c.r) + 0.587 * exact_channel(c.g)
            + 0.114 * exact_channel(c.b);
        if (clamp(y, 0.0, 1.0) >= level) {
            out = vec3<f32>(1.0);
        } else {
            out = vec3<f32>(0.0);
        }
    } else if (params.mode == 10u) {
        // Noise: deterministic additive noise from the integer pixel position.
        let amount = params.p0;
        let x = u32(coord.x);
        let y = u32(coord.y);
        let base = vec3<f32>(
            exact_channel(c.r),
            exact_channel(c.g),
            exact_channel(c.b),
        );
        if (params.p1 != 0.0) {
            // Monochrome: one noise value for R, G and B.
            let n = noise_unit(x, y, 0u);
            out = base + vec3<f32>((n - 0.5) * amount);
        } else {
            let nr = noise_unit(x, y, 0u);
            let ng = noise_unit(x, y, 1u);
            let nb = noise_unit(x, y, 2u);
            out = base
                + vec3<f32>(
                    (nr - 0.5) * amount,
                    (ng - 0.5) * amount,
                    (nb - 0.5) * amount,
                );
        }
    } else if (params.mode == 18u) {
        // Hue/Saturation: RGB -> HSL, shift hue (wrap 360) and add the
        // clamped saturation/lightness offsets, then HSL -> RGB.
        let rgb = vec3<f32>(
            exact_channel(c.r),
            exact_channel(c.g),
            exact_channel(c.b),
        );
        let hsl = rgb_to_hsl(rgb);
        let shifted_hue = rem_euclid_f32(hsl.x + params.p0, 360.0);
        let shifted_saturation = clamp(hsl.y + params.p1, 0.0, 1.0);
        let shifted_lightness = clamp(hsl.z + params.p2, 0.0, 1.0);
        out = hsl_to_rgb(shifted_hue, shifted_saturation, shifted_lightness);
    } else if (params.mode == 19u) {
        // Exposure: p0 is the CPU-precomputed factor `2^amount`.
        let rgb = vec3<f32>(
            exact_channel(c.r),
            exact_channel(c.g),
            exact_channel(c.b),
        );
        out = rgb * params.p0;
    } else if (params.mode == 20u) {
        // Temperature/tint: p0..p2 are the CPU-precomputed channel factors
        // (`1 + 0.3*temperature`, `1 + 0.3*tint`, `1 - 0.3*temperature`), so the
        // GPU does not fuse the factor computation differently from the CPU.
        let rgb = vec3<f32>(
            exact_channel(c.r),
            exact_channel(c.g),
            exact_channel(c.b),
        );
        out = vec3<f32>(
            rgb.r * params.p0,
            rgb.g * params.p1,
            rgb.b * params.p2,
        );
    } else if (params.mode == 21u) {
        // Desaturate: lerp towards the Rec.601 luma; the CPU special-cases the
        // 0 and >= 1 endpoints, which we mirror exactly.
        let rgb = vec3<f32>(
            exact_channel(c.r),
            exact_channel(c.g),
            exact_channel(c.b),
        );
        let grey = 0.299 * rgb.r + 0.587 * rgb.g + 0.114 * rgb.b;
        let amount = params.p0;
        if (amount <= 0.0) {
            out = rgb;
        } else if (amount >= 1.0) {
            out = vec3<f32>(grey, grey, grey);
        } else {
            out = rgb + (vec3<f32>(grey) - rgb) * amount;
        }
    } else if (params.mode == 22u) {
        // InvertAlpha: RGB bytes untouched, alpha' = 255 - alpha.
        out = vec3<f32>(
            exact_channel(c.r),
            exact_channel(c.g),
            exact_channel(c.b),
        );
        out_alpha = 1.0 - src.a;
    } else if (params.mode == 23u) {
        // AutoLevel: per-channel stretch with the CPU-computed (min, span).
        // Span 0 means the CPU kept this channel unchanged (< 1/255 range).
        let rgb = vec3<f32>(
            exact_channel(c.r),
            exact_channel(c.g),
            exact_channel(c.b),
        );
        let mins = vec3<f32>(params.p0, params.p2, params.m0);
        let spans = vec3<f32>(params.p1, params.p3, params.m1);
        var stretched = rgb;
        if (spans.r > 0.0) {
            stretched.r = clamp((rgb.r - mins.r) / spans.r, 0.0, 1.0);
        }
        if (spans.g > 0.0) {
            stretched.g = clamp((rgb.g - mins.g) / spans.g, 0.0, 1.0);
        }
        if (spans.b > 0.0) {
            stretched.b = clamp((rgb.b - mins.b) / spans.b, 0.0, 1.0);
        }
        out = stretched;
    } else if (params.mode == 24u) {
        // Vignette: p0 = amount, p1 = radius. Normalized coordinates with the
        // pixel centre offset, `0.70710677 = FRAC_1_SQRT_2` (ideal corner = 1),
        // matching `vpaint_core::effects::vignette_factor`.
        let size = vec2<f32>(f32(dims.x), f32(dims.y));
        let nx = (f32(coord.x) + 0.5) / size.x - 0.5;
        let ny = (f32(coord.y) + 0.5) / size.y - 0.5;
        let distance = sqrt(nx * nx + ny * ny) / 0.70710677;
        let amount = params.p0;
        let radius = params.p1;
        var t = 0.0;
        if (radius >= 1.0) {
            // radius 1: only the ideal corners reach the full falloff.
            if (distance >= 1.0) {
                t = 1.0;
            }
        } else {
            t = clamp((distance - radius) / (1.0 - radius), 0.0, 1.0);
        }
        let falloff = t * t * (3.0 - 2.0 * t);
        let factor = clamp(1.0 - amount * falloff, 0.0, 1.0);
        out = vec3<f32>(
            exact_channel(c.r),
            exact_channel(c.g),
            exact_channel(c.b),
        ) * factor;
    } else if (params.mode == 26u) {
        // Clouds: deterministic greyscale value-noise fBm from the pixel index.
        let value = clouds_value(u32(coord.x), u32(coord.y), params.p0, params.seed);
        out = vec3<f32>(value, value, value);
    } else if (params.mode == 35u) {
        // Black & White: weighted RGB -> grey. The CPU pre-resolves the weights
        // and their sum (including the epsilon fallback to Rec.601), p0..p2 are
        // the weights and p3 the sum.
        let rgb = vec3<f32>(
            exact_channel(c.r),
            exact_channel(c.g),
            exact_channel(c.b),
        );
        let value = clamp(
            (rgb.r * params.p0 + rgb.g * params.p1 + rgb.b * params.p2) / params.p3,
            0.0,
            1.0,
        );
        out = vec3<f32>(value, value, value);
    } else if (params.mode == 38u) {
        // Red-eye removal: reduce the red channel where it dominates G/B.
        // p0 = sanitized amount; G, B and alpha are untouched.
        let red = round(clamp(c.r, 0.0, 1.0) * 255.0);
        let green = round(clamp(c.g, 0.0, 1.0) * 255.0);
        let blue = round(clamp(c.b, 0.0, 1.0) * 255.0);
        let redness = (red - max(green, blue)) / 255.0;
        if (redness <= 0.15) {
            out = vec3<f32>(
                exact_channel(c.r),
                exact_channel(c.g),
                exact_channel(c.b),
            );
        } else {
            let t = clamp((redness - 0.15) / 0.85, 0.0, 1.0) * params.p0;
            let replacement = (green + blue) / 2.0;
            let new_red = clamp(
                round_half_away(red * (1.0 - t) + replacement * t),
                0.0,
                255.0,
            );
            out = vec3<f32>(
                new_red / 255.0,
                exact_channel(c.g),
                exact_channel(c.b),
            );
        }
    } else if (params.mode == 41u) {
        // Color balance: additive per-channel offsets (0.2 * component).
        out = vec3<f32>(
            exact_channel(c.r) + 0.2 * params.p0,
            exact_channel(c.g) + 0.2 * params.p1,
            exact_channel(c.b) + 0.2 * params.p2,
        );
    } else if (params.mode == 42u) {
        // Highlights & shadows: lift/dampen by the Rec.601 luma.
        // p0 = highlights, p1 = shadows.
        let rgb = vec3<f32>(
            exact_channel(c.r),
            exact_channel(c.g),
            exact_channel(c.b),
        );
        let luma_value = 0.299 * rgb.r + 0.587 * rgb.g + 0.114 * rgb.b;
        let delta = params.p1 * 0.5 * (1.0 - luma_value) * (1.0 - luma_value)
            - params.p0 * 0.5 * luma_value * luma_value;
        out = rgb + vec3<f32>(delta, delta, delta);
    } else if (params.mode == 43u || params.mode == 44u) {
        // Julia (43) and Mandelbrot (44) share one code path so the backend
        // contracts the f32 arithmetic identically for both modes; only the
        // start value and the constant differ.
        let dims = textureDimensions(src_tex);
        let xmap = aux[u32(coord.x)];
        let ymap = aux[dims.x + u32(coord.y)];
        let is_julia = params.mode == 43u;
        // Julia: z0 = axis maps, c = (p0, p1).
        // Mandelbrot: z0 = 0, c = (p0, p1) + axis maps.
        var zr = select(0.0, xmap, is_julia);
        var zi = select(0.0, ymap, is_julia);
        let cr = select(params.p0 + xmap, params.p0, is_julia);
        let ci = select(params.p1 + ymap, params.p1, is_julia);
        let iterations = params.seed;
        var escape = iterations;
        for (var step = 0u; step < iterations; step = step + 1u) {
            // CPU core mirrors this exact rounding pattern (see
            // `complex_square_add` in vpaint-core): real = fma(-zi, zi,
            // fma(zr, zr, cr)) (nested FMA), imaginary = 2*zr*zi + ci (plain).
            let next_r = fma(-zi, zi, fma(zr, zr, cr));
            let next_i = 2.0 * zr * zi + ci;
            zr = next_r;
            zi = next_i;
            if (fma(zr, zr, zi * zi) > 4.0) {
                escape = step + 1u;
                break;
            }
        }
        let grey = f32(escape) / f32(iterations);
        out = vec3<f32>(grey, grey, grey);
    } else if (params.mode == 45u) {
        // Lens: inverse radial map r_src = r / (1 + amount*(1-r)); stable at
        // r == 0 (centre) and r == 1 (corners). nearest+bias+clamp, RGBA.
        let size = vec2<f32>(textureDimensions(src_tex));
        let centre = (size - vec2<f32>(1.0)) / 2.0;
        let half_diag = sqrt(centre.x * centre.x + centre.y * centre.y);
        if (half_diag <= 0.0) {
            out = vec3<f32>(
                exact_channel(c.r),
                exact_channel(c.g),
                exact_channel(c.b),
            );
        } else {
            let vx = f32(coord.x) - centre.x;
            let vy = f32(coord.y) - centre.y;
            let radius = sqrt(vx * vx + vy * vy) / half_diag;
            var factor = 1.0;
            if (radius > 0.0) {
                let source_radius = radius / (1.0 + params.p0 * (1.0 - radius));
                factor = source_radius / radius;
            }
            let sampled = nearest_sample_rgba(vec2<f32>(
                centre.x + vx * factor,
                centre.y + vy * factor,
            ));
            out = sampled.rgb;
            out_alpha = sampled.a;
        }
    } else if (params.mode == 46u) {
        // Dents: deterministic Clouds fBm (seeds 0 and 1) displaces the sample
        // by depth*(noise-0.5) pixels; nearest+bias+clamp, RGBA.
        let noise_x = clouds_value(u32(coord.x), u32(coord.y), params.p0, 0u);
        let noise_y = clouds_value(u32(coord.x), u32(coord.y), params.p0, 1u);
        let sampled = nearest_sample_rgba(vec2<f32>(
            f32(coord.x) + params.p1 * (noise_x - 0.5),
            f32(coord.y) + params.p1 * (noise_y - 0.5),
        ));
        out = sampled.rgb;
        out_alpha = sampled.a;
    } else if (params.mode == 48u) {
        // Polar inversion: factor = lerp(1, radius2/max(|d|^2, eps), amount);
        // centre and corners are fixed points. nearest+bias+clamp, RGBA.
        let size = vec2<f32>(textureDimensions(src_tex));
        let centre = (size - vec2<f32>(1.0)) / 2.0;
        let radius2 = centre.x * centre.x + centre.y * centre.y;
        if (radius2 <= 0.0) {
            out = vec3<f32>(
                exact_channel(c.r),
                exact_channel(c.g),
                exact_channel(c.b),
            );
        } else {
            let dx = f32(coord.x) - centre.x;
            let dy = f32(coord.y) - centre.y;
            let distance_sq = dx * dx + dy * dy;
            let inverted = radius2 / max(distance_sq, 1e-6);
            let factor = 1.0 + (inverted - 1.0) * params.p0;
            let sampled = nearest_sample_rgba(vec2<f32>(
                centre.x + dx * factor,
                centre.y + dy * factor,
            ));
            out = sampled.rgb;
            out_alpha = sampled.a;
        }
    } else if (params.mode == 51u) {
        let threshold = params.p0;
        let r = exact_channel(c.r);
        let g = exact_channel(c.g);
        let b = exact_channel(c.b);
        out = vec3<f32>(
            select(r, 1.0 - r, r > threshold),
            select(g, 1.0 - g, g > threshold),
            select(b, 1.0 - b, b > threshold),
        );
    } else if (params.mode == 52u) {
        let r = exact_channel(c.r);
        let g = exact_channel(c.g);
        let b = exact_channel(c.b);
        let amount = params.p0;
        if (amount == 0.0) {
            out = vec3<f32>(r, g, b);
        } else {
            let maxc = max(r, max(g, b));
            let minc = min(r, min(g, b));
            let saturation = clamp(maxc - minc, 0.0, 1.0);
            var delta = amount * saturation;
            if (amount >= 0.0) {
                delta = amount * (1.0 - saturation);
            }
            let factor = max(1.0 + delta, 0.0);
            let y = 0.299 * r + 0.587 * g + 0.114 * b;
            out = vec3<f32>(
                clamp(y + (r - y) * factor, 0.0, 1.0),
                clamp(y + (g - y) * factor, 0.0, 1.0),
                clamp(y + (b - y) * factor, 0.0, 1.0),
            );
        }
    } else if (params.mode == 53u) {
        let rgb = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        let amount = params.p2;
        if (amount <= 0.0) {
            out = rgb;
        } else {
            let hsl = rgb_to_hsl(rgb);
            let tinted = hsl_to_rgb(params.p0, params.p1, hsl.z);
            out = rgb + (tinted - rgb) * amount;
        }
    } else if (params.mode == 54u) {
        let spacing = max(u32(params.p0), 1u);
        let strength = params.p1;
        let rgb = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        if (strength <= 0.0 || (u32(coord.y) % spacing) != spacing - 1u) {
            out = rgb;
        } else {
            out = rgb * (1.0 - strength);
        }
    } else if (params.mode == 55u) {
        let shift = i32(params.p0);
        let center = sample_exact(coord.x, coord.y);
        let left = sample_exact(coord.x - shift, coord.y);
        let right = sample_exact(coord.x + shift, coord.y);
        out = vec3<f32>(left.r, center.g, right.b);
    } else if (params.mode == 56u) {
        let radius = u32(params.p0);
        if (radius == 0u) {
            out = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        } else {
            let span = radius * 2u + 1u;
            let hash = noise_hash(u32(coord.x), u32(coord.y), params.seed);
            let dx = i32(hash % span) - i32(radius);
            let dy = i32((hash / span) % span) - i32(radius);
            let sample = sample_exact(coord.x + dx, coord.y + dy);
            out = sample.rgb;
        }
    } else if (params.mode == 57u) {
        let amplitude = u32(params.p1);
        if (amplitude == 0u) {
            out = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        } else {
            let period = max(u32(params.p0), 4u);
            let half = period / 2u;
            let t = u32(coord.y) % period;
            var tri = t;
            if (t >= half) {
                tri = period - t;
            }
            let shift = i32(tri * 2u * amplitude / half) - i32(amplitude);
            out = sample_exact(coord.x + shift, coord.y).rgb;
        }
    } else if (params.mode == 58u) {
        let amount = params.seed;
        if (amount == 0u) {
            out = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        } else {
            let tile = max(u32(params.p0), 4u);
            let span = tile * 2u;
            let local = u32(coord.x) % span;
            var folded = local;
            if (local >= tile) {
                folded = span - 1u - local;
            }
            let sample = sample_exact(i32(folded), coord.y);
            if (amount == 255u) {
                out = sample.rgb;
            } else {
                let sr = u32(round(exact_channel(c.r) * 255.0));
                let sg = u32(round(exact_channel(c.g) * 255.0));
                let sb = u32(round(exact_channel(c.b) * 255.0));
                let or = u32(round(sample.r * 255.0));
                let og = u32(round(sample.g * 255.0));
                let ob = u32(round(sample.b * 255.0));
                out = vec3<f32>(
                    f32(blend_byte(sr, or, amount)) / 255.0,
                    f32(blend_byte(sg, og, amount)) / 255.0,
                    f32(blend_byte(sb, ob, amount)) / 255.0,
                );
            }
        }
    } else if (params.mode == 59u) {
        let amount = params.seed;
        let r = u32(round(exact_channel(c.r) * 255.0));
        let g = u32(round(exact_channel(c.g) * 255.0));
        let b = u32(round(exact_channel(c.b) * 255.0));
        if (amount == 0u) {
            out = vec3<f32>(f32(r) / 255.0, f32(g) / 255.0, f32(b) / 255.0);
        } else {
            let cell = max(u32(params.p0), 4u);
            let half = cell / 2u;
            let luma = (299u * r + 587u * g + 114u * b) / 1000u;
            let darkness = 255u - luma;
            let dx = i32(u32(coord.x) % cell) - i32(half);
            let dy = i32(u32(coord.y) % cell) - i32(half);
            let dist2 = u32(dx * dx + dy * dy);
            let ink = darkness > 0u && half > 0u && dist2 * 255u * 255u <= darkness * darkness * half * half;
            var dot = 255u;
            if (ink) {
                dot = 0u;
            }
            out = vec3<f32>(
                f32(blend_byte(r, dot, amount)) / 255.0,
                f32(blend_byte(g, dot, amount)) / 255.0,
                f32(blend_byte(b, dot, amount)) / 255.0,
            );
        }
    } else if (params.mode == 60u) {
        let amount = params.seed;
        let r = u32(round(exact_channel(c.r) * 255.0));
        let g = u32(round(exact_channel(c.g) * 255.0));
        let b = u32(round(exact_channel(c.b) * 255.0));
        if (amount == 0u) {
            out = vec3<f32>(f32(r) / 255.0, f32(g) / 255.0, f32(b) / 255.0);
        } else {
            let luma = (299u * r + 587u * g + 114u * b) / 1000u;
            let mixed_r = blend_byte(u32(params.p0), u32(params.p3), luma);
            let mixed_g = blend_byte(u32(params.p1), u32(params.m0), luma);
            let mixed_b = blend_byte(u32(params.p2), u32(params.m1), luma);
            out = vec3<f32>(
                f32(blend_byte(r, mixed_r, amount)) / 255.0,
                f32(blend_byte(g, mixed_g, amount)) / 255.0,
                f32(blend_byte(b, mixed_b, amount)) / 255.0,
            );
        }
    } else if (params.mode == 61u) {
        let amount = u32(params.p1);
        if (amount == 0u) {
            out = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        } else {
            let band = max(u32(params.p0), 2u);
            let hash = noise_hash(u32(coord.y) / band, 0u, params.seed);
            let span = amount * 2u + 1u;
            let shift = i32(hash % span) - i32(amount);
            out = sample_exact(coord.x + shift, coord.y).rgb;
        }
    } else if (params.mode == 62u) {
        let amount = params.seed;
        let r = u32(round(exact_channel(c.r) * 255.0));
        let g = u32(round(exact_channel(c.g) * 255.0));
        let b = u32(round(exact_channel(c.b) * 255.0));
        if (amount == 0u) {
            out = vec3<f32>(f32(r) / 255.0, f32(g) / 255.0, f32(b) / 255.0);
        } else {
            let luma = (299u * r + 587u * g + 114u * b) / 1000u;
            let mapped_r = thermal_channel(luma, 0u, 0u, 180u, 255u, 255u);
            let mapped_g = thermal_channel(luma, 0u, 0u, 0u, 140u, 255u);
            let mapped_b = thermal_channel(luma, 40u, 255u, 180u, 0u, 210u);
            out = vec3<f32>(
                f32(blend_byte(r, mapped_r, amount)) / 255.0,
                f32(blend_byte(g, mapped_g, amount)) / 255.0,
                f32(blend_byte(b, mapped_b, amount)) / 255.0,
            );
        }
    } else if (params.mode == 63u) {
        let amount = params.seed;
        if (amount == 0u) {
            out = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        } else {
            let dims = textureDimensions(src_tex);
            var sx = coord.x;
            var sy = coord.y;
            if (u32(params.p0) == 0u) {
                if (u32(coord.x) >= dims.x / 2u && dims.x > 0u) {
                    sx = i32(dims.x - 1u) - coord.x;
                }
            } else if (u32(coord.y) >= dims.y / 2u && dims.y > 0u) {
                sy = i32(dims.y - 1u) - coord.y;
            }
            let sample = sample_exact(sx, sy);
            let sr = u32(round(exact_channel(c.r) * 255.0));
            let sg = u32(round(exact_channel(c.g) * 255.0));
            let sb = u32(round(exact_channel(c.b) * 255.0));
            out = vec3<f32>(
                f32(blend_byte(sr, u32(round(sample.r * 255.0)), amount)) / 255.0,
                f32(blend_byte(sg, u32(round(sample.g * 255.0)), amount)) / 255.0,
                f32(blend_byte(sb, u32(round(sample.b * 255.0)), amount)) / 255.0,
            );
        }
    } else if (params.mode == 64u) {
        let dx = i32(params.p0);
        let dy = i32(params.p1);
        if (dx == 0 && dy == 0) {
            out = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        } else {
            let dims = vec2<i32>(textureDimensions(src_tex));
            out = sample_exact(wrap_coord(coord.x + dx, dims.x), wrap_coord(coord.y + dy, dims.y)).rgb;
        }
    } else if (params.mode == 65u) {
        let amount = clamp(i32(params.p0), -32, 32);
        if (amount == 0) {
            out = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        } else {
            let shift = (coord.y * amount) / 8;
            out = sample_exact(coord.x + shift, coord.y).rgb;
        }
    } else if (params.mode == 66u) {
        let amplitude = min(u32(params.p1), 16u);
        if (amplitude == 0u) {
            out = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        } else {
            let dims = textureDimensions(src_tex);
            let dx = abs(coord.x - i32(dims.x) / 2);
            let dy = abs(coord.y - i32(dims.y) / 2);
            let period = clamp(u32(params.p0), 4u, 64u);
            let shift = triangle_shift(u32(max(dx, dy)), period, amplitude);
            out = sample_exact(coord.x + shift, coord.y).rgb;
        }
    } else if (params.mode == 67u) {
        let amount = params.seed;
        if (amount == 0u) {
            out = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        } else {
            let levels = u32(params.p0);
            let r = u32(round(exact_channel(c.r) * 255.0));
            let g = u32(round(exact_channel(c.g) * 255.0));
            let b = u32(round(exact_channel(c.b) * 255.0));
            let x = u32(coord.x);
            let y = u32(coord.y);
            out = vec3<f32>(
                f32(blend_byte(r, bayer_channel(r, x, y, levels), amount)) / 255.0,
                f32(blend_byte(g, bayer_channel(g, x, y, levels), amount)) / 255.0,
                f32(blend_byte(b, bayer_channel(b, x, y, levels), amount)) / 255.0,
            );
        }
    } else if (params.mode == 98u) {
        let amount = params.seed;
        let r = u32(round(exact_channel(c.r) * 255.0));
        let g = u32(round(exact_channel(c.g) * 255.0));
        let b = u32(round(exact_channel(c.b) * 255.0));
        if (amount == 0u) {
            out = vec3<f32>(f32(r) / 255.0, f32(g) / 255.0, f32(b) / 255.0);
        } else {
            let mono = blue_noise_channel(luma3(vec3<u32>(r,g,b)), u32(coord.x), u32(coord.y), u32(params.p0));
            let mono_r = select(mono, blue_noise_channel(r, u32(coord.x), u32(coord.y), u32(params.p0)), params.p1 > 0.5);
            let mono_g = select(mono, blue_noise_channel(g, u32(coord.x), u32(coord.y), u32(params.p0)), params.p1 > 0.5);
            let mono_b = select(mono, blue_noise_channel(b, u32(coord.x), u32(coord.y), u32(params.p0)), params.p1 > 0.5);
            out = vec3<f32>(
                f32(blend_byte(r, mono_r, amount)) / 255.0,
                f32(blend_byte(g, mono_g, amount)) / 255.0,
                f32(blend_byte(b, mono_b, amount)) / 255.0,
            );
        }
    } else if (params.mode == 68u) {
        let amount = u32(params.p1);
        if (amount == 0u) {
            out = vec3<f32>(exact_channel(c.r), exact_channel(c.g), exact_channel(c.b));
        } else {
            let cell = max(u32(params.p0), 4u);
            let hash = noise_hash(u32(coord.x) / cell, u32(coord.y) / cell, params.seed);
            let span = amount * 2u + 1u;
            let dx = i32(hash % span) - i32(amount);
            let dy = i32((hash / span) % span) - i32(amount);
            out = sample_exact(coord.x + dx, coord.y + dy).rgb;
        }
    } else if (params.mode == 69u) {
        let amount = params.seed;
        let r = u32(round(exact_channel(c.r) * 255.0));
        let g = u32(round(exact_channel(c.g) * 255.0));
        let b = u32(round(exact_channel(c.b) * 255.0));
        if (amount == 0u) {
            out = vec3<f32>(f32(r) / 255.0, f32(g) / 255.0, f32(b) / 255.0);
        } else {
            let luma = (299u * r + 587u * g + 114u * b) / 1000u;
            var weight = (luma - 128u) * 2u;
            var tr = u32(params.p3);
            var tg = u32(params.m0);
            var tb = u32(params.m1);
            if (luma < 128u) {
                weight = (128u - luma) * 2u;
                tr = u32(params.p0);
                tg = u32(params.p1);
                tb = u32(params.p2);
            }
            weight = min(weight, 255u);
            out = vec3<f32>(
                f32(blend_byte(r, blend_byte(r, tr, weight), amount)) / 255.0,
                f32(blend_byte(g, blend_byte(g, tg, weight), amount)) / 255.0,
                f32(blend_byte(b, blend_byte(b, tb, weight), amount)) / 255.0,
            );
        }
    } else if (params.mode == 70u) {
        let amount = params.seed;
        let r = u32(round(exact_channel(c.r) * 255.0));
        let g = u32(round(exact_channel(c.g) * 255.0));
        let b = u32(round(exact_channel(c.b) * 255.0));
        if (amount == 0u) {
            out = vec3<f32>(f32(r) / 255.0, f32(g) / 255.0, f32(b) / 255.0);
        } else {
            let luma = (299u * r + 587u * g + 114u * b) / 1000u;
            out = vec3<f32>(
                f32(blend_byte(r, bleach_channel(r, luma), amount)) / 255.0,
                f32(blend_byte(g, bleach_channel(g, luma), amount)) / 255.0,
                f32(blend_byte(b, bleach_channel(b, luma), amount)) / 255.0,
            );
        }
    } else if (params.mode == 71u) {
        let amount = params.seed;
        let r = u32(round(exact_channel(c.r) * 255.0));
        let g = u32(round(exact_channel(c.g) * 255.0));
        let b = u32(round(exact_channel(c.b) * 255.0));
        if (amount == 0u) {
            out = vec3<f32>(f32(r) / 255.0, f32(g) / 255.0, f32(b) / 255.0);
        } else {
            let luma = (299u * r + 587u * g + 114u * b) / 1000u;
            out = vec3<f32>(
                f32(blend_byte(r, blend_byte(20u, 230u, luma), amount)) / 255.0,
                f32(blend_byte(g, blend_byte(40u, 240u, luma), amount)) / 255.0,
                f32(blend_byte(b, blend_byte(80u, 255u, luma), amount)) / 255.0,
            );
        }
    } else if (params.mode == 82u) {
        // 3D LUT (.cube), sizes 2–4. The 64 packed RGB entries and the strength
        // live in the storage buffers so a LUT change cannot reuse a stale table.
        let n = params.seed;
        let strength = aux[0];
        let src_r = exact_channel(c.r);
        let src_g = exact_channel(c.g);
        let src_b = exact_channel(c.b);
        let byte_r = round_half_away(src_r * 255.0);
        let byte_g = round_half_away(src_g * 255.0);
        let byte_b = round_half_away(src_b * 255.0);
        if (n < 2u || n > 4u || strength == 0.0) {
            out = vec3<f32>(src_r, src_g, src_b);
        } else {
            let nf = f32(n);
            let coord_r = cube_coord(src_r, params.p0, params.p3, nf);
            let coord_g = cube_coord(src_g, params.p1, params.m0, nf);
            let coord_b = cube_coord(src_b, params.p2, params.m1, nf);
            let low_r = u32(floor(coord_r));
            let low_g = u32(floor(coord_g));
            let low_b = u32(floor(coord_b));
            let high_r = min(low_r + 1u, n - 1u);
            let high_g = min(low_g + 1u, n - 1u);
            let high_b = min(low_b + 1u, n - 1u);
            let frac_r = coord_r - f32(low_r);
            let frac_g = coord_g - f32(low_g);
            let frac_b = coord_b - f32(low_b);
            var sampled = vec3<f32>(0.0, 0.0, 0.0);
            for (var db = 0u; db < 2u; db++) {
                for (var dg = 0u; dg < 2u; dg++) {
                    for (var dr = 0u; dr < 2u; dr++) {
                        let r = select(low_r, high_r, dr == 1u);
                        let g = select(low_g, high_g, dg == 1u);
                        let b = select(low_b, high_b, db == 1u);
                        let weight = select(1.0 - frac_r, frac_r, dr == 1u)
                            * select(1.0 - frac_g, frac_g, dg == 1u)
                            * select(1.0 - frac_b, frac_b, db == 1u);
                        sampled += cube_sample(r, g, b, n) * weight;
                    }
                }
            }
            out = vec3<f32>(
                cube_mix(byte_r, sampled.x, strength) / 255.0,
                cube_mix(byte_g, sampled.y, strength) / 255.0,
                cube_mix(byte_b, sampled.z, strength) / 255.0,
            );
        }
    } else if (params.mode == 72u) {
        let amount = params.seed;
        let r = u32(round(exact_channel(c.r) * 255.0));
        let g = u32(round(exact_channel(c.g) * 255.0));
        let b = u32(round(exact_channel(c.b) * 255.0));
        if (amount == 0u) {
            out = vec3<f32>(f32(r) / 255.0, f32(g) / 255.0, f32(b) / 255.0);
        } else {
            let luma = (299u * r + 587u * g + 114u * b) / 1000u;
            var green = luma;
            if (u32(coord.y) % 3u == 2u) {
                green = green * 3u / 4u;
            }
            out = vec3<f32>(
                f32(blend_byte(r, luma / 5u, amount)) / 255.0,
                f32(blend_byte(g, green, amount)) / 255.0,
                f32(blend_byte(b, luma / 8u, amount)) / 255.0,
            );
        }
    } else if (params.mode == 85u) {
        let length = min(u32(params.p0), 48u);
        let threshold = u32(params.p1);
        let decay = u32(params.p2);
        let axis = u32(params.p3);
        let src_rgb = sample_rgb_bytes(coord.x, coord.y);
        if (length == 0u || decay == 0u) {
            out = bytes_out(src_rgb);
        } else {
            var acc = src_rgb;
            if (axis == 0u || axis == 2u) {
                acc = streak_walk(acc, coord.x, coord.y, 0, 1, length, threshold, decay);
            }
            if (axis == 1u || axis == 2u) {
                acc = streak_walk(acc, coord.x, coord.y, 0, -1, length, threshold, decay);
            }
            if (axis == 3u) {
                acc = streak_walk(acc, coord.x, coord.y, 1, 0, length, threshold, decay);
                acc = streak_walk(acc, coord.x, coord.y, -1, 0, length, threshold, decay);
            }
            out = bytes_out(acc);
        }
    } else if (params.mode == 87u) {
        out = tracking_tear_rgb(coord.x, coord.y);
    } else if (params.mode == 88u) {
        let red = sample_rgb_bytes(coord.x + i32(params.p0), coord.y + i32(params.p1));
        let green = sample_rgb_bytes(coord.x + i32(params.p2), coord.y + i32(params.p3));
        let blue = sample_rgb_bytes(coord.x + i32(params.m0), coord.y + i32(params.m1));
        out = bytes_out(vec3<u32>(red.x, green.y, blue.z));
    } else if (params.mode == 89u) {
        out = chroma_bleed_rgb(coord.x, coord.y);
    } else if (params.mode == 90u) {
        out = echo_trail_rgb(coord.x, coord.y);
    } else if (params.mode == 91u) {
        out = edge_displace_rgb(coord.x, coord.y);
    } else if (params.mode == 92u) {
        out = macroblock_rgb(coord.x, coord.y);
    } else if (params.mode == 93u) {
        out = bit_crush_rgb(coord.x, coord.y);
    } else if (params.mode == 94u) {
        out = signal_dropout_rgb(coord.x, coord.y);
    } else {
        // GaussianBlur (mode 4) goes through blur.wgsl and Pixelate/EdgeDetect
        // (modes 7/8) through neighborhood.wgsl. Modes 84 (Neonfy) and 86 (PixelSort)
        // are CPU-only and must not be dispatched here.
        // Unknown ids stay identity so a stale mode cannot corrupt pixels.
        out = c;
    }

    let rgb = vec3<f32>(cpu_round(out.r), cpu_round(out.g), cpu_round(out.b));
    textureStore(dst_tex, coord, vec4<f32>(rgb, cpu_round(out_alpha)));
}
