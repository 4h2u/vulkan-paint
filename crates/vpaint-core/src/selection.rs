use serde::{Deserialize, Serialize};

use crate::{
    color::Rgba8,
    effects::{gaussian_kernel, gaussian_radius},
    geom::{Point, Rect},
    surface::Surface,
};

/// How two selection masks are combined (the shift/ctrl modifiers of the
/// selection tools).
///
/// Formulas apply to the 8-bit coverage values `a` (this mask) and `b` (the
/// other mask); products are rounded to nearest and clamped to `u8`, so
/// anti-aliased edges survive combinations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionCombineMode {
    /// Copy the other mask (replaces any existing selection).
    #[default]
    Replace,
    /// Union: `max(a, b)`.
    Add,
    /// Difference: `a * (1 - b)`.
    Subtract,
    /// Intersection: `a * b`.
    Intersect,
    /// Symmetric difference: `a + b - 2ab`.
    Xor,
}

impl SelectionCombineMode {
    pub const ALL: [Self; 5] = [
        Self::Replace,
        Self::Add,
        Self::Subtract,
        Self::Intersect,
        Self::Xor,
    ];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn label(self) -> &'static str {
        match self {
            Self::Replace => "Replace",
            Self::Add => "Add",
            Self::Subtract => "Subtract",
            Self::Intersect => "Intersect",
            Self::Xor => "Xor",
        }
    }
}

impl std::fmt::Display for SelectionCombineMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Traversal mode for [`magic_wand`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MagicWandOptions {
    /// 4-neighbour flood fill starting at the seed (only connected pixels).
    #[default]
    Contiguous,
    /// Every pixel within the tolerance, regardless of connectivity.
    Global,
}

impl MagicWandOptions {
    pub const ALL: [Self; 2] = [Self::Contiguous, Self::Global];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn label(self) -> &'static str {
        match self {
            Self::Contiguous => "Contiguous",
            Self::Global => "Global",
        }
    }
}

impl std::fmt::Display for MagicWandOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Rounded `coverage_a * coverage_b / 255` for values in `0..=255`.
#[inline]
fn coverage_mul(a: u8, b: u8) -> u8 {
    (((u32::from(a) * u32::from(b)) + 127) / 255) as u8
}

/// Smallest accepted selection-transform scale factor.
pub const SELECTION_TRANSFORM_MIN_SCALE: f32 = 0.05;
/// Largest accepted selection-transform scale factor.
pub const SELECTION_TRANSFORM_MAX_SCALE: f32 = 20.0;
/// Default selection-transform scale factor.
pub const SELECTION_TRANSFORM_DEFAULT_SCALE: f32 = 1.0;

/// Clamp a selection-transform scale into `[0.05, 20]`; NaN -> `1`.
pub fn sanitize_selection_transform_scale(scale: f32) -> f32 {
    if scale.is_nan() {
        SELECTION_TRANSFORM_DEFAULT_SCALE
    } else {
        scale.clamp(SELECTION_TRANSFORM_MIN_SCALE, SELECTION_TRANSFORM_MAX_SCALE)
    }
}

/// 8-bit coverage mask selection (0 = unselected, 255 = fully selected).
///
/// The mask is soft: ellipse and polygon edges may carry intermediate coverage,
/// and every consumer multiplies coverage into its own alpha. All public
/// operations clip to the mask bounds and tolerate zero-sized selections.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    width: u32,
    height: u32,
    mask: Vec<u8>,
}

impl Selection {
    pub fn empty(width: u32, height: u32) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            width,
            height,
            mask: vec![0; len],
        }
    }

    pub fn full(width: u32, height: u32) -> Self {
        let len = (width as usize).saturating_mul(height as usize);
        Self {
            width,
            height,
            mask: vec![255; len],
        }
    }

    pub fn from_mask(width: u32, height: u32, mask: Vec<u8>) -> Option<Self> {
        let expected = (width as usize).checked_mul(height as usize)?;
        if mask.len() != expected {
            return None;
        }
        Some(Self {
            width,
            height,
            mask,
        })
    }

    pub fn rectangle(width: u32, height: u32, rect: Rect) -> Self {
        let mut s = Self::empty(width, height);
        s.add_rect(rect);
        s
    }

    pub fn ellipse(width: u32, height: u32, rect: Rect) -> Self {
        let mut s = Self::empty(width, height);
        s.add_ellipse(rect);
        s
    }

    /// Lasso / polygon selection mask via even-odd scanline fill. The polygon is
    /// implicitly closed; fewer than three points yield an empty selection.
    pub fn from_polygon(width: u32, height: u32, points: &[Point]) -> Self {
        let mut s = Self::empty(width, height);
        s.add_polygon(points);
        s
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn bounds_rect(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    pub fn mask(&self) -> &[u8] {
        &self.mask
    }

    pub fn mask_mut(&mut self) -> &mut [u8] {
        &mut self.mask
    }

    pub fn is_empty(&self) -> bool {
        self.mask.iter().all(|&v| v == 0)
    }

    /// Number of pixels with non-zero coverage.
    pub fn pixel_count(&self) -> usize {
        self.mask.iter().filter(|&&v| v > 0).count()
    }

    pub fn coverage(&self, p: Point) -> u8 {
        if p.x < 0 || p.y < 0 || p.x >= self.width as i32 || p.y >= self.height as i32 {
            return 0;
        }
        self.mask[p.y as usize * self.width as usize + p.x as usize]
    }

    /// Set one pixel's coverage; returns `false` if the point is out of bounds.
    pub fn set_coverage(&mut self, p: Point, coverage: u8) -> bool {
        if p.x < 0 || p.y < 0 || p.x >= self.width as i32 || p.y >= self.height as i32 {
            return false;
        }
        let i = p.y as usize * self.width as usize + p.x as usize;
        self.mask[i] = coverage;
        true
    }

    /// Tight bounding box of all non-zero coverage pixels.
    pub fn bounds(&self) -> Option<Rect> {
        if self.width == 0 || self.height == 0 {
            return None;
        }
        let mut min_x = self.width;
        let mut max_x = 0u32;
        let mut min_y = self.height;
        let mut max_y = 0u32;
        let mut any = false;
        for y in 0..self.height {
            let row = &self.mask
                [y as usize * self.width as usize..(y as usize + 1) * self.width as usize];
            let Some(first) = row.iter().position(|&v| v > 0) else {
                continue;
            };
            let last = row
                .iter()
                .rposition(|&v| v > 0)
                .expect("position found a non-zero pixel");
            any = true;
            min_x = min_x.min(first as u32);
            max_x = max_x.max(last as u32);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
        any.then(|| {
            Rect::new(
                min_x as i32,
                min_y as i32,
                max_x - min_x + 1,
                max_y - min_y + 1,
            )
        })
    }

    /// Set full coverage for the intersection of `rect` and the selection.
    pub fn add_rect(&mut self, rect: Rect) {
        let Some(r) = rect.intersect(self.bounds_rect()) else {
            return;
        };
        for y in r.y..r.bottom() {
            let row = y as usize * self.width as usize + r.x as usize;
            self.mask[row..row + r.width as usize].fill(255);
        }
    }

    /// Add an anti-aliased ellipse (2x2 supersampling).
    pub fn add_ellipse(&mut self, rect: Rect) {
        let Some(r) = rect.intersect(self.bounds_rect()) else {
            return;
        };
        if r.width == 0 || r.height == 0 {
            return;
        }
        let cx = r.x as f32 + r.width as f32 / 2.0;
        let cy = r.y as f32 + r.height as f32 / 2.0;
        let rx = (r.width as f32 / 2.0).max(0.5);
        let ry = (r.height as f32 / 2.0).max(0.5);
        for y in r.y..r.bottom() {
            for x in r.x..r.right() {
                let mut hits = 0u32;
                for sy in [0.25f32, 0.75] {
                    for sx in [0.25f32, 0.75] {
                        let px = (x as f32 + sx - cx) / rx;
                        let py = (y as f32 + sy - cy) / ry;
                        if px * px + py * py <= 1.0 {
                            hits += 1;
                        }
                    }
                }
                let v = (hits * 255 / 4) as u8;
                let idx = y as usize * self.width as usize + x as usize;
                self.mask[idx] = self.mask[idx].max(v);
            }
        }
    }

    /// Add a lasso/polygon mask (even-odd fill) to the selection.
    pub fn add_polygon(&mut self, points: &[Point]) {
        if points.len() < 3 || self.width == 0 || self.height == 0 {
            return;
        }
        // Edges as (x0, y0, x1, y1) in f64; f64 represents every i32 exactly.
        let mut edges = Vec::with_capacity(points.len());
        for i in 0..points.len() {
            let a = points[i];
            let b = points[(i + 1) % points.len()];
            if a.y == b.y {
                // Horizontal edges never cross a scanline.
                continue;
            }
            edges.push((
                f64::from(a.x),
                f64::from(a.y),
                f64::from(b.x),
                f64::from(b.y),
            ));
        }
        if edges.is_empty() {
            return;
        }

        let min_y = points.iter().map(|p| p.y).min().unwrap_or(0);
        let max_y = points.iter().map(|p| p.y).max().unwrap_or(0);
        let y_start = min_y.max(0) as u32;
        let y_end = max_y.max(0) as u32;
        let mut crossings: Vec<f64> = Vec::with_capacity(edges.len());
        for y in y_start..=y_end.min(self.height.saturating_sub(1)) {
            let sample_y = f64::from(y) + 0.5;
            crossings.clear();
            for &(ax, ay, bx, by) in &edges {
                // Half-open rule: counts each vertex exactly once per row.
                if (ay <= sample_y) != (by <= sample_y) {
                    let x = ax + (sample_y - ay) / (by - ay) * (bx - ax);
                    if x.is_finite() {
                        crossings.push(x);
                    }
                }
            }
            if crossings.len() < 2 {
                continue;
            }
            crossings.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            for pair in crossings.as_chunks::<2>().0 {
                // Pixel x is covered when its center x+0.5 lies in [x0, x1).
                let start = ((pair[0] - 0.5).ceil()).clamp(0.0, f64::from(self.width)) as u32;
                let end = ((pair[1] - 0.5).ceil()).clamp(0.0, f64::from(self.width)) as u32;
                let row = y as usize * self.width as usize;
                for x in start..end {
                    self.mask[row + x as usize] = 255;
                }
            }
        }
    }

    /// Remove coverage inside `rect`.
    pub fn subtract_rect(&mut self, rect: Rect) {
        let Some(r) = rect.intersect(self.bounds_rect()) else {
            return;
        };
        for y in r.y..r.bottom() {
            let row = y as usize * self.width as usize;
            for x in r.x..r.right() {
                self.mask[row + x as usize] = 0;
            }
        }
    }

    /// Return the inverted mask (`255 - coverage` per pixel). The receiver is
    /// unchanged; anti-aliased coverage values are complemented, so a soft edge
    /// stays soft.
    pub fn inverted(&self) -> Selection {
        let mut out = self.clone();
        out.invert();
        out
    }

    /// Translate the mask by `(dx, dy)` pixels, keeping the same dimensions.
    ///
    /// Each destination pixel takes the coverage of the source pixel
    /// `(x - dx, y - dy)`; pixels whose source lies outside the mask become `0`.
    /// The receiver is not modified. Extreme offsets are handled with `i64`
    /// arithmetic, so this never panics or overflows.
    pub fn translate(&self, dx: i32, dy: i32) -> Selection {
        let mut out = Selection::empty(self.width, self.height);
        let width = i64::from(self.width);
        let height = i64::from(self.height);
        for y in 0..height {
            let source_y = y - i64::from(dy);
            if source_y < 0 || source_y >= height {
                continue;
            }
            let first = i64::from(dx).max(0);
            let last = (width + i64::from(dx)).min(width);
            if first < last {
                let count = (last - first) as usize;
                let source_start = (source_y * width + first - i64::from(dx)) as usize;
                let destination_start = (y * width + first) as usize;
                out.mask[destination_start..destination_start + count]
                    .copy_from_slice(&self.mask[source_start..source_start + count]);
            }
        }
        out
    }

    /// Scale and rotate the mask around its centre, keeping the dimensions.
    ///
    /// The centre is `(w/2, h/2)`. For every destination pixel the source pixel
    /// is the nearest neighbour of the inverse mapping
    /// `p_src = R(-angle) * ((p_dst - centre) / scale) + centre`; source pixels
    /// outside the mask contribute `0`, otherwise the coverage is copied
    /// unchanged (soft edges are preserved, no interpolation). `scale_x` and
    /// `scale_y` clamp to `[0.05, 20]` (NaN -> 1); `angle_degrees` is normalized
    /// modulo 360 (non-finite -> 0). Zero-sized selections stay empty.
    pub fn transformed(&self, scale_x: f32, scale_y: f32, angle_degrees: f32) -> Selection {
        let scale_x = sanitize_selection_transform_scale(scale_x);
        let scale_y = sanitize_selection_transform_scale(scale_y);
        let mut out = Selection::empty(self.width, self.height);
        if self.width == 0 || self.height == 0 {
            return out;
        }
        let width = self.width as f32;
        let height = self.height as f32;
        let width_usize = self.width as usize;
        let height_usize = self.height as usize;
        let centre_x = width / 2.0;
        let centre_y = height / 2.0;
        let angle = if angle_degrees.is_finite() {
            angle_degrees.rem_euclid(360.0)
        } else {
            0.0
        };
        let (sin, cos) = angle.to_radians().sin_cos();
        for y in 0..height_usize {
            for x in 0..width_usize {
                let offset_x = (x as f32 - centre_x) / scale_x;
                let offset_y = (y as f32 - centre_y) / scale_y;
                // R(-angle) applied to the centred, unscaled destination offset.
                let source_x = (offset_x * cos + offset_y * sin + centre_x).round();
                let source_y = (-offset_x * sin + offset_y * cos + centre_y).round();
                if source_x < 0.0 || source_y < 0.0 || source_x >= width || source_y >= height {
                    continue;
                }
                let source_x = source_x as usize;
                let source_y = source_y as usize;
                out.mask[y * width_usize + x] = self.mask[source_y * width_usize + source_x];
            }
        }
        out
    }

    /// Boundary edges of the selected region as pixel-corner coordinate pairs.
    ///
    /// A pixel counts as selected when its coverage is both non-zero and
    /// `>= threshold` (so a threshold of `0` still treats completely unselected
    /// pixels as outside; an empty selection always yields no segments). For
    /// every selected pixel every side whose neighbour is outside the mask or
    /// not selected emits one segment, using corner coordinates in
    /// `0..=width` / `0..=height`:
    ///
    /// * top: `[(x, y), (x+1, y)]`
    /// * bottom: `[(x, y+1), (x+1, y+1)]`
    /// * left: `[(x, y), (x, y+1)]`
    /// * right: `[(x+1, y), (x+1, y+1)]`
    ///
    /// Each boundary edge is emitted exactly once (only from its selected side),
    /// in row-major pixel order. Zero-sized masks return an empty vector.
    pub fn boundary_segments(&self, threshold: u8) -> Vec<[Point; 2]> {
        let width = self.width as i64;
        let height = self.height as i64;
        if width == 0 || height == 0 {
            return Vec::new();
        }
        let is_selected = |x: i64, y: i64| -> bool {
            let coverage = self.mask[(y * width + x) as usize];
            coverage > 0 && coverage >= threshold
        };
        let mut segments = Vec::new();
        for y in 0..height {
            for x in 0..width {
                if !is_selected(x, y) {
                    continue;
                }
                let (left, top) = (x as i32, y as i32);
                let (right, bottom) = (left + 1, top + 1);
                if y == 0 || !is_selected(x, y - 1) {
                    segments.push([Point::new(left, top), Point::new(right, top)]);
                }
                if y + 1 == height || !is_selected(x, y + 1) {
                    segments.push([Point::new(left, bottom), Point::new(right, bottom)]);
                }
                if x == 0 || !is_selected(x - 1, y) {
                    segments.push([Point::new(left, top), Point::new(left, bottom)]);
                }
                if x + 1 == width || !is_selected(x + 1, y) {
                    segments.push([Point::new(right, top), Point::new(right, bottom)]);
                }
            }
        }
        segments
    }

    /// Invert the mask (preserves anti-aliased edges).
    pub fn invert(&mut self) {
        for v in &mut self.mask {
            *v = 255 - *v;
        }
    }

    /// Combine this mask with `other` in place. Mismatched dimensions leave the
    /// selection untouched (use [`Self::try_combine`] to observe that case).
    pub fn combine(&mut self, other: &Selection, mode: SelectionCombineMode) {
        let _ = self.try_combine(other, mode);
    }

    /// Fallible version of [`Self::combine`]: returns `false` (and changes
    /// nothing) when the two masks have different dimensions.
    pub fn try_combine(&mut self, other: &Selection, mode: SelectionCombineMode) -> bool {
        if self.width != other.width || self.height != other.height {
            return false;
        }
        for (a, b) in self.mask.iter_mut().zip(other.mask.iter()) {
            *a = match mode {
                SelectionCombineMode::Replace => *b,
                SelectionCombineMode::Add => (*a).max(*b),
                SelectionCombineMode::Subtract => coverage_mul(*a, 255 - *b),
                SelectionCombineMode::Intersect => coverage_mul(*a, *b),
                SelectionCombineMode::Xor => {
                    let product = u16::from(coverage_mul(*a, *b));
                    (u16::from(*a) + u16::from(*b))
                        .saturating_sub(2 * product)
                        .min(255) as u8
                }
            };
        }
        true
    }

    /// Non-mutating [`Self::combine`]: `None` on dimension mismatch.
    pub fn combined(&self, other: &Selection, mode: SelectionCombineMode) -> Option<Selection> {
        let mut out = self.clone();
        out.try_combine(other, mode).then_some(out)
    }

    /// Soften the mask with a separable Gaussian, returning a new selection
    /// (the receiver is unchanged).
    ///
    /// The mask is convolved in f32 with the same normalized taps as
    /// [`crate::effects::gaussian_kernel`] (`r = round(radius)`,
    /// `sigma = max(radius/2, 0.5)`, radius clamped to `[0, 64]`, NaN -> 0),
    /// sampling with edge-repeat. `radius <= 0` (or a rounded radius of 0) is a
    /// byte-exact clone.
    pub fn feather(&self, radius: f32) -> Selection {
        let taps = gaussian_radius(radius);
        if taps == 0 || self.width == 0 || self.height == 0 {
            return self.clone();
        }
        let kernel = gaussian_kernel(radius);
        let width = self.width as usize;
        let height = self.height as usize;

        // Horizontal pass into f32 scratch, no intermediate u8 rounding.
        let mut temp = vec![0.0f32; width * height];
        for y in 0..height {
            let row = y * width;
            for x in 0..width {
                let mut acc = 0.0f32;
                for (k, &weight) in kernel.iter().enumerate() {
                    let x0 = edge_index(x as i64 - k as i64, width);
                    acc += f32::from(self.mask[row + x0]) / 255.0 * weight;
                    if k > 0 {
                        let x1 = edge_index(x as i64 + k as i64, width);
                        acc += f32::from(self.mask[row + x1]) / 255.0 * weight;
                    }
                }
                temp[row + x] = acc;
            }
        }

        // Vertical pass, then quantize back to 8-bit coverage.
        let mut out = self.clone();
        for y in 0..height {
            for x in 0..width {
                let mut acc = 0.0f32;
                for (k, &weight) in kernel.iter().enumerate() {
                    let y0 = edge_index(y as i64 - k as i64, height);
                    acc += temp[y0 * width + x] * weight;
                    if k > 0 {
                        let y1 = edge_index(y as i64 + k as i64, height);
                        acc += temp[y1 * width + x] * weight;
                    }
                }
                let coverage = (acc.clamp(0.0, 1.0) * 255.0).round() as u8;
                out.mask[y * width + x] = coverage;
            }
        }
        out
    }

    pub fn clear(&mut self) {
        self.mask.fill(0);
    }
}

/// Clamp an out-of-range sample index to the border (edge-repeat).
#[inline]
fn edge_index(index: i64, len: usize) -> usize {
    index.clamp(0, len as i64 - 1) as usize
}

/// Maximum per-channel difference (including alpha) between two colors.
#[inline]
fn channel_distance(a: Rgba8, b: Rgba8) -> u8 {
    let d = |x: u8, y: u8| x.abs_diff(y);
    d(a.r, b.r)
        .max(d(a.g, b.g))
        .max(d(a.b, b.b))
        .max(d(a.a, b.a))
}

/// Build a selection from the color at `seed`.
///
/// A pixel is selected when the **maximum per-channel distance including
/// alpha** to the seed color is `<= tolerance` (0 = exact color match).
/// [`MagicWandOptions::Contiguous`] performs a 4-neighbour flood fill from the
/// seed; [`MagicWandOptions::Global`] selects every matching pixel. An
/// out-of-bounds seed or an empty surface yields an empty selection.
pub fn magic_wand(
    surface: &Surface,
    seed: Point,
    tolerance: u8,
    options: MagicWandOptions,
) -> Selection {
    let width = surface.width() as usize;
    let height = surface.height() as usize;
    let mut mask = vec![0u8; width.saturating_mul(height)];
    if width == 0 || height == 0 {
        return Selection::empty(surface.width(), surface.height());
    }
    let Some(reference) = surface.get(seed) else {
        return Selection::empty(surface.width(), surface.height());
    };
    let matches = |color: Rgba8| channel_distance(color, reference) <= tolerance;

    match options {
        MagicWandOptions::Global => {
            for (index, color) in surface.pixels().iter().enumerate() {
                if matches(*color) {
                    mask[index] = 255;
                }
            }
        }
        MagicWandOptions::Contiguous => {
            let seed_x = seed.x as usize;
            let seed_y = seed.y as usize;
            let mut visited = vec![false; width * height];
            let mut stack = vec![seed_y * width + seed_x];
            visited[seed_y * width + seed_x] = true;
            while let Some(index) = stack.pop() {
                mask[index] = 255;
                let x = index % width;
                let y = index / width;
                let push = |nx: usize, ny: usize, visited: &mut [bool], stack: &mut Vec<usize>| {
                    let next = ny * width + nx;
                    if !visited[next] && matches(surface.pixels()[next]) {
                        visited[next] = true;
                        stack.push(next);
                    }
                };
                if x > 0 {
                    push(x - 1, y, &mut visited, &mut stack);
                }
                if x + 1 < width {
                    push(x + 1, y, &mut visited, &mut stack);
                }
                if y > 0 {
                    push(x, y - 1, &mut visited, &mut stack);
                }
                if y + 1 < height {
                    push(x, y + 1, &mut visited, &mut stack);
                }
            }
        }
    }
    Selection::from_mask(surface.width(), surface.height(), mask)
        .expect("mask length matches surface dimensions")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square_points(x: i32, y: i32, size: i32) -> Vec<Point> {
        vec![
            Point::new(x, y),
            Point::new(x + size, y),
            Point::new(x + size, y + size),
            Point::new(x, y + size),
        ]
    }

    #[test]
    fn rectangle_and_ellipse_masks() {
        let s = Selection::rectangle(10, 10, Rect::new(2, 2, 4, 3));
        assert_eq!(s.coverage(Point::new(2, 2)), 255);
        assert_eq!(s.coverage(Point::new(6, 2)), 0);
        assert_eq!(s.bounds(), Some(Rect::new(2, 2, 4, 3)));
        let e = Selection::ellipse(10, 10, Rect::new(0, 0, 10, 10));
        assert!(e.coverage(Point::new(5, 5)) > 200);
        assert_eq!(e.coverage(Point::new(0, 0)), 0);
        assert_eq!(e.coverage(Point::new(-1, 0)), 0);
        assert_eq!(e.coverage(Point::new(10, 10)), 0);
    }

    #[test]
    fn polygon_square_matches_rectangle_mask() {
        let poly = Selection::from_polygon(8, 8, &square_points(2, 2, 4));
        let rect = Selection::rectangle(8, 8, Rect::new(2, 2, 4, 4));
        assert_eq!(poly, rect);
        assert_eq!(poly.bounds(), Some(Rect::new(2, 2, 4, 4)));
        assert_eq!(poly.coverage(Point::new(1, 1)), 0);
    }

    #[test]
    fn polygon_triangle_covers_interior_only() {
        let tri = Selection::from_polygon(
            10,
            10,
            &[Point::new(0, 0), Point::new(10, 0), Point::new(0, 10)],
        );
        assert_eq!(tri.coverage(Point::new(0, 0)), 255);
        assert_eq!(tri.coverage(Point::new(1, 1)), 255);
        // Hypotenuse: (8, 8) is outside the triangle.
        assert_eq!(tri.coverage(Point::new(8, 8)), 0);
        assert_eq!(tri.bounds(), Some(Rect::new(0, 0, 9, 9)));
        assert!(tri.pixel_count() > 0 && tri.pixel_count() < 100);
    }

    #[test]
    fn polygon_is_clipped_to_selection_bounds() {
        let sel = Selection::from_polygon(
            6,
            6,
            &[
                Point::new(-20, -20),
                Point::new(40, -20),
                Point::new(40, 40),
                Point::new(-20, 40),
            ],
        );
        assert_eq!(sel.coverage(Point::new(0, 0)), 255);
        assert_eq!(sel.coverage(Point::new(5, 5)), 255);
        // No out-of-bounds writes: mask keeps its length.
        assert_eq!(sel.mask().len(), 36);
        assert_eq!(sel.bounds(), Some(Rect::new(0, 0, 6, 6)));
    }

    #[test]
    fn degenerate_polygons_are_empty() {
        for points in [
            vec![],
            vec![Point::new(1, 1)],
            vec![Point::new(1, 1), Point::new(5, 5)],
            // Collinear: zero area.
            vec![Point::new(0, 0), Point::new(4, 4), Point::new(8, 8)],
        ] {
            let sel = Selection::from_polygon(8, 8, &points);
            assert!(sel.is_empty(), "points {points:?} must not select pixels");
            assert_eq!(sel.bounds(), None);
        }
    }

    #[test]
    fn add_polygon_unions_with_rectangle() {
        let mut sel = Selection::rectangle(8, 8, Rect::new(0, 0, 2, 2));
        sel.add_polygon(&square_points(4, 4, 2));
        assert_eq!(sel.coverage(Point::new(0, 0)), 255);
        assert_eq!(sel.coverage(Point::new(5, 5)), 255);
        assert_eq!(sel.bounds(), Some(Rect::new(0, 0, 6, 6)));
    }

    #[test]
    fn subtract_and_invert() {
        let mut sel = Selection::rectangle(6, 6, Rect::new(0, 0, 6, 6));
        sel.subtract_rect(Rect::new(2, 2, 2, 2));
        assert_eq!(sel.coverage(Point::new(2, 2)), 0);
        assert_eq!(sel.coverage(Point::new(0, 0)), 255);
        sel.invert();
        assert_eq!(sel.coverage(Point::new(2, 2)), 255);
        assert_eq!(sel.coverage(Point::new(0, 0)), 0);
    }

    #[test]
    fn inverted_complements_coverage_without_mutating_the_receiver() {
        let soft = mask(&[0, 1, 128, 254, 255]);
        let inverted = soft.inverted();
        assert_eq!(inverted.mask(), &[255, 254, 127, 1, 0]);
        assert_eq!(soft.mask(), &[0, 1, 128, 254, 255], "receiver unchanged");
        assert_eq!(
            (inverted.width(), inverted.height()),
            (soft.width(), soft.height())
        );
        // Empty <-> full.
        assert_eq!(Selection::empty(3, 2).inverted(), Selection::full(3, 2));
        assert_eq!(Selection::full(3, 2).inverted(), Selection::empty(3, 2));
        // Involution.
        assert_eq!(soft.inverted().inverted(), soft);
        // Soft rectangle edges stay soft after inversion.
        let ellipse = Selection::ellipse(12, 12, Rect::new(0, 0, 12, 12));
        let complement = ellipse.inverted();
        for index in 0..ellipse.mask().len() {
            assert_eq!(complement.mask()[index], 255 - ellipse.mask()[index]);
        }
    }

    #[test]
    fn zero_sized_and_out_of_bounds_operations_do_not_panic() {
        let mut sel = Selection::empty(0, 0);
        assert!(sel.is_empty());
        assert_eq!(sel.bounds(), None);
        assert_eq!(sel.pixel_count(), 0);
        assert!(!sel.set_coverage(Point::new(0, 0), 255));
        sel.add_rect(Rect::new(0, 0, 4, 4));
        sel.add_ellipse(Rect::new(0, 0, 4, 4));
        sel.add_polygon(&square_points(0, 0, 2));
        sel.subtract_rect(Rect::new(0, 0, 4, 4));
        sel.invert();
        sel.clear();

        let mut wide = Selection::empty(4, 4);
        assert!(wide.set_coverage(Point::new(1, 1), 42));
        assert_eq!(wide.coverage(Point::new(1, 1)), 42);
        assert!(!wide.set_coverage(Point::new(4, 1), 42));
        assert_eq!(wide.pixel_count(), 1);
        assert_eq!(wide.bounds(), Some(Rect::new(1, 1, 1, 1)));
        assert!(Selection::from_mask(2, 2, vec![0; 3]).is_none());
    }
    // -----------------------------------------------------------------------
    // Coverage combination modes
    // -----------------------------------------------------------------------

    fn mask(values: &[u8]) -> Selection {
        Selection::from_mask(values.len() as u32, 1, values.to_vec()).expect("valid mask")
    }

    #[test]
    fn combine_mode_enum_metadata_and_serde() {
        assert_eq!(SelectionCombineMode::COUNT, SelectionCombineMode::ALL.len());
        assert_eq!(SelectionCombineMode::COUNT, 5);
        assert_eq!(
            SelectionCombineMode::default(),
            SelectionCombineMode::Replace
        );
        let mut labels: Vec<&str> = SelectionCombineMode::ALL
            .iter()
            .map(|m| m.label())
            .collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), SelectionCombineMode::COUNT);
        assert_eq!(format!("{}", SelectionCombineMode::Intersect), "Intersect");
        for mode in SelectionCombineMode::ALL {
            let json = serde_json::to_string(&mode).unwrap();
            assert_eq!(
                serde_json::from_str::<SelectionCombineMode>(&json).unwrap(),
                mode
            );
        }
        assert_eq!(
            serde_json::to_string(&SelectionCombineMode::Xor).unwrap(),
            "\"xor\""
        );
    }

    #[test]
    fn combine_replace_copies_the_other_mask() {
        let mut sel = Selection::rectangle(4, 1, Rect::new(0, 0, 4, 1));
        let other = mask(&[0, 42, 128, 255]);
        assert!(sel.try_combine(&other, SelectionCombineMode::Replace));
        assert_eq!(sel, other);
    }

    #[test]
    fn combine_add_takes_the_maximum() {
        let mut sel = mask(&[0, 100, 200, 255, 50]);
        let other = mask(&[255, 50, 0, 64, 100]);
        assert!(sel.try_combine(&other, SelectionCombineMode::Add));
        assert_eq!(sel.mask(), &[255, 100, 200, 255, 100]);
    }

    #[test]
    fn combine_subtract_scales_by_inverse_coverage() {
        let mut sel = mask(&[255, 128, 128, 0, 64]);
        let other = mask(&[128, 0, 255, 255, 128]);
        assert!(sel.try_combine(&other, SelectionCombineMode::Subtract));
        // 255*(1-128/255)=127; 128*(1-0)=128; 128*0=0; 0; 64*(1-128/255)=32
        assert_eq!(sel.mask(), &[127, 128, 0, 0, 32]);
        // Subtracting a full mask clears the selection.
        let mut full = Selection::full(3, 3);
        assert!(full.try_combine(&Selection::full(3, 3), SelectionCombineMode::Subtract));
        assert!(full.is_empty());
    }

    #[test]
    fn combine_intersect_multiplies_coverage() {
        let mut sel = mask(&[255, 255, 128, 0, 200]);
        let other = mask(&[128, 0, 128, 255, 64]);
        assert!(sel.try_combine(&other, SelectionCombineMode::Intersect));
        // round(255*128/255)=128; 0; round(128*128/255)=64; 0; round(200*64/255)=50
        assert_eq!(sel.mask(), &[128, 0, 64, 0, 50]);
        // Intersecting with a full mask is the identity.
        let mut sel = mask(&[10, 200, 255]);
        assert!(sel.try_combine(&Selection::full(3, 1), SelectionCombineMode::Intersect));
        assert_eq!(sel.mask(), &[10, 200, 255]);
    }

    #[test]
    fn combine_xor_is_a_plus_b_minus_2ab() {
        let mut sel = mask(&[255, 255, 128, 128, 0, 200]);
        let other = mask(&[255, 0, 128, 64, 255, 100]);
        assert!(sel.try_combine(&other, SelectionCombineMode::Xor));
        // 255+255-2*255=0; 255+0-0=255; 128+128-2*64=128;
        // 128+64-2*32=128; 0+255-0=255; 200+100-2*78=144
        assert_eq!(sel.mask(), &[0, 255, 128, 128, 255, 144]);
        // On soft coverage Xor follows the formula (not a binary truth table):
        // it is the complement where the other mask is fully selected.
        let mut sel = mask(&[1, 77, 128, 255]);
        assert!(sel.try_combine(&Selection::full(4, 1), SelectionCombineMode::Xor));
        assert_eq!(sel.mask(), &[254, 178, 127, 0]);
    }

    #[test]
    fn combine_aa_edges_matches_the_formulas() {
        // Ellipse has partial coverage on its rim; combine with a rectangle and
        // verify every pixel equals the documented formula, not a binarisation.
        let ellipse = Selection::ellipse(16, 16, Rect::new(0, 0, 16, 16));
        let rect = Selection::rectangle(16, 16, Rect::new(8, 0, 8, 16));
        assert!(
            ellipse.mask().iter().any(|&v| v > 0 && v < 255),
            "test needs anti-aliased coverage"
        );
        for mode in [
            SelectionCombineMode::Add,
            SelectionCombineMode::Subtract,
            SelectionCombineMode::Intersect,
            SelectionCombineMode::Xor,
        ] {
            let out = ellipse.combined(&rect, mode).expect("same dimensions");
            for index in 0..ellipse.mask().len() {
                let a = ellipse.mask()[index];
                let b = rect.mask()[index];
                let expected = match mode {
                    SelectionCombineMode::Add => a.max(b),
                    SelectionCombineMode::Subtract => {
                        (((u32::from(a) * u32::from(255 - b)) + 127) / 255) as u8
                    }
                    SelectionCombineMode::Intersect => {
                        (((u32::from(a) * u32::from(b)) + 127) / 255) as u8
                    }
                    SelectionCombineMode::Xor => {
                        let ab = (((u32::from(a) * u32::from(b)) + 127) / 255) as u16;
                        (u16::from(a) + u16::from(b))
                            .saturating_sub(2 * ab)
                            .min(255) as u8
                    }
                    SelectionCombineMode::Replace => b,
                };
                assert_eq!(out.mask()[index], expected, "mode {mode:?} index {index}");
            }
        }
    }

    #[test]
    fn combine_dimension_mismatch_is_rejected_without_changes() {
        let mut sel = Selection::rectangle(4, 4, Rect::new(1, 1, 2, 2));
        let before = sel.clone();
        let other = Selection::full(3, 4);
        // Contract `combine` is infallible: it silently ignores the mismatch.
        sel.combine(&other, SelectionCombineMode::Add);
        assert_eq!(sel, before);
        assert!(!sel.try_combine(&other, SelectionCombineMode::Add));
        assert_eq!(sel, before);
        assert!(sel.combined(&other, SelectionCombineMode::Add).is_none());
    }

    #[test]
    fn combine_zero_sized_masks() {
        let mut sel = Selection::empty(0, 0);
        assert!(sel.try_combine(&Selection::empty(0, 0), SelectionCombineMode::Xor));
        assert!(sel.is_empty());
        assert!(
            sel.combined(&Selection::empty(0, 0), SelectionCombineMode::Replace)
                .is_some()
        );
        // Different zero-sized dimensions still mismatch.
        assert!(!sel.try_combine(&Selection::empty(0, 1), SelectionCombineMode::Replace));
    }
    // -----------------------------------------------------------------------
    // Feather
    // -----------------------------------------------------------------------

    #[test]
    fn feather_zero_radius_and_nan_are_byte_exact_identity() {
        let sel = Selection::ellipse(12, 9, Rect::new(1, 1, 9, 6));
        assert_eq!(sel.feather(0.0), sel);
        assert_eq!(sel.feather(f32::NAN), sel);
        assert_eq!(sel.feather(-3.0), sel);
        // Radius below 0.5 rounds to an integer kernel of 0.
        assert_eq!(sel.feather(0.4), sel);
    }

    #[test]
    fn feather_impulse_matches_the_gaussian_kernel() {
        let mut sel = Selection::empty(7, 7);
        assert!(sel.set_coverage(Point::new(3, 3), 255));
        let original = sel.clone();
        let out = sel.feather(1.0);
        let kernel = crate::effects::gaussian_kernel(1.0);
        let expected = |dx: i32, dy: i32| {
            (255.0 * kernel[dx.unsigned_abs() as usize] * kernel[dy.unsigned_abs() as usize])
                .round() as u8
        };
        assert_eq!(out.coverage(Point::new(3, 3)), expected(0, 0));
        assert_eq!(out.coverage(Point::new(4, 3)), expected(1, 0));
        assert_eq!(out.coverage(Point::new(2, 3)), expected(1, 0));
        assert_eq!(out.coverage(Point::new(3, 4)), expected(0, 1));
        assert_eq!(out.coverage(Point::new(4, 4)), expected(1, 1));
        assert_eq!(out.coverage(Point::new(5, 3)), 0);
        assert_eq!(out.coverage(Point::new(0, 0)), 0);
        // Symmetry around the impulse.
        assert_eq!(
            out.coverage(Point::new(2, 3)),
            out.coverage(Point::new(4, 3))
        );
        assert_eq!(
            out.coverage(Point::new(3, 2)),
            out.coverage(Point::new(3, 4))
        );
        // The receiver is unchanged and the impulse keeps its mass.
        assert_eq!(sel, original);
        let total: u32 = (0..7)
            .flat_map(|y| (0..7).map(move |x| (x, y)))
            .map(|(x, y)| u32::from(out.coverage(Point::new(x, y))))
            .sum();
        assert!((250..=260).contains(&total), "impulse mass {total}");
    }

    #[test]
    fn feather_softens_a_hard_edge_and_keeps_the_interior() {
        let sel = Selection::rectangle(21, 21, Rect::new(3, 3, 15, 15));
        let out = sel.feather(2.0);
        // Far inside: still fully selected.
        assert_eq!(out.coverage(Point::new(10, 10)), 255);
        // Just inside the edge: softened below 255 and above 0.
        let edge = out.coverage(Point::new(3, 10));
        assert!(edge > 100 && edge < 255, "edge coverage {edge}");
        // Just outside: partial coverage (feather bleeds outward).
        let outside = out.coverage(Point::new(2, 10));
        assert!(outside > 0 && outside < 255, "outside coverage {outside}");
        // Far outside stays empty.
        assert_eq!(out.coverage(Point::new(0, 0)), 0);
        // Feathering creates genuinely soft values (not just 0/255).
        assert!(
            out.mask().iter().any(|&v| v > 0 && v < 255),
            "feather must produce intermediate coverage"
        );
        // Pixels at least the kernel radius away from the edge stay binary.
        for (x, y) in [(5, 5), (15, 15), (5, 15), (15, 5), (10, 10)] {
            assert_eq!(out.coverage(Point::new(x, y)), 255, "interior ({x},{y})");
        }
    }

    #[test]
    fn feather_radius_is_clamped_and_empty_masks_are_safe() {
        let sel = Selection::rectangle(9, 9, Rect::new(2, 2, 5, 5));
        assert_eq!(sel.feather(100.0), sel.feather(64.0));
        let empty = Selection::empty(0, 0);
        assert_eq!(empty.feather(5.0), empty);
        let mut empty_mask = Selection::empty(6, 6);
        assert!(empty_mask.feather(3.0).is_empty());
        empty_mask.set_coverage(Point::new(1, 1), 10);
        // Tiny sparse masks stay bounded (dimensions preserved, no panic).
        let sparse = empty_mask.feather(64.0);
        assert_eq!((sparse.width(), sparse.height()), (6, 6));
    }

    // -----------------------------------------------------------------------
    // Magic wand
    // -----------------------------------------------------------------------

    fn wand_surface(width: u32, height: u32, colors: &[Rgba8]) -> Surface {
        Surface::from_pixels(width, height, colors.to_vec()).expect("valid surface")
    }

    const WAND_RED: Rgba8 = Rgba8::new(255, 0, 0, 255);
    const WAND_BLUE: Rgba8 = Rgba8::new(0, 0, 255, 255);

    #[test]
    fn magic_wand_contiguous_selects_only_the_connected_region() {
        // 4x2: left half red, right half blue.
        let surface = wand_surface(
            4,
            2,
            &[
                WAND_RED, WAND_RED, WAND_BLUE, WAND_BLUE, WAND_RED, WAND_RED, WAND_BLUE, WAND_BLUE,
            ],
        );
        let sel = magic_wand(&surface, Point::new(0, 0), 0, MagicWandOptions::Contiguous);
        assert_eq!(sel.pixel_count(), 4);
        assert_eq!(sel.bounds(), Some(Rect::new(0, 0, 2, 2)));
        assert_eq!(sel.coverage(Point::new(1, 1)), 255);
        assert_eq!(sel.coverage(Point::new(2, 0)), 0);

        // Global finds every red pixel even if it were disconnected.
        let global = magic_wand(&surface, Point::new(0, 0), 0, MagicWandOptions::Global);
        assert_eq!(global.pixel_count(), 4);
    }

    #[test]
    fn magic_wand_global_selects_scattered_matches() {
        // Checkerboard: red cells are only diagonally adjacent.
        let colors: Vec<Rgba8> = (0..16)
            .map(|i| {
                if (i % 2 + i / 4) % 2 == 0 {
                    WAND_RED
                } else {
                    WAND_BLUE
                }
            })
            .collect();
        let surface = wand_surface(4, 4, &colors);
        let global = magic_wand(&surface, Point::new(0, 0), 0, MagicWandOptions::Global);
        assert_eq!(global.pixel_count(), 8);
        let contiguous = magic_wand(&surface, Point::new(0, 0), 0, MagicWandOptions::Contiguous);
        assert_eq!(
            contiguous.pixel_count(),
            1,
            "4-neighbour fill cannot cross diagonals"
        );
        assert_eq!(contiguous.coverage(Point::new(0, 0)), 255);
    }

    #[test]
    fn magic_wand_contiguous_uses_4_neighbours() {
        // Centre red, orthogonal neighbours blue, diagonal neighbours red.
        let mut colors = vec![WAND_BLUE; 9];
        colors[4] = WAND_RED;
        for corner in [0usize, 2, 6, 8] {
            colors[corner] = WAND_RED;
        }
        let surface = wand_surface(3, 3, &colors);
        let contiguous = magic_wand(&surface, Point::new(1, 1), 0, MagicWandOptions::Contiguous);
        assert_eq!(contiguous.pixel_count(), 1);
        let global = magic_wand(&surface, Point::new(1, 1), 0, MagicWandOptions::Global);
        assert_eq!(global.pixel_count(), 5);
    }

    #[test]
    fn magic_wand_tolerance_is_max_per_channel_distance() {
        let surface = wand_surface(
            1,
            4,
            &[
                Rgba8::opaque(100, 100, 100),
                Rgba8::opaque(105, 100, 100),
                Rgba8::opaque(110, 100, 100),
                Rgba8::opaque(120, 100, 100),
            ],
        );
        let tol9 = magic_wand(&surface, Point::new(0, 0), 9, MagicWandOptions::Global);
        assert_eq!(
            tol9.pixel_count(),
            2,
            "diff 10 must be rejected at tolerance 9"
        );
        let tol10 = magic_wand(&surface, Point::new(0, 0), 10, MagicWandOptions::Global);
        assert_eq!(tol10.pixel_count(), 3);
        let tol255 = magic_wand(&surface, Point::new(0, 0), 255, MagicWandOptions::Global);
        assert_eq!(tol255.pixel_count(), 4);

        // Alpha counts as a channel.
        let alpha_surface = wand_surface(
            1,
            2,
            &[Rgba8::new(10, 20, 30, 200), Rgba8::new(10, 20, 30, 205)],
        );
        let tol4 = magic_wand(
            &alpha_surface,
            Point::new(0, 0),
            4,
            MagicWandOptions::Global,
        );
        assert_eq!(tol4.pixel_count(), 1);
        let tol5 = magic_wand(
            &alpha_surface,
            Point::new(0, 0),
            5,
            MagicWandOptions::Global,
        );
        assert_eq!(tol5.pixel_count(), 2);
    }

    #[test]
    fn magic_wand_handles_edges_and_degenerate_inputs() {
        let surface = wand_surface(3, 3, &[WAND_RED; 9]);
        // Seed at the corner still fills the whole uniform surface.
        let sel = magic_wand(&surface, Point::new(0, 0), 0, MagicWandOptions::Contiguous);
        assert_eq!(sel.pixel_count(), 9);
        assert_eq!(sel.bounds(), Some(Rect::new(0, 0, 3, 3)));

        // Out-of-range seeds and empty surfaces give empty selections.
        for seed in [
            Point::new(-1, 0),
            Point::new(0, -1),
            Point::new(3, 0),
            Point::new(0, 3),
        ] {
            assert!(
                magic_wand(&surface, seed, 0, MagicWandOptions::Contiguous).is_empty(),
                "seed {seed:?} must be rejected"
            );
        }
        let empty = Surface::transparent(0, 0);
        assert!(magic_wand(&empty, Point::ZERO, 0, MagicWandOptions::Global).is_empty());
        let empty_row = Surface::transparent(0, 5);
        assert!(magic_wand(&empty_row, Point::ZERO, 0, MagicWandOptions::Contiguous).is_empty());
    }

    #[test]
    fn magic_wand_options_metadata_and_serde() {
        assert_eq!(MagicWandOptions::default(), MagicWandOptions::Contiguous);
        assert_eq!(MagicWandOptions::COUNT, MagicWandOptions::ALL.len());
        assert_eq!(MagicWandOptions::COUNT, 2);
        assert_eq!(MagicWandOptions::Contiguous.label(), "Contiguous");
        assert_eq!(MagicWandOptions::Global.label(), "Global");
        assert_eq!(format!("{}", MagicWandOptions::Global), "Global");
        for options in MagicWandOptions::ALL {
            let json = serde_json::to_string(&options).unwrap();
            assert_eq!(
                serde_json::from_str::<MagicWandOptions>(&json).unwrap(),
                options
            );
        }
        assert_eq!(
            serde_json::to_string(&MagicWandOptions::Contiguous).unwrap(),
            "\"contiguous\""
        );
    }
    // -----------------------------------------------------------------------
    // Boundary segments
    // -----------------------------------------------------------------------

    fn edge_key([a, b]: [Point; 2]) -> ((i32, i32), (i32, i32)) {
        let (a, b) = ((a.x, a.y), (b.x, b.y));
        if a <= b { (a, b) } else { (b, a) }
    }

    fn edge_set(segments: &[[Point; 2]]) -> std::collections::HashSet<((i32, i32), (i32, i32))> {
        segments.iter().map(|segment| edge_key(*segment)).collect()
    }

    fn mask_of(width: u32, height: u32, values: &[u8]) -> Selection {
        Selection::from_mask(width, height, values.to_vec()).expect("valid mask")
    }

    #[test]
    fn boundary_segments_single_pixel() {
        let mut sel = Selection::empty(5, 4);
        assert!(sel.set_coverage(Point::new(2, 2), 255));
        let segments = sel.boundary_segments(128);
        assert_eq!(segments.len(), 4);
        let expected: std::collections::HashSet<_> = [
            ((2, 2), (3, 2)),
            ((2, 3), (3, 3)),
            ((2, 2), (2, 3)),
            ((3, 2), (3, 3)),
        ]
        .into_iter()
        .collect();
        assert_eq!(edge_set(&segments), expected);
        // Every edge is a unit axis-aligned segment.
        for [a, b] in &segments {
            assert_eq!((a.x - b.x).abs() + (a.y - b.y).abs(), 1);
        }
    }

    #[test]
    fn boundary_segments_rectangle_is_its_perimeter() {
        let sel = Selection::rectangle(6, 5, Rect::new(1, 1, 3, 2));
        let segments = sel.boundary_segments(128);
        // 3x2 rectangle -> 2*(3+2) = 10 unit edges.
        assert_eq!(segments.len(), 10);
        let set = edge_set(&segments);
        assert_eq!(set.len(), segments.len(), "no duplicate edges");
        // Top and bottom rows.
        for x in 1..4 {
            assert!(set.contains(&((x, 1), (x + 1, 1))), "top edge at x={x}");
            assert!(set.contains(&((x, 3), (x + 1, 3))), "bottom edge at x={x}");
        }
        // Left and right columns.
        for y in 1..3 {
            assert!(set.contains(&((1, y), (1, y + 1))), "left edge at y={y}");
            assert!(set.contains(&((4, y), (4, y + 1))), "right edge at y={y}");
        }
        // Interior edges are not emitted.
        assert!(!set.contains(&((2, 1), (2, 2))));
        assert!(!set.contains(&((3, 3), (3, 4))));
        // Coordinates stay in 0..=width / 0..=height.
        for [a, b] in &segments {
            for point in [a, b] {
                assert!((0..=6).contains(&point.x) && (0..=5).contains(&point.y));
            }
        }
    }

    #[test]
    fn boundary_segments_merge_adjacent_pixels() {
        // Two horizontally adjacent selected pixels share their inner edge.
        let domino = mask_of(4, 1, &[0, 255, 255, 0]);
        let segments = domino.boundary_segments(128);
        assert_eq!(segments.len(), 6, "perimeter of a 2x1 block");
        let set = edge_set(&segments);
        assert!(!set.contains(&((2, 0), (2, 1))), "inner edge omitted");
        // Full 2x2 block: perimeter 8, no interior edges.
        let block = mask_of(2, 2, &[255, 255, 255, 255]);
        let segments = block.boundary_segments(1);
        assert_eq!(segments.len(), 8);
        assert!(!edge_set(&segments).contains(&((1, 0), (1, 1))));
        // Diagonal neighbours only touch at a corner: 8 separate edges.
        let diagonal = mask_of(2, 2, &[255, 0, 0, 255]);
        assert_eq!(diagonal.boundary_segments(1).len(), 8);
    }

    #[test]
    fn boundary_segments_threshold_and_empty_selection() {
        // One row: coverage 255, 128, 64, 0.
        let sel = mask_of(4, 1, &[255, 128, 64, 0]);
        // threshold 0 -> pixels 0..2 selected (coverage > 0) -> 3x1 block: 8 edges.
        assert_eq!(sel.boundary_segments(0).len(), 8);
        // threshold 128 -> 2x1 block: 6 edges.
        assert_eq!(sel.boundary_segments(128).len(), 6);
        // threshold 129 -> only the 255 pixel: 4 edges.
        assert_eq!(sel.boundary_segments(129).len(), 4);
        // threshold 255 -> only the 255 pixel: 4 edges.
        assert_eq!(sel.boundary_segments(255).len(), 4);
        // Completely empty selections are empty for every threshold.
        let empty = Selection::empty(5, 4);
        for threshold in [0u8, 1, 64, 128, 254, 255] {
            assert!(
                empty.boundary_segments(threshold).is_empty(),
                "threshold {threshold}"
            );
        }
        // A coverage of 1 is selected at threshold 0 and 1, but not at 2.
        let faint = mask_of(3, 1, &[0, 1, 0]);
        assert_eq!(faint.boundary_segments(0).len(), 4);
        assert_eq!(faint.boundary_segments(1).len(), 4);
        assert!(faint.boundary_segments(2).is_empty());
    }

    #[test]
    fn boundary_segments_ellipse_forms_closed_loops() {
        let sel = Selection::ellipse(20, 14, Rect::new(2, 1, 16, 12));
        let segments = sel.boundary_segments(128);
        assert!(!segments.is_empty());
        for [a, b] in &segments {
            assert_eq!((a.x - b.x).abs() + (a.y - b.y).abs(), 1, "unit edge");
            for point in [a, b] {
                assert!((0..=20).contains(&point.x), "x bound {point:?}");
                assert!((0..=14).contains(&point.y), "y bound {point:?}");
            }
        }
        // The boundary of a pixel region is a union of closed loops: every
        // vertex is used an even number of times.
        let mut degrees = std::collections::HashMap::new();
        for [a, b] in &segments {
            *degrees.entry((a.x, a.y)).or_insert(0u32) += 1;
            *degrees.entry((b.x, b.y)).or_insert(0u32) += 1;
        }
        for (vertex, degree) in degrees {
            assert_eq!(degree % 2, 0, "odd degree at {vertex:?}");
        }
        // No edge appears twice.
        assert_eq!(edge_set(&segments).len(), segments.len());
        // Thresholds across the whole range never panic.
        for threshold in 0..=255u8 {
            let _ = sel.boundary_segments(threshold);
        }
    }

    #[test]
    fn boundary_segments_lasso_triangle_and_magic_wand() {
        // Lasso triangle.
        let triangle = Selection::from_polygon(
            12,
            10,
            &[Point::new(1, 1), Point::new(10, 1), Point::new(1, 8)],
        );
        let segments = triangle.boundary_segments(128);
        assert!(!segments.is_empty());
        for [a, b] in &segments {
            assert_eq!((a.x - b.x).abs() + (a.y - b.y).abs(), 1);
            for point in [a, b] {
                assert!((0..=12).contains(&point.x) && (0..=10).contains(&point.y));
            }
        }
        // Magic wand on a white rectangle over black.
        let mut surface = Surface::new(10, 10, Rgba8::BLACK);
        for y in 2..6 {
            for x in 2..6 {
                surface.set(Point::new(x, y), Rgba8::WHITE);
            }
        }
        let selection = crate::magic_wand(&surface, Point::new(3, 3), 0, MagicWandOptions::Global);
        let segments = selection.boundary_segments(128);
        // 4x4 white rectangle -> perimeter 16.
        assert_eq!(segments.len(), 16);
        let set = edge_set(&segments);
        assert!(set.contains(&((2, 2), (3, 2))));
        assert!(set.contains(&((5, 6), (6, 6))), "bottom-right edge");
        assert!(!set.contains(&((3, 2), (3, 3))), "inner edges omitted");
    }

    #[test]
    fn boundary_segments_zero_sizes_and_degenerate_masks() {
        for (width, height) in [(0u32, 0u32), (0, 3), (3, 0)] {
            let sel = Selection::empty(width, height);
            for threshold in [0u8, 128, 255] {
                assert!(
                    sel.boundary_segments(threshold).is_empty(),
                    "{width}x{height} threshold {threshold}"
                );
            }
        }
        // Full-surface selection: only the outer border remains.
        let full = Selection::full(4, 3);
        let segments = full.boundary_segments(255);
        // Perimeter 2*(4+3) = 14 edges.
        assert_eq!(segments.len(), 14);
        // The row-major order is deterministic.
        assert_eq!(full.boundary_segments(128), segments);
    }

    // -----------------------------------------------------------------------
    // Translation
    // -----------------------------------------------------------------------

    #[test]
    fn translate_moves_the_mask_in_every_direction() {
        let sel = Selection::rectangle(6, 5, Rect::new(1, 1, 2, 2));
        let right = sel.translate(2, 0);
        assert_eq!(right.bounds(), Some(Rect::new(3, 1, 2, 2)));
        let left = sel.translate(-1, 0);
        assert_eq!(left.bounds(), Some(Rect::new(0, 1, 2, 2)));
        let down = sel.translate(0, 2);
        assert_eq!(down.bounds(), Some(Rect::new(1, 3, 2, 2)));
        let up = sel.translate(0, -1);
        assert_eq!(up.bounds(), Some(Rect::new(1, 0, 2, 2)));
        let diagonal = sel.translate(3, -2);
        // Vertically clipped: only the row that stays on the mask survives.
        assert_eq!(diagonal.bounds(), Some(Rect::new(4, 0, 2, 1)));
        assert_eq!((diagonal.width(), diagonal.height()), (6, 5));
        // Exact per-pixel copy semantics (including soft coverage).
        let source = Selection::from_mask(5, 2, vec![0, 1, 128, 255, 200, 10, 20, 30, 40, 50])
            .expect("valid 5x2 mask");
        let moved = source.translate(0, 1);
        for y in 0..2 {
            for x in 0..5 {
                let expected = if y == 1 {
                    source.coverage(Point::new(x, 0))
                } else {
                    0
                };
                assert_eq!(moved.coverage(Point::new(x, y)), expected, "({x},{y})");
            }
        }
        // Receiver unchanged.
        assert_eq!(sel.bounds(), Some(Rect::new(1, 1, 2, 2)));
    }

    #[test]
    fn translate_zero_is_identity_and_clips_outside() {
        let sel = Selection::ellipse(9, 7, Rect::new(1, 1, 7, 5));
        assert_eq!(sel.translate(0, 0), sel, "zero offset is the identity");
        // Moving completely out of the mask yields an empty selection of the
        // same dimensions.
        for (dx, dy) in [(100, 0), (-100, 0), (0, 100), (0, -100)] {
            let moved = sel.translate(dx, dy);
            assert_eq!(moved.bounds(), None, "offset ({dx},{dy})");
            assert_eq!((moved.width(), moved.height()), (9, 7));
        }
        // Partial clipping: a full mask shifted right loses the last column.
        let full = Selection::full(5, 3);
        let shifted = full.translate(1, 0);
        assert_eq!(shifted.coverage(Point::new(0, 0)), 0);
        for x in 1..5 {
            assert_eq!(shifted.coverage(Point::new(x, 0)), 255, "x={x}");
        }
        assert_eq!(shifted.bounds(), Some(Rect::new(1, 0, 4, 3)));
        // Empty masks stay empty.
        let empty = Selection::empty(4, 4);
        assert_eq!(empty.translate(2, 2), empty);
        // Extreme offsets never panic/overflow.
        for (dx, dy) in [
            (i32::MIN, i32::MIN),
            (i32::MAX, i32::MAX),
            (i32::MIN, i32::MAX),
        ] {
            let moved = sel.translate(dx, dy);
            assert_eq!((moved.width(), moved.height()), (9, 7));
            assert_eq!(moved.bounds(), None);
        }
        // Zero-sized selections translate without panicking.
        for (width, height) in [(0u32, 0u32), (0, 3), (3, 0)] {
            let empty = Selection::empty(width, height);
            assert_eq!(empty.translate(5, -5), empty);
        }
    }

    // -----------------------------------------------------------------------
    // Scale/rotate transform
    // -----------------------------------------------------------------------

    fn single_pixel_selection(width: u32, height: u32, x: i32, y: i32, value: u8) -> Selection {
        let mut selection = Selection::empty(width, height);
        assert!(selection.set_coverage(Point::new(x, y), value));
        selection
    }

    fn coverage_pixels(selection: &Selection) -> Vec<(Point, u8)> {
        let mut pixels = Vec::new();
        for y in 0..selection.height() as i32 {
            for x in 0..selection.width() as i32 {
                let point = Point::new(x, y);
                let coverage = selection.coverage(point);
                if coverage > 0 {
                    pixels.push((point, coverage));
                }
            }
        }
        pixels
    }

    #[test]
    fn transformed_identity_angles_and_soft_coverage() {
        let soft = mask(&[0, 1, 128, 255, 200]);
        // scale 1 / angle 0 is the exact identity for any size (including odd
        // dimensions and soft coverage).
        assert_eq!(soft.transformed(1.0, 1.0, 0.0), soft);
        assert_eq!(soft.transformed(1.0, 1.0, 360.0), soft);
        assert_eq!(soft.transformed(1.0, 1.0, -360.0), soft);
        assert_eq!(soft.transformed(f32::NAN, f32::NAN, 0.0), soft);
        // Angles are normalized modulo 360.
        let section = Selection::rectangle(9, 7, Rect::new(2, 1, 4, 3));
        assert_eq!(
            section.transformed(1.0, 1.0, 90.0),
            section.transformed(1.0, 1.0, 450.0)
        );
        assert_eq!(
            section.transformed(1.0, 1.0, -90.0),
            section.transformed(1.0, 1.0, 270.0)
        );
        // The centre pixel of an even-sized mask is a fixed point.
        let centre = single_pixel_selection(4, 4, 2, 2, 255);
        for (scale_x, scale_y, angle) in [
            (2.0f32, 2.0f32, 0.0f32),
            (0.5, 0.5, 0.0),
            (1.0, 1.0, 90.0),
            (3.0, 0.5, 45.0),
        ] {
            assert_eq!(
                centre
                    .transformed(scale_x, scale_y, angle)
                    .coverage(Point::new(2, 2)),
                255,
                "centre scale {scale_x}/{scale_y} angle {angle}"
            );
        }
        // 1x1 and zero-sized selections.
        let single = single_pixel_selection(1, 1, 0, 0, 77);
        assert_eq!(
            single.transformed(1.0, 1.0, 0.0).coverage(Point::new(0, 0)),
            77
        );
        assert_eq!(
            single.transformed(2.0, 2.0, 0.0).coverage(Point::new(0, 0)),
            77
        );
        // Rotating the single pixel around (0.5, 0.5) maps it out of the mask.
        assert_eq!(
            single
                .transformed(1.0, 1.0, 90.0)
                .coverage(Point::new(0, 0)),
            0
        );
        for (width, height) in [(0u32, 0u32), (0, 3), (3, 0)] {
            let empty = Selection::empty(width, height);
            let transformed = empty.transformed(2.0, 2.0, 45.0);
            assert_eq!((transformed.width(), transformed.height()), (width, height));
            assert!(transformed.mask().iter().all(|value| *value == 0));
        }
    }

    #[test]
    fn transformed_scale_uses_nearest_half_away_rounding() {
        // 4x4 mask with a single pixel at (2,2); centre = (2,2).
        let selection = single_pixel_selection(4, 4, 2, 2, 255);
        // scale 2: destination x/y in {1,2} invert to 1.5/2.0 -> round -> 2.
        let scaled = selection.transformed(2.0, 2.0, 0.0);
        let painted = coverage_pixels(&scaled);
        assert_eq!(
            painted,
            vec![
                (Point::new(1, 1), 255),
                (Point::new(2, 1), 255),
                (Point::new(1, 2), 255),
                (Point::new(2, 2), 255)
            ]
        );
        // scale 1/2 keeps a single pixel at the centre.
        let shrunk = selection.transformed(0.5, 0.5, 0.0);
        assert_eq!(coverage_pixels(&shrunk), vec![(Point::new(2, 2), 255)]);
        // Non-uniform scale: only the x axis doubles.
        let wide = selection.transformed(2.0, 1.0, 0.0);
        assert_eq!(
            coverage_pixels(&wide),
            vec![(Point::new(1, 2), 255), (Point::new(2, 2), 255)]
        );
        // Full masks stay full when zoomed in; zooming out clips the corners.
        let full = Selection::full(6, 4);
        assert_eq!(full.transformed(2.0, 2.0, 0.0), full);
        let shrunk = full.transformed(0.5, 0.5, 0.0);
        assert!(shrunk.coverage(Point::new(0, 0)) == 0);
        assert!(shrunk.coverage(Point::new(5, 3)) == 0);
        assert!(shrunk.bounds().is_some());
    }

    #[test]
    fn transformed_rotation_90_180_and_coverage_copy() {
        // 5x5 mask (centre 2.5) with a soft pixel right of the centre.
        let selection = single_pixel_selection(5, 5, 3, 2, 128);
        // angle 90: dst (x,y) <- src (y, 5-x); the pixel (3,2) appears at (3,3).
        let rotated = selection.transformed(1.0, 1.0, 90.0);
        assert_eq!(
            coverage_pixels(&rotated),
            vec![(Point::new(3, 3), 128)],
            "90 degree rotation copies coverage"
        );
        // 180 degrees: (x,y) <- (5-x,5-y) -> (3,2) moves to (2,3).
        let rotated = selection.transformed(1.0, 1.0, 180.0);
        assert_eq!(coverage_pixels(&rotated), vec![(Point::new(2, 3), 128)]);
        // Two 90-degree rotations equal one 180-degree rotation for an interior
        // block (no intermediate clipping).
        let block = Selection::rectangle(5, 5, Rect::new(1, 1, 3, 3));
        assert_eq!(
            block
                .transformed(1.0, 1.0, 90.0)
                .transformed(1.0, 1.0, 90.0),
            block.transformed(1.0, 1.0, 180.0)
        );
        // Soft coverage values are copied unchanged (no interpolation).
        let mut soft = Selection::empty(7, 7);
        for (point, value) in [
            (Point::new(1, 2), 1),
            (Point::new(2, 2), 128),
            (Point::new(3, 2), 255),
        ] {
            assert!(soft.set_coverage(point, value));
        }
        let transformed = soft.transformed(1.0, 1.0, 90.0);
        assert_eq!(
            coverage_pixels(&transformed)
                .into_iter()
                .map(|(_, value)| value)
                .collect::<Vec<_>>(),
            vec![1, 128, 255]
        );
    }

    #[test]
    fn transformed_clamps_bounds_and_matches_a_reference() {
        // Scale clamps and NaN defaults.
        let selection = Selection::rectangle(9, 7, Rect::new(2, 1, 4, 3));
        assert_eq!(
            selection.transformed(0.0, 0.0, 0.0),
            selection.transformed(0.05, 0.05, 0.0)
        );
        assert_eq!(
            selection.transformed(1000.0, -5.0, 0.0),
            selection.transformed(20.0, 0.05, 0.0)
        );
        assert_eq!(
            selection.transformed(f32::NAN, f32::NAN, 0.0),
            selection.transformed(1.0, 1.0, 0.0)
        );
        // Non-finite angles are treated as 0.
        assert_eq!(
            selection.transformed(1.0, 1.0, f32::NAN),
            selection.transformed(1.0, 1.0, 0.0)
        );
        // Independent reference mirror over several transforms.
        let mut soft = Selection::empty(11, 9);
        for y in 0..9 {
            for x in 0..11 {
                let value = ((x * 37 + y * 53) % 256) as u8;
                assert!(soft.set_coverage(Point::new(x, y), value));
            }
        }
        for (scale_x, scale_y, angle) in [
            (1.0f32, 1.0f32, 0.0f32),
            (2.0, 2.0, 0.0),
            (0.5, 0.75, 0.0),
            (1.0, 1.0, 90.0),
            (1.5, 0.5, 30.0),
            (4.0, 4.0, 180.0),
            (0.1, 3.0, -45.0),
        ] {
            let actual = soft.transformed(scale_x, scale_y, angle);
            let reference = reference_selection_transform(&soft, scale_x, scale_y, angle);
            assert_eq!(actual, reference, "transform {scale_x}/{scale_y}/{angle}");
            // Every nonzero output value is a copied source coverage value.
            for (_, value) in coverage_pixels(&actual) {
                assert!(soft.mask().contains(&value), "coverage {value} copied");
            }
        }
        // All output pixels stay inside the mask and keep the dimensions.
        let out = soft.transformed(3.0, 0.5, 123.0);
        assert_eq!((out.width(), out.height()), (11, 9));
        for (point, _) in coverage_pixels(&out) {
            assert!((0..11).contains(&point.x) && (0..9).contains(&point.y));
        }
    }

    /// Independent inverse-mapping reference for the selection transform.
    fn reference_selection_transform(
        selection: &Selection,
        scale_x: f32,
        scale_y: f32,
        angle_degrees: f32,
    ) -> Selection {
        let scale_x = sanitize_selection_transform_scale(scale_x);
        let scale_y = sanitize_selection_transform_scale(scale_y);
        let mut out = Selection::empty(selection.width(), selection.height());
        let width = selection.width() as f32;
        let height = selection.height() as f32;
        let centre_x = width / 2.0;
        let centre_y = height / 2.0;
        let angle = if angle_degrees.is_finite() {
            angle_degrees.rem_euclid(360.0)
        } else {
            0.0
        };
        let (sin, cos) = angle.to_radians().sin_cos();
        for y in 0..selection.height() {
            for x in 0..selection.width() {
                let offset_x = (x as f32 - centre_x) / scale_x;
                let offset_y = (y as f32 - centre_y) / scale_y;
                let source_x = (offset_x * cos + offset_y * sin + centre_x).round();
                let source_y = (-offset_x * sin + offset_y * cos + centre_y).round();
                if source_x < 0.0 || source_y < 0.0 || source_x >= width || source_y >= height {
                    continue;
                }
                let value = selection.coverage(Point::new(source_x as i32, source_y as i32));
                assert!(out.set_coverage(Point::new(x as i32, y as i32), value));
            }
        }
        out
    }
}
