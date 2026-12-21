//! Deterministic still-image glitch effects.
//!
//! Every effect keeps the destination alpha byte and is a byte-identical clone
//! when its identity condition holds. Neighborhood math is integer so the WGSL
//! port can match without `pow` or a YUV roundtrip. [`pixel_sort`] is CPU-only:
//! a segmented sort is not dispatched to the GPU.

use crate::effects::{blend_amount_byte, blend_byte, luma_byte, noise_hash};
use crate::{Rgba8, Surface};

pub const HIGHLIGHT_STREAK_MAX_LENGTH: u32 = 48;
pub const HIGHLIGHT_STREAK_DEFAULT_LENGTH: u32 = 24;
pub const HIGHLIGHT_STREAK_DEFAULT_THRESHOLD: u8 = 220;
pub const HIGHLIGHT_STREAK_DEFAULT_DECAY: u8 = 220;
/// `2` walks both vertical directions. `0` is +Y, `1` is -Y, `3` is both X.
pub const HIGHLIGHT_STREAK_DEFAULT_AXIS: u32 = 2;

pub const PIXEL_SORT_DEFAULT_LO: u8 = 0;
pub const PIXEL_SORT_DEFAULT_HI: u8 = 200;
/// `1` sorts columns. `0` sorts rows.
pub const PIXEL_SORT_DEFAULT_DIRECTION: u32 = 1;
/// `1` sorts pixels at or above `hi`. `0` sorts the closed window `[lo, hi]`.
pub const PIXEL_SORT_DEFAULT_MODE: u32 = 1;
pub const PIXEL_SORT_DEFAULT_AMOUNT: f32 = 1.0;

pub const TRACKING_MIN_BAND: u32 = 4;
pub const TRACKING_MAX_BAND: u32 = 32;
pub const TRACKING_DEFAULT_BAND: u32 = 8;
pub const TRACKING_DEFAULT_CHANCE: u8 = 40;
pub const TRACKING_MAX_AMOUNT: u32 = 128;
pub const TRACKING_DEFAULT_AMOUNT: u32 = 24;
pub const TRACKING_MAX_BAR: u8 = 2;
pub const TRACKING_DEFAULT_BAR: u8 = 1;
pub const TRACKING_MAX_SKEW: u8 = 8;
pub const TRACKING_DEFAULT_SKEW: u8 = 2;
pub const TRACKING_DEFAULT_WRAP: u8 = 0;
pub const TRACKING_DEFAULT_SEED: u32 = 1;

pub const RGB_SPLIT_MAX: i32 = 32;
pub const RGB_SPLIT_DEFAULT_RX: i32 = -4;
pub const RGB_SPLIT_DEFAULT_RY: i32 = 2;
pub const RGB_SPLIT_DEFAULT_GX: i32 = 0;
pub const RGB_SPLIT_DEFAULT_GY: i32 = 0;
pub const RGB_SPLIT_DEFAULT_BX: i32 = 4;
pub const RGB_SPLIT_DEFAULT_BY: i32 = -2;

pub const CHROMA_BLEED_MAX_RADIUS: u32 = 24;
pub const CHROMA_BLEED_DEFAULT_RADIUS: u32 = 8;
pub const CHROMA_BLEED_DEFAULT_SUBSAMPLE: u8 = 0;

pub const ECHO_MAX_OFFSET: i32 = 16;
pub const ECHO_MAX_COUNT: u32 = 6;
pub const ECHO_DEFAULT_DX: i32 = 0;
pub const ECHO_DEFAULT_DY: i32 = 3;
pub const ECHO_DEFAULT_COUNT: u32 = 4;
pub const ECHO_DEFAULT_DECAY: u8 = 180;

pub const EDGE_DISPLACE_MAX_AMOUNT: u32 = 16;
pub const EDGE_DISPLACE_DEFAULT_AMOUNT: u32 = 6;
pub const EDGE_DISPLACE_DEFAULT_THRESHOLD: u8 = 24;
pub const EDGE_DISPLACE_MAX_SHIFT: u32 = 16;
pub const EDGE_DISPLACE_DEFAULT_SHIFT: u32 = 8;
/// `2` shifts vertically only. `0` follows the gradient, `1` is horizontal.
pub const EDGE_DISPLACE_DEFAULT_AXIS: u32 = 2;

pub const MACROBLOCK_MIN_CELL: u32 = 4;
pub const MACROBLOCK_MAX_CELL: u32 = 16;
pub const MACROBLOCK_DEFAULT_CELL: u32 = 8;
pub const MACROBLOCK_DEFAULT_CHANCE: u8 = 24;
pub const MACROBLOCK_MAX_AMOUNT: u32 = 8;
pub const MACROBLOCK_DEFAULT_AMOUNT: u32 = 2;
pub const MACROBLOCK_DEFAULT_SEED: u32 = 1;

pub const BITCRUSH_MAX_SHIFT: u8 = 6;
pub const BITCRUSH_DEFAULT_SHIFT_R: u8 = 2;
pub const BITCRUSH_DEFAULT_SHIFT_G: u8 = 1;
pub const BITCRUSH_DEFAULT_SHIFT_B: u8 = 0;
pub const BITCRUSH_DEFAULT_MASK: u8 = 15;
pub const BITCRUSH_DEFAULT_XOR_X: u8 = 1;
pub const BITCRUSH_DEFAULT_XOR_Y: u8 = 0;
pub const BITCRUSH_DEFAULT_AMOUNT: f32 = 0.65;

pub const DROPOUT_DEFAULT_CHANCE: u8 = 18;
pub const DROPOUT_MAX_BARS: u8 = 3;
pub const DROPOUT_DEFAULT_BARS: u8 = 1;
pub const DROPOUT_MAX_WIDTH: u32 = 256;
pub const DROPOUT_DEFAULT_WIDTH: u32 = 48;
/// `3` repeats the bar start pixel. `0` black, `1` white, `2` invert.
pub const DROPOUT_DEFAULT_MODE: u32 = 3;
pub const DROPOUT_DEFAULT_SEED: u32 = 1;

pub fn sanitize_highlight_length(value: u32) -> u32 {
    value.min(HIGHLIGHT_STREAK_MAX_LENGTH)
}

pub fn sanitize_highlight_axis(value: u32) -> u32 {
    value.min(3)
}

pub fn sanitize_pixel_sort_direction(value: u32) -> u32 {
    u32::from(value != 0)
}

pub fn sanitize_pixel_sort_mode(value: u32) -> u32 {
    u32::from(value != 0)
}

pub fn sanitize_pixel_sort_window(lo: u8, hi: u8) -> (u8, u8) {
    if lo <= hi { (lo, hi) } else { (hi, lo) }
}

pub fn sanitize_tracking_band(value: u32) -> u32 {
    value.clamp(TRACKING_MIN_BAND, TRACKING_MAX_BAND)
}

pub fn sanitize_tracking_amount(value: u32) -> u32 {
    value.min(TRACKING_MAX_AMOUNT)
}

pub fn sanitize_tracking_bar(value: u8) -> u8 {
    value.min(TRACKING_MAX_BAR)
}

pub fn sanitize_tracking_skew(value: u8) -> u8 {
    value.min(TRACKING_MAX_SKEW)
}

pub fn sanitize_tracking_wrap(value: u8) -> u8 {
    u32::from(value != 0) as u8
}

pub fn sanitize_rgb_split(value: i32) -> i32 {
    value.clamp(-RGB_SPLIT_MAX, RGB_SPLIT_MAX)
}

pub fn sanitize_chroma_radius(value: u32) -> u32 {
    value.min(CHROMA_BLEED_MAX_RADIUS)
}

pub fn sanitize_chroma_subsample(value: u8) -> u8 {
    u32::from(value != 0) as u8
}

pub fn sanitize_echo_offset(value: i32) -> i32 {
    value.clamp(-ECHO_MAX_OFFSET, ECHO_MAX_OFFSET)
}

pub fn sanitize_echo_count(value: u32) -> u32 {
    value.min(ECHO_MAX_COUNT)
}

pub fn sanitize_edge_amount(value: u32) -> u32 {
    value.min(EDGE_DISPLACE_MAX_AMOUNT)
}

pub fn sanitize_edge_shift(value: u32) -> u32 {
    value.min(EDGE_DISPLACE_MAX_SHIFT)
}

pub fn sanitize_edge_axis(value: u32) -> u32 {
    value.min(2)
}

pub fn sanitize_macro_cell(value: u32) -> u32 {
    value.clamp(MACROBLOCK_MIN_CELL, MACROBLOCK_MAX_CELL)
}

pub fn sanitize_macro_amount(value: u32) -> u32 {
    value.min(MACROBLOCK_MAX_AMOUNT)
}

pub fn sanitize_bit_shift(value: u8) -> u8 {
    value.min(BITCRUSH_MAX_SHIFT)
}

pub fn sanitize_dropout_bars(value: u8) -> u8 {
    value.clamp(1, DROPOUT_MAX_BARS)
}

pub fn sanitize_dropout_width(value: u32) -> u32 {
    value.clamp(1, DROPOUT_MAX_WIDTH)
}

pub fn sanitize_dropout_mode(value: u32) -> u32 {
    value.min(3)
}

pub fn sanitize_dropout_axis(value: u32) -> u32 {
    value.min(1)
}

fn clamp_index(index: i32, len: u32) -> usize {
    if len == 0 {
        return 0;
    }
    index.clamp(0, len as i32 - 1) as usize
}

fn wrap_index(index: i32, len: u32) -> usize {
    if len == 0 {
        return 0;
    }
    let size = len as i32;
    let mut wrapped = index % size;
    if wrapped < 0 {
        wrapped += size;
    }
    wrapped as usize
}

fn sample(src: &[Rgba8], width: u32, height: u32, x: i32, y: i32) -> Rgba8 {
    src[clamp_index(y, height) * width as usize + clamp_index(x, width)]
}

fn sample_x(src: &[Rgba8], width: u32, y: u32, x: i32, wrap: bool) -> Rgba8 {
    let index = if wrap {
        wrap_index(x, width)
    } else {
        clamp_index(x, width)
    };
    src[y as usize * width as usize + index]
}

fn put_rgb(dst: &mut Rgba8, rgb: [u8; 3]) {
    dst.r = rgb[0];
    dst.g = rgb[1];
    dst.b = rgb[2];
}

/// Integer screen of `sample` scaled by `weight` onto `base`. Weight `0` is `base`.
pub fn screen_byte(base: u8, sample: u8, weight: u8) -> u8 {
    let scaled = u32::from(sample) * u32::from(weight) / 255;
    (255 - (255 - u32::from(base)) * (255 - scaled) / 255) as u8
}

fn next_weight(weight: u32, decay: u8) -> u32 {
    weight * u32::from(decay) / 255
}

fn screen_rgb(acc: [u8; 3], sample: Rgba8, weight: u8) -> [u8; 3] {
    [
        screen_byte(acc[0], sample.r, weight),
        screen_byte(acc[1], sample.g, weight),
        screen_byte(acc[2], sample.b, weight),
    ]
}

fn walk_streak(
    src: &[Rgba8],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    step_x: i32,
    step_y: i32,
    length: u32,
    threshold: u8,
    decay: u8,
    mut acc: [u8; 3],
) -> [u8; 3] {
    let mut weight = 255u32;
    for step in 1..=length {
        weight = next_weight(weight, decay);
        let sample = sample(
            src,
            width,
            height,
            x + step_x * step as i32,
            y + step_y * step as i32,
        );
        if luma_byte(sample.r, sample.g, sample.b) < threshold {
            break;
        }
        acc = screen_rgb(acc, sample, weight as u8);
    }
    acc
}

/// Screen clipped highlights along an axis. `length == 0` or `decay == 0` clones.
pub fn highlight_streak(
    input: &Surface,
    length: u32,
    threshold: u8,
    decay: u8,
    axis: u32,
) -> Surface {
    let length = sanitize_highlight_length(length);
    let axis = sanitize_highlight_axis(axis);
    let mut out = input.clone();
    if length == 0 || decay == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * width as usize + x as usize;
            let pixel = src[index];
            let mut acc = [pixel.r, pixel.g, pixel.b];
            let xi = x as i32;
            let yi = y as i32;
            if axis == 0 || axis == 2 {
                acc = walk_streak(
                    src, width, height, xi, yi, 0, 1, length, threshold, decay, acc,
                );
            }
            if axis == 1 || axis == 2 {
                acc = walk_streak(
                    src, width, height, xi, yi, 0, -1, length, threshold, decay, acc,
                );
            }
            if axis == 3 {
                acc = walk_streak(
                    src, width, height, xi, yi, 1, 0, length, threshold, decay, acc,
                );
                acc = walk_streak(
                    src, width, height, xi, yi, -1, 0, length, threshold, decay, acc,
                );
            }
            put_rgb(&mut out.pixels_mut()[index], acc);
        }
    }
    out
}

fn in_sort_window(luma: u8, lo: u8, hi: u8, mode: u32) -> bool {
    if mode == 0 {
        luma >= lo && luma <= hi
    } else {
        luma >= hi
    }
}

fn sort_less(src: &[Rgba8], a: usize, b: usize) -> std::cmp::Ordering {
    let pa = src[a];
    let pb = src[b];
    let la = luma_byte(pa.r, pa.g, pa.b);
    let lb = luma_byte(pb.r, pb.g, pb.b);
    la.cmp(&lb)
        .then(pa.r.cmp(&pb.r))
        .then(pa.g.cmp(&pb.g))
        .then(pa.b.cmp(&pb.b))
        .then(a.cmp(&b))
}

fn write_sorted_run(
    src: &[Rgba8],
    out: &mut [Rgba8],
    order: &[usize],
    destinations: &[usize],
    amount: u8,
) {
    for (slot, &src_index) in order.iter().enumerate() {
        let dst_index = destinations[slot];
        let sample = src[src_index];
        let dest = src[dst_index];
        out[dst_index] = Rgba8::new(
            blend_byte(dest.r, sample.r, amount),
            blend_byte(dest.g, sample.g, amount),
            blend_byte(dest.b, sample.b, amount),
            dest.a,
        );
    }
}

/// Sort luma runs along rows or columns. `amount == 0` clones. CPU-only.
pub fn pixel_sort(
    input: &Surface,
    lo: u8,
    hi: u8,
    direction: u32,
    mode: u32,
    amount: f32,
) -> Surface {
    let (lo, hi) = sanitize_pixel_sort_window(lo, hi);
    let direction = sanitize_pixel_sort_direction(direction);
    let mode = sanitize_pixel_sort_mode(mode);
    let amount = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    let mut run = Vec::new();
    let mut destinations = Vec::new();
    if direction == 0 {
        for y in 0..height {
            let row = y as usize * width as usize;
            let mut x = 0u32;
            while x < width {
                let index = row + x as usize;
                if !in_sort_window(
                    luma_byte(src[index].r, src[index].g, src[index].b),
                    lo,
                    hi,
                    mode,
                ) {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < width {
                    let cursor = row + x as usize;
                    if !in_sort_window(
                        luma_byte(src[cursor].r, src[cursor].g, src[cursor].b),
                        lo,
                        hi,
                        mode,
                    ) {
                        break;
                    }
                    x += 1;
                }
                if x - start < 2 {
                    continue;
                }
                run.clear();
                destinations.clear();
                for slot in start..x {
                    run.push(row + slot as usize);
                    destinations.push(row + slot as usize);
                }
                run.sort_by(|&a, &b| sort_less(src, a, b));
                write_sorted_run(src, out.pixels_mut(), &run, &destinations, amount);
            }
        }
    } else {
        for x in 0..width {
            let mut y = 0u32;
            while y < height {
                let index = y as usize * width as usize + x as usize;
                if !in_sort_window(
                    luma_byte(src[index].r, src[index].g, src[index].b),
                    lo,
                    hi,
                    mode,
                ) {
                    y += 1;
                    continue;
                }
                let start = y;
                while y < height {
                    let cursor = y as usize * width as usize + x as usize;
                    if !in_sort_window(
                        luma_byte(src[cursor].r, src[cursor].g, src[cursor].b),
                        lo,
                        hi,
                        mode,
                    ) {
                        break;
                    }
                    y += 1;
                }
                if y - start < 2 {
                    continue;
                }
                run.clear();
                destinations.clear();
                for slot in start..y {
                    let index = slot as usize * width as usize + x as usize;
                    run.push(index);
                    destinations.push(index);
                }
                run.sort_by(|&a, &b| sort_less(src, a, b));
                write_sorted_run(src, out.pixels_mut(), &run, &destinations, amount);
            }
        }
    }
    out
}

/// Sparse horizontal tears. `chance == 0` clones. Active bands shift, then an
/// optional head-switch bar repeats or inverts.
pub fn tracking_tear(
    input: &Surface,
    band: u32,
    chance: u8,
    amount: u32,
    bar: u8,
    skew: u8,
    wrap: u8,
    seed: u32,
) -> Surface {
    let band = sanitize_tracking_band(band);
    let amount = sanitize_tracking_amount(amount);
    let bar = sanitize_tracking_bar(bar);
    let skew = i32::from(sanitize_tracking_skew(skew));
    let wrap = sanitize_tracking_wrap(wrap) != 0;
    let mut out = input.clone();
    if chance == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        let band_index = y / band;
        let gate = noise_hash(band_index, 0, seed);
        if (gate % 256) as u8 >= chance {
            continue;
        }
        let span = amount * 2 + 1;
        let shift_hash = noise_hash(band_index, 1, seed);
        let shift = (shift_hash % span) as i32 - amount as i32;
        let hold_x = noise_hash(band_index, 2, seed) % width.max(1);
        let invert_bar = noise_hash(band_index, 3, seed) % 2 == 1;
        let local = y % band;
        let is_bar = bar > 0 && local >= band - u32::from(bar);
        let row = y as usize * width as usize;
        for x in 0..width {
            let shifted = x as i32 + shift;
            let rgb = if is_bar {
                if invert_bar {
                    let sample = sample_x(src, width, y, shifted, wrap);
                    [255 - sample.r, 255 - sample.g, 255 - sample.b]
                } else {
                    let sample = sample_x(src, width, y, hold_x as i32, wrap);
                    [sample.r, sample.g, sample.b]
                }
            } else {
                let green = sample_x(src, width, y, shifted, wrap);
                let red = sample_x(src, width, y, shifted - skew, wrap);
                let blue = sample_x(src, width, y, shifted + skew, wrap);
                [red.r, green.g, blue.b]
            };
            let index = row + x as usize;
            put_rgb(&mut out.pixels_mut()[index], rgb);
        }
    }
    out
}

/// Independent per-channel integer offsets. All zeros clones.
pub fn rgb_split(input: &Surface, rx: i32, ry: i32, gx: i32, gy: i32, bx: i32, by: i32) -> Surface {
    let rx = sanitize_rgb_split(rx);
    let ry = sanitize_rgb_split(ry);
    let gx = sanitize_rgb_split(gx);
    let gy = sanitize_rgb_split(gy);
    let bx = sanitize_rgb_split(bx);
    let by = sanitize_rgb_split(by);
    let mut out = input.clone();
    if input.is_empty() || (rx == 0 && ry == 0 && gx == 0 && gy == 0 && bx == 0 && by == 0) {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        for x in 0..width {
            let xi = x as i32;
            let yi = y as i32;
            let red = sample(src, width, height, xi + rx, yi + ry);
            let green = sample(src, width, height, xi + gx, yi + gy);
            let blue = sample(src, width, height, xi + bx, yi + by);
            let index = y as usize * width as usize + x as usize;
            put_rgb(&mut out.pixels_mut()[index], [red.r, green.g, blue.b]);
        }
    }
    out
}

fn restore_luma(src: Rgba8, blurred: [u8; 3]) -> [u8; 3] {
    let delta = i32::from(luma_byte(src.r, src.g, src.b))
        - i32::from(luma_byte(blurred[0], blurred[1], blurred[2]));
    [
        (i32::from(blurred[0]) + delta).clamp(0, 255) as u8,
        (i32::from(blurred[1]) + delta).clamp(0, 255) as u8,
        (i32::from(blurred[2]) + delta).clamp(0, 255) as u8,
    ]
}

fn box_rgb(src: &[Rgba8], width: u32, height: u32, x: i32, y: i32, radius: i32) -> [u8; 3] {
    let mut sum = [0u32; 3];
    let mut count = 0u32;
    for dx in -radius..=radius {
        let sample = sample(src, width, height, x + dx, y);
        sum[0] += u32::from(sample.r);
        sum[1] += u32::from(sample.g);
        sum[2] += u32::from(sample.b);
        count += 1;
    }
    [
        (sum[0] / count) as u8,
        (sum[1] / count) as u8,
        (sum[2] / count) as u8,
    ]
}

fn pair_rgb(src: &[Rgba8], width: u32, y: u32, x: u32) -> [u8; 3] {
    let x0 = x & !1;
    let x1 = if x0 + 1 < width { x0 + 1 } else { x0 };
    let row = y as usize * width as usize;
    let left = src[row + x0 as usize];
    if x0 == x1 {
        return [left.r, left.g, left.b];
    }
    let right = src[row + x1 as usize];
    [
        ((u32::from(left.r) + u32::from(right.r)) / 2) as u8,
        ((u32::from(left.g) + u32::from(right.g)) / 2) as u8,
        ((u32::from(left.b) + u32::from(right.b)) / 2) as u8,
    ]
}

/// Horizontal chroma smear with luma restored. `radius == 0` and `subsample == 0`
/// clones, with no colour roundtrip. A uniform image stays byte-identical.
pub fn chroma_bleed(input: &Surface, radius: u32, subsample: u8) -> Surface {
    let radius = sanitize_chroma_radius(radius);
    let subsample = sanitize_chroma_subsample(subsample);
    let mut out = input.clone();
    if input.is_empty() || (radius == 0 && subsample == 0) {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * width as usize + x as usize;
            let pixel = src[index];
            let blurred = if subsample != 0 {
                pair_rgb(src, width, y, x)
            } else {
                box_rgb(src, width, height, x as i32, y as i32, radius as i32)
            };
            put_rgb(&mut out.pixels_mut()[index], restore_luma(pixel, blurred));
        }
    }
    out
}

/// Directional ghosts with falling `blend_byte` weight. Zero count, decay, or
/// offset clones.
pub fn echo_trail(input: &Surface, dx: i32, dy: i32, count: u32, decay: u8) -> Surface {
    let dx = sanitize_echo_offset(dx);
    let dy = sanitize_echo_offset(dy);
    let count = sanitize_echo_count(count);
    let mut out = input.clone();
    if input.is_empty() || count == 0 || decay == 0 || (dx == 0 && dy == 0) {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    for y in 0..height {
        for x in 0..width {
            let index = y as usize * width as usize + x as usize;
            let pixel = src[index];
            let mut acc = [pixel.r, pixel.g, pixel.b];
            let mut weight = 255u32;
            for step in 1..=count {
                weight = next_weight(weight, decay);
                let sample = sample(
                    src,
                    width,
                    height,
                    x as i32 + dx * step as i32,
                    y as i32 + dy * step as i32,
                );
                let blend = weight as u8;
                acc = [
                    blend_byte(acc[0], sample.r, blend),
                    blend_byte(acc[1], sample.g, blend),
                    blend_byte(acc[2], sample.b, blend),
                ];
            }
            put_rgb(&mut out.pixels_mut()[index], acc);
        }
    }
    out
}

fn luma_at(src: &[Rgba8], width: u32, height: u32, x: i32, y: i32) -> i32 {
    let pixel = sample(src, width, height, x, y);
    i32::from(luma_byte(pixel.r, pixel.g, pixel.b))
}

/// Sobel `(gx, gy)` on Rec.601 luma bytes. Matches the GPU port.
pub fn sobel_luma(src: &[Rgba8], width: u32, height: u32, x: i32, y: i32) -> (i32, i32) {
    let l00 = luma_at(src, width, height, x - 1, y - 1);
    let l10 = luma_at(src, width, height, x, y - 1);
    let l20 = luma_at(src, width, height, x + 1, y - 1);
    let l01 = luma_at(src, width, height, x - 1, y);
    let l21 = luma_at(src, width, height, x + 1, y);
    let l02 = luma_at(src, width, height, x - 1, y + 1);
    let l12 = luma_at(src, width, height, x, y + 1);
    let l22 = luma_at(src, width, height, x + 1, y + 1);
    let gx = (l20 + 2 * l21 + l22) - (l00 + 2 * l01 + l02);
    let gy = (l02 + 2 * l12 + l22) - (l00 + 2 * l10 + l20);
    (gx, gy)
}

fn displace_delta(gradient: i32, amount: i32, max_shift: i32) -> i32 {
    ((gradient * amount) / 255).clamp(-max_shift, max_shift)
}

/// Shift along the integer Sobel gradient. `amount == 0` or `max_shift == 0` clones.
pub fn edge_displace(
    input: &Surface,
    amount: u32,
    threshold: u8,
    max_shift: u32,
    axis: u32,
) -> Surface {
    let amount = sanitize_edge_amount(amount);
    let max_shift = sanitize_edge_shift(max_shift);
    let axis = sanitize_edge_axis(axis);
    let mut out = input.clone();
    if input.is_empty() || amount == 0 || max_shift == 0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    let limit = i32::from(threshold) * 4;
    let amount_i = amount as i32;
    let max_i = max_shift as i32;
    for y in 0..height {
        for x in 0..width {
            let (gx, gy) = sobel_luma(src, width, height, x as i32, y as i32);
            let index = y as usize * width as usize + x as usize;
            if gx.abs() + gy.abs() < limit {
                continue;
            }
            let mut dx = displace_delta(gx, amount_i, max_i);
            let mut dy = displace_delta(gy, amount_i, max_i);
            if axis == 1 {
                dy = 0;
            } else if axis == 2 {
                dx = 0;
            }
            let sample = sample(src, width, height, x as i32 + dx, y as i32 + dy);
            put_rgb(&mut out.pixels_mut()[index], [sample.r, sample.g, sample.b]);
        }
    }
    out
}

/// Copy sparse blocks from a hash neighbour. `chance == 0` or `amount == 0` clones.
pub fn macroblock_copy(input: &Surface, cell: u32, chance: u8, amount: u32, seed: u32) -> Surface {
    let cell = sanitize_macro_cell(cell);
    let amount = sanitize_macro_amount(amount);
    let mut out = input.clone();
    if input.is_empty() || chance == 0 || amount == 0 {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    let span = amount * 2 + 1;
    for y in 0..height {
        for x in 0..width {
            let hash = noise_hash(x / cell, y / cell, seed);
            if (hash % 256) as u8 >= chance {
                continue;
            }
            let dx = (hash % span) as i32 - amount as i32;
            let dy = ((hash / span) % span) as i32 - amount as i32;
            if dx == 0 && dy == 0 {
                continue;
            }
            let sample = sample(
                src,
                width,
                height,
                x as i32 + dx * cell as i32,
                y as i32 + dy * cell as i32,
            );
            let index = y as usize * width as usize + x as usize;
            put_rgb(&mut out.pixels_mut()[index], [sample.r, sample.g, sample.b]);
        }
    }
    out
}

#[cfg(test)]
fn crush_channel(channel: u8, shift: u8) -> u8 {
    let shift = u32::from(sanitize_bit_shift(shift));
    ((u32::from(channel) >> shift) << shift) as u8
}

#[cfg(test)]
fn bend_pattern(x: u32, y: u32, xor_x: u8, xor_y: u8, mask: u8) -> u8 {
    (x.wrapping_mul(u32::from(xor_x))
        .wrapping_add(y.wrapping_mul(u32::from(xor_y)))
        & u32::from(mask)) as u8
}

/// Bit shift plus a coordinate XOR, blended by `amount`. `amount == 0` clones.
pub fn bit_crush(
    input: &Surface,
    shift_r: u8,
    shift_g: u8,
    shift_b: u8,
    mask: u8,
    xor_x: u8,
    xor_y: u8,
    amount: f32,
) -> Surface {
    let amount = blend_amount_byte(amount);
    let mut out = input.clone();
    if amount == 0 || input.is_empty() {
        return out;
    }
    let width = input.width() as usize;
    let shift_r = u32::from(sanitize_bit_shift(shift_r));
    let shift_g = u32::from(sanitize_bit_shift(shift_g));
    let shift_b = u32::from(sanitize_bit_shift(shift_b));
    let shift_mask = |shift: u32| ((u32::from(u8::MAX) >> shift) << shift) as u8;
    let mask_r = shift_mask(shift_r);
    let mask_g = shift_mask(shift_g);
    let mask_b = shift_mask(shift_b);
    let x_terms: Vec<u32> = (0..input.width())
        .map(|x| x.wrapping_mul(u32::from(xor_x)))
        .collect();
    let source = input.pixels();
    let destination = out.pixels_mut();
    let threads = if source.len() >= 262_144 {
        std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4)
    } else {
        1
    };
    let rows_per_chunk = input.height() as usize / threads.max(1) + 1;
    std::thread::scope(|scope| {
        for (chunk, destination) in destination.chunks_mut(rows_per_chunk * width).enumerate() {
            let base_y = chunk * rows_per_chunk;
            let source = &source;
            let x_terms = &x_terms;
            scope.spawn(move || {
                for (local_y, row) in destination.chunks_mut(width).enumerate() {
                    let y = (base_y + local_y) as u32;
                    let y_term = y.wrapping_mul(u32::from(xor_y));
                    for (x, output) in row.iter_mut().enumerate() {
                        let pixel = source[y as usize * width + x];
                        let pattern = (x_terms[x].wrapping_add(y_term) & u32::from(mask)) as u8;
                        let bent = [
                            pixel.r & mask_r ^ pattern,
                            pixel.g & mask_g ^ pattern,
                            pixel.b & mask_b ^ pattern,
                        ];
                        *output = if amount == 255 {
                            Rgba8::new(bent[0], bent[1], bent[2], pixel.a)
                        } else {
                            Rgba8::new(
                                blend_byte(pixel.r, bent[0], amount),
                                blend_byte(pixel.g, bent[1], amount),
                                blend_byte(pixel.b, bent[2], amount),
                                pixel.a,
                            )
                        };
                    }
                }
            });
        }
    });
    out
}

fn dropout_hits(
    x: u32,
    y: u32,
    width: u32,
    max_bars: u8,
    max_width: u32,
    seed: u32,
) -> Option<u32> {
    let bars = 1 + noise_hash(1, y, seed) % u32::from(max_bars);
    for bar in 0..bars {
        let start = noise_hash(2 + bar, y, seed) % width;
        let span = 1 + noise_hash(8 + bar, y, seed) % max_width;
        if x >= start && x < start.saturating_add(span) && x < width {
            return Some(start);
        }
    }
    None
}

/// Sparse partial-width bars. `chance == 0` clones. Mode `3` holds the start pixel.
pub fn signal_dropout(
    input: &Surface,
    chance: u8,
    max_bars: u8,
    max_width: u32,
    mode: u32,
    seed: u32,
) -> Surface {
    signal_dropout_axis(input, chance, max_bars, max_width, mode, seed, 0)
}

/// Axis 0 draws horizontal bars; axis 1 draws vertical bars using columns.
pub fn signal_dropout_axis(
    input: &Surface,
    chance: u8,
    max_bars: u8,
    max_width: u32,
    mode: u32,
    seed: u32,
    axis: u32,
) -> Surface {
    let max_bars = sanitize_dropout_bars(max_bars);
    let max_width = sanitize_dropout_width(max_width);
    let mode = sanitize_dropout_mode(mode);
    let axis = sanitize_dropout_axis(axis);
    let mut out = input.clone();
    if chance == 0 || input.is_empty() {
        return out;
    }
    let width = input.width();
    let height = input.height();
    let src = input.pixels();
    let destination = out.pixels_mut();
    let lines = if axis == 0 { height } else { width };
    let positions = if axis == 0 { width } else { height };
    for line in 0..lines {
        if (noise_hash(0, line, seed) % 256) as u8 >= chance {
            continue;
        }
        for position in 0..positions {
            let Some(start) = dropout_hits(position, line, positions, max_bars, max_width, seed)
            else {
                continue;
            };
            let index = if axis == 0 {
                line as usize * width as usize + position as usize
            } else {
                position as usize * width as usize + line as usize
            };
            let rgb = match mode {
                0 => [0, 0, 0],
                1 => [255, 255, 255],
                2 => {
                    let pixel = src[index];
                    [255 - pixel.r, 255 - pixel.g, 255 - pixel.b]
                }
                _ => {
                    let held_index = if axis == 0 {
                        line as usize * width as usize + start as usize
                    } else {
                        start as usize * width as usize + line as usize
                    };
                    let held = src[held_index];
                    [held.r, held.g, held.b]
                }
            };
            destination[index] = Rgba8::new(rgb[0], rgb[1], rgb[2], src[index].a);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(width: u32, height: u32, color: Rgba8) -> Surface {
        Surface::new(width, height, color)
    }

    fn assert_clone(input: &Surface, output: &Surface) {
        assert_eq!(output.width(), input.width());
        assert_eq!(output.height(), input.height());
        assert_eq!(output.pixels(), input.pixels());
    }

    #[test]
    fn identities_are_byte_clones_and_keep_alpha() {
        let mut input = solid(6, 4, Rgba8::new(10, 20, 30, 77));
        input.pixels_mut()[3] = Rgba8::new(255, 255, 255, 12);
        assert_clone(&input, &highlight_streak(&input, 0, 220, 220, 2));
        assert_clone(&input, &highlight_streak(&input, 24, 220, 0, 2));
        assert_clone(&input, &pixel_sort(&input, 0, 200, 1, 1, 0.0));
        assert_clone(&input, &tracking_tear(&input, 8, 0, 24, 1, 2, 0, 1));
        assert_clone(&input, &rgb_split(&input, 0, 0, 0, 0, 0, 0));
        assert_clone(&input, &chroma_bleed(&input, 0, 0));
        assert_clone(&input, &echo_trail(&input, 0, 3, 0, 180));
        assert_clone(&input, &echo_trail(&input, 0, 0, 4, 180));
        assert_clone(&input, &edge_displace(&input, 0, 24, 8, 2));
        assert_clone(&input, &macroblock_copy(&input, 8, 0, 2, 1));
        assert_clone(&input, &bit_crush(&input, 2, 1, 0, 15, 1, 0, 0.0));
        assert_clone(&input, &signal_dropout(&input, 0, 1, 48, 3, 1));
        let streak = highlight_streak(&input, 8, 200, 255, 0);
        assert!(
            streak
                .pixels()
                .iter()
                .all(|pixel| pixel.a == input.pixels()[0].a || pixel.a == 12 || pixel.a == 77)
        );
        assert_eq!(streak.pixels()[3].a, 12);
    }

    #[test]
    fn bit_crush_edges_match_scalar_reference_and_keep_alpha() {
        let mut input = Surface::transparent(7, 3);
        for (index, pixel) in input.pixels_mut().iter_mut().enumerate() {
            *pixel = Rgba8::new(
                (index * 37) as u8,
                (index * 61) as u8,
                (index * 97) as u8,
                (index * 19) as u8,
            );
        }
        for (shift, mask, amount) in [(0, 0, 1.0), (6, 255, 1.0), (2, 15, 0.5), (6, 255, 0.0)] {
            let output = bit_crush(&input, shift, shift, shift, mask, 3, 5, amount);
            let amount_byte = blend_amount_byte(amount);
            for (index, (source, result)) in input.pixels().iter().zip(output.pixels()).enumerate()
            {
                let x = index as u32 % input.width();
                let y = index as u32 / input.width();
                let pattern = bend_pattern(x, y, 3, 5, mask);
                let expected = [
                    blend_byte(
                        source.r,
                        crush_channel(source.r, shift) ^ pattern,
                        amount_byte,
                    ),
                    blend_byte(
                        source.g,
                        crush_channel(source.g, shift) ^ pattern,
                        amount_byte,
                    ),
                    blend_byte(
                        source.b,
                        crush_channel(source.b, shift) ^ pattern,
                        amount_byte,
                    ),
                ];
                assert_eq!([result.r, result.g, result.b], expected);
                assert_eq!(result.a, source.a);
            }
        }
    }

    #[test]
    fn signal_dropout_vertical_uses_columns_and_preserves_horizontal_and_alpha() {
        let mut input = Surface::transparent(7, 5);
        for (index, pixel) in input.pixels_mut().iter_mut().enumerate() {
            *pixel = Rgba8::new(
                (index * 29) as u8,
                (index * 43) as u8,
                (index * 71) as u8,
                (index * 17) as u8,
            );
        }
        assert_clone(&input, &signal_dropout_axis(&input, 0, 2, 3, 0, 7, 1));
        assert_eq!(
            signal_dropout(&input, 255, 2, 3, 2, 7),
            signal_dropout_axis(&input, 255, 2, 3, 2, 7, 0)
        );
        let horizontal = signal_dropout_axis(&input, 255, 1, 2, 0, 7, 0);
        let vertical = signal_dropout_axis(&input, 255, 1, 2, 0, 7, 1);
        assert_ne!(horizontal, vertical);
        for mode in 0..=3 {
            let output = signal_dropout_axis(&input, 255, 2, 3, mode, 7, 1);
            for (source, result) in input.pixels().iter().zip(output.pixels()) {
                assert_eq!(source.a, result.a);
            }
        }
    }

    #[test]
    fn highlight_streak_smears_only_clipped_whites_downward() {
        let mut input = solid(1, 5, Rgba8::new(0, 0, 0, 9));
        input.pixels_mut()[1] = Rgba8::new(255, 255, 255, 9);
        let down_sample = highlight_streak(&input, 3, 220, 255, 0);
        assert!(
            down_sample.pixels()[0].r > 0,
            "pixel above pulls the white below it"
        );
        assert_eq!(down_sample.pixels()[1].r, 255);
        assert_eq!(
            down_sample.pixels()[2].r,
            0,
            "first downward sample is black, so the walk stops"
        );
        let up_sample = highlight_streak(&input, 3, 220, 255, 1);
        assert_eq!(up_sample.pixels()[0].r, 0);
        assert!(
            up_sample.pixels()[2].r > 0,
            "pixel below pulls the white above it"
        );
        assert_eq!(up_sample.pixels()[3].r, 0, "next sample is black");
        assert!(down_sample.pixels().iter().all(|pixel| pixel.a == 9));
    }

    #[test]
    fn pixel_sort_orders_a_highlight_run_and_keeps_alpha() {
        let mut input = solid(4, 1, Rgba8::new(0, 0, 0, 3));
        input.pixels_mut()[1] = Rgba8::new(250, 250, 250, 4);
        input.pixels_mut()[2] = Rgba8::new(230, 230, 230, 5);
        let out = pixel_sort(&input, 0, 200, 0, 1, 1.0);
        assert_eq!(out.pixels()[0].r, 0);
        assert_eq!(out.pixels()[1].r, 230);
        assert_eq!(out.pixels()[2].r, 250);
        assert_eq!(out.pixels()[1].a, 4);
        assert_eq!(out.pixels()[2].a, 5);
        assert_eq!(out.pixels()[3].a, 3);
    }

    #[test]
    fn chroma_bleed_keeps_a_uniform_image_and_skips_radius_zero() {
        let input = solid(5, 3, Rgba8::new(0, 255, 255, 8));
        assert_clone(&input, &chroma_bleed(&input, 0, 0));
        assert_clone(&input, &chroma_bleed(&input, 4, 0));
        assert_clone(&input, &chroma_bleed(&input, 0, 1));
    }

    #[test]
    fn chroma_bleed_changes_colored_edges_with_visible_radius() {
        let mut input = solid(9, 1, Rgba8::new(0, 0, 0, 255));
        input.pixels_mut()[4] = Rgba8::new(0, 0, 255, 255);
        let out = chroma_bleed(&input, CHROMA_BLEED_DEFAULT_RADIUS, 0);
        assert_ne!(out.pixels(), input.pixels());
        assert_eq!(out.pixels()[4].a, 255);
        // The white/blue fringe must reach beyond the source pixel.
        assert_ne!(out.pixels()[0], input.pixels()[0]);
        let high_radius = chroma_bleed(&input, CHROMA_BLEED_MAX_RADIUS, 0);
        assert_ne!(high_radius.pixels(), input.pixels());
    }

    #[test]
    fn rgb_split_moves_only_the_named_channel() {
        let mut input = solid(3, 1, Rgba8::new(0, 0, 0, 6));
        input.pixels_mut()[0] = Rgba8::new(255, 0, 0, 6);
        let out = rgb_split(&input, -1, 0, 0, 0, 0, 0);
        assert_eq!(
            out.pixels()[1].r,
            255,
            "negative rx samples the pixel to the left"
        );
        assert_eq!(out.pixels()[1].g, 0);
        assert_eq!(out.pixels()[1].b, 0);
        assert_eq!(out.pixels()[1].a, 6);
    }

    #[test]
    fn empty_and_one_pixel_surfaces_do_not_panic() {
        let empty = Surface::new(0, 0, Rgba8::BLACK);
        assert!(highlight_streak(&empty, 8, 220, 220, 2).is_empty());
        let one = solid(1, 1, Rgba8::new(1, 2, 3, 4));
        assert_clone(&one, &pixel_sort(&one, 0, 1, 1, 1, 1.0));
        let dropped = signal_dropout(&one, 255, 1, 8, 0, 1);
        assert_eq!(dropped.width(), 1);
        assert_eq!(dropped.height(), 1);
        assert_eq!(dropped.pixels()[0].a, 4);
    }

    #[test]
    fn medium_frame_keeps_size_and_alpha() {
        let width = 160u32;
        let height = 100u32;
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                let luma = ((x * 3 + y * 5) % 256) as u8;
                pixels.push(Rgba8::new(luma, 255 - luma, 40, 200));
            }
        }
        let input = Surface::from_pixels(width, height, pixels).expect("size");
        let effects = [
            highlight_streak(&input, 12, 200, 200, 2),
            pixel_sort(&input, 0, 180, 1, 1, 1.0),
            tracking_tear(&input, 8, 80, 16, 1, 2, 0, 3),
            rgb_split(&input, -2, 1, 0, 0, 2, -1),
            chroma_bleed(&input, 2, 0),
            echo_trail(&input, 0, 2, 3, 160),
            edge_displace(&input, 4, 16, 6, 2),
            macroblock_copy(&input, 8, 40, 2, 9),
            bit_crush(&input, 2, 1, 0, 15, 1, 0, 0.5),
            signal_dropout(&input, 30, 2, 24, 3, 5),
        ];
        for output in &effects {
            assert_eq!(output.width(), width);
            assert_eq!(output.height(), height);
            assert!(output.pixels().iter().all(|pixel| pixel.a == 200));
        }
    }
}
