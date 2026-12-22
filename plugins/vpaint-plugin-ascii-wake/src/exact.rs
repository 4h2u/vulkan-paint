//! Structural Rust port of glyph_edges.py's static Style 1/2 analysis.

use fontdue::{Font, FontSettings};
use std::sync::{Arc, Mutex, OnceLock};

pub(crate) const CELL: usize = 16;
const GLYPHS: &[char] = &[
    ' ', '─', '│', '┌', '┐', '└', '┘', '├', '┤', '┬', '┴', '┼', '━', '┃', '┏', '┓', '┗', '┛', '┣',
    '┫', '┳', '┻', '╋', '╱', '╲', '╳', '╴', '╵', '╶', '╷', '╸', '╹', '╺', '╻',
];

#[derive(Debug)]
pub(crate) struct Analysis {
    pub(crate) cell_rgb: Vec<[u8; 3]>,
    pub(crate) ids: Vec<u8>,
    pub(crate) glyph_chars: Vec<char>,
}
struct Cached {
    key: u64,
    value: Arc<Analysis>,
}
static ANALYSIS_CACHE: OnceLock<Mutex<Option<Cached>>> = OnceLock::new();

fn sinc(x: f32) -> f32 {
    if x == 0.0 {
        1.0
    } else {
        let x = x * std::f32::consts::PI;
        x.sin() / x
    }
}
fn lanczos(x: f32) -> f32 {
    if x.abs() >= 3.0 {
        0.0
    } else {
        sinc(x) * sinc(x / 3.0)
    }
}
fn weights(src: usize, dst: usize) -> Vec<Vec<(usize, f32)>> {
    let ratio = src as f32 / dst as f32;
    let scale = ratio.max(1.0);
    let support = 3.0 * scale;
    (0..dst)
        .map(|i| {
            let center = (i as f32 + 0.5) * ratio;
            let left = (center - support).ceil() as isize;
            let right = (center + support).floor() as isize;
            let mut out = Vec::new();
            let mut sum = 0.0;
            for j in left..=right {
                if j < 0 || j >= src as isize {
                    continue;
                }
                let weight = lanczos(((j as f32 + 0.5) - center) / scale);
                out.push((j as usize, weight));
                sum += weight;
            }
            if sum != 0.0 {
                for entry in &mut out {
                    entry.1 /= sum;
                }
            }
            out
        })
        .collect()
}
pub(crate) fn resize(
    source: &[u8],
    width: usize,
    height: usize,
    new_width: usize,
    new_height: usize,
) -> Vec<[u8; 3]> {
    let wx = weights(width, new_width);
    let wy = weights(height, new_height);
    let mut horizontal = vec![[0.0f32; 3]; new_width * height];
    for y in 0..height {
        for x in 0..new_width {
            for (sx, weight) in &wx[x] {
                let i = (y * width + *sx) * 4;
                for c in 0..3 {
                    horizontal[y * new_width + x][c] += source[i + c] as f32 * weight;
                }
            }
        }
    }
    let mut out = vec![[0u8; 3]; new_width * new_height];
    for y in 0..new_height {
        for x in 0..new_width {
            let mut rgb = [0.0; 3];
            for (sy, weight) in &wy[y] {
                for c in 0..3 {
                    rgb[c] += horizontal[*sy * new_width + x][c] * weight;
                }
            }
            out[y * new_width + x] = rgb.map(|v| v.round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}
fn resize_box(
    source: &[u8],
    width: usize,
    height: usize,
    new_width: usize,
    new_height: usize,
) -> Vec<[u8; 3]> {
    let mut out = vec![[0u8; 3]; new_width * new_height];
    for y in 0..new_height {
        let y0 = y * height / new_height;
        let y1 = ((y + 1) * height / new_height).max(y0 + 1).min(height);
        for x in 0..new_width {
            let x0 = x * width / new_width;
            let x1 = ((x + 1) * width / new_width).max(x0 + 1).min(width);
            let mut sum = [0u32; 3];
            let mut n = 0;
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = (sy * width + sx) * 4;
                    for c in 0..3 {
                        sum[c] += source[i + c] as u32;
                    }
                    n += 1;
                }
            }
            out[y * new_width + x] = sum.map(|v| (v / n) as u8);
        }
    }
    out
}
fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)
}
fn nearest(color: [f32; 3], centers: &[[f32; 3]]) -> usize {
    let mut best = 0;
    let mut d = f32::MAX;
    for (i, c) in centers.iter().enumerate() {
        let n = dist2(color, *c);
        if n < d {
            d = n;
            best = i;
        }
    }
    best
}
fn quantize(rgb: &[[u8; 3]], k: usize) -> (Vec<u8>, Vec<[u8; 3]>) {
    let mut present = [false; 64];
    for p in rgb {
        let q = p.map(|v| (v / 64).min(3));
        present[(q[0] * 16 + q[1] * 4 + q[2]) as usize] = true;
    }
    let mut bins = Vec::new();
    for (i, on) in present.iter().enumerate() {
        if *on {
            let r = i / 16;
            let g = (i / 4) % 4;
            let b = i % 4;
            bins.push([
                r as f32 * 64.0 + 32.0,
                g as f32 * 64.0 + 32.0,
                b as f32 * 64.0 + 32.0,
            ]);
        }
    }
    if bins.is_empty() {
        return (vec![0; rgb.len()], vec![[0; 3]; k]);
    }
    let power = |c: [f32; 3]| c[0] * c[0] + c[1] * c[1] + c[2] * c[2];
    let mut dark = 0;
    let mut light = 0;
    for i in 1..bins.len() {
        if power(bins[i]) < power(bins[dark]) {
            dark = i;
        }
        if power(bins[i]) > power(bins[light]) {
            light = i;
        }
    }
    let mut chosen = vec![dark, light];
    while chosen.len() < k.min(bins.len()) {
        let mut best = 0;
        let mut best_d = -1.0;
        for i in 0..bins.len() {
            if chosen.contains(&i) {
                continue;
            }
            let d = chosen
                .iter()
                .map(|c| dist2(bins[i], bins[*c]))
                .fold(f32::MAX, f32::min);
            if d > best_d {
                best_d = d;
                best = i;
            }
        }
        if best_d <= 0.0 {
            break;
        }
        chosen.push(best);
    }
    let mut centers: Vec<[f32; 3]> = chosen.iter().map(|i| bins[*i]).collect();
    while centers.len() < k {
        centers.push(*centers.last().unwrap());
    }
    let step = (rgb.len() / 80000).max(1);
    let sample: Vec<[f32; 3]> = rgb
        .iter()
        .step_by(step)
        .map(|p| p.map(|v| v as f32))
        .collect();
    for _ in 0..8 {
        let mut sums = vec![[0.0; 3]; k];
        let mut counts = vec![0usize; k];
        for p in &sample {
            let label = nearest(*p, &centers);
            counts[label] += 1;
            for c in 0..3 {
                sums[label][c] += p[c];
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
    let raw: Vec<usize> = rgb
        .iter()
        .map(|p| nearest(p.map(|v| v as f32), &centers))
        .collect();
    let mut counts = vec![0usize; k];
    for l in &raw {
        counts[*l] += 1;
    }
    let mut order: Vec<usize> = (0..k).collect();
    order.sort_by(|a, b| counts[*b].cmp(&counts[*a]).then(a.cmp(b)));
    let mut remap = vec![0u8; k];
    for (i, o) in order.iter().enumerate() {
        remap[*o] = i as u8;
    }
    let labels = raw.into_iter().map(|l| remap[l]).collect();
    let palette = order
        .into_iter()
        .map(|i| centers[i].map(|v| v.clamp(0.0, 255.0) as u8))
        .collect();
    (labels, palette)
}
fn same_count(labels: &[u8], w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0; w * h];
    for y in 0..h {
        for x in 0..w {
            let c = labels[y * w + x];
            let mut n = 0;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if (dx == 0 && dy == 0) || x as isize + dx < 0 || y as isize + dy < 0 {
                        continue;
                    }
                    let nx = (x as isize + dx) as usize;
                    let ny = (y as isize + dy) as usize;
                    if nx < w && ny < h && labels[ny * w + nx] == c {
                        n += 1;
                    }
                }
            }
            out[y * w + x] = n;
        }
    }
    out
}
fn line_pixels(labels: &[u8], w: usize, h: usize) -> Vec<bool> {
    let same = same_count(labels, w, h);
    let mut out = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let mut keep = same[i] >= 2;
            if same[i] == 1 {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if (dx == 0 && dy == 0) || x as isize + dx < 0 || y as isize + dy < 0 {
                            continue;
                        }
                        let nx = (x as isize + dx) as usize;
                        let ny = (y as isize + dy) as usize;
                        if nx < w
                            && ny < h
                            && labels[ny * w + nx] == labels[i]
                            && same[ny * w + nx] >= 2
                        {
                            keep = true;
                        }
                    }
                }
            }
            out[i] = keep;
        }
    }
    out
}
fn fill_neighbors(labels: &[u8], kill: &[bool], w: usize, h: usize) -> Vec<u8> {
    let mut out = labels.to_vec();
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !kill[i] {
                continue;
            }
            let mut best = 0;
            let mut mode = labels[i];
            for lab in 0..8u8 {
                let mut count = 0;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if (dx == 0 && dy == 0) || x as isize + dx < 0 || y as isize + dy < 0 {
                            continue;
                        }
                        let nx = (x as isize + dx) as usize;
                        let ny = (y as isize + dy) as usize;
                        if nx < w && ny < h && labels[ny * w + nx] == lab {
                            count += 1;
                        }
                    }
                }
                if count > best {
                    best = count;
                    mode = lab;
                }
            }
            out[i] = mode;
        }
    }
    out
}
fn denoise(labels: &[u8], protect: &[bool], w: usize, h: usize) -> Vec<u8> {
    let mut out = labels.to_vec();
    for _ in 0..1 {
        let same = same_count(&out, w, h);
        let mut kill = vec![false; w * h];
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let mut k = same[i] == 0;
                if same[i] == 1 {
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            if (dx == 0 && dy == 0) || x as isize + dx < 0 || y as isize + dy < 0 {
                                continue;
                            }
                            let nx = (x as isize + dx) as usize;
                            let ny = (y as isize + dy) as usize;
                            if nx < w
                                && ny < h
                                && out[ny * w + nx] == out[i]
                                && same[ny * w + nx] == 1
                            {
                                k = true;
                            }
                        }
                    }
                }
                kill[i] = k && !protect[i];
            }
        }
        if !kill.iter().any(|v| *v) {
            break;
        }
        out = fill_neighbors(&out, &kill, w, h);
    }
    for i in 0..out.len() {
        if protect[i] {
            out[i] = labels[i];
        }
    }
    out
}
#[allow(dead_code)]
fn denoise_high(labels: &[u8], w: usize, h: usize) -> Vec<u8> {
    let same = same_count(labels, w, h);
    let kill: Vec<bool> = same.iter().map(|v| *v == 0).collect();
    if kill.iter().any(|v| *v) {
        fill_neighbors(labels, &kill, w, h)
    } else {
        labels.to_vec()
    }
}
fn rgb_distance2(a: [u8; 3], b: [u8; 3]) -> i32 {
    let d = [
        a[0] as i32 - b[0] as i32,
        a[1] as i32 - b[1] as i32,
        a[2] as i32 - b[2] as i32,
    ];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}
fn label_edges(labels: &[u8], rgb: &[[u8; 3]], w: usize, h: usize) -> Vec<bool> {
    let limit = 48 * 48;
    let wide = (limit as f32 / 0.5184) as i32;
    let mut edges = vec![false; w * h];
    for y in 0..h {
        for x in 0..w - 1 {
            let a = y * w + x;
            let b = a + 1;
            if labels[a] == labels[b] {
                continue;
            }
            let mut ok = rgb_distance2(rgb[a], rgb[b]) >= limit;
            if !ok && x >= 1 {
                ok |= rgb_distance2(rgb[y * w + x - 1], rgb[b]) >= wide;
            }
            if !ok && x + 2 < w {
                ok |= rgb_distance2(rgb[a], rgb[y * w + x + 2]) >= wide;
            }
            if ok {
                edges[if labels[b] > labels[a] { b } else { a }] = true;
            }
        }
    }
    for y in 0..h - 1 {
        for x in 0..w {
            let a = y * w + x;
            let b = a + w;
            if labels[a] == labels[b] {
                continue;
            }
            let mut ok = rgb_distance2(rgb[a], rgb[b]) >= limit;
            if !ok && y >= 1 {
                ok |= rgb_distance2(rgb[(y - 1) * w + x], rgb[b]) >= wide;
            }
            if !ok && y + 2 < h {
                ok |= rgb_distance2(rgb[a], rgb[(y + 2) * w + x]) >= wide;
            }
            if ok {
                edges[if labels[b] > labels[a] { b } else { a }] = true;
            }
        }
    }
    edges
}
fn dilate(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut out = mask.to_vec();
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let nx = x as isize + dx;
                        let ny = y as isize + dy;
                        if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                            out[ny as usize * w + nx as usize] = true;
                        }
                    }
                }
            }
        }
    }
    out
}
fn ridges(rgb: &[[u8; 3]], w: usize, h: usize, delta: f32, wide: f32) -> Vec<bool> {
    let luma: Vec<f32> = rgb
        .iter()
        .map(|p| 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32)
        .collect();
    let mut raw = vec![false; w * h];
    for y in 0..h {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            let m = luma[i];
            let a = luma[i - 1];
            let b = luma[i + 1];
            if (m - a).abs() >= delta && (m - b).abs() >= delta && (m - a) * (m - b) > 0.0 {
                raw[i] = true;
            }
        }
    }
    for y in 1..h.saturating_sub(1) {
        for x in 0..w {
            let i = y * w + x;
            let m = luma[i];
            let a = luma[i - w];
            let b = luma[i + w];
            if (m - a).abs() >= delta && (m - b).abs() >= delta && (m - a) * (m - b) > 0.0 {
                raw[i] = true;
            }
        }
    }
    let mut pair = vec![false; w * h];
    if w >= 4 {
        for y in 0..h {
            for x in 0..w - 3 {
                let a = luma[y * w + x];
                let b = luma[y * w + x + 1];
                let c = luma[y * w + x + 2];
                let d = luma[y * w + x + 3];
                if (b - c).abs() <= wide * 0.55
                    && (b - a).abs() >= wide
                    && (c - d).abs() >= wide
                    && (b - a) * (c - d) > 0.0
                {
                    pair[y * w + x + 1] = true;
                    pair[y * w + x + 2] = true;
                }
            }
        }
    }
    if h >= 4 {
        for y in 0..h - 3 {
            for x in 0..w {
                let a = luma[y * w + x];
                let b = luma[(y + 1) * w + x];
                let c = luma[(y + 2) * w + x];
                let d = luma[(y + 3) * w + x];
                if (b - c).abs() <= wide * 0.55
                    && (b - a).abs() >= wide
                    && (c - d).abs() >= wide
                    && (b - a) * (c - d) > 0.0
                {
                    pair[(y + 1) * w + x] = true;
                    pair[(y + 2) * w + x] = true;
                }
            }
        }
    }
    let mut out = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !(raw[i] || pair[i]) {
                continue;
            }
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx >= 0
                        && ny >= 0
                        && (nx as usize) < w
                        && (ny as usize) < h
                        && (raw[ny as usize * w + nx as usize]
                            || pair[ny as usize * w + nx as usize])
                    {
                        out[i] = true;
                    }
                }
            }
        }
    }
    out
}
fn thin_ridges(rgb: &[[u8; 3]], w: usize, h: usize) -> Vec<bool> {
    let mut mask = ridges(rgb, w, h, 52.0, 70.0);
    if mask.iter().filter(|v| **v).count() as f32 / (w * h) as f32 > 0.018 {
        mask = ridges(rgb, w, h, 74.0, 88.0);
    }
    mask
}
fn collapse_parallel(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut out = mask.to_vec();
    let mut hc = vec![false; w * h];
    let mut vc = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            if x > 0 {
                hc[y * w + x] = mask[y * w + x] && mask[y * w + x - 1];
            }
            if x + 1 < w {
                hc[y * w + x] |= mask[y * w + x] && mask[y * w + x + 1];
            }
            if y > 0 {
                vc[y * w + x] = mask[y * w + x] && mask[(y - 1) * w + x];
            }
            if y + 1 < h {
                vc[y * w + x] |= mask[y * w + x] && mask[(y + 1) * w + x];
            }
        }
    }
    for d in 1..=5 {
        for y in d..h {
            for x in 0..w {
                let a = (y - d) * w + x;
                let b = y * w + x;
                if out[a] && out[b] && hc[a] && hc[b] && !vc[b] {
                    out[b] = false;
                }
            }
        }
        for y in 0..h {
            for x in d..w {
                let a = y * w + x - d;
                let b = y * w + x;
                if out[a] && out[b] && vc[a] && vc[b] && !hc[b] {
                    out[b] = false;
                }
            }
        }
    }
    out
}
fn thin_width(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut out = mask.to_vec();
    for y in 0..h {
        for x in 0..w - 1 {
            let a = y * w + x;
            let b = a + 1;
            let va = y > 0 && mask[a] && mask[a - w] || y + 1 < h && mask[a] && mask[a + w];
            let vb = y > 0 && mask[b] && mask[b - w] || y + 1 < h && mask[b] && mask[b + w];
            if mask[a] && mask[b] && va && vb {
                out[b] = false;
            }
        }
    }
    for y in 0..h - 1 {
        for x in 0..w {
            let a = y * w + x;
            let b = a + w;
            let ha = x > 0 && out[a] && out[a - 1] || x + 1 < w && out[a] && out[a + 1];
            let hb = x > 0 && out[b] && out[b - 1] || x + 1 < w && out[b] && out[b + 1];
            if out[a] && out[b] && ha && hb {
                out[b] = false;
            }
        }
    }
    out
}
fn transfer(mask: &[bool], w: usize, h: usize, ow: usize, oh: usize) -> Vec<bool> {
    let mut out = vec![false; ow * oh];
    for y in 0..h {
        for x in 0..w {
            if mask[y * w + x] {
                out[(y * oh / h) * ow + x * ow / w] = true;
            }
        }
    }
    out
}
#[allow(dead_code)]
fn mask_edges(mask: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut out = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !mask[i] {
                continue;
            }
            if x > 0 && !mask[i - 1]
                || x + 1 < w && !mask[i + 1]
                || y > 0 && !mask[i - w]
                || y + 1 < h && !mask[i + w]
            {
                out[i] = true;
            }
        }
    }
    out
}
fn manhattan(ink: &[bool]) -> Vec<i16> {
    let mut d = vec![32i16; 256];
    for i in 0..256 {
        if ink[i] {
            d[i] = 0;
        }
    }
    for y in 0..16 {
        for x in 0..16 {
            let i = y * 16 + x;
            if x > 0 {
                d[i] = d[i].min(d[i - 1] + 1);
            }
            if y > 0 {
                d[i] = d[i].min(d[i - 16] + 1);
            }
        }
    }
    for y in (0..16).rev() {
        for x in (0..16).rev() {
            let i = y * 16 + x;
            if x < 15 {
                d[i] = d[i].min(d[i + 1] + 1);
            }
            if y < 15 {
                d[i] = d[i].min(d[i + 16] + 1);
            }
        }
    }
    d
}
struct GlyphMask {
    ch: char,
    ink: Vec<bool>,
    dist: Vec<i16>,
}
static GLYPH_CACHE: OnceLock<Vec<GlyphMask>> = OnceLock::new();
fn glyph_masks() -> &'static [GlyphMask] {
    GLYPH_CACHE.get_or_init(|| {
        let font = Font::from_bytes(
            include_bytes!("../assets/DejaVuSansMono-Bold.ttf") as &[u8],
            FontSettings::default(),
        )
        .unwrap();
        let mut out: Vec<GlyphMask> = Vec::new();
        for &ch in GLYPHS {
            let (m, c) = font.rasterize(ch, 16.0);
            let mut ink = vec![false; 256];
            if ch != ' ' && m.width > 0 && m.height > 0 {
                let ox = (16usize.saturating_sub(m.width)) / 2;
                let oy = (16usize.saturating_sub(m.height)) / 2;
                for y in 0..m.height {
                    for x in 0..m.width {
                        if ox + x < 16 && oy + y < 16 {
                            ink[(oy + y) * 16 + ox + x] = c[y * m.width + x] >= 28;
                        }
                    }
                }
            }
            if ch != ' ' && !ink.iter().any(|v| *v) {
                continue;
            }
            if out
                .iter()
                .any(|g| g.ink.iter().zip(&ink).filter(|(a, b)| a != b).count() <= 8)
            {
                continue;
            }
            let dist = manhattan(&ink);
            out.push(GlyphMask { ch, ink, dist });
        }
        out
    })
}
fn paint_span(out: &mut [bool], vertical: bool, a0: usize, a1: usize, thick: bool) {
    let (c0, c1) = if thick { (6, 10) } else { (7, 9) };
    let a1 = a1.min(16);
    for a in a0.min(16)..a1 {
        for c in c0..c1 {
            if vertical {
                out[a * 16 + c] = true;
            } else {
                out[c * 16 + a] = true;
            }
        }
    }
}
fn paint_arms(out: &mut [bool], arms: &str, thick: bool) {
    if arms.contains('d') {
        paint_span(out, true, 8 - (if thick { 2 } else { 1 }), 16, thick);
    }
    if arms.contains('u') {
        paint_span(out, true, 0, 8 + (if thick { 2 } else { 1 }), thick);
    }
    if arms.contains('r') {
        paint_span(out, false, 8 - (if thick { 2 } else { 1 }), 16, thick);
    }
    if arms.contains('l') {
        paint_span(out, false, 0, 8 + (if thick { 2 } else { 1 }), thick);
    }
}
fn idealize(mask: &[bool]) -> Option<Vec<bool>> {
    let points: Vec<(usize, usize)> = (0..256)
        .filter(|i| mask[*i])
        .map(|i| (i / 16, i % 16))
        .collect();
    let n = points.len();
    if n < 4 {
        return None;
    }
    let y0 = points.iter().map(|p| p.0).min().unwrap();
    let y1 = points.iter().map(|p| p.0).max().unwrap();
    let x0 = points.iter().map(|p| p.1).min().unwrap();
    let x1 = points.iter().map(|p| p.1).max().unwrap();
    let hs = y1 - y0 + 1;
    let ws = x1 - x0 + 1;
    let thick = hs.min(ws) >= 3 && n >= 26;
    let mut out = vec![false; 256];
    let extend = |_span, lo, hi| if hi - lo >= 11 { (0, 16) } else { (lo, hi) };
    if hs >= 8 && (ws as f32 * 1.6) <= hs as f32 {
        let (lo, hi) = extend(hs, y0, y1 + 1);
        paint_span(&mut out, true, lo, hi, thick && ws >= 3);
        return Some(out);
    }
    if ws >= 8 && (hs as f32 * 1.6) <= ws as f32 {
        let (lo, hi) = extend(ws, x0, x1 + 1);
        paint_span(&mut out, false, lo, hi, thick && hs >= 3);
        return Some(out);
    }
    if hs >= 6 && ws >= 6 {
        let my = points.iter().map(|p| p.0 as f32).sum::<f32>() / n as f32;
        let mx = points.iter().map(|p| p.1 as f32).sum::<f32>() / n as f32;
        let mut cov = 0.0;
        let mut vy = 0.0;
        let mut vx = 0.0;
        for (y, x) in &points {
            let a = *y as f32 - my;
            let b = *x as f32 - mx;
            cov += a * b;
            vy += a * a;
            vx += b * b;
        }
        let corr = cov / (vy * vx).sqrt();
        if corr.abs() >= 0.62 {
            for y in 0..16usize {
                let x = if corr > 0.0 { y } else { 15 - y };
                for xx in x.saturating_sub(1)..(x + 2).min(16) {
                    out[y * 16 + xx] = true;
                }
            }
            return Some(out);
        }
        let mut best = 0.0;
        let mut corner = "";
        for (name, vy, vx) in [
            ("tl", y0, x0),
            ("tr", y0, x1),
            ("bl", y1, x0),
            ("br", y1, x1),
        ] {
            let score = points
                .iter()
                .filter(|(y, x)| {
                    (*y as isize - vy as isize).abs() <= 2 || (*x as isize - vx as isize).abs() <= 2
                })
                .count() as f32
                / n as f32;
            if score > best {
                best = score;
                corner = name;
            }
        }
        if best >= 0.68 {
            let arms = match corner {
                "tl" => "rd",
                "tr" => "ld",
                "bl" => "ru",
                _ => "lu",
            };
            paint_arms(&mut out, arms, thick);
            return Some(out);
        }
        let mut ys: Vec<usize> = points.iter().map(|p| p.0).collect();
        let mut xs: Vec<usize> = points.iter().map(|p| p.1).collect();
        ys.sort();
        xs.sort();
        let median = |v: &[usize]| {
            if v.len() % 2 == 1 {
                v[v.len() / 2] as f32
            } else {
                (v[v.len() / 2 - 1] + v[v.len() / 2]) as f32 / 2.0
            }
        };
        let cy = median(&ys);
        let cx = median(&xs);
        let up = points
            .iter()
            .filter(|(y, _)| (*y as f32) < cy - 2.0)
            .count()
            >= 3;
        let down = points
            .iter()
            .filter(|(y, _)| (*y as f32) > cy + 2.0)
            .count()
            >= 3;
        let left = points
            .iter()
            .filter(|(_, x)| (*x as f32) < cx - 2.0)
            .count()
            >= 3;
        let right = points
            .iter()
            .filter(|(_, x)| (*x as f32) > cx + 2.0)
            .count()
            >= 3;
        if [up, down, left, right].iter().filter(|v| **v).count() >= 3 {
            let on = points
                .iter()
                .filter(|(y, x)| (*y as f32 - cy).abs() <= 2.0 || (*x as f32 - cx).abs() <= 2.0)
                .count() as f32
                / n as f32;
            if on >= 0.62 {
                let arms = format!(
                    "{}{}{}{}",
                    if up { "u" } else { "" },
                    if down { "d" } else { "" },
                    if left { "l" } else { "" },
                    if right { "r" } else { "" }
                );
                paint_arms(&mut out, &arms, thick);
                return Some(out);
            }
        }
    }
    if hs.max(ws) >= 6 && hs.min(ws) <= 3 {
        if hs >= ws {
            paint_span(&mut out, true, y0, y1 + 1, false);
        } else {
            paint_span(&mut out, false, x0, x1 + 1, false);
        }
        return Some(out);
    }
    None
}
fn edge_ids(mask: &[bool], cols: usize, rows: usize, threshold: usize) -> (Vec<u8>, Vec<char>) {
    let glyphs = glyph_masks();
    let mut ids = vec![0u8; cols * rows];
    for cy in 0..rows {
        for cx in 0..cols {
            let cell_index = cy * cols + cx;
            let mut ink = vec![false; 256];
            let mut count = 0;
            for y in 0..16 {
                for x in 0..16 {
                    let v = mask[(cy * 16 + y) * cols * 16 + cx * 16 + x];
                    ink[y * 16 + x] = v;
                    count += v as usize;
                }
            }
            if count < threshold.max(1) {
                continue;
            }
            let Some(ideal) = idealize(&ink) else {
                continue;
            };
            if !ideal.iter().any(|v| *v) {
                continue;
            }
            let dist = manhattan(&ideal);
            let mut best = 0;
            let mut sad = i32::MAX;
            for (i, g) in glyphs.iter().enumerate().skip(1) {
                let s = dist
                    .iter()
                    .zip(&g.dist)
                    .map(|(a, b)| (*a as i32 - *b as i32).abs())
                    .sum();
                if s < sad {
                    sad = s;
                    best = i;
                }
            }
            ids[cell_index] = best as u8;
        }
    }
    let original = ids.clone();
    for y in 0..rows {
        for x in 0..cols {
            let i = y * cols + x;
            if original[i] == 0 {
                continue;
            }
            let mut neighbor = false;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx >= 0
                        && ny >= 0
                        && (nx as usize) < cols
                        && (ny as usize) < rows
                        && original[ny as usize * cols + nx as usize] > 0
                    {
                        neighbor = true;
                    }
                }
            }
            if !neighbor {
                ids[i] = 0;
            }
        }
    }
    let chars = glyphs.iter().map(|g| g.ch).collect();
    (ids, chars)
}

pub(crate) fn analyze(
    source: &[u8],
    width: usize,
    height: usize,
    cols: usize,
    rows: usize,
    threshold: usize,
    colors: usize,
) -> Arc<Analysis> {
    let mut key = 0xcbf29ce484222325u64;
    for b in source {
        key ^= *b as u64;
        key = key.wrapping_mul(0x100000001b3);
    }
    for v in [width, height, cols, rows, threshold, colors] {
        key ^= v as u64;
        key = key.wrapping_mul(0x100000001b3);
    }
    let cache = ANALYSIS_CACHE.get_or_init(|| Mutex::new(None));
    if let Some(value) = cache
        .lock()
        .unwrap()
        .as_ref()
        .filter(|c| c.key == key)
        .map(|c| c.value.clone())
    {
        return value;
    }
    let cell_rgb = resize(source, width, height, cols, rows);
    let w = cols * CELL;
    let h = rows * CELL;
    let rgb = resize_box(source, width, height, w, h);
    let original_rgb: Vec<[u8; 3]> = source.chunks_exact(4).map(|p| [p[0], p[1], p[2]]).collect();
    let (labels, _palette) = quantize(&rgb, colors);
    let thin = thin_ridges(&original_rgb, width, height);
    let ridges = transfer(&thin, width, height, w, h);
    let protect: Vec<bool> = line_pixels(&labels, w, h)
        .into_iter()
        .zip(&ridges)
        .map(|(a, b)| a || *b)
        .collect();
    let clean = denoise(&labels, &protect, w, h);
    let mut edges = label_edges(&clean, &rgb, w, h);
    let thin_lines = thin_width(&ridges, w, h);
    let near = dilate(&dilate(&thin_lines, w, h), w, h);
    for i in 0..edges.len() {
        edges[i] = (edges[i] && !near[i]) || thin_lines[i];
    }
    edges = thin_width(&edges, w, h);
    edges = collapse_parallel(&edges, w, h);
    let (ids, glyph_chars) = edge_ids(&edges, cols, rows, threshold);
    let value = Arc::new(Analysis {
        cell_rgb,
        ids,
        glyph_chars,
    });
    *cache.lock().unwrap() = Some(Cached {
        key,
        value: value.clone(),
    });
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idealize_rejects_noise_and_keeps_structured_lines() {
        let mut noise = vec![false; 256];
        for y in 0..16 {
            for x in 0..16 {
                noise[y * 16 + x] = (x * 7 + y * 11 + x * y) % 5 == 0;
            }
        }
        assert!(idealize(&noise).is_none());
        let mut line = vec![false; 256];
        for y in 0..16 {
            line[y * 16 + 7] = true;
            line[y * 16 + 8] = true;
        }
        assert!(idealize(&line).is_some());
    }
    #[test]
    fn exact_edges_require_structure_and_drop_isolated_cells() {
        let mut isolated = vec![false; 256];
        for x in 0..16 {
            isolated[7 * 16 + x] = true;
            isolated[8 * 16 + x] = true;
        }
        let (ids, _) = edge_ids(&isolated, 1, 1, 3);
        assert_eq!(ids[0], 0);
        let mut connected = vec![false; 2 * 256];
        for y in [7, 8] {
            for x in 0..32 {
                connected[y * 32 + x] = true;
            }
        }
        let (ids, _) = edge_ids(&connected, 2, 1, 3);
        assert!(ids.iter().any(|id| *id > 0));
    }
}
