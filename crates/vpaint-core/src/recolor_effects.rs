//! Luminance ramps and OkLCh recoloring. Alpha is always copied byte-exactly.

use crate::{Rgba8, Surface};
use std::sync::OnceLock;

pub const GRADIENT_MAP_DEFAULT_POSITIONS: [u8; 4] = [0, 85, 170, 255];
pub const GRADIENT_MAP_DEFAULT_COLORS: [Rgba8; 4] = [
    Rgba8::BLACK,
    Rgba8::opaque(50, 40, 110),
    Rgba8::opaque(230, 120, 80),
    Rgba8::WHITE,
];
pub const OKLCH_DEFAULT_HUE: f32 = 25.0;
pub const OKLCH_DEFAULT_CHROMA: f32 = 0.15;
pub const OKLCH_DEFAULT_NEUTRAL_THRESHOLD: f32 = 0.02;
pub const OKLCH_DEFAULT_STRENGTH: f32 = 1.0;

pub fn sanitize_gradient_positions(positions: [u8; 4]) -> [u8; 4] {
    let low = positions[1].min(positions[2]);
    let high = positions[1].max(positions[2]);
    [0, low, high, 255]
}

pub fn sanitize_oklch_hue(hue: f32) -> f32 {
    if hue.is_finite() {
        hue.rem_euclid(360.0)
    } else {
        OKLCH_DEFAULT_HUE
    }
}

pub fn sanitize_oklch_chroma(chroma: f32) -> f32 {
    if chroma.is_finite() {
        chroma.clamp(0.0, 0.4)
    } else {
        OKLCH_DEFAULT_CHROMA
    }
}

pub fn sanitize_oklch_neutral_threshold(threshold: f32) -> f32 {
    if threshold.is_finite() {
        threshold.clamp(0.0, 0.2)
    } else {
        OKLCH_DEFAULT_NEUTRAL_THRESHOLD
    }
}

pub fn sanitize_oklch_strength(strength: f32) -> f32 {
    if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        OKLCH_DEFAULT_STRENGTH
    }
}

fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb8_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|index| srgb_to_linear(index as f32 / 255.0)))
}

fn linear_rgb_to_oklab(rgb: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = rgb;
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}

/// Linear-light sRGB to OkLab `(L, a, b)`.
pub fn rgb_to_oklab(r: f32, g: f32, b: f32) -> [f32; 3] {
    let r = srgb_to_linear(r.clamp(0.0, 1.0));
    let g = srgb_to_linear(g.clamp(0.0, 1.0));
    let b = srgb_to_linear(b.clamp(0.0, 1.0));
    linear_rgb_to_oklab([r, g, b])
}

/// Exact 8-bit sRGB input path; only the 256-entry conversion is tabulated.
pub fn rgba_to_oklab(pixel: Rgba8) -> [f32; 3] {
    let lut = srgb8_lut();
    linear_rgb_to_oklab([
        lut[pixel.r as usize],
        lut[pixel.g as usize],
        lut[pixel.b as usize],
    ])
}

fn oklab_to_linear_rgb(lab: [f32; 3]) -> [f32; 3] {
    let l = lab[0] + 0.3963377774 * lab[1] + 0.2158037573 * lab[2];
    let m = lab[0] - 0.1055613458 * lab[1] - 0.0638541728 * lab[2];
    let s = lab[0] - 0.0894841775 * lab[1] - 1.2914855480 * lab[2];
    let l = l * l * l;
    let m = m * m * m;
    let s = s * s * s;
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}

fn inside_gamut(rgb: [f32; 3]) -> bool {
    rgb.iter()
        .all(|value| value.is_finite() && *value >= -0.00001 && *value <= 1.00001)
}

/// Convert with chroma reduction instead of hard RGB clipping, preserving L/hue.
pub(crate) fn oklab_to_rgba_gamut(lab: [f32; 3]) -> Rgba8 {
    let mut scale = 1.0_f32;
    let mut rgb = oklab_to_linear_rgb(lab);
    for _ in 0..24 {
        if inside_gamut(rgb) {
            break;
        }
        scale *= 0.9;
        rgb = oklab_to_linear_rgb([lab[0], lab[1] * scale, lab[2] * scale]);
    }
    Rgba8::opaque(
        (linear_to_srgb(rgb[0]) * 255.0).round() as u8,
        (linear_to_srgb(rgb[1]) * 255.0).round() as u8,
        (linear_to_srgb(rgb[2]) * 255.0).round() as u8,
    )
}

fn color_oklab(color: Rgba8) -> [f32; 3] {
    rgba_to_oklab(color)
}

/// Build the 256-entry luminance LUT once per effect invocation.
pub fn gradient_map_lut(positions: [u8; 4], colors: [Rgba8; 4]) -> [Rgba8; 256] {
    let positions = sanitize_gradient_positions(positions);
    let labs = colors.map(color_oklab);
    let mut lut = [Rgba8::BLACK; 256];
    for (x, slot) in lut.iter_mut().enumerate() {
        let mut segment = 0usize;
        while segment < 2 && x > positions[segment + 1] as usize {
            segment += 1;
        }
        let start = positions[segment] as usize;
        let end = positions[segment + 1] as usize;
        let t = if end > start {
            ((x.saturating_sub(start)) as f32 / (end - start) as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let lab = [
            labs[segment][0] + (labs[segment + 1][0] - labs[segment][0]) * t,
            labs[segment][1] + (labs[segment + 1][1] - labs[segment][1]) * t,
            labs[segment][2] + (labs[segment + 1][2] - labs[segment][2]) * t,
        ];
        *slot = oklab_to_rgba_gamut(lab);
    }
    // Exact endpoints are a UI contract; conversion roundoff must not alter them.
    lut[0] = colors[0].with_alpha(255);
    lut[255] = colors[3].with_alpha(255);
    lut
}

/// Cached LUT key: positions + colors packed into a u128 for fast comparison.
fn gradient_lut_key(positions: [u8; 4], colors: [Rgba8; 4]) -> u128 {
    let mut key = 0u128;
    for (i, p) in positions.iter().enumerate() {
        key |= (*p as u128) << (i * 8);
    }
    for (i, c) in colors.iter().enumerate() {
        key |= (c.r as u128) << (32 + i * 24);
        key |= (c.g as u128) << (32 + i * 24 + 8);
        key |= (c.b as u128) << (32 + i * 24 + 16);
    }
    key
}

/// Thread-local cache for the last gradient LUT. GradientMap is often applied
/// repeatedly with the same parameters (e.g. live preview), so caching the
/// 256-entry LUT avoids 256 OkLab conversions per invocation.
fn cached_gradient_lut(positions: [u8; 4], colors: [Rgba8; 4]) -> [Rgba8; 256] {
    use std::cell::RefCell;
    thread_local! {
        static CACHE: RefCell<(u128, [Rgba8; 256])> = RefCell::new((u128::MAX, [Rgba8::BLACK; 256]));
    }
    let key = gradient_lut_key(positions, colors);
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.0 == key {
            return cache.1;
        }
        let lut = gradient_map_lut(positions, colors);
        *cache = (key, lut);
        lut
    })
}

pub fn gradient_map(
    input: &Surface,
    positions: [u8; 4],
    colors: [Rgba8; 4],
    amount: f32,
) -> Surface {
    let amount = super::effects::blend_amount_byte(amount);
    if amount == 0 || input.is_empty() {
        return input.clone();
    }
    let lut = cached_gradient_lut(positions, colors);
    let mut out = input.clone();
    if amount == 255 {
        for pixel in out.pixels_mut() {
            let mapped = lut[super::effects::luma_byte(pixel.r, pixel.g, pixel.b) as usize];
            *pixel = mapped.with_alpha(pixel.a);
        }
    } else {
        for pixel in out.pixels_mut() {
            let original = *pixel;
            let luma = super::effects::luma_byte(pixel.r, pixel.g, pixel.b) as usize;
            let mapped = lut[luma];
            *pixel = Rgba8::new(
                super::effects::blend_byte(original.r, mapped.r, amount),
                super::effects::blend_byte(original.g, mapped.g, amount),
                super::effects::blend_byte(original.b, mapped.b, amount),
                original.a,
            );
        }
    }
    out
}

fn smoothstep01(value: f32) -> f32 {
    let t = value.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Set target hue/chroma while preserving OkLab L. Neutral pixels can be tinted
/// selectively; pure black/white remain neutral through a 0.04 luminance knee.
pub fn oklch_tint(
    input: &Surface,
    hue: f32,
    chroma: f32,
    neutral_threshold: f32,
    strength: f32,
    neutrals_only: bool,
) -> Surface {
    let hue = sanitize_oklch_hue(hue).to_radians();
    let chroma = sanitize_oklch_chroma(chroma);
    let threshold = sanitize_oklch_neutral_threshold(neutral_threshold);
    let strength = sanitize_oklch_strength(strength);
    let (hue_sin, hue_cos) = hue.sin_cos();
    const CACHE_SIZE: usize = 4096;
    let mut cache_keys = vec![u32::MAX; CACHE_SIZE];
    let mut cache_values = vec![Rgba8::BLACK; CACHE_SIZE];
    let mut out = input.clone();
    if strength == 0.0 || input.is_empty() {
        return out;
    }
    for pixel in out.pixels_mut() {
        let original = *pixel;
        let lab = rgba_to_oklab(original);
        let original_chroma = lab[1].hypot(lab[2]);
        let neutral = original_chroma <= threshold;
        if neutrals_only && !neutral {
            continue;
        }
        let target_chroma = if neutral {
            let knee = smoothstep01(lab[0] / 0.04) * smoothstep01((1.0 - lab[0]) / 0.04);
            chroma * knee
        } else {
            original_chroma * (chroma / OKLCH_DEFAULT_CHROMA)
        };
        let target_a = target_chroma * hue_cos;
        let target_b = target_chroma * hue_sin;
        let a = lab[1] + (target_a - lab[1]) * strength;
        let b = lab[2] + (target_b - lab[2]) * strength;
        let key = (original.r as u32) << 16 | (original.g as u32) << 8 | original.b as u32;
        let slot = (key.wrapping_mul(0x9E37_79B1) as usize >> 16) & (CACHE_SIZE - 1);
        let mapped = if cache_keys[slot] == key {
            cache_values[slot]
        } else {
            let mapped = oklab_to_rgba_gamut([lab[0], a, b]);
            cache_keys[slot] = key;
            cache_values[slot] = mapped;
            mapped
        };
        *pixel = mapped.with_alpha(original.a);
    }
    out
}

pub const PALETTE_MAP_DEFAULT_COLORS: [Rgba8; 6] = [
    Rgba8::BLACK,
    Rgba8::opaque(55, 45, 100),
    Rgba8::opaque(40, 130, 160),
    Rgba8::opaque(210, 110, 70),
    Rgba8::opaque(240, 200, 130),
    Rgba8::WHITE,
];

fn blend_rgb_strength(original: Rgba8, mapped: Rgba8, strength: f32) -> Rgba8 {
    let mix = |a: u8, b: u8| {
        (a as f32 + (b as f32 - a as f32) * strength)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Rgba8::new(
        mix(original.r, mapped.r),
        mix(original.g, mapped.g),
        mix(original.b, mapped.b),
        original.a,
    )
}

/// Soft nearest-palette assignment in OkLab. Neutrals use luminance distance;
/// colored pixels additionally use chroma distance. This is not a luma ramp.
pub fn palette_map(
    input: &Surface,
    colors: [Rgba8; 6],
    softness: f32,
    strength: f32,
    preserve_luminance: bool,
) -> Surface {
    let softness = if softness.is_finite() {
        softness.clamp(0.0, 1.0)
    } else {
        0.25
    };
    let strength = sanitize_oklch_strength(strength);
    let mut out = input.clone();
    if strength == 0.0 || input.is_empty() {
        return out;
    }
    let palette = colors.map(color_oklab);
    // Precompute reciprocal constants to avoid per-pixel division.
    let inv_neutral = 1.0 / 0.18;
    let inv_chroma_l = 1.0 / 0.30;
    let inv_chroma_ab = 1.0 / 0.02;
    let inv_softness = 1.0 / (0.002 + softness * 0.20);
    // Direct-mapped cache: many images have large flat regions, so caching the
    // mapped output for repeated RGB keys avoids the expensive OkLab roundtrip.
    const CACHE_SIZE: usize = 8192;
    let mut cache_keys = vec![u32::MAX; CACHE_SIZE];
    let mut cache_values = vec![Rgba8::BLACK; CACHE_SIZE];
    for pixel in out.pixels_mut() {
        let original = *pixel;
        let key = (original.r as u32) << 16 | (original.g as u32) << 8 | original.b as u32;
        let slot = (key.wrapping_mul(0x9E37_79B1) as usize >> 16) & (CACHE_SIZE - 1);
        let mapped = if cache_keys[slot] == key {
            cache_values[slot]
        } else {
            let lab = color_oklab(original);
            let neutral = lab[1] * lab[1] + lab[2] * lab[2] <= 0.02 * 0.02;
            let mut distances = [0.0_f32; 6];
            for (index, candidate) in palette.iter().enumerate() {
                let dl = lab[0] - candidate[0];
                distances[index] = if neutral {
                    let t = dl * inv_neutral;
                    t * t
                } else {
                    let tl = dl * inv_chroma_l;
                    let da = lab[1] - candidate[1];
                    let db = lab[2] - candidate[2];
                    tl * tl + (da * da + db * db) * inv_chroma_ab
                };
            }
            let minimum = distances.iter().copied().fold(f32::INFINITY, f32::min);
            let mut weights = [0.0_f32; 6];
            let mut total = 0.0_f32;
            for index in 0..6 {
                let weight = (-(distances[index] - minimum) * inv_softness).exp();
                weights[index] = weight;
                total += weight;
            }
            if total <= f32::EPSILON {
                let nearest = (0..6)
                    .min_by(|a, b| distances[*a].total_cmp(&distances[*b]))
                    .unwrap_or(0);
                weights[nearest] = 1.0;
                total = 1.0;
            }
            let inv_total = 1.0 / total;
            let mut mapped = [0.0_f32; 3];
            for (index, candidate) in palette.iter().enumerate() {
                let w = weights[index] * inv_total;
                mapped[0] += candidate[0] * w;
                mapped[1] += candidate[1] * w;
                mapped[2] += candidate[2] * w;
            }
            if preserve_luminance {
                mapped[0] = lab[0];
            }
            let mapped = oklab_to_rgba_gamut(mapped);
            cache_keys[slot] = key;
            cache_values[slot] = mapped;
            mapped
        };
        *pixel = blend_rgb_strength(original, mapped, strength);
    }
    out
}

pub fn reference_moments(input: &Surface) -> [f32; 6] {
    let mut sum = [0.0_f64; 3];
    let mut sum2 = [0.0_f64; 3];
    let mut count = 0u64;
    for pixel in input.pixels().iter().filter(|pixel| pixel.a > 0) {
        let lab = color_oklab(*pixel);
        for channel in 0..3 {
            sum[channel] += lab[channel] as f64;
            sum2[channel] += (lab[channel] * lab[channel]) as f64;
        }
        count += 1;
    }
    if count == 0 {
        return [0.5, 0.0, 0.0, 1.0, 1.0, 1.0];
    }
    let mut result = [0.0_f32; 6];
    for channel in 0..3 {
        let mean = sum[channel] / count as f64;
        let variance = (sum2[channel] / count as f64 - mean * mean).max(0.0);
        result[channel] = mean as f32;
        result[channel + 3] = variance.sqrt() as f32;
    }
    result
}

/// Reinhard-style mean/std transfer in OkLab with a source chroma floor.
pub fn color_transfer(
    input: &Surface,
    target: [f32; 6],
    preserve_luminance: bool,
    strength: f32,
) -> Surface {
    let strength = sanitize_oklch_strength(strength);
    let mut out = input.clone();
    if strength == 0.0 || input.is_empty() {
        return out;
    }
    let source = reference_moments(input);
    for pixel in out.pixels_mut() {
        let original = *pixel;
        let mut lab = color_oklab(original);
        let start = usize::from(preserve_luminance);
        for channel in start..3 {
            let source_mean = if source[channel].is_finite() {
                source[channel]
            } else {
                0.0
            };
            let source_std = if source[channel + 3].is_finite() {
                source[channel + 3].abs().max(0.02)
            } else {
                0.02
            };
            let target_mean = if target[channel].is_finite() {
                target[channel]
            } else {
                source_mean
            };
            let target_std = if target[channel + 3].is_finite() {
                target[channel + 3].abs().clamp(0.0, 1.0)
            } else {
                source_std
            };
            lab[channel] = (lab[channel] - source_mean) / source_std * target_std + target_mean;
        }
        let mapped = oklab_to_rgba_gamut(lab);
        *pixel = blend_rgb_strength(original, mapped, strength);
    }
    out
}

pub const REFERENCE_QUANTILE_COUNT: usize = 17;

const fn identity_quantiles() -> [[u8; REFERENCE_QUANTILE_COUNT]; 3] {
    let mut result = [[0u8; REFERENCE_QUANTILE_COUNT]; 3];
    let mut channel = 0;
    while channel < 3 {
        let mut index = 0;
        while index < REFERENCE_QUANTILE_COUNT {
            result[channel][index] = (index * 255 / (REFERENCE_QUANTILE_COUNT - 1)) as u8;
            index += 1;
        }
        channel += 1;
    }
    result
}

pub const IDENTITY_QUANTILES: [[u8; REFERENCE_QUANTILE_COUNT]; 3] = identity_quantiles();

fn encode_lab_channel(value: f32, channel: usize) -> u8 {
    let value = if channel == 0 { value } else { value + 0.5 };
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn decode_lab_channel(value: u8, channel: usize) -> f32 {
    let value = value as f32 / 255.0;
    if channel == 0 { value } else { value - 0.5 }
}

fn quantiles_from_histogram<const N: usize>(histogram: &[u32; 256]) -> [u8; N] {
    let total: u32 = histogram.iter().sum();
    if total == 0 {
        return std::array::from_fn(|index| (index * 255 / (N - 1)) as u8);
    }
    let mut result = [0u8; N];
    for (index, slot) in result.iter_mut().enumerate() {
        let rank = index * (total as usize - 1) / (N - 1);
        let mut cumulative = 0usize;
        for (value, count) in histogram.iter().enumerate() {
            cumulative += *count as usize;
            if cumulative > rank {
                *slot = value as u8;
                break;
            }
        }
    }
    result
}

fn reference_quantiles_n<const N: usize>(input: &Surface) -> [[u8; N]; 3] {
    let mut histograms = [[0u32; 256]; 3];
    for pixel in input.pixels().iter().filter(|pixel| pixel.a > 0) {
        let lab = color_oklab(*pixel);
        for channel in 0..3 {
            histograms[channel][encode_lab_channel(lab[channel], channel) as usize] += 1;
        }
    }
    [
        quantiles_from_histogram(&histograms[0]),
        quantiles_from_histogram(&histograms[1]),
        quantiles_from_histogram(&histograms[2]),
    ]
}

pub fn reference_quantiles(input: &Surface) -> [[u8; REFERENCE_QUANTILE_COUNT]; 3] {
    reference_quantiles_n::<REFERENCE_QUANTILE_COUNT>(input)
}

fn sanitize_quantiles(
    mut target: [[u8; REFERENCE_QUANTILE_COUNT]; 3],
) -> [[u8; REFERENCE_QUANTILE_COUNT]; 3] {
    for channel in &mut target {
        for index in 1..REFERENCE_QUANTILE_COUNT {
            channel[index] = channel[index].max(channel[index - 1]);
        }
    }
    target
}

fn histogram_mapping(source: &[u8; 256], target: &[u8; REFERENCE_QUANTILE_COUNT]) -> [u8; 256] {
    let mut mapping = [0u8; 256];
    for value in 0..256usize {
        let quantile = if value <= source[0] as usize {
            0.0
        } else if value >= source[255] as usize {
            255.0
        } else {
            let mut upper = 1usize;
            while upper < 255 && (source[upper] as usize) < value {
                upper += 1;
            }
            let lower = upper - 1;
            let a = source[lower] as f32;
            let b = source[upper] as f32;
            let t = if b > a {
                (value as f32 - a) / (b - a)
            } else {
                0.0
            };
            (lower as f32 + t).clamp(0.0, 255.0)
        };
        let target_position = quantile * (REFERENCE_QUANTILE_COUNT - 1) as f32 / 255.0;
        let low = target_position.floor() as usize;
        let high = (low + 1).min(REFERENCE_QUANTILE_COUNT - 1);
        let t = target_position - low as f32;
        mapping[value] =
            (target[low] as f32 + (target[high] as f32 - target[low] as f32) * t).round() as u8;
    }
    mapping
}

/// 1D optimal-transport/quantile matching independently on OkLab L, a and b.
pub fn histogram_match(
    input: &Surface,
    target: [[u8; REFERENCE_QUANTILE_COUNT]; 3],
    preserve_luminance: bool,
    strength: f32,
) -> Surface {
    let strength = sanitize_oklch_strength(strength);
    let mut out = input.clone();
    if strength == 0.0 || input.is_empty() {
        return out;
    }
    let source = reference_quantiles_n::<256>(input);
    let target = sanitize_quantiles(target);
    let mappings = [
        if preserve_luminance {
            std::array::from_fn(|index| index as u8)
        } else {
            histogram_mapping(&source[0], &target[0])
        },
        histogram_mapping(&source[1], &target[1]),
        histogram_mapping(&source[2], &target[2]),
    ];
    for pixel in out.pixels_mut() {
        let original = *pixel;
        let lab = color_oklab(original);
        let mut mapped = [0.0_f32; 3];
        for channel in 0..3 {
            let encoded = encode_lab_channel(lab[channel], channel);
            mapped[channel] = decode_lab_channel(mappings[channel][encoded as usize], channel);
        }
        let mapped = oklab_to_rgba_gamut(mapped);
        *pixel = blend_rgb_strength(original, mapped, strength);
    }
    out
}

/// Soft circular hue-range selection with target hue/chroma and preserved L.
#[allow(clippy::too_many_arguments)]
pub fn selective_chroma(
    input: &Surface,
    source_hue: f32,
    hue_width: f32,
    target_hue: f32,
    chroma_scale: f32,
    neutral_threshold: f32,
    strength: f32,
) -> Surface {
    let source_hue = sanitize_oklch_hue(source_hue);
    let target_hue = sanitize_oklch_hue(target_hue).to_radians();
    let width = if hue_width.is_finite() {
        hue_width.clamp(1.0, 180.0)
    } else {
        30.0
    };
    let scale = if chroma_scale.is_finite() {
        chroma_scale.clamp(0.0, 2.0)
    } else {
        1.0
    };
    let threshold = sanitize_oklch_neutral_threshold(neutral_threshold);
    let strength = sanitize_oklch_strength(strength);
    let mut out = input.clone();
    if strength == 0.0 || input.is_empty() {
        return out;
    }
    for pixel in out.pixels_mut() {
        let original = *pixel;
        let lab = color_oklab(original);
        let chroma = lab[1].hypot(lab[2]);
        if chroma <= threshold {
            continue;
        }
        let hue = lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0);
        let distance = (hue - source_hue)
            .abs()
            .min(360.0 - (hue - source_hue).abs());
        if distance >= width {
            continue;
        }
        let t = 1.0 - distance / width;
        let weight = t * t * (3.0 - 2.0 * t) * strength;
        let target_c = chroma * scale;
        let a = lab[1] + (target_c * target_hue.cos() - lab[1]) * weight;
        let b = lab[2] + (target_c * target_hue.sin() - lab[2]) * weight;
        let mapped = oklab_to_rgba_gamut([lab[0], a, b]);
        *pixel = mapped.with_alpha(original.a);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Point, Selection, apply_effect, apply_masked};

    fn gray(value: u8, alpha: u8) -> Rgba8 {
        Rgba8::new(value, value, value, alpha)
    }

    #[test]
    fn gradient_lut_has_exact_endpoints_ordered_stops_and_monotonic_default_luma() {
        let lut = gradient_map_lut(GRADIENT_MAP_DEFAULT_POSITIONS, GRADIENT_MAP_DEFAULT_COLORS);
        assert_eq!(lut[0], GRADIENT_MAP_DEFAULT_COLORS[0]);
        assert_eq!(lut[255], GRADIENT_MAP_DEFAULT_COLORS[3]);
        for pair in lut.windows(2) {
            let a = super::super::effects::luma_byte(pair[0].r, pair[0].g, pair[0].b);
            let b = super::super::effects::luma_byte(pair[1].r, pair[1].g, pair[1].b);
            assert!(b >= a, "non-monotonic {a} -> {b}");
        }
        let duplicate = gradient_map_lut([200, 180, 20, 0], GRADIENT_MAP_DEFAULT_COLORS);
        assert_eq!(duplicate.len(), 256);
    }

    #[test]
    fn gradient_map_handles_gray_and_color_preserves_alpha_and_masks_selection() {
        let colors = [Rgba8::BLACK, Rgba8::BLUE, Rgba8::RED, Rgba8::WHITE];
        let positions = [0, 85, 170, 255];
        let lut = gradient_map_lut(positions, colors);
        let mut surface = Surface::transparent(5, 1);
        for (x, value) in [0u8, 64, 128, 192, 255].into_iter().enumerate() {
            surface.set(Point::new(x as i32, 0), gray(value, 40 + x as u8));
        }
        let result = gradient_map(&surface, positions, colors, 1.0);
        for (index, pixel) in result.pixels().iter().enumerate() {
            assert_eq!(pixel.a, surface.pixels()[index].a);
            let source = surface.pixels()[index];
            assert_eq!(*pixel, lut[source.r as usize].with_alpha(source.a));
        }
        let colored = Surface::new(1, 1, Rgba8::new(20, 100, 200, 77));
        let colored_result = gradient_map(&colored, positions, colors, 1.0);
        assert_eq!(colored_result.pixels()[0].a, 77);
        assert_ne!(colored_result.pixels()[0].r, 20);
        assert_eq!(gradient_map(&surface, positions, colors, 0.0), surface);
        let selection = Selection::rectangle(5, 1, crate::Rect::new(1, 0, 1, 1));
        let masked = apply_masked(&surface, &result, Some(&selection));
        assert_eq!(masked.pixels()[0], surface.pixels()[0]);
        assert_eq!(masked.pixels()[1], result.pixels()[1]);
        let spec = crate::EffectSpec::GradientMap {
            positions,
            colors,
            amount: 1.0,
        };
        assert_eq!(apply_effect(&surface, &spec), result);
    }

    #[test]
    fn oklch_tint_colors_neutral_preserves_l_alpha_and_black_white() {
        let surface = Surface::from_pixels(
            4,
            1,
            vec![
                gray(0, 10),
                gray(128, 20),
                gray(255, 30),
                Rgba8::new(180, 40, 20, 40),
            ],
        )
        .expect("surface");
        let result = oklch_tint(&surface, 30.0, 0.15, 0.02, 1.0, false);
        assert_eq!(result.pixels()[0], gray(0, 10));
        assert_eq!(result.pixels()[2], gray(255, 30));
        assert_ne!(result.pixels()[1].r, result.pixels()[1].g);
        for (before, after) in surface.pixels().iter().zip(result.pixels()) {
            assert_eq!(before.a, after.a);
        }
        let before = color_oklab(surface.pixels()[1]);
        let after = color_oklab(result.pixels()[1]);
        assert!(
            (before[0] - after[0]).abs() < 0.025,
            "{} vs {}",
            before[0],
            after[0]
        );
        assert_eq!(oklch_tint(&surface, 30.0, 0.15, 0.02, 0.0, false), surface);
    }

    #[test]
    fn oklch_neutral_only_skips_colored_and_parameters_are_sanitized() {
        let surface =
            Surface::from_pixels(2, 1, vec![gray(120, 100), Rgba8::new(200, 20, 10, 120)])
                .expect("surface");
        let result = oklch_tint(&surface, 240.0, 0.2, 0.03, 1.0, true);
        assert_ne!(result.pixels()[0], surface.pixels()[0]);
        assert_eq!(result.pixels()[1], surface.pixels()[1]);
        assert_eq!(
            sanitize_gradient_positions([9, 200, 20, 8]),
            [0, 20, 200, 255]
        );
        assert_eq!(sanitize_oklch_hue(-30.0), 330.0);
        assert_eq!(sanitize_oklch_chroma(2.0), 0.4);
        assert_eq!(sanitize_oklch_neutral_threshold(-1.0), 0.0);
        assert_eq!(sanitize_oklch_strength(f32::NAN), 1.0);
        let extreme = oklch_tint(&surface, f32::NAN, f32::INFINITY, f32::NAN, 2.0, false);
        assert!(
            extreme
                .pixels()
                .iter()
                .all(|pixel| pixel.a == 100 || pixel.a == 120)
        );
    }

    #[test]
    fn palette_map_colors_true_gray_and_preserves_alpha() {
        let surface = Surface::from_pixels(
            3,
            1,
            vec![gray(40, 10), gray(140, 20), Rgba8::new(180, 30, 20, 30)],
        )
        .expect("surface");
        let hard = palette_map(&surface, PALETTE_MAP_DEFAULT_COLORS, 0.0, 1.0, true);
        let soft = palette_map(&surface, PALETTE_MAP_DEFAULT_COLORS, 0.8, 1.0, true);
        assert_ne!(hard.pixels()[0], surface.pixels()[0]);
        assert_ne!(hard.pixels()[1], surface.pixels()[1]);
        assert_ne!(hard, soft);
        for (before, after) in surface.pixels().iter().zip(soft.pixels()) {
            assert_eq!(before.a, after.a);
        }
        assert_eq!(
            palette_map(&surface, PALETTE_MAP_DEFAULT_COLORS, 0.2, 0.0, true),
            surface
        );
        let dark_blue = Surface::new(1, 1, Rgba8::opaque(0, 0, 64));
        let mapped = palette_map(&dark_blue, PALETTE_MAP_DEFAULT_COLORS, 0.0, 1.0, false);
        assert_eq!(mapped.pixels()[0], PALETTE_MAP_DEFAULT_COLORS[1]);
    }

    #[test]
    fn transfer_and_histogram_reference_statistics_are_safe_and_usable() {
        let source = Surface::from_pixels(3, 1, vec![gray(30, 10), gray(128, 20), gray(230, 30)])
            .expect("source");
        let gray_reference = Surface::new(2, 2, gray(180, 255));
        let moments = reference_moments(&gray_reference);
        let transferred = color_transfer(&source, moments, true, 1.0);
        assert!(
            transferred
                .pixels()
                .iter()
                .all(|pixel| { pixel.r.abs_diff(pixel.g) <= 1 && pixel.g.abs_diff(pixel.b) <= 1 })
        );
        for (before, after) in source.pixels().iter().zip(transferred.pixels()) {
            assert_eq!(before.a, after.a);
        }
        let quantiles = reference_quantiles(&source);
        let matched = histogram_match(&source, quantiles, false, 1.0);
        for (before, after) in source.pixels().iter().zip(matched.pixels()) {
            assert_eq!(before.a, after.a);
            assert!(
                before.r.abs_diff(after.r) <= 2
                    && before.g.abs_diff(after.g) <= 2
                    && before.b.abs_diff(after.b) <= 2
            );
        }
        assert_eq!(
            histogram_match(&source, IDENTITY_QUANTILES, false, 0.0),
            source
        );
    }

    #[test]
    fn selective_chroma_uses_soft_hue_range_and_leaves_neutrals() {
        let surface = Surface::from_pixels(
            4,
            1,
            vec![
                Rgba8::new(200, 20, 10, 10),
                Rgba8::new(20, 180, 30, 20),
                gray(128, 30),
                Rgba8::new(180, 80, 20, 40),
            ],
        )
        .expect("surface");
        let red_hue = {
            let lab = color_oklab(surface.pixels()[0]);
            lab[2].atan2(lab[1]).to_degrees().rem_euclid(360.0)
        };
        let result = selective_chroma(&surface, red_hue, 60.0, 240.0, 1.2, 0.02, 1.0);
        assert_ne!(result.pixels()[0], surface.pixels()[0]);
        assert_eq!(result.pixels()[1], surface.pixels()[1]);
        assert_eq!(result.pixels()[2], surface.pixels()[2]);
        assert_ne!(result.pixels()[3], surface.pixels()[3]);
        for (before, after) in surface.pixels().iter().zip(result.pixels()) {
            assert_eq!(before.a, after.a);
        }
        assert_eq!(
            selective_chroma(&surface, red_hue, 60.0, 240.0, 1.0, 0.02, 0.0),
            surface
        );
    }

    #[test]
    fn srgb8_lut_matches_scalar_reference_bit_exactly() {
        for value in 0..=u8::MAX {
            let pixel = Rgba8::opaque(value, 255 - value, value / 2);
            let reference = rgb_to_oklab(
                pixel.r as f32 / 255.0,
                pixel.g as f32 / 255.0,
                pixel.b as f32 / 255.0,
            );
            assert_eq!(rgba_to_oklab(pixel), reference);
        }
    }

    #[test]
    fn oklch_tint_lut_and_cache_match_uncached_scalar_reference() {
        let mut input = Surface::transparent(64, 8);
        for (index, pixel) in input.pixels_mut().iter_mut().enumerate() {
            *pixel = Rgba8::new(
                (index * 37) as u8,
                (index * 61) as u8,
                (index * 97) as u8,
                (index * 19) as u8,
            );
        }
        for (hue, chroma, threshold, strength, neutrals_only) in [
            (25.0, 0.15, 0.02, 1.0, true),
            (180.0, 0.25, 0.1, 0.6, false),
        ] {
            let actual = oklch_tint(&input, hue, chroma, threshold, strength, neutrals_only);
            let mut expected = input.clone();
            let hue = sanitize_oklch_hue(hue).to_radians();
            let chroma = sanitize_oklch_chroma(chroma);
            let threshold = sanitize_oklch_neutral_threshold(threshold);
            let strength = sanitize_oklch_strength(strength);
            for pixel in expected.pixels_mut() {
                let original = *pixel;
                let lab = rgb_to_oklab(
                    pixel.r as f32 / 255.0,
                    pixel.g as f32 / 255.0,
                    pixel.b as f32 / 255.0,
                );
                let original_chroma = lab[1].hypot(lab[2]);
                let neutral = original_chroma <= threshold;
                if neutrals_only && !neutral {
                    continue;
                }
                let target_chroma = if neutral {
                    smoothstep01(lab[0] / 0.04) * smoothstep01((1.0 - lab[0]) / 0.04) * chroma
                } else {
                    original_chroma * (chroma / OKLCH_DEFAULT_CHROMA)
                };
                let a = lab[1] + (target_chroma * hue.cos() - lab[1]) * strength;
                let b = lab[2] + (target_chroma * hue.sin() - lab[2]) * strength;
                *pixel = oklab_to_rgba_gamut([lab[0], a, b]).with_alpha(original.a);
            }
            assert_eq!(actual, expected);
        }
    }
}
