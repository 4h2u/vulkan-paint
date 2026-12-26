//! Static ASCII Wake wallpaper preview as a native ABI v2 plugin.
//!
//! The renderer is a self-contained Rust port of the still-image core: image
//! grading, cell colours, palette/edge analysis, shaded and box-drawing glyphs,
//! deterministic random glyph selection and cached font rasterization. It has
//! no Qt, KWin, Python, pointer, audio or video runtime dependency.

#![deny(unsafe_op_in_unsafe_fn)]
mod exact;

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
    b"Background\0",
    b"Edge Color\0",
    b"Tint Hue (-1 = off)\0",
];
const STYLE_CHOICES: [&[u8]; 3] = [b"Shaded\0", b"Edges\0", b"Shaded + Edges\0"];
const GLYPH_CHOICES: [&[u8]; 5] = [
    b"ASCII Ramp\0",
    b"Kanji\0",
    b"Katakana\0",
    b"Hiragana\0",
    b"Blocks\0",
];
const DEFAULTS: [f32; 16] = [
    93.0,
    0.0,
    2.0,
    1.0,
    1.0,
    1.0,
    0.0,
    0.0,
    0.0,
    0.0,
    3.0,
    8.0,
    1.0,
    0x000000 as f32,
    0x82d8c2 as f32,
    172.0,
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
            GLYPH_CHOICES[3].as_ptr().cast(),
            GLYPH_CHOICES[4].as_ptr().cast(),
        ]
        .as_ptr(),
        5,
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
    param(NAMES[15], PARAM_KIND_FLOAT, -1.0, 359.0, DEFAULTS[15], 1.0),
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
    level: usize,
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
    background: [u8; 3],
    edge_color: [u8; 3],
    tint_hue: f32,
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
            rows: finite(v[0], 93.0, 8.0, 180.0).round() as usize,
            columns: finite(v[1], 0.0, 0.0, 240.0).round() as usize,
            style: finite(v[2], 2.0, 0.0, 2.0).round() as usize,
            glyph_set: finite(v[3], 1.0, 0.0, 4.0).round() as usize,
            random: !v[4].is_finite() || v[4] >= 0.5,
            seed: finite(v[5], 1.0, 0.0, 999.0).round() as u32,
            contrast: finite(v[6], 0.0, -100.0, 100.0),
            hue: finite(v[7], 0.0, -180.0, 180.0),
            saturation: finite(v[8], 0.0, -100.0, 100.0),
            brightness: finite(v[9], 0.0, -100.0, 100.0),
            edge_threshold: finite(v[10], 3.0, 1.0, 12.0).round() as usize,
            edge_colors: finite(v[11], 8.0, 2.0, 8.0).round() as usize,
            image_tint: !v[12].is_finite() || v[12] >= 0.5,
            background: color(v[13], DEFAULTS[13]),
            edge_color: color(v[14], DEFAULTS[14]),
            tint_hue: finite(v[15], 172.0, -1.0, 359.0),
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
fn snap_channel(value: f32) -> f32 {
    let mut x = (value / 255.0).clamp(0.0, 1.0);
    x = (x - 0.5) * 1.25 + 0.5;
    if x >= 0.9 {
        let u = (x.min(1.0) - 0.9) / 0.1;
        x = 0.9 + u.powf(0.55) * 0.1;
    } else if x <= 0.12 {
        let u = x.max(0.0) / 0.12;
        x = u.powf(1.4) * 0.12;
    }
    (x * 255.0).clamp(0.0, 255.0)
}
fn ink_and_fill(rgb: [f32; 3]) -> [f32; 3] {
    let mut out = rgb.map(snap_channel);
    let luma = 0.299 * out[0] + 0.587 * out[1] + 0.114 * out[2];
    if luma < 210.0 {
        for channel in &mut out {
            *channel = luma + (*channel - luma) * 1.65;
        }
    }
    let peak = out[0].max(out[1]).max(out[2]).max(1.0);
    if peak > 255.0 && luma < 210.0 {
        for channel in &mut out {
            *channel *= 255.0 / peak;
        }
    }
    out.map(|channel| channel.round().clamp(0.0, 255.0))
}
#[allow(dead_code)]
fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    distance_squared(a, b).sqrt()
}
#[allow(dead_code)]
fn distance_squared(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}
#[allow(dead_code)]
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
#[allow(dead_code)]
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
            let distance = centers
                .iter()
                .map(|center| distance_squared(cell.color, *center))
                .fold(f32::MAX, f32::min);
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
const ASCII_RAMP: [char; 10] = [' ', '.', ':', '-', '=', '+', '*', '#', '%', '@'];
const KANJI_RAMP: [char; 10] = [' ', '一', '二', '三', '口', '日', '林', '田', '森', '龍'];
const KATAKANA_RAMP: [char; 10] = [' ', '・', 'ー', 'イ', 'ナ', 'メ', 'サ', 'カ', 'タ', 'モ'];
const HIRAGANA_RAMP: [char; 10] = [' ', '・', 'ー', 'り', 'さ', 'た', 'か', 'な', 'ま', 'あ'];
const BLOCK_RAMP: [char; 10] = [' ', '.', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
fn ramp(set: usize) -> &'static [char; 10] {
    match set {
        1 => &KANJI_RAMP,
        2 => &KATAKANA_RAMP,
        3 => &HIRAGANA_RAMP,
        4 => &BLOCK_RAMP,
        _ => &ASCII_RAMP,
    }
}
fn pool_source(set: usize) -> Vec<char> {
    const KANJI: &str = " 一二三四五六七八九十百千万上下左右中大小日月火水木金土山川田森林石空海花草雨雪風天星雲電気車駅学先生本語国人心手足目耳口体力男女父母子供友達読書食飲歩走開閉龍";
    const KATAKANA: &str = " ・ーァアィイゥウェエォオカガキギクグケゲコゴサザシジスズセゼソゾタダチヂッツヅテデトドナニヌネノハバパヒビピフブプヘベペホボポマミムメモャヤュユョヨラリルレロヮワヰヱヲン";
    const HIRAGANA: &str = " ・ーぁあぃいぅうぇえぉおかがきぎくぐけげこごさざしじすずせぜそぞただちぢっつづてでとどなにぬねのはばぱひびぴふぶぷへべぺほぼぽまみむめもゃやゅゆょよらりるれろゎわゐゑをん";
    match set {
        0 => (32u8..127).map(char::from).collect(),
        1 => KANJI.chars().collect(),
        2 => KATAKANA.chars().collect(),
        3 => HIRAGANA.chars().collect(),
        _ => {
            let mut out: Vec<char> = (0x2580..0x25a0).filter_map(char::from_u32).collect();
            out.extend("■□▢▣▤▥▦▧▨▩▪▫▬▭▮▯▰▱◆◇○●◐◑◒◓◔◕".chars());
            out
        }
    }
}
fn ramp_glyph(
    level: usize,
    set: usize,
    pool: Option<&[char]>,
    x: usize,
    y: usize,
    seed: u32,
) -> char {
    let level = level.min(9);
    let Some(pool) = pool else {
        return ramp(set)[level];
    };
    let start = level * pool.len() / 10;
    let end = ((level + 1) * pool.len() / 10)
        .max(start + 1)
        .min(pool.len());
    pool[start + hash(x, y, seed) as usize % (end - start)]
}
#[allow(dead_code)]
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
    font: u8,
}
#[derive(Clone)]
struct Bitmap {
    width: usize,
    height: usize,
    coverage: Vec<u8>,
}
struct FontState {
    font: Font,
    cjk: Font,
    cache: HashMap<GlyphKey, Bitmap>,
    random_pools: [Option<Vec<char>>; 5],
}
static FONT: OnceLock<Mutex<FontState>> = OnceLock::new();
fn font_state() -> &'static Mutex<FontState> {
    FONT.get_or_init(|| {
        Mutex::new(FontState {
            font: Font::from_bytes(
                include_bytes!("../assets/DejaVuSansMono-Bold.ttf") as &[u8],
                FontSettings::default(),
            )
            .expect("embedded font"),
            cjk: Font::from_bytes(
                include_bytes!("../assets/ZenKakuGothicNew-Regular.ttf") as &[u8],
                FontSettings::default(),
            )
            .expect("embedded CJK font"),
            cache: HashMap::new(),
            random_pools: std::array::from_fn(|_| None),
        })
    })
}
fn random_pool(set: usize) -> Vec<char> {
    let mut state = font_state().lock().unwrap_or_else(|p| p.into_inner());
    if let Some(pool) = &state.random_pools[set] {
        return pool.clone();
    }
    let scale = match set {
        1..=3 => 0.9,
        4 => 0.8,
        _ => 1.2,
    };
    let mut measured: Vec<(char, f32)> = pool_source(set)
        .into_iter()
        .map(|ch| {
            let (_metrics, coverage) = if (1..=3).contains(&set) {
                state.cjk.rasterize(ch, 64.0 * scale)
            } else {
                state.font.rasterize(ch, 64.0 * scale)
            };
            let ink = coverage.iter().map(|value| *value as u64).sum::<u64>() as f32
                / (255.0 * 64.0 * 64.0);
            (ch, ink)
        })
        .collect();
    measured.sort_by(|a, b| a.1.total_cmp(&b.1).then((a.0 as u32).cmp(&(b.0 as u32))));
    let pool: Vec<char> = measured.into_iter().map(|entry| entry.0).collect();
    state.random_pools[set] = Some(pool.clone());
    pool
}
fn glyph_bitmaps(
    glyphs: &BTreeSet<char>,
    width: u32,
    height: u32,
    set: usize,
    random: bool,
) -> HashMap<char, Bitmap> {
    let mut result = HashMap::new();
    if width == 0 || height == 0 {
        return result;
    }
    let state = font_state();
    let mut state = state.lock().unwrap_or_else(|p| p.into_inner());
    if state.cache.len() > 4096 {
        state.cache.clear();
    }
    for &ch in glyphs {
        if ch == ' ' {
            continue;
        }
        let edge = "─│┌┐└┘├┤┬┴┼╱╲╳".contains(ch);
        let font_kind = if (1..=3).contains(&set) && !edge {
            1
        } else {
            0
        };
        let key = GlyphKey {
            ch,
            width,
            height,
            font: font_kind,
        };
        let bitmap = if let Some(bitmap) = state.cache.get(&key) {
            bitmap.clone()
        } else {
            let mut scale = match set {
                1..=3 => 0.9,
                4 => 0.8,
                _ => 1.2,
            };
            if random {
                scale *= 0.85;
            }
            let (metrics, coverage) = if font_kind == 1 {
                state.cjk.rasterize(ch, height as f32 * scale)
            } else {
                state.font.rasterize(ch, height as f32 * scale)
            };
            let bitmap = Bitmap {
                width: metrics.width,
                height: metrics.height,
                coverage,
            };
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
    let tint_active = settings.image_tint && settings.tint_hue >= 0.0;
    // Image Tint has a strong 73% neon overlay. When it is active, apply the
    // user's Hue to the final tinted image instead of grading the source before
    // the tint (where the overlay would hide almost all of the hue change).
    // Contrast/saturation/brightness still grade the source for conversion.
    let mut source_grading = settings;
    if tint_active {
        source_grading.hue = 0.0;
        source_grading.saturation = 0.0;
    }
    let graded = if source_grading.contrast != 0.0
        || source_grading.hue != 0.0
        || source_grading.saturation != 0.0
        || source_grading.brightness != 0.0
    {
        let mut bytes = source.to_vec();
        for pixel in bytes.chunks_exact_mut(4) {
            let rgb = grade(
                [
                    pixel[0] as f32 / 255.0,
                    pixel[1] as f32 / 255.0,
                    pixel[2] as f32 / 255.0,
                ],
                &source_grading,
            );
            for c in 0..3 {
                pixel[c] = (rgb[c].clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        Some(bytes)
    } else {
        None
    };
    let converted = graded.as_deref().unwrap_or(source);
    let cols = if settings.columns == 0 {
        ((settings.rows as f32 * width as f32 / height as f32).round() as usize).clamp(4, 240)
    } else {
        settings.columns.clamp(4, 240)
    };
    let rows = settings.rows;
    let analysis = (settings.style > 0).then(|| {
        exact::analyze(
            converted,
            width,
            height,
            cols,
            rows,
            settings.edge_threshold,
            settings.edge_colors,
        )
    });
    let cell_rgb = analysis
        .as_ref()
        .map(|analysis| analysis.cell_rgb.clone())
        .unwrap_or_else(|| exact::resize(converted, width, height, cols, rows));
    let mut cells = Vec::with_capacity(cols * rows);
    for index in 0..cols * rows {
        let x = index % cols;
        let y = index / cols;
        let raw = cell_rgb[index].map(|v| v as f32);
        let (_c, alpha) = sample(
            source,
            width,
            height,
            (x as f32 + 0.5) * width as f32 / cols as f32 - 0.5,
            (y as f32 + 0.5) * height as f32 / rows as f32 - 0.5,
        );
        let luma = (0.299 * raw[0] + 0.587 * raw[1] + 0.114 * raw[2]) / 255.0;
        let (edge, glyph) = if let Some(analysis) = &analysis {
            let id = analysis.ids[index] as usize;
            (
                id > 0,
                if id > 0 {
                    analysis.glyph_chars[id]
                } else {
                    ' '
                },
            )
        } else {
            (false, ' ')
        };
        let color = ink_and_fill(raw);
        cells.push(Cell {
            color,
            luma,
            alpha,
            label: 0,
            edge,
            glyph,
            level: 0,
        });
    }
    let mut order: Vec<usize> = (0..cells.len()).collect();
    order.sort_by(|a, b| cells[*a].luma.total_cmp(&cells[*b].luma));
    let last = cells.len().saturating_sub(1).max(1) as f32;
    for (rank, index) in order.iter().enumerate() {
        cells[*index].level = (rank as f32 / last * 9.0).round() as usize;
    }
    if cells.len() > 8 {
        let cutoff = cells[order[(cells.len() as f32 * 0.88) as usize]]
            .luma
            .max(175.0 / 255.0);
        for cell in &mut cells {
            if cell.luma >= cutoff {
                cell.color = [255.0; 3];
            }
        }
    }
    let mut glyph_ids = Vec::with_capacity(cells.len());
    let mut unique_glyphs = BTreeSet::new();
    let pool = if settings.random {
        Some(random_pool(settings.glyph_set))
    } else {
        None
    };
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
            ramp_glyph(
                cell.level,
                settings.glyph_set,
                pool.as_deref(),
                x,
                y,
                settings.seed,
            )
        };
        glyph_ids.push(glyph);
        unique_glyphs.insert(glyph);
    }
    let bitmaps = glyph_bitmaps(
        &unique_glyphs,
        (width / cols).max(1) as u32,
        (height / rows).max(1) as u32,
        settings.glyph_set,
        settings.random,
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
            // Image Tint is the optional neon-hue overlay, not a switch for
            // using image colours. Without it the glyphs keep the cell colour
            // from the source image (the real ASCII Wake behavior).
            let rgb = if cell.edge {
                settings.edge_color
            } else {
                [
                    cell.color[0].round().clamp(0.0, 255.0) as u8,
                    cell.color[1].round().clamp(0.0, 255.0) as u8,
                    cell.color[2].round().clamp(0.0, 255.0) as u8,
                ]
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
    if settings.image_tint && settings.tint_hue >= 0.0 {
        let h = settings.tint_hue.rem_euclid(360.0) / 60.0;
        let hue = |offset: f32| ((h + offset).rem_euclid(6.0) - 3.0).abs() - 1.0;
        let neon = [
            hue(0.0).clamp(0.0, 1.0),
            hue(4.0).clamp(0.0, 1.0),
            hue(2.0).clamp(0.0, 1.0),
        ];
        for pixel in output.chunks_exact_mut(4) {
            let luma =
                (0.299 * pixel[0] as f32 + 0.587 * pixel[1] as f32 + 0.114 * pixel[2] as f32)
                    / 255.0;
            if luma <= 0.004 {
                continue;
            }
            for c in 0..3 {
                let base = pixel[c] as f32 / 255.0;
                let target = neon[c] * (0.55 + 0.45 * luma);
                pixel[c] = ((base + (target - base) * 0.73).clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
    }
    if tint_active && settings.hue != 0.0 {
        let mut post = settings;
        post.contrast = 0.0;
        post.brightness = 0.0;
        for pixel in output.chunks_exact_mut(4) {
            let rgb = grade(
                [
                    pixel[0] as f32 / 255.0,
                    pixel[1] as f32 / 255.0,
                    pixel[2] as f32 / 255.0,
                ],
                &post,
            );
            for c in 0..3 {
                pixel[c] = (rgb[c].clamp(0.0, 1.0) * 255.0).round() as u8;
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
        assert_eq!(params[0].default_value, 93.0);
        assert_eq!(params[3].default_value, 1.0);
        assert_eq!(params[4].default_value, 1.0);
        assert_eq!(params[15].default_value, 172.0);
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
    fn real_kanji_pool_bands_and_cyan_ink_are_active() {
        let pool = random_pool(1);
        assert!(pool.len() > 50);
        assert!(pool.contains(&'一') && pool.contains(&'龍'));
        assert_eq!(ramp(1)[9], '龍');
        let first = ramp_glyph(7, 1, Some(&pool), 3, 4, 1);
        assert_eq!(first, ramp_glyph(7, 1, Some(&pool), 3, 4, 1));
        let start = 7 * pool.len() / 10;
        let end = (8 * pool.len() / 10).max(start + 1);
        assert!(pool[start..end].contains(&first));

        let mut input = vec![0u8; 512 * 512 * 4];
        for pixel in input.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[180, 120, 80, 255]);
        }
        let output = render(&input, 512, 512, &DEFAULTS).unwrap();
        assert_eq!(Settings::from_slice(&DEFAULTS).background, [0; 3]);
        assert!(
            output
                .chunks_exact(4)
                .any(|p| p[0] == 0 && p[1] == 0 && p[2] == 0)
        );
        assert!(
            output
                .chunks_exact(4)
                .any(|p| p[2] > p[0] + 20 && p[1] > p[0] + 20)
        );
    }
    #[test]
    fn hue_and_saturation_change_source_colors() {
        let mut input = vec![0u8; 64 * 32 * 4];
        for (i, pixel) in input.chunks_exact_mut(4).enumerate() {
            let x = i % 64;
            let color = if x < 32 {
                [160u8, 40, 40, 255]
            } else {
                [40, 160, 40, 255]
            };
            pixel.copy_from_slice(&color);
        }
        let mut base = DEFAULTS;
        base[12] = 0.0; // Image Tint off: regular hue grading must be visible
        base[2] = 0.0; // Shaded
        base[4] = 0.0; // no random pool
        let plain = render(&input, 64, 32, &base).unwrap();
        let mut rotated = base;
        rotated[7] = 120.0;
        let rotated_out = render(&input, 64, 32, &rotated).unwrap();
        assert_ne!(rotated_out, plain, "Hue must visibly change the preview");
        let mut saturated = base;
        saturated[8] = 100.0;
        assert_ne!(
            render(&input, 64, 32, &saturated).unwrap(),
            plain,
            "Saturation must visibly change the preview"
        );
    }

    #[test]
    fn image_tint_off_keeps_source_colors() {
        let mut input = vec![0u8; 64 * 32 * 4];
        for (i, pixel) in input.chunks_exact_mut(4).enumerate() {
            let x = i % 64;
            let color = if x < 32 {
                [160u8, 40, 40, 255]
            } else {
                [40, 40, 160, 255]
            };
            pixel.copy_from_slice(&color);
        }
        let mut without_tint = DEFAULTS;
        without_tint[12] = 0.0; // Image Tint off
        without_tint[2] = 0.0; // Shaded
        without_tint[4] = 0.0; // no random pool
        let output = render(&input, 64, 32, &without_tint).unwrap();
        let has_red = output
            .chunks_exact(4)
            .any(|pixel| pixel[0] > pixel[1] + 20 && pixel[0] > pixel[2] + 20);
        let has_blue = output
            .chunks_exact(4)
            .any(|pixel| pixel[2] > pixel[0] + 20 && pixel[2] > pixel[1] + 20);
        assert!(
            has_red && has_blue,
            "Image Tint off must keep source colors"
        );
        let tinted = render(&input, 64, 32, &DEFAULTS).unwrap();
        assert_ne!(output, tinted, "Image Tint must change the tinted output");
    }

    #[test]
    fn hue_is_visible_with_default_image_tint() {
        let mut input = vec![0u8; 96 * 48 * 4];
        for (i, pixel) in input.chunks_exact_mut(4).enumerate() {
            let x = i % 96;
            let color = if x < 48 {
                [160u8, 40, 40, 255]
            } else {
                [40, 160, 40, 255]
            };
            pixel.copy_from_slice(&color);
        }
        let plain = render(&input, 96, 48, &DEFAULTS).unwrap();
        let mut rotated = DEFAULTS;
        rotated[7] = 120.0;
        let rotated_out = render(&input, 96, 48, &rotated).unwrap();
        let changed = plain
            .chunks_exact(4)
            .zip(rotated_out.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        let total = plain.len() / 4;
        let mean_delta = plain
            .chunks_exact(4)
            .zip(rotated_out.chunks_exact(4))
            .map(|(a, b)| {
                (0..3)
                    .map(|c| (i32::from(a[c]) - i32::from(b[c])).unsigned_abs())
                    .sum::<u32>()
            })
            .sum::<u32>() as f64
            / (total as f64 * 3.0);
        eprintln!(
            "hue with default tint changed {changed}/{total} pixels; mean channel delta {mean_delta:.2}"
        );
        assert!(
            changed > total / 20,
            "Hue should visibly affect tinted output"
        );
        assert!(
            mean_delta > 20.0,
            "Hue should be clearly visible through the tint"
        );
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
