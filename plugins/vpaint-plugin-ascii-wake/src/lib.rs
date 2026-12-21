//! Static ASCII Wake wallpaper preview as a native ABI v2 plugin.
//!
//! The renderer is a self-contained Rust port of the still-image core: image
//! grading, cell colours, palette/edge analysis, shaded and box-drawing glyphs,
//! deterministic random glyph selection and cached font rasterization. It has
//! no Qt, KWin, Python, pointer, audio or video runtime dependency.

#![deny(unsafe_op_in_unsafe_fn)]

use std::collections::{BTreeSet, HashMap};
use std::ffi::c_char;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::slice;
use std::sync::{Mutex, OnceLock};

use fontdue::{Font, FontSettings};
use vpaint_plugin::{
    ABI_VERSION_V2, APPLY_INTERNAL, APPLY_INVALID, APPLY_OK, ApplyFn,
    EFFECT_FLAG_PREVIEW_COMPOSITE, EFFECT_FLAG_PREVIEW_ONLY, EFFECT_FLAG_TOP_LEVEL_MENU,
    EffectDescV2, PARAM_KIND_BOOL, PARAM_KIND_CHOICE, PARAM_KIND_COLOR, PARAM_KIND_FLOAT,
    PARAM_KIND_INT, ParamDescV2, PluginDescV2,
};

const PLUGIN_NAME: &[u8] = b"ASCII Wake\0";
const EFFECT_NAME: &[u8] = b"Wallpaper Preview\0";
const NAMES: [&[u8]; 16] = [
    b"Rows\0",
    b"Columns (0 = auto)\0",
    b"Style\0",
    b"Glyph Set\0",
    b"Random Glyphs\0",
    b"Random Seed\0",
    b"Contrast\0",
    b"Hue\0",
    b"Saturation\0",
    b"Brightness\0",
    b"Edge Threshold\0",
    b"Edge Colors\0",
    b"Image Tint\0",
    b"Ink\0",
    b"Background\0",
    b"Edge Color\0",
];
const STYLE_CHOICES: [&[u8]; 3] = [b"Shaded\0", b"Edges\0", b"Shaded + Edges\0"];
const GLYPH_CHOICES: [&[u8]; 3] = [b"ASCII Ramp\0", b"Blocks\0", b"Ink\0"];
const DEFAULTS: [f32; 16] = [
    64.0,
    0.0,
    2.0,
    0.0,
    0.0,
    1.0,
    20.0,
    0.0,
    20.0,
    0.0,
    3.0,
    4.0,
    1.0,
    0xe8edf5 as f32,
    0x060606 as f32,
    0x82d8c2 as f32,
];

const fn param(
    name: &'static [u8],
    kind: u32,
    min: f32,
    max: f32,
    default: f32,
    step: f32,
) -> ParamDescV2 {
    ParamDescV2 {
        name: name.as_ptr().cast::<c_char>(),
        kind,
        min,
        max,
        default_value: default,
        step,
        choice_count: 0,
        choices: std::ptr::null(),
    }
}
const fn choice(
    name: &'static [u8],
    choices: *const *const c_char,
    count: u32,
    default: f32,
) -> ParamDescV2 {
    ParamDescV2 {
        name: name.as_ptr().cast::<c_char>(),
        kind: PARAM_KIND_CHOICE,
        min: 0.0,
        max: count as f32 - 1.0,
        default_value: default,
        step: 1.0,
        choice_count: count,
        choices,
    }
}

const PARAMS: [ParamDescV2; 16] = [
    param(NAMES[0], PARAM_KIND_INT, 8.0, 180.0, DEFAULTS[0], 1.0),
    param(NAMES[1], PARAM_KIND_INT, 0.0, 240.0, DEFAULTS[1], 1.0),
    choice(
        NAMES[2],
        [
            STYLE_CHOICES[0].as_ptr().cast(),
            STYLE_CHOICES[1].as_ptr().cast(),
            STYLE_CHOICES[2].as_ptr().cast(),
        ]
        .as_ptr(),
        3,
        DEFAULTS[2],
    ),
    choice(
        NAMES[3],
        [
            GLYPH_CHOICES[0].as_ptr().cast(),
            GLYPH_CHOICES[1].as_ptr().cast(),
            GLYPH_CHOICES[2].as_ptr().cast(),
        ]
        .as_ptr(),
        3,
        DEFAULTS[3],
    ),
    param(NAMES[4], PARAM_KIND_BOOL, 0.0, 1.0, DEFAULTS[4], 1.0),
    param(NAMES[5], PARAM_KIND_INT, 0.0, 999.0, DEFAULTS[5], 1.0),
    param(NAMES[6], PARAM_KIND_FLOAT, -100.0, 100.0, DEFAULTS[6], 1.0),
    param(NAMES[7], PARAM_KIND_FLOAT, -180.0, 180.0, DEFAULTS[7], 1.0),
    param(NAMES[8], PARAM_KIND_FLOAT, -100.0, 100.0, DEFAULTS[8], 1.0),
    param(NAMES[9], PARAM_KIND_FLOAT, -100.0, 100.0, DEFAULTS[9], 1.0),
    param(NAMES[10], PARAM_KIND_INT, 1.0, 12.0, DEFAULTS[10], 1.0),
    param(NAMES[11], PARAM_KIND_INT, 2.0, 8.0, DEFAULTS[11], 1.0),
    param(NAMES[12], PARAM_KIND_BOOL, 0.0, 1.0, DEFAULTS[12], 1.0),
    param(
        NAMES[13],
        PARAM_KIND_COLOR,
        0.0,
        0x00ff_ffff as f32,
        DEFAULTS[13],
        1.0,
    ),
    param(
        NAMES[14],
        PARAM_KIND_COLOR,
        0.0,
        0x00ff_ffff as f32,
        DEFAULTS[14],
        1.0,
    ),
    param(
        NAMES[15],
        PARAM_KIND_COLOR,
        0.0,
        0x00ff_ffff as f32,
        DEFAULTS[15],
        1.0,
    ),
];

struct SyncEffects([EffectDescV2; 1]);
// SAFETY: immutable descriptor data for the lifetime of the library.
unsafe impl Sync for SyncEffects {}
struct SyncPlugin(PluginDescV2);
// SAFETY: immutable descriptor data for the lifetime of the library.
unsafe impl Sync for SyncPlugin {}
static EFFECTS: SyncEffects = SyncEffects([EffectDescV2 {
    name: EFFECT_NAME.as_ptr().cast::<c_char>(),
    param_count: PARAMS.len() as u32,
    params: PARAMS.as_ptr(),
    apply: Some(apply_ascii_wake as ApplyFn),
    flags: EFFECT_FLAG_PREVIEW_COMPOSITE | EFFECT_FLAG_PREVIEW_ONLY | EFFECT_FLAG_TOP_LEVEL_MENU,
}]);
static PLUGIN: SyncPlugin = SyncPlugin(PluginDescV2 {
    abi_version: ABI_VERSION_V2,
    name: PLUGIN_NAME.as_ptr().cast::<c_char>(),
    effect_count: 1,
    effects: EFFECTS.0.as_ptr(),
});

#[unsafe(no_mangle)]
pub extern "C" fn vpaint_plugin_entry() -> *const PluginDescV2 {
    &PLUGIN.0
}

#[derive(Clone)]
struct Cell {
    color: [f32; 3],
    luma: f32,
    alpha: f32,
    label: usize,
    edge: bool,
    glyph: char,
}
#[derive(Clone, Copy)]
struct Settings {
    rows: usize,
    columns: usize,
    style: usize,
    glyph_set: usize,
    random: bool,
    seed: u32,
    contrast: f32,
    hue: f32,
    saturation: f32,
    brightness: f32,
    edge_threshold: usize,
    edge_colors: usize,
    image_tint: bool,
    ink: [u8; 3],
    background: [u8; 3],
    edge_color: [u8; 3],
}
fn finite(value: f32, default: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        default
    }
}
fn color(value: f32, default: f32) -> [u8; 3] {
    let value = finite(value, default, 0.0, 0x00ff_ffff as f32).round() as u32;
    [
        ((value >> 16) & 255) as u8,
        ((value >> 8) & 255) as u8,
        (value & 255) as u8,
    ]
}
impl Settings {
    fn from_slice(input: &[f32]) -> Self {
        let mut v = DEFAULTS;
        for (slot, value) in v.iter_mut().zip(input.iter().copied()) {
            *slot = value;
        }
        Self {
            rows: finite(v[0], 64.0, 8.0, 180.0).round() as usize,
            columns: finite(v[1], 0.0, 0.0, 240.0).round() as usize,
            style: finite(v[2], 2.0, 0.0, 2.0).round() as usize,
            glyph_set: finite(v[3], 0.0, 0.0, 2.0).round() as usize,
            random: v[4].is_finite() && v[4] >= 0.5,
            seed: finite(v[5], 1.0, 0.0, 999.0).round() as u32,
            contrast: finite(v[6], 20.0, -100.0, 100.0),
            hue: finite(v[7], 0.0, -180.0, 180.0),
            saturation: finite(v[8], 20.0, -100.0, 100.0),
            brightness: finite(v[9], 0.0, -100.0, 100.0),
            edge_threshold: finite(v[10], 3.0, 1.0, 12.0).round() as usize,
            edge_colors: finite(v[11], 4.0, 2.0, 8.0).round() as usize,
            image_tint: !v[12].is_finite() || v[12] >= 0.5,
            ink: color(v[13], DEFAULTS[13]),
            background: color(v[14], DEFAULTS[14]),
            edge_color: color(v[15], DEFAULTS[15]),
        }
    }
}

fn hue_channel(p: f32, q: f32, mut t: f32) -> f32 {
    if t < 0.0 {
        t += 1.0;
    }
    if t > 1.0 {
        t -= 1.0;
    }
    if t < 1.0 / 6.0 {
        p + (q - p) * 6.0 * t
    } else if t < 0.5 {
        q
    } else if t < 2.0 / 3.0 {
        p + (q - p) * (2.0 / 3.0 - t) * 6.0
    } else {
        p
    }
}
fn grade(mut c: [f32; 3], settings: &Settings) -> [f32; 3] {
    let factor = 1.0 + settings.contrast / 100.0;
    for channel in &mut c {
        *channel = ((*channel - 0.5) * factor + 0.5 + settings.brightness / 100.0).clamp(0.0, 1.0);
    }
    let hi = c[0].max(c[1]).max(c[2]);
    let lo = c[0].min(c[1]).min(c[2]);
    let light = (hi + lo) / 2.0;
    let span = hi - lo;
    let (mut h, mut s) = if span <= f32::EPSILON {
        (0.0, 0.0)
    } else {
        let s = if light > 0.5 {
            span / (2.0 - hi - lo)
        } else {
            span / (hi + lo)
        };
        let h = if hi == c[0] {
            ((c[1] - c[2]) / span).rem_euclid(6.0)
        } else if hi == c[1] {
            (c[2] - c[0]) / span + 2.0
        } else {
            (c[0] - c[1]) / span + 4.0
        };
        (h / 6.0, s)
    };
    h = (h + settings.hue / 360.0).rem_euclid(1.0);
    s = (s * (1.0 + settings.saturation / 100.0)).clamp(0.0, 1.0);
    if s == 0.0 {
        return [light; 3];
    }
    let q = if light < 0.5 {
        light * (1.0 + s)
    } else {
        light + s - light * s
    };
    let p = 2.0 * light - q;
    [
        hue_channel(p, q, h + 1.0 / 3.0),
        hue_channel(p, q, h),
        hue_channel(p, q, h - 1.0 / 3.0),
    ]
}
fn sample(source: &[u8], width: usize, height: usize, x: f32, y: f32) -> ([f32; 3], f32) {
    let x = x.clamp(0.0, width as f32 - 1.0);
    let y = y.clamp(0.0, height as f32 - 1.0);
    let x0 = x.floor() as usize;
    let y0 = y.floor() as usize;
    let x1 = (x0 + 1).min(width - 1);
    let y1 = (y0 + 1).min(height - 1);
    let tx = x - x0 as f32;
    let ty = y - y0 as f32;
    let at = |x, y| {
        let i = (y * width + x) * 4;
        [source[i], source[i + 1], source[i + 2], source[i + 3]]
    };
    let a = at(x0, y0);
    let b = at(x1, y0);
    let c = at(x0, y1);
    let d = at(x1, y1);
    let mut rgb = [0.0; 3];
    for channel in 0..3 {
        let top = a[channel] as f32 + (b[channel] as f32 - a[channel] as f32) * tx;
        let bottom = c[channel] as f32 + (d[channel] as f32 - c[channel] as f32) * tx;
        rgb[channel] = (top + (bottom - top) * ty) / 255.0;
    }
    let top = a[3] as f32 + (b[3] as f32 - a[3] as f32) * tx;
    let bottom = c[3] as f32 + (d[3] as f32 - c[3] as f32) * tx;
    (rgb, (top + (bottom - top) * ty) / 255.0)
}
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    distance_squared(a, b).sqrt()
}
fn distance_squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}
fn nearest_center(color: [f32; 3], centers: &[[f32; 3]]) -> usize {
    let mut best = 0;
    let mut best_distance = f32::MAX;
    for (index, center) in centers.iter().enumerate() {
        let distance = distance_squared(color, *center);
        if distance < best_distance {
            best_distance = distance;
            best = index;
        }
    }
    best
}
fn quantize(cells: &mut [Cell], count: usize) {
    if cells.is_empty() {
        return;
    }
    let k = count.min(cells.len()).max(1);
    let mut centers = vec![cells[0].color];
    while centers.len() < k {
        let mut best = 0;
        let mut best_distance = -1.0f32;
        for (index, cell) in cells.iter().enumerate() {
            let distance = centers.iter().map(|center| distance_squared(cell.color, *center)).fold(f32::MAX, f32::min);
            if distance > best_distance {
                best_distance = distance;
                best = index;
            }
        }
        centers.push(cells[best].color);
    }
    for _ in 0..4 {
        let mut sums = vec![[0.0; 3]; k];
        let mut counts = vec![0usize; k];
        for cell in cells.iter_mut() {
            cell.label = nearest_center(cell.color, &centers);
            counts[cell.label] += 1;
            for c in 0..3 {
                sums[cell.label][c] += cell.color[c];
            }
        }
        for i in 0..k {
            if counts[i] > 0 {
                for c in 0..3 {
                    centers[i][c] = sums[i][c] / counts[i] as f32;
                }
            }
        }
    }
    for cell in cells {
        cell.label = nearest_center(cell.color, &centers);
        cell.color = centers[cell.label];
        cell.luma = (0.299 * cell.color[0] + 0.587 * cell.color[1] + 0.114 * cell.color[2]) / 255.0;
    }
}
fn hash(x: usize, y: usize, seed: u32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9e3779b1) ^ (y as u32).wrapping_mul(0x85ebca6b) ^ seed;
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb352d);
    h ^= h >> 15;
    h
}
fn shaded_glyph(luma: f32, set: usize, random: bool, x: usize, y: usize, seed: u32) -> char {
    const ASCII: [char; 10] = [' ', '.', ':', '-', '=', '+', '*', '#', '%', '@'];
    const BLOCKS: [char; 5] = [' ', '░', '▒', '▓', '█'];
    const INK: [char; 11] = [' ', '.', ',', ';', 'o', 'x', 'X', 'A', 'M', 'W', '@'];
    let ramp: &[char] = match set {
        1 => &BLOCKS,
        2 => &INK,
        _ => &ASCII,
    };
    let rank = (luma.clamp(0.0, 1.0) * (ramp.len() - 1) as f32).round() as usize;
    if !random || rank == 0 {
        return ramp[rank];
    }
    let low = rank.saturating_sub(2).max(1);
    let high = (rank + 2).min(ramp.len() - 1);
    ramp[low + (hash(x, y, seed) as usize % (high - low + 1))]
}
fn edge_glyph(mask: u8, gx: f32, gy: f32) -> char {
    match mask {
        1 | 2 | 3 => '─',
        4 | 8 | 12 => '│',
        6 => '┌',
        5 => '┐',
        10 => '└',
        9 => '┘',
        7 => '┬',
        11 => '┴',
        14 => '├',
        13 => '┤',
        15 => '┼',
        _ => {
            if gx.abs() > gy.abs() {
                '│'
            } else if gx.signum() == gy.signum() {
                '╲'
            } else {
                '╱'
            }
        }
    }
}

#[derive(Hash, PartialEq, Eq)]
struct GlyphKey {
    ch: char,
    width: u32,
    height: u32,
}
#[derive(Clone)]
struct Bitmap {
    width: usize,
    height: usize,
    coverage: Vec<u8>,
}
struct FontState {
    font: Font,
    cache: HashMap<GlyphKey, Bitmap>,
}
static FONT: OnceLock<Mutex<FontState>> = OnceLock::new();
fn glyph_bitmaps(glyphs: &BTreeSet<char>, width: u32, height: u32) -> HashMap<char, Bitmap> {
    let mut result = HashMap::new();
    if width == 0 || height == 0 {
        return result;
    }
    let state = FONT.get_or_init(|| {
        Mutex::new(FontState {
            font: Font::from_bytes(
                include_bytes!("../assets/DejaVuSansMono-Bold.ttf") as &[u8],
                FontSettings::default(),
            )
            .expect("embedded font"),
            cache: HashMap::new(),
        })
    });
    let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
    if state.cache.len() > 4096 {
        state.cache.clear();
    }
    for &ch in glyphs {
        if ch == ' ' {
            continue;
        }
        let key = GlyphKey { ch, width, height };
        let bitmap = if let Some(bitmap) = state.cache.get(&key) {
            bitmap.clone()
        } else {
            let (metrics, coverage) = state.font.rasterize(ch, height as f32 * 1.15);
            let bitmap = Bitmap { width: metrics.width, height: metrics.height, coverage };
            state.cache.insert(key, bitmap.clone());
            bitmap
        };
        result.insert(ch, bitmap);
    }
    result
}
fn render(source: &[u8], width: usize, height: usize, values: &[f32]) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || source.len() != width.checked_mul(height)?.checked_mul(4)? {
        return None;
    }
    let settings = Settings::from_slice(values);
    let cols = if settings.columns == 0 {
        ((settings.rows as f32 * width as f32 / height as f32).round() as usize).clamp(4, 240)
    } else {
        settings.columns.clamp(4, 240)
    };
    let rows = settings.rows;
    let mut cells = Vec::with_capacity(cols * rows);
    for y in 0..rows {
        for x in 0..cols {
            let mut rgb = [0.0; 3];
            let mut alpha = 0.0;
            for (ox, oy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                let sx = (x as f32 + ox) * width as f32 / cols as f32 - 0.5;
                let sy = (y as f32 + oy) * height as f32 / rows as f32 - 0.5;
                let (c, a) = sample(source, width, height, sx, sy);
                let c = grade(c, &settings);
                for channel in 0..3 {
                    rgb[channel] += c[channel] * 255.0 / 4.0;
                }
                alpha += a / 4.0;
            }
            let luma = (0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2]) / 255.0;
            cells.push(Cell {
                color: rgb,
                luma,
                alpha,
                label: 0,
                edge: false,
                glyph: ' ',
            });
        }
    }
    if settings.style > 0 {
        quantize(&mut cells, settings.edge_colors);
    }
    if settings.style > 0 {
        let original = cells.clone();
        for y in 0..rows {
            for x in 0..cols {
                let i = y * cols + x;
                let here = original[i].color;
                let mut mask = 0u8;
                for (bit, nx, ny) in [
                    (1, x.wrapping_sub(1), y),
                    (2, x + 1, y),
                    (4, x, y.wrapping_sub(1)),
                    (8, x, y + 1),
                ] {
                    if nx >= cols || ny >= rows {
                        continue;
                    }
                    let other = &original[ny * cols + nx];
                    if here != other.color
                        && distance(here, other.color) * 255.0
                            >= (20 + settings.edge_threshold * 8) as f32
                    {
                        mask |= bit;
                    }
                }
                let left = original[y * cols + x.saturating_sub(1)].luma;
                let right = original[y * cols + (x + 1).min(cols - 1)].luma;
                let up = original[y.saturating_sub(1) * cols + x].luma;
                let down = original[(y + 1).min(rows - 1) * cols + x].luma;
                let gx = right - left;
                let gy = down - up;
                if (gx * gx + gy * gy).sqrt() > 0.05 + settings.edge_threshold as f32 * 0.01 {
                    cells[i].edge = true;
                }
                if mask != 0 {
                    cells[i].edge = true;
                }
                if cells[i].edge {
                    cells[i].glyph = edge_glyph(mask, gx, gy);
                }
            }
        }
    }
    let mut glyph_ids = Vec::with_capacity(cells.len());
    let mut unique_glyphs = BTreeSet::new();
    for (index, cell) in cells.iter().enumerate() {
        let x = index % cols;
        let y = index / cols;
        let glyph = if cell.alpha <= 0.0 {
            ' '
        } else if cell.edge {
            cell.glyph
        } else if settings.style == 1 {
            ' '
        } else {
            shaded_glyph(cell.luma, settings.glyph_set, settings.random, x, y, settings.seed)
        };
        glyph_ids.push(glyph);
        unique_glyphs.insert(glyph);
    }
    let bitmaps = glyph_bitmaps(
        &unique_glyphs,
        (width / cols).max(1) as u32,
        (height / rows).max(1) as u32,
    );
    let mut output = vec![0u8; width * height * 4];
    for (src, dst) in source.chunks_exact(4).zip(output.chunks_exact_mut(4)) {
        dst[0] = settings.background[0];
        dst[1] = settings.background[1];
        dst[2] = settings.background[2];
        dst[3] = src[3];
    }
    for y in 0..rows {
        for x in 0..cols {
            let cell = &cells[y * cols + x];
            if cell.alpha <= 0.0 {
                continue;
            }
            let glyph = glyph_ids[y * cols + x];
            let Some(bitmap) = bitmaps.get(&glyph) else {
                continue;
            };
            let cell_x = x * width / cols;
            let cell_y = y * height / rows;
            let cell_w = (x + 1) * width / cols - cell_x;
            let cell_h = (y + 1) * height / rows - cell_y;
            if bitmap.width == 0 || bitmap.height == 0 {
                continue;
            }
            let start_x = cell_x + cell_w.saturating_sub(bitmap.width) / 2;
            let start_y = cell_y + cell_h.saturating_sub(bitmap.height) / 2;
            let rgb = if cell.edge {
                settings.edge_color
            } else if settings.image_tint {
                [
                    cell.color[0].round().clamp(0.0, 255.0) as u8,
                    cell.color[1].round().clamp(0.0, 255.0) as u8,
                    cell.color[2].round().clamp(0.0, 255.0) as u8,
                ]
            } else {
                settings.ink
            };
            for by in 0..bitmap.height {
                for bx in 0..bitmap.width {
                    let dx = start_x + bx;
                    let dy = start_y + by;
                    if dx >= cell_x + cell_w || dy >= cell_y + cell_h || dx >= width || dy >= height
                    {
                        continue;
                    }
                    let coverage = bitmap.coverage[by * bitmap.width + bx] as f32 / 255.0;
                    if coverage <= 0.0 {
                        continue;
                    }
                    let dst = &mut output[(dy * width + dx) * 4..][..4];
                    for c in 0..3 {
                        dst[c] = (dst[c] as f32 + (rgb[c] as f32 - dst[c] as f32) * coverage)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
    }
    Some(output)
}

unsafe extern "C" fn apply_ascii_wake(
    input: *const u8,
    width: u32,
    height: u32,
    params: *const f32,
    param_count: u32,
    output: *mut u8,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if input.is_null()
            || output.is_null()
            || width == 0
            || height == 0
            || param_count > PARAMS.len() as u32
            || (param_count > 0 && params.is_null())
        {
            return APPLY_INVALID;
        }
        let Some(len) = (width as usize)
            .checked_mul(height as usize)
            .and_then(|p| p.checked_mul(4))
        else {
            return APPLY_INVALID;
        };
        let values = if param_count == 0 {
            &DEFAULTS[..]
        } else {
            unsafe { slice::from_raw_parts(params, param_count as usize) }
        };
        let rendered = {
            let source = unsafe { slice::from_raw_parts(input, len) };
            render(source, width as usize, height as usize, values)
        };
        let Some(rendered) = rendered else {
            return APPLY_INVALID;
        };
        let target = unsafe { slice::from_raw_parts_mut(output, len) };
        target.copy_from_slice(&rendered);
        APPLY_OK
    }))
    .unwrap_or(APPLY_INTERNAL)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn descriptor_typed_flags_and_choices() {
        let desc = unsafe { &*vpaint_plugin_entry() };
        let effect = unsafe { &*desc.effects };
        assert_eq!(desc.abi_version, ABI_VERSION_V2);
        assert_eq!(effect.param_count, 16);
        assert_eq!(
            effect.flags & EFFECT_FLAG_TOP_LEVEL_MENU,
            EFFECT_FLAG_TOP_LEVEL_MENU
        );
        let params = unsafe { slice::from_raw_parts(effect.params, 16) };
        assert_eq!(params[2].kind, PARAM_KIND_CHOICE);
        assert_eq!(params[4].kind, PARAM_KIND_BOOL);
        assert_eq!(params[13].kind, PARAM_KIND_COLOR);
    }
    #[test]
    fn odd_tiny_transparent_and_deterministic() {
        for (w, h) in [(1, 1), (7, 5), (16, 9)] {
            let mut input = vec![0u8; w * h * 4];
            for (i, p) in input.chunks_exact_mut(4).enumerate() {
                p.copy_from_slice(&[
                    (i * 37) as u8,
                    (i * 61) as u8,
                    (i * 97) as u8,
                    (i * 19) as u8,
                ]);
            }
            let a = render(&input, w, h, &DEFAULTS).unwrap();
            let b = render(&input, w, h, &DEFAULTS).unwrap();
            assert_eq!(a, b);
            assert_eq!(a.len(), input.len());
            for (src, dst) in input.chunks_exact(4).zip(a.chunks_exact(4)) {
                assert_eq!(src[3], dst[3]);
            }
        }
    }
    #[test]
    fn settings_change_output_and_styles_work() {
        let mut input = vec![0u8; 32 * 16 * 4];
        for (i, p) in input.chunks_exact_mut(4).enumerate() {
            p.copy_from_slice(&[(i * 13) as u8, (i * 31) as u8, (i * 47) as u8, 255]);
        }
        let base = render(&input, 32, 16, &DEFAULTS).unwrap();
        for style in 0..3 {
            let mut p = DEFAULTS;
            p[2] = style as f32;
            p[4] = 1.0;
            let out = render(&input, 32, 16, &p).unwrap();
            assert_eq!(out.len(), base.len());
        }
        let mut p = DEFAULTS;
        p[0] = 16.0;
        p[8] = 100.0;
        assert_ne!(render(&input, 32, 16, &p).unwrap(), base);
    }
    #[test]
    fn preview_performance_evidence() {
        for (width, height) in [(512, 512), (1280, 800)] {
            let mut input = vec![0u8; width * height * 4];
            for (i, p) in input.chunks_exact_mut(4).enumerate() {
                p.copy_from_slice(&[(i * 13) as u8, (i * 31) as u8, (i * 47) as u8, 255]);
            }
            let start = std::time::Instant::now();
            std::hint::black_box(render(&input, width, height, &DEFAULTS).unwrap());
            let first = start.elapsed();
            let start = std::time::Instant::now();
            std::hint::black_box(render(&input, width, height, &DEFAULTS).unwrap());
            let cached = start.elapsed();
            eprintln!("ASCII Wake {width}x{height}: first={first:?} cached={cached:?}");
        }
    }
}
