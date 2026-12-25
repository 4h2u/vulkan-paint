//! Shape rasterisation helpers: filled/outlined rectangles and ellipses plus
//! stroked lines.
//!
//! All helpers paint with straight-alpha [`Rgba8`] colors using
//! `BlendMode::Normal`, multiply coverage by an optional [`Selection`] mask and
//! clip to the surface. Anti-aliasing is analytic for axis-aligned rectangles
//! (pixel/rectangle overlap) and 4x4 supersampling for ellipses; lines use an
//! analytic distance-to-segment coverage.
//!
//! Coordinate conventions:
//! * `Rect` geometry uses continuous coordinates: `(x, y)` is the top-left
//!   pixel's top-left corner, so `Rect::new(1, 1, 2, 2)` covers pixels `(1,1)`
//!   and `(2,2)` completely.
//! * `Point` endpoints of [`paint_line_shape`] address pixel centers
//!   (`pixel (x, y)` has its center at `(x + 0.5, y + 0.5)`), like the brush.
//!
//! Zero-sized surfaces/rects, huge or NaN stroke widths and out-of-bounds
//! coordinates are handled without panicking.

use serde::{Deserialize, Serialize};

use crate::{
    blend::BlendMode,
    color::Rgba8,
    geom::{Point, Rect},
    selection::Selection,
    surface::Surface,
};

/// Largest accepted stroke width; keeps pathological UI values finite.
pub const MAX_STROKE_WIDTH: f32 = 16384.0;

/// Largest accepted curve bend factor.
pub const CURVE_BEND_MAX: f32 = 2.0;
/// Minimum number of Bézier polyline segments painted by [`paint_curve_shape`].
pub const CURVE_MIN_SEGMENTS: u32 = 16;
/// Maximum number of Bézier polyline segments painted by [`paint_curve_shape`].
pub const CURVE_MAX_SEGMENTS: u32 = 256;

/// Whether a shape is solid or only its border is painted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShapeStyle {
    /// Solid interior.
    #[default]
    Filled,
    /// Border of `stroke_width` pixels.
    Outline,
}

impl ShapeStyle {
    pub const ALL: [Self; 2] = [Self::Filled, Self::Outline];

    pub const COUNT: usize = Self::ALL.len();

    pub const fn label(self) -> &'static str {
        match self {
            Self::Filled => "Filled",
            Self::Outline => "Outline",
        }
    }
}

impl std::fmt::Display for ShapeStyle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Style + stroke width for [`paint_rect`] and [`paint_ellipse`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShapeOptions {
    pub style: ShapeStyle,
    /// Outline thickness in pixels; clamped to `[1, MAX_STROKE_WIDTH]`.
    pub stroke_width: f32,
}

impl Default for ShapeOptions {
    fn default() -> Self {
        Self {
            style: ShapeStyle::Filled,
            stroke_width: 1.0,
        }
    }
}

impl ShapeOptions {
    pub const fn filled() -> Self {
        Self {
            style: ShapeStyle::Filled,
            stroke_width: 1.0,
        }
    }

    pub const fn outline(stroke_width: f32) -> Self {
        Self {
            style: ShapeStyle::Outline,
            stroke_width,
        }
    }

    /// Clamp the stroke width into `[1, MAX_STROKE_WIDTH]`; NaN -> 1,
    /// infinities saturate.
    pub fn sanitized(&self) -> Self {
        Self {
            style: self.style,
            stroke_width: sanitize_stroke_width(self.stroke_width),
        }
    }
}

/// Clamp a curve bend into `[-2, 2]`; NaN -> 0.
pub fn sanitize_curve_bend(bend: f32) -> f32 {
    if bend.is_nan() {
        0.0
    } else {
        bend.clamp(-CURVE_BEND_MAX, CURVE_BEND_MAX)
    }
}

/// Clamp a stroke width into `[1, MAX_STROKE_WIDTH]`; NaN -> 1, infinities
/// saturate.
pub fn sanitize_stroke_width(width: f32) -> f32 {
    if width.is_nan() {
        1.0
    } else {
        width.clamp(1.0, MAX_STROKE_WIDTH)
    }
}

/// Blend `color` into one pixel with `coverage` (0..=1), multiplied by the
/// selection coverage. Out-of-bounds pixels are ignored. Returns whether the
/// pixel was touched.
fn paint_pixel_slice(
    pixels: &mut [Rgba8],
    width: u32,
    selection: Option<&Selection>,
    point: Point,
    color: Rgba8,
    coverage: f32,
) -> bool {
    let coverage = coverage.clamp(0.0, 1.0);
    if coverage <= 0.0 || color.a == 0 {
        return false;
    }
    let selection_coverage = selection.map_or(1.0, |mask| f32::from(mask.coverage(point)) / 255.0);
    let effective = coverage * selection_coverage;
    if effective <= 0.0 {
        return false;
    }
    if point.x < 0 || point.y < 0 || point.x >= width as i32 {
        return false;
    }
    let index = point.y as usize * width as usize + point.x as usize;
    let Some(pixel) = pixels.get_mut(index) else {
        return false;
    };
    *pixel = crate::blend::blend_over(*pixel, color, BlendMode::Normal, effective);
    true
}

/// Coverage of pixel `(px, py)` by the axis-aligned rectangle
/// `[x0, x1] x [y0, y1]` in continuous coordinates (exact area overlap).
fn rect_pixel_coverage(px: i32, py: i32, x0: f32, y0: f32, x1: f32, y1: f32) -> f32 {
    let left = (px as f32).max(x0);
    let right = (px as f32 + 1.0).min(x1);
    let top = (py as f32).max(y0);
    let bottom = (py as f32 + 1.0).min(y1);
    if right <= left || bottom <= top {
        return 0.0;
    }
    (right - left).clamp(0.0, 1.0) * (bottom - top).clamp(0.0, 1.0)
}

/// Paint a filled or outlined rectangle.
pub fn paint_rect(
    surface: &mut Surface,
    selection: Option<&Selection>,
    rect: Rect,
    color: Rgba8,
    options: ShapeOptions,
) {
    if rect.is_empty() || surface.is_empty() {
        return;
    }
    let options = options.sanitized();
    let x0 = rect.x as f32;
    let y0 = rect.y as f32;
    let x1 = x0 + rect.width as f32;
    let y1 = y0 + rect.height as f32;
    let Some(clip) = rect.intersect(surface.bounds()) else {
        return;
    };
    let (inner_x0, inner_y0, inner_x1, inner_y1) = match options.style {
        ShapeStyle::Filled => (0.0, 0.0, -1.0, -1.0),
        ShapeStyle::Outline => {
            let inset = options.stroke_width;
            (x0 + inset, y0 + inset, x1 - inset, y1 - inset)
        }
    };
    let has_inner = inner_x1 > inner_x0 && inner_y1 > inner_y0;
    let surface_width = surface.width();
    let pixels = surface.pixels_mut();
    for py in clip.y..clip.bottom() {
        for px in clip.x..clip.right() {
            let outer = rect_pixel_coverage(px, py, x0, y0, x1, y1);
            let coverage = match options.style {
                ShapeStyle::Filled => outer,
                ShapeStyle::Outline => {
                    let inner = if has_inner {
                        rect_pixel_coverage(px, py, inner_x0, inner_y0, inner_x1, inner_y1)
                    } else {
                        0.0
                    };
                    (outer - inner).clamp(0.0, 1.0)
                }
            };
            paint_pixel_slice(
                pixels,
                surface_width,
                selection,
                Point::new(px, py),
                color,
                coverage,
            );
        }
    }
}

/// Hard cap for a rounded-rectangle corner radius.
pub const ROUNDED_RADIUS_MAX: f32 = 256.0;

/// Clamp a corner radius into `[0, ROUNDED_RADIUS_MAX]`; NaN -> 0.
pub fn sanitize_corner_radius(radius: f32) -> f32 {
    if radius.is_nan() {
        0.0
    } else {
        radius.clamp(0.0, ROUNDED_RADIUS_MAX)
    }
}

/// Coverage of pixel `(px, py)` by a rounded rectangle, sampled at the pixel
/// centre. `radius` is clamped to the half-extents so a huge radius stays a pill.
fn rounded_coverage(px: i32, py: i32, x0: f32, y0: f32, x1: f32, y1: f32, radius: f32) -> f32 {
    let hx = (x1 - x0) * 0.5;
    let hy = (y1 - y0) * 0.5;
    if hx <= 0.0 || hy <= 0.0 {
        return 0.0;
    }
    let radius = radius.min(hx).min(hy).max(0.0);
    let dx = (px as f32 + 0.5 - (x0 + x1) * 0.5).abs() - (hx - radius);
    let dy = (py as f32 + 0.5 - (y0 + y1) * 0.5).abs() - (hy - radius);
    let outside = dx.max(0.0).hypot(dy.max(0.0));
    let inside = dx.max(dy).min(0.0);
    (0.5 - (outside + inside - radius)).clamp(0.0, 1.0)
}

/// Paint a filled or outlined rounded rectangle.
///
/// `radius` 0 is a normal rectangle. Outline insets by the stroke width and
/// keeps the inner corner radius; a stroke wider than the shape fills it.
pub fn paint_rounded_rect(
    surface: &mut Surface,
    selection: Option<&Selection>,
    rect: Rect,
    color: Rgba8,
    options: ShapeOptions,
    radius: f32,
) {
    if rect.is_empty() || surface.is_empty() {
        return;
    }
    let options = options.sanitized();
    let radius = sanitize_corner_radius(radius);
    let x0 = rect.x as f32;
    let y0 = rect.y as f32;
    let x1 = x0 + rect.width as f32;
    let y1 = y0 + rect.height as f32;
    let expanded = Rect::new(
        rect.x.saturating_sub(1),
        rect.y.saturating_sub(1),
        rect.width.saturating_add(2),
        rect.height.saturating_add(2),
    );
    let Some(clip) = expanded.intersect(surface.bounds()) else {
        return;
    };
    let (inner_x0, inner_y0, inner_x1, inner_y1, inner_radius) = match options.style {
        ShapeStyle::Filled => (0.0, 0.0, -1.0, -1.0, 0.0),
        ShapeStyle::Outline => {
            let inset = options.stroke_width;
            (
                x0 + inset,
                y0 + inset,
                x1 - inset,
                y1 - inset,
                (radius - inset).max(0.0),
            )
        }
    };
    let has_inner = inner_x1 > inner_x0 && inner_y1 > inner_y0;
    let surface_width = surface.width();
    let pixels = surface.pixels_mut();
    for py in clip.y..clip.bottom() {
        for px in clip.x..clip.right() {
            let outer = rounded_coverage(px, py, x0, y0, x1, y1, radius);
            let coverage = match options.style {
                ShapeStyle::Filled => outer,
                ShapeStyle::Outline => {
                    let inner = if has_inner {
                        rounded_coverage(
                            px,
                            py,
                            inner_x0,
                            inner_y0,
                            inner_x1,
                            inner_y1,
                            inner_radius,
                        )
                    } else {
                        0.0
                    };
                    (outer - inner).clamp(0.0, 1.0)
                }
            };
            paint_pixel_slice(
                pixels,
                surface_width,
                selection,
                Point::new(px, py),
                color,
                coverage,
            );
        }
    }
}

/// Paint a filled or outlined ellipse inscribed in `rect`.
///
/// Anti-aliasing uses 4x4 supersampling per pixel. For outlines the inner
/// ellipse is the outer one shrunk by `stroke_width` on both axes. If the
/// stroke exceeds either radius the outline is empty; it never falls back to
/// a silently filled ellipse.
pub fn paint_ellipse(
    surface: &mut Surface,
    selection: Option<&Selection>,
    rect: Rect,
    color: Rgba8,
    options: ShapeOptions,
) {
    if rect.is_empty() || surface.is_empty() {
        return;
    }
    let options = options.sanitized();
    let Some(clip) = rect.intersect(surface.bounds()) else {
        return;
    };
    let center_x = rect.x as f32 + rect.width as f32 / 2.0;
    let center_y = rect.y as f32 + rect.height as f32 / 2.0;
    let radius_x = (rect.width as f32 / 2.0).max(1e-6);
    let radius_y = (rect.height as f32 / 2.0).max(1e-6);
    let filled = options.style == ShapeStyle::Filled;
    let inner = match options.style {
        ShapeStyle::Filled => None,
        ShapeStyle::Outline => {
            let inset = options.stroke_width;
            let inner_x = radius_x - inset;
            let inner_y = radius_y - inset;
            (inner_x > 0.0 && inner_y > 0.0).then_some((inner_x, inner_y))
        }
    };
    const SAMPLES: u32 = 4;
    let surface_width = surface.width();
    let pixels = surface.pixels_mut();
    for py in clip.y..clip.bottom() {
        for px in clip.x..clip.right() {
            let mut hits = 0u32;
            for sample_y in 0..SAMPLES {
                for sample_x in 0..SAMPLES {
                    let fx = px as f32 + (sample_x as f32 + 0.5) / SAMPLES as f32;
                    let fy = py as f32 + (sample_y as f32 + 0.5) / SAMPLES as f32;
                    let dx = (fx - center_x) / radius_x;
                    let dy = (fy - center_y) / radius_y;
                    if dx * dx + dy * dy > 1.0 {
                        continue;
                    }
                    let covered = if filled {
                        true
                    } else {
                        match inner {
                            None => false,
                            Some((inner_x, inner_y)) => {
                                let idx = (fx - center_x) / inner_x;
                                let idy = (fy - center_y) / inner_y;
                                idx * idx + idy * idy > 1.0
                            }
                        }
                    };
                    if covered {
                        hits += 1;
                    }
                }
            }
            let coverage = hits as f32 / (SAMPLES * SAMPLES) as f32;
            paint_pixel_slice(
                pixels,
                surface_width,
                selection,
                Point::new(px, py),
                color,
                coverage,
            );
        }
    }
}

/// Squared distance from point `(px, py)` to the segment `(ax, ay)`-`(bx, by)`.
fn distance_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = bx - ax;
    let dy = by - ay;
    let length_sq = dx * dx + dy * dy;
    if length_sq <= f32::EPSILON {
        return ((px - ax).powi(2) + (py - ay).powi(2)).sqrt();
    }
    let t = (((px - ax) * dx + (py - ay) * dy) / length_sq).clamp(0.0, 1.0);
    let nearest_x = ax + t * dx;
    let nearest_y = ay + t * dy;
    ((px - nearest_x).powi(2) + (py - nearest_y).powi(2)).sqrt()
}

/// Paint a stroked line from `from` to `to` with `width` pixels.
///
/// Endpoints address pixel centers. Coverage is
/// `clamp(width/2 + 0.5 - distance, 0, 1)`, giving one pixel of anti-aliased
/// feathering; a zero-length line paints a dot.
pub fn paint_line_shape(
    surface: &mut Surface,
    selection: Option<&Selection>,
    from: Point,
    to: Point,
    color: Rgba8,
    width: f32,
) {
    let _ = paint_line_shape_dirty(surface, selection, from, to, color, width);
}

pub fn paint_line_shape_styled(
    surface: &mut Surface,
    selection: Option<&Selection>,
    from: Point,
    to: Point,
    color: Rgba8,
    options: ShapeOptions,
) {
    let options = options.sanitized();
    let _ = paint_line_shape_dirty_style(
        surface,
        selection,
        from,
        to,
        color,
        options.stroke_width,
        options.style,
    );
}

/// Like [`paint_line_shape`], but returns the union of the touched pixels as a
/// dirty rectangle (`None` when nothing was painted).
pub fn paint_line_shape_dirty(
    surface: &mut Surface,
    selection: Option<&Selection>,
    from: Point,
    to: Point,
    color: Rgba8,
    width: f32,
) -> Option<Rect> {
    paint_line_shape_dirty_style(
        surface,
        selection,
        from,
        to,
        color,
        width,
        ShapeStyle::Filled,
    )
}
fn paint_line_shape_dirty_style(
    surface: &mut Surface,
    selection: Option<&Selection>,
    from: Point,
    to: Point,
    color: Rgba8,
    width: f32,
    style: ShapeStyle,
) -> Option<Rect> {
    if surface.is_empty() || color.a == 0 {
        return None;
    }
    let width = sanitize_stroke_width(width);
    let half = width / 2.0;
    let start_x = from.x as f32 + 0.5;
    let start_y = from.y as f32 + 0.5;
    let end_x = to.x as f32 + 0.5;
    let end_y = to.y as f32 + 0.5;

    // Clamped bounding box (inclusive) of the stroke, using i64 to avoid i32
    // overflow for extreme coordinates.
    let reach = f64::from(half) + 1.0;
    let min_x = (f64::from(start_x.min(end_x)) - reach).floor() as i64;
    let max_x = (f64::from(start_x.max(end_x)) + reach).ceil() as i64;
    let min_y = (f64::from(start_y.min(end_y)) - reach).floor() as i64;
    let max_y = (f64::from(start_y.max(end_y)) + reach).ceil() as i64;
    let x0 = min_x.max(0);
    let x1 = max_x.min(i64::from(surface.width()) - 1);
    let y0 = min_y.max(0);
    let y1 = max_y.min(i64::from(surface.height()) - 1);
    if x1 < x0 || y1 < y0 {
        return None;
    }
    let surface_width = surface.width();
    let pixels = surface.pixels_mut();
    let mut dirty: Option<Rect> = None;
    for py in y0..=y1 {
        for px in x0..=x1 {
            let center_x = px as f32 + 0.5;
            let center_y = py as f32 + 0.5;
            let distance = distance_to_segment(center_x, center_y, start_x, start_y, end_x, end_y);
            let outer = (half + 0.5 - distance).clamp(0.0, 1.0);
            let inner = if style == ShapeStyle::Outline && width > 2.0 {
                (half - 1.0 + 0.5 - distance).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let coverage = if style == ShapeStyle::Outline {
                (outer - inner).clamp(0.0, 1.0)
            } else {
                outer
            };
            if paint_pixel_slice(
                pixels,
                surface_width,
                selection,
                Point::new(px as i32, py as i32),
                color,
                coverage,
            ) {
                let pixel = Rect::new(px as i32, py as i32, 1, 1);
                dirty = Some(match dirty {
                    Some(acc) => acc.union(pixel).unwrap_or(acc),
                    None => pixel,
                });
            }
        }
    }
    dirty
}

/// Paint a freeform polygon (freeform-shape tool).
///
/// `points` are pixel-center vertices of an implicitly closed polygon. With
/// `fill = true` the interior is filled using the
/// [`Selection::from_polygon`] coverage mask (soft coverage multiplied by the
/// optional selection mask, Normal blend, like the other shape helpers). With
/// `fill = false` only the outline is stroked: every polygon edge (including the
/// closing edge) is painted via [`paint_line_shape_dirty`] with
/// `stroke_width` (sanitized to `[1, MAX_STROKE_WIDTH]`).
///
/// Fewer than three points, an empty surface, a fully transparent colour or a
/// polygon entirely outside the surface paint nothing and return `None`.
/// Returns the union of painted pixels as a dirty rectangle.
pub fn paint_polygon_shape(
    surface: &mut Surface,
    selection: Option<&Selection>,
    points: &[Point],
    color: Rgba8,
    fill: bool,
    stroke_width: f32,
) -> Option<Rect> {
    if points.len() < 3 || surface.is_empty() || color.a == 0 {
        return None;
    }
    if fill {
        let mask = Selection::from_polygon(surface.width(), surface.height(), points);
        let bounds = mask.bounds()?;
        let clip = bounds.intersect(surface.bounds())?;
        let surface_width = surface.width();
        let pixels = surface.pixels_mut();
        let mut dirty: Option<Rect> = None;
        for py in clip.y..clip.bottom() {
            for px in clip.x..clip.right() {
                let point = Point::new(px, py);
                let mask_coverage = f32::from(mask.coverage(point)) / 255.0;
                if mask_coverage <= 0.0 {
                    continue;
                }
                if paint_pixel_slice(
                    pixels,
                    surface_width,
                    selection,
                    point,
                    color,
                    mask_coverage,
                ) {
                    let pixel = Rect::new(px, py, 1, 1);
                    dirty = Some(match dirty {
                        Some(acc) => acc.union(pixel).unwrap_or(acc),
                        None => pixel,
                    });
                }
            }
        }
        dirty
    } else {
        let mut dirty: Option<Rect> = None;
        for index in 0..points.len() {
            let from = points[index];
            let to = points[(index + 1) % points.len()];
            if let Some(rect) =
                paint_line_shape_dirty(surface, selection, from, to, color, stroke_width)
            {
                dirty = Some(match dirty {
                    Some(acc) => acc.union(rect).unwrap_or(acc),
                    None => rect,
                });
            }
        }
        dirty
    }
}

/// Control point of the quadratic Bézier for a curve from `from` to `to`.
///
/// `control = midpoint + normal * bend * |to - from| / 2` with the left normal
/// `(-dy, dx) / |d|` (positive `bend` bulges towards the positive-normal side).
fn curve_control(from: Point, to: Point, bend: f32) -> (f32, f32) {
    let dx = to.x as f32 - from.x as f32;
    let dy = to.y as f32 - from.y as f32;
    let length = (dx * dx + dy * dy).sqrt();
    let mid_x = (from.x as f32 + to.x as f32) / 2.0;
    let mid_y = (from.y as f32 + to.y as f32) / 2.0;
    if length <= 0.0 {
        return (mid_x, mid_y);
    }
    let normal_x = -dy / length;
    let normal_y = dx / length;
    let reach = bend * length / 2.0;
    (mid_x + normal_x * reach, mid_y + normal_y * reach)
}

/// Number of polyline segments for a curve: the control-polygon length, rounded
/// up and clamped to `[CURVE_MIN_SEGMENTS, CURVE_MAX_SEGMENTS]`.
fn curve_segments(from: Point, to: Point, bend: f32) -> u32 {
    let (control_x, control_y) = curve_control(from, to, bend);
    let from_x = from.x as f32;
    let from_y = from.y as f32;
    let to_x = to.x as f32;
    let to_y = to.y as f32;
    let first = ((control_x - from_x).powi(2) + (control_y - from_y).powi(2)).sqrt();
    let second = ((to_x - control_x).powi(2) + (to_y - control_y).powi(2)).sqrt();
    let estimate = (first + second).ceil();
    if estimate.is_finite() {
        (estimate as u32).clamp(CURVE_MIN_SEGMENTS, CURVE_MAX_SEGMENTS)
    } else {
        CURVE_MAX_SEGMENTS
    }
}

/// Integer sample points of the quadratic Bézier curve (inclusive endpoints).
///
/// Samples `CURVE_MIN_SEGMENTS..=CURVE_MAX_SEGMENTS` points at uniform `t` and
/// rounds them to the nearest pixel center.
fn curve_sample_points(from: Point, to: Point, bend: f32) -> Vec<Point> {
    let (control_x, control_y) = curve_control(from, to, bend);
    let segments = curve_segments(from, to, bend) as usize;
    let mut points = Vec::with_capacity(segments + 1);
    let from_x = from.x as f32;
    let from_y = from.y as f32;
    let to_x = to.x as f32;
    let to_y = to.y as f32;
    for index in 0..=segments {
        let t = index as f32 / segments as f32;
        let one_minus_t = 1.0 - t;
        let a = one_minus_t * one_minus_t;
        let b = 2.0 * one_minus_t * t;
        let c = t * t;
        let x = a * from_x + b * control_x + c * to_x;
        let y = a * from_y + b * control_y + c * to_y;
        points.push(Point::new(x.round() as i32, y.round() as i32));
    }
    points
}

/// Paint a quadratic Bézier curve from `from` to `to`.
///
/// `bend` (clamped to `[-2, 2]`, NaN -> 0) controls the control point
/// `midpoint + normal * bend * |to - from| / 2`; the curve is sampled as a
/// polyline with `CURVE_MIN_SEGMENTS..=CURVE_MAX_SEGMENTS` segments and each
/// segment is painted with [`paint_line_shape_dirty`] (same selection/alpha rule
/// as the line shape). `bend == 0` delegates to the straight line shape
/// byte-exactly; coincident endpoints paint a line-shape dot. Returns the union
/// of painted pixels as a dirty rectangle, or `None` for empty surfaces,
/// transparent colours or curves that are fully clipped away.
pub fn paint_curve_shape(
    surface: &mut Surface,
    selection: Option<&Selection>,
    from: Point,
    to: Point,
    bend: f32,
    color: Rgba8,
    stroke_width: f32,
) -> Option<Rect> {
    let bend = sanitize_curve_bend(bend);
    if surface.is_empty() || color.a == 0 {
        return None;
    }
    // `bend == 0` (and the degenerate single point) is exactly the line shape.
    if bend == 0.0 || from == to {
        return paint_line_shape_dirty(surface, selection, from, to, color, stroke_width);
    }
    let points = curve_sample_points(from, to, bend);
    let mut dirty: Option<Rect> = None;
    for pair in points.windows(2) {
        if let Some(rect) =
            paint_line_shape_dirty(surface, selection, pair[0], pair[1], color, stroke_width)
        {
            dirty = Some(match dirty {
                Some(acc) => acc.union(rect).unwrap_or(acc),
                None => rect,
            });
        }
    }
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alpha_at(surface: &Surface, x: i32, y: i32) -> u8 {
        surface.get(Point::new(x, y)).map_or(0, |p| p.a)
    }

    #[test]
    fn shape_style_and_options_metadata() {
        assert_eq!(ShapeStyle::ALL.len(), ShapeStyle::COUNT);
        assert_eq!(ShapeStyle::COUNT, 2);
        assert_eq!(ShapeStyle::default(), ShapeStyle::Filled);
        assert_eq!(ShapeStyle::Filled.label(), "Filled");
        assert_eq!(format!("{}", ShapeStyle::Outline), "Outline");
        assert_eq!(ShapeOptions::default(), ShapeOptions::filled());
        assert_eq!(ShapeOptions::default().stroke_width, 1.0);
        for style in ShapeStyle::ALL {
            let json = serde_json::to_string(&style).unwrap();
            assert_eq!(serde_json::from_str::<ShapeStyle>(&json).unwrap(), style);
        }
        assert_eq!(
            serde_json::to_string(&ShapeStyle::Outline).unwrap(),
            "\"outline\""
        );
        assert_eq!(
            serde_json::to_string(&ShapeOptions::outline(3.0)).unwrap(),
            "{\"style\":\"outline\",\"stroke_width\":3.0}"
        );
    }

    #[test]
    fn stroke_width_is_sanitized() {
        assert_eq!(sanitize_stroke_width(f32::NAN), 1.0);
        assert_eq!(sanitize_stroke_width(0.0), 1.0);
        assert_eq!(sanitize_stroke_width(-5.0), 1.0);
        assert_eq!(sanitize_stroke_width(0.5), 1.0);
        assert_eq!(sanitize_stroke_width(3.5), 3.5);
        assert_eq!(sanitize_stroke_width(f32::INFINITY), MAX_STROKE_WIDTH);
        assert_eq!(
            ShapeOptions::outline(f32::NAN).sanitized().stroke_width,
            1.0
        );
    }

    #[test]
    fn filled_rect_paints_exact_pixels() {
        let mut surface = Surface::transparent(8, 8);
        paint_rect(
            &mut surface,
            None,
            Rect::new(2, 2, 3, 2),
            Rgba8::RED,
            ShapeOptions::filled(),
        );
        for y in 0..8 {
            for x in 0..8 {
                let inside = (2..5).contains(&x) && (2..4).contains(&y);
                let expected = if inside {
                    Rgba8::RED
                } else {
                    Rgba8::TRANSPARENT
                };
                assert_eq!(
                    surface.get(Point::new(x, y)),
                    Some(expected),
                    "pixel ({x},{y})"
                );
            }
        }
    }

    #[test]
    fn filled_rect_respects_color_alpha_and_selection() {
        let mut surface = Surface::transparent(8, 8);
        let selection = Selection::rectangle(8, 8, Rect::new(0, 0, 4, 8));
        paint_rect(
            &mut surface,
            Some(&selection),
            Rect::new(0, 0, 8, 8),
            Rgba8::new(10, 20, 30, 128),
            ShapeOptions::filled(),
        );
        let inside = surface.get(Point::new(1, 1)).unwrap();
        assert_eq!(inside.a, 128);
        assert_eq!((inside.r, inside.g, inside.b), (10, 20, 30));
        assert_eq!(alpha_at(&surface, 5, 1), 0, "outside selection");
    }

    #[test]
    fn outlined_rect_paints_only_the_border() {
        let mut surface = Surface::transparent(10, 10);
        paint_rect(
            &mut surface,
            None,
            Rect::new(1, 1, 6, 6),
            Rgba8::WHITE,
            ShapeOptions::outline(2.0),
        );
        // Pixel index 1..=6 is the rectangle; stroke 2 covers a 2px frame.
        assert_eq!(alpha_at(&surface, 1, 1), 255, "corner");
        assert_eq!(alpha_at(&surface, 2, 2), 255, "border interior");
        assert_eq!(alpha_at(&surface, 3, 3), 0, "interior is hollow");
        assert_eq!(alpha_at(&surface, 0, 0), 0, "outside");
        assert_eq!(alpha_at(&surface, 4, 1), 255, "top edge");
        assert_eq!(alpha_at(&surface, 1, 4), 255, "left edge");
        assert_eq!(alpha_at(&surface, 6, 6), 255, "bottom-right corner");
    }

    #[test]
    fn outlined_rect_with_fractional_stroke_is_anti_aliased() {
        let mut surface = Surface::transparent(8, 8);
        paint_rect(
            &mut surface,
            None,
            Rect::new(1, 1, 6, 6),
            Rgba8::WHITE,
            ShapeOptions::outline(1.5),
        );
        // Inner rectangle starts at 2.5, so pixel 2 is half covered.
        let edge = alpha_at(&surface, 2, 3);
        assert!((100..=160).contains(&edge), "fractional stroke edge {edge}");
        assert_eq!(alpha_at(&surface, 3, 3), 0, "interior hollow");
        assert_eq!(alpha_at(&surface, 1, 3), 255, "outer stroke full");
    }

    #[test]
    fn filled_ellipse_has_soft_edges() {
        let mut surface = Surface::transparent(11, 11);
        paint_ellipse(
            &mut surface,
            None,
            Rect::new(0, 0, 11, 11),
            Rgba8::WHITE,
            ShapeOptions::filled(),
        );
        assert_eq!(alpha_at(&surface, 5, 5), 255, "centre");
        assert_eq!(alpha_at(&surface, 0, 0), 0, "corner outside");
        assert_eq!(alpha_at(&surface, 10, 10), 0, "corner outside");
        let has_aa = surface.pixels().iter().any(|p| p.a > 0 && p.a < 255);
        assert!(has_aa, "ellipse edge must be anti-aliased");
        assert!(surface.pixels().iter().any(|p| p.a == 255));
    }

    #[test]
    fn outlined_ellipse_is_hollow() {
        let mut surface = Surface::transparent(15, 15);
        paint_ellipse(
            &mut surface,
            None,
            Rect::new(0, 0, 15, 15),
            Rgba8::WHITE,
            ShapeOptions::outline(2.0),
        );
        assert_eq!(alpha_at(&surface, 7, 7), 0, "centre is hollow");
        assert_eq!(alpha_at(&surface, 7, 0), 255, "top edge of the ring");
        assert_eq!(alpha_at(&surface, 0, 0), 0, "corner outside");
        assert!(surface.pixels().iter().any(|p| p.a > 0));
    }

    #[test]
    fn thick_ellipse_and_line_outlines_never_silently_become_filled() {
        let mut ellipse = Surface::transparent(8, 8);
        paint_ellipse(
            &mut ellipse,
            None,
            Rect::new(1, 1, 6, 6),
            Rgba8::WHITE,
            ShapeOptions::outline(20.0),
        );
        assert!(ellipse.pixels().iter().all(|p| p.a == 0));
        let mut filled = Surface::transparent(8, 8);
        paint_ellipse(
            &mut filled,
            None,
            Rect::new(1, 1, 6, 6),
            Rgba8::WHITE,
            ShapeOptions::filled(),
        );
        assert!(filled.pixels().iter().any(|p| p.a > 0));

        let from = Point::new(1, 4);
        let to = Point::new(10, 4);
        let mut line = Surface::transparent(12, 9);
        paint_line_shape_styled(
            &mut line,
            None,
            from,
            to,
            Rgba8::WHITE,
            ShapeOptions::outline(5.0),
        );
        assert_eq!(line.get(Point::new(5, 4)).unwrap().a, 0);
        assert!(line.pixels().iter().any(|p| p.a > 0));
        let mut solid = Surface::transparent(12, 9);
        paint_line_shape_styled(
            &mut solid,
            None,
            from,
            to,
            Rgba8::WHITE,
            ShapeOptions {
                style: ShapeStyle::Filled,
                stroke_width: 5.0,
            },
        );
        assert!(solid.get(Point::new(5, 4)).unwrap().a > 0);
    }

    #[test]
    fn ellipse_handles_tiny_and_degenerate_rects() {
        let mut surface = Surface::transparent(4, 4);
        paint_ellipse(
            &mut surface,
            None,
            Rect::new(0, 0, 0, 4),
            Rgba8::WHITE,
            ShapeOptions::filled(),
        );
        assert!(surface.pixels().iter().all(|p| p.a == 0), "empty rect");
        paint_ellipse(
            &mut surface,
            None,
            Rect::new(1, 1, 1, 1),
            Rgba8::WHITE,
            ShapeOptions::filled(),
        );
        assert!(alpha_at(&surface, 1, 1) > 0, "1x1 ellipse paints its pixel");
    }

    #[test]
    fn line_paints_the_expected_width() {
        let mut surface = Surface::transparent(12, 12);
        paint_line_shape(
            &mut surface,
            None,
            Point::new(1, 5),
            Point::new(8, 5),
            Rgba8::WHITE,
            1.0,
        );
        for x in 0..12 {
            let expected = if (1..=8).contains(&x) { 255 } else { 0 };
            assert_eq!(alpha_at(&surface, x, 5), expected, "row 5, x={x}");
        }
        for y in [4, 6] {
            assert!(
                (0..12).all(|x| alpha_at(&surface, x, y) == 0),
                "width 1 must not bleed into row {y}"
            );
        }

        let mut wide = Surface::transparent(12, 12);
        paint_line_shape(
            &mut wide,
            None,
            Point::new(1, 5),
            Point::new(8, 5),
            Rgba8::WHITE,
            3.0,
        );
        for y in 4..=6 {
            assert_eq!(alpha_at(&wide, 4, y), 255, "width 3 covers row {y}");
        }
        for y in [3, 7] {
            assert_eq!(alpha_at(&wide, 4, y), 0, "width 3 stops before row {y}");
        }
    }

    #[test]
    fn zero_length_line_paints_a_dot() {
        let mut surface = Surface::transparent(5, 5);
        paint_line_shape(
            &mut surface,
            None,
            Point::new(2, 2),
            Point::new(2, 2),
            Rgba8::WHITE,
            1.0,
        );
        assert_eq!(alpha_at(&surface, 2, 2), 255);
        assert_eq!(alpha_at(&surface, 1, 2), 0);
        assert_eq!(alpha_at(&surface, 2, 1), 0);
    }

    #[test]
    fn line_is_anti_aliased_on_a_diagonal() {
        let mut surface = Surface::transparent(10, 10);
        paint_line_shape(
            &mut surface,
            None,
            Point::new(0, 0),
            Point::new(9, 9),
            Rgba8::WHITE,
            1.0,
        );
        assert_eq!(alpha_at(&surface, 4, 4), 255);
        let partial = surface
            .pixels()
            .iter()
            .filter(|p| p.a > 0 && p.a < 255)
            .count();
        assert!(partial > 0, "diagonal line must have AA pixels");
    }

    #[test]
    fn line_respects_selection_and_color_alpha() {
        let mut surface = Surface::transparent(10, 10);
        let selection = Selection::rectangle(10, 10, Rect::new(0, 0, 5, 10));
        paint_line_shape(
            &mut surface,
            Some(&selection),
            Point::new(0, 5),
            Point::new(9, 5),
            Rgba8::new(200, 100, 50, 64),
            2.0,
        );
        let inside = surface.get(Point::new(2, 5)).unwrap();
        assert!(inside.a > 0);
        assert_eq!((inside.r, inside.g, inside.b), (200, 100, 50));
        assert_eq!(alpha_at(&surface, 7, 5), 0, "outside selection");
    }

    #[test]
    fn shapes_handle_empty_surfaces_extreme_coordinates_and_bad_widths() {
        let mut empty = Surface::transparent(0, 0);
        paint_rect(
            &mut empty,
            None,
            Rect::new(0, 0, 4, 4),
            Rgba8::WHITE,
            ShapeOptions::filled(),
        );
        paint_ellipse(
            &mut empty,
            None,
            Rect::new(0, 0, 4, 4),
            Rgba8::WHITE,
            ShapeOptions::filled(),
        );
        paint_line_shape(
            &mut empty,
            None,
            Point::ZERO,
            Point::new(3, 3),
            Rgba8::WHITE,
            2.0,
        );
        assert!(empty.pixels().is_empty());

        let mut surface = Surface::transparent(4, 4);
        // Huge / off-surface geometry must clip without panicking.
        paint_rect(
            &mut surface,
            None,
            Rect::new(-1_000_000, -1_000_000, 2_000_000, 2_000_000),
            Rgba8::WHITE,
            ShapeOptions::outline(3.0),
        );
        paint_line_shape(
            &mut surface,
            None,
            Point::new(i32::MIN, 2),
            Point::new(i32::MAX, 2),
            Rgba8::WHITE,
            1.0,
        );
        // Extreme coordinates lose f32 precision in the distance math, but the
        // stroke must still land inside the clipped bounds without panicking.
        assert!((0..4).any(|x| alpha_at(&surface, x, 2) > 0));

        let mut surface = Surface::transparent(6, 6);
        for width in [f32::NAN, 0.0, -2.0, f32::INFINITY] {
            paint_line_shape(
                &mut surface,
                None,
                Point::new(0, 3),
                Point::new(5, 3),
                Rgba8::WHITE,
                width,
            );
        }
        assert!(alpha_at(&surface, 3, 3) > 0, "sanitized widths still paint");
    }

    // -----------------------------------------------------------------------
    // Freeform polygon shapes
    // -----------------------------------------------------------------------

    fn painted(surface: &Surface) -> Vec<Point> {
        surface
            .pixels()
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel.a > 0)
            .map(|(index, _)| {
                Point::new(
                    (index % surface.width() as usize) as i32,
                    (index / surface.width() as usize) as i32,
                )
            })
            .collect()
    }

    fn triangle() -> [Point; 3] {
        [Point::new(1, 1), Point::new(8, 1), Point::new(1, 8)]
    }

    #[test]
    fn polygon_needs_three_points_and_a_real_surface() {
        let mut surface = Surface::transparent(10, 10);
        for points in [
            vec![],
            vec![Point::new(1, 1)],
            vec![Point::new(1, 1), Point::new(5, 1)],
        ] {
            assert_eq!(
                paint_polygon_shape(&mut surface, None, &points, Rgba8::WHITE, true, 1.0),
                None
            );
            assert_eq!(
                paint_polygon_shape(&mut surface, None, &points, Rgba8::WHITE, false, 1.0),
                None
            );
        }
        assert!(surface.pixels().iter().all(|pixel| pixel.a == 0));
        // Empty surface / transparent colour.
        let mut empty = Surface::transparent(0, 0);
        assert_eq!(
            paint_polygon_shape(&mut empty, None, &triangle(), Rgba8::WHITE, true, 1.0),
            None
        );
        assert_eq!(
            paint_polygon_shape(
                &mut surface,
                None,
                &triangle(),
                Rgba8::TRANSPARENT,
                true,
                1.0
            ),
            None
        );
        // Entirely off-screen polygon.
        let off_screen = [
            Point::new(-50, -50),
            Point::new(-40, -50),
            Point::new(-50, -40),
        ];
        assert_eq!(
            paint_polygon_shape(&mut surface, None, &off_screen, Rgba8::WHITE, true, 1.0),
            None
        );
    }

    #[test]
    fn polygon_fill_uses_the_polygon_mask_coverage() {
        let mut surface = Surface::transparent(10, 10);
        let dirty = paint_polygon_shape(&mut surface, None, &triangle(), Rgba8::WHITE, true, 1.0);
        let dirty = dirty.expect("triangle fill paints");
        assert!(dirty.width > 0 && dirty.height > 0);
        // Exactly the pixels of the polygon mask are painted.
        let mask = Selection::from_polygon(10, 10, &triangle());
        let mut mask_pixels: Vec<Point> = (0..10)
            .flat_map(|y| (0..10).map(move |x| Point::new(x, y)))
            .filter(|point| mask.coverage(*point) > 0)
            .collect();
        mask_pixels.sort_by_key(|p| (p.x, p.y));
        let mut painted_pixels = painted(&surface);
        painted_pixels.sort_by_key(|p| (p.x, p.y));
        assert_eq!(painted_pixels, mask_pixels);
        // Inside / outside spot checks (triangle with hypotenuse x + y = 9).
        assert_eq!(surface.get(Point::new(2, 2)).unwrap(), Rgba8::WHITE);
        assert_eq!(surface.get(Point::new(8, 8)).unwrap().a, 0);
        assert_eq!(surface.get(Point::new(7, 7)).unwrap().a, 0);
        // Fill alpha honours the source alpha on a transparent base.
        let mut soft = Surface::transparent(10, 10);
        paint_polygon_shape(
            &mut soft,
            None,
            &triangle(),
            Rgba8::opaque(10, 20, 30).with_alpha(128),
            true,
            1.0,
        );
        assert_eq!(soft.get(Point::new(2, 2)).unwrap().a, 128);
    }

    #[test]
    fn polygon_stroke_paints_all_edges_including_the_closing_one() {
        let mut surface = Surface::transparent(10, 10);
        let dirty = paint_polygon_shape(&mut surface, None, &triangle(), Rgba8::WHITE, false, 1.0);
        let dirty = dirty.expect("triangle stroke paints");
        assert!(dirty.width > 0 && dirty.height > 0);
        let points = painted(&surface);
        // The interior stays empty for a thin outline.
        assert_eq!(surface.get(Point::new(3, 3)).unwrap().a, 0);
        // Every edge has painted pixels: top (y=1), left (x=1), hypotenuse.
        assert!(points.iter().any(|p| p.y == 1 && (1..=8).contains(&p.x)));
        assert!(points.iter().any(|p| p.x == 1 && (1..=8).contains(&p.y)));
        assert!(
            points
                .iter()
                .any(|p| p.x <= 7 && p.y <= 7 && p.x + p.y >= 6)
        );
        // The closing edge (last -> first) is the left edge and is painted at
        // its midpoint.
        assert_eq!(surface.get(Point::new(1, 8)).unwrap(), Rgba8::WHITE);
        // Stroke width 3 paints more pixels than a 1px outline.
        let mut wide = Surface::transparent(10, 10);
        paint_polygon_shape(&mut wide, None, &triangle(), Rgba8::WHITE, false, 3.0);
        assert!(painted(&wide).len() > points.len());
        // Stroke width is sanitized: 0 / NaN behave like 1.
        let mut zero = Surface::transparent(10, 10);
        assert!(
            paint_polygon_shape(&mut zero, None, &triangle(), Rgba8::WHITE, false, 0.0).is_some()
        );
        let mut nan = Surface::transparent(10, 10);
        assert!(
            paint_polygon_shape(&mut nan, None, &triangle(), Rgba8::WHITE, false, f32::NAN)
                .is_some()
        );
    }

    #[test]
    fn polygon_respects_the_selection_mask() {
        let mut surface = Surface::transparent(10, 10);
        let selection = Selection::rectangle(10, 10, Rect::new(0, 0, 5, 10));
        paint_polygon_shape(
            &mut surface,
            Some(&selection),
            &triangle(),
            Rgba8::WHITE,
            true,
            1.0,
        );
        // Masked side (x >= 5) stays transparent even though the triangle covers it.
        for y in 0..10 {
            for x in 5..10 {
                assert_eq!(surface.get(Point::new(x, y)).unwrap().a, 0, "({x},{y})");
            }
        }
        assert!(surface.get(Point::new(2, 2)).unwrap().a > 0);
        // Fully masked-out polygon paints nothing.
        let empty = Selection::empty(10, 10);
        assert_eq!(
            paint_polygon_shape(
                &mut surface,
                Some(&empty),
                &triangle(),
                Rgba8::WHITE,
                true,
                1.0
            ),
            None
        );
        assert_eq!(
            paint_polygon_shape(
                &mut surface,
                Some(&empty),
                &triangle(),
                Rgba8::WHITE,
                false,
                1.0
            ),
            None
        );
    }

    #[test]
    fn polygon_dirty_rectangle_matches_painted_pixels() {
        let mut surface = Surface::transparent(10, 10);
        let dirty = paint_polygon_shape(&mut surface, None, &triangle(), Rgba8::WHITE, true, 1.0)
            .expect("painted");
        for point in painted(&surface) {
            assert!(
                dirty.contains(point),
                "painted pixel {point:?} outside dirty {dirty:?}"
            );
        }
        assert_eq!(dirty, dirty.intersect(surface.bounds()).unwrap_or(dirty));
    }

    #[test]
    fn paint_line_shape_dirty_matches_the_plain_helper() {
        let mut plain = Surface::transparent(8, 5);
        paint_line_shape(
            &mut plain,
            None,
            Point::new(1, 1),
            Point::new(6, 3),
            Rgba8::WHITE,
            2.0,
        );
        let mut dirty_surface = Surface::transparent(8, 5);
        let dirty = paint_line_shape_dirty(
            &mut dirty_surface,
            None,
            Point::new(1, 1),
            Point::new(6, 3),
            Rgba8::WHITE,
            2.0,
        )
        .expect("line paints");
        assert_eq!(dirty_surface, plain);
        for point in painted(&dirty_surface) {
            assert!(dirty.contains(point));
        }
        // Transparent colour / empty surface -> None.
        assert_eq!(
            paint_line_shape_dirty(
                &mut dirty_surface,
                None,
                Point::new(1, 1),
                Point::new(6, 3),
                Rgba8::TRANSPARENT,
                1.0
            ),
            None
        );
        let mut empty = Surface::transparent(0, 0);
        assert_eq!(
            paint_line_shape_dirty(
                &mut empty,
                None,
                Point::new(0, 0),
                Point::new(1, 1),
                Rgba8::WHITE,
                1.0
            ),
            None
        );
    }

    // -----------------------------------------------------------------------
    // Curve shape
    // -----------------------------------------------------------------------

    #[test]
    fn curve_control_and_sampling_are_symmetric() {
        // from -> to along +x, bend 1: normal (0, 1) -> control below the chord.
        let control = curve_control(Point::new(0, 0), Point::new(10, 0), 1.0);
        assert!((control.0 - 5.0).abs() < 1e-6, "control x {control:?}");
        assert!((control.1 - 5.0).abs() < 1e-6, "control y {control:?}");
        // Negative bend mirrors the control point.
        let mirrored = curve_control(Point::new(0, 0), Point::new(10, 0), -1.0);
        assert!((mirrored.0 - 5.0).abs() < 1e-6);
        assert!((mirrored.1 + 5.0).abs() < 1e-6);
        // Reversing the endpoints flips the normal, so the same positive bend
        // bulges to the other side (the control point mirrors vertically).
        let reversed = curve_control(Point::new(10, 0), Point::new(0, 0), 1.0);
        assert!((reversed.0 - 5.0).abs() < 1e-6);
        assert!(
            (reversed.1 + 5.0).abs() < 1e-6,
            "reversed control {reversed:?}"
        );
        // Segment counts stay within the contract bounds.
        for (from, to, bend) in [
            (Point::new(0, 0), Point::new(1, 0), 0.0f32),
            (Point::new(0, 0), Point::new(4, 3), 2.0),
            (Point::new(-100, -100), Point::new(100, 100), -1.5),
            (Point::new(i32::MIN, 0), Point::new(i32::MAX, 0), 1.0),
        ] {
            let segments = curve_segments(from, to, bend);
            assert!(
                (CURVE_MIN_SEGMENTS..=CURVE_MAX_SEGMENTS).contains(&segments),
                "segments {segments}"
            );
        }
        // Endpoints are hit exactly and the midpoint of the quadratic is
        // B(0.5) = (from + 2*control + to) / 4.
        let points = curve_sample_points(Point::new(0, 0), Point::new(10, 0), 1.0);
        assert_eq!(points.first(), Some(&Point::new(0, 0)));
        assert_eq!(points.last(), Some(&Point::new(10, 0)));
        assert!(
            points.contains(&Point::new(5, 3)),
            "round(2.5) = 3: {points:?}"
        );
    }

    #[test]
    fn curve_bend_zero_is_the_line_shape() {
        let from = Point::new(1, 2);
        let to = Point::new(6, 5);
        let mut line_surface = Surface::transparent(8, 8);
        paint_line_shape(&mut line_surface, None, from, to, Rgba8::WHITE, 2.0);
        let mut curve_surface = Surface::transparent(8, 8);
        let curve_dirty =
            paint_curve_shape(&mut curve_surface, None, from, to, 0.0, Rgba8::WHITE, 2.0);
        assert_eq!(curve_surface, line_surface, "bend 0 == line shape");
        let mut reference = Surface::transparent(8, 8);
        let reference_dirty =
            paint_line_shape_dirty(&mut reference, None, from, to, Rgba8::WHITE, 2.0);
        assert_eq!(curve_dirty, reference_dirty);
        // NaN bend sanitizes to 0.
        let mut nan = Surface::transparent(8, 8);
        paint_curve_shape(&mut nan, None, from, to, f32::NAN, Rgba8::WHITE, 2.0);
        assert_eq!(nan, line_surface);
        // Coincident endpoints paint the line-shape dot.
        let mut dot = Surface::transparent(8, 8);
        let mut reference_dot = Surface::transparent(8, 8);
        assert_eq!(
            paint_curve_shape(
                &mut dot,
                None,
                Point::new(3, 4),
                Point::new(3, 4),
                1.5,
                Rgba8::WHITE,
                1.0
            ),
            paint_line_shape_dirty(
                &mut reference_dot,
                None,
                Point::new(3, 4),
                Point::new(3, 4),
                Rgba8::WHITE,
                1.0
            )
        );
        assert_eq!(dot, reference_dot);
        // Clamps.
        let mut clamped = Surface::transparent(20, 20);
        let mut strong = Surface::transparent(20, 20);
        paint_curve_shape(
            &mut clamped,
            None,
            Point::new(2, 5),
            Point::new(18, 5),
            100.0,
            Rgba8::WHITE,
            1.0,
        );
        paint_curve_shape(
            &mut strong,
            None,
            Point::new(2, 5),
            Point::new(18, 5),
            2.0,
            Rgba8::WHITE,
            1.0,
        );
        assert_eq!(clamped, strong);
        let mut negative = Surface::transparent(20, 20);
        let mut negative_strong = Surface::transparent(20, 20);
        paint_curve_shape(
            &mut negative,
            None,
            Point::new(2, 5),
            Point::new(18, 5),
            -100.0,
            Rgba8::WHITE,
            1.0,
        );
        paint_curve_shape(
            &mut negative_strong,
            None,
            Point::new(2, 5),
            Point::new(18, 5),
            -2.0,
            Rgba8::WHITE,
            1.0,
        );
        assert_eq!(negative, negative_strong);
    }

    #[test]
    fn curve_bulges_and_is_vertically_symmetric() {
        // from (2,8) to (18,8), bend 1: control (10,16), midpoint B(0.5)=(10,12).
        let mut downward = Surface::transparent(21, 17);
        paint_curve_shape(
            &mut downward,
            None,
            Point::new(2, 8),
            Point::new(18, 8),
            1.0,
            Rgba8::WHITE,
            1.0,
        );
        assert!(alpha_at(&downward, 2, 8) > 0, "start painted");
        assert!(alpha_at(&downward, 18, 8) > 0, "end painted");
        assert!(alpha_at(&downward, 10, 12) > 0, "midpoint of the Bézier");
        assert_eq!(alpha_at(&downward, 10, 8), 0, "chord is not painted");
        // The mirrored curve around the chord y=8 matches exactly.
        let mut upward = Surface::transparent(21, 17);
        paint_curve_shape(
            &mut upward,
            None,
            Point::new(2, 8),
            Point::new(18, 8),
            -1.0,
            Rgba8::WHITE,
            1.0,
        );
        for y in 0..17 {
            for x in 0..21 {
                assert_eq!(
                    alpha_at(&downward, x, y),
                    alpha_at(&upward, x, 16 - y),
                    "mirror ({x},{y})"
                );
            }
        }
        // Painted pixels stay inside the dirty rectangle; deterministic.
        let mut again = Surface::transparent(21, 17);
        let dirty = paint_curve_shape(
            &mut again,
            None,
            Point::new(2, 8),
            Point::new(18, 8),
            1.0,
            Rgba8::WHITE,
            1.0,
        )
        .expect("curve paints");
        assert_eq!(again, downward);
        for y in 0..17 {
            for x in 0..21 {
                if alpha_at(&downward, x, y) > 0 {
                    assert!(dirty.contains(Point::new(x, y)), "dirty misses ({x},{y})");
                }
            }
        }
    }

    #[test]
    fn curve_respects_selection_width_and_empty_inputs() {
        let from = Point::new(2, 6);
        let to = Point::new(18, 6);
        // Selection covering the left half: nothing is painted on the right.
        let mut surface = Surface::transparent(21, 13);
        let selection = Selection::rectangle(21, 13, Rect::new(0, 0, 10, 13));
        paint_curve_shape(
            &mut surface,
            Some(&selection),
            from,
            to,
            1.0,
            Rgba8::WHITE,
            1.0,
        );
        for y in 0..13 {
            for x in 10..21 {
                assert_eq!(alpha_at(&surface, x, y), 0, "masked ({x},{y})");
            }
        }
        assert!(alpha_at(&surface, 5, 8) > 0, "left side painted");
        // Fully masked / empty surface / transparent colour -> None.
        let empty_selection = Selection::empty(21, 13);
        assert_eq!(
            paint_curve_shape(
                &mut surface,
                Some(&empty_selection),
                from,
                to,
                1.0,
                Rgba8::WHITE,
                1.0
            ),
            None
        );
        let mut empty_surface = Surface::transparent(0, 0);
        assert_eq!(
            paint_curve_shape(&mut empty_surface, None, from, to, 1.0, Rgba8::WHITE, 1.0),
            None
        );
        assert_eq!(
            paint_curve_shape(&mut surface, None, from, to, 1.0, Rgba8::TRANSPARENT, 1.0),
            None
        );
        // Wider strokes paint more pixels.
        let mut thin = Surface::transparent(21, 13);
        paint_curve_shape(&mut thin, None, from, to, 1.0, Rgba8::WHITE, 1.0);
        let mut wide = Surface::transparent(21, 13);
        paint_curve_shape(&mut wide, None, from, to, 1.0, Rgba8::WHITE, 4.0);
        let count = |surface: &Surface| surface.pixels().iter().filter(|p| p.a > 0).count();
        assert!(
            count(&wide) > count(&thin),
            "wide {} > thin {}",
            count(&wide),
            count(&thin)
        );
        // Stroke widths 0/NaN sanitize to 1 and still paint.
        let mut zero = Surface::transparent(21, 13);
        assert!(paint_curve_shape(&mut zero, None, from, to, 1.0, Rgba8::WHITE, 0.0).is_some());
        let mut nan = Surface::transparent(21, 13);
        assert!(paint_curve_shape(&mut nan, None, from, to, 1.0, Rgba8::WHITE, f32::NAN).is_some());
        // Extreme coordinates never panic.
        let mut extreme = Surface::transparent(16, 16);
        let _ = paint_curve_shape(
            &mut extreme,
            None,
            Point::new(i32::MIN, i32::MIN),
            Point::new(i32::MAX, i32::MAX),
            1.0,
            Rgba8::WHITE,
            1.0,
        );
        let _ = paint_curve_shape(
            &mut extreme,
            None,
            Point::new(i32::MIN, 5),
            Point::new(i32::MAX, 5),
            -2.0,
            Rgba8::WHITE,
            1024.0,
        );
    }

    #[test]
    fn rounded_rect_radius_zero_fills_the_corner_and_a_large_radius_does_not() {
        let rect = Rect::new(2, 2, 16, 16);
        let filled = ShapeOptions {
            style: ShapeStyle::Filled,
            stroke_width: 1.0,
        };
        let mut sharp = Surface::transparent(24, 24);
        paint_rounded_rect(&mut sharp, None, rect, Rgba8::WHITE, filled, 0.0);
        assert_eq!(sharp.get(Point::new(2, 2)), Some(Rgba8::WHITE));
        assert_eq!(sharp.get(Point::new(9, 9)), Some(Rgba8::WHITE));
        assert_eq!(sharp.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));

        let mut round = Surface::transparent(24, 24);
        paint_rounded_rect(&mut round, None, rect, Rgba8::WHITE, filled, 8.0);
        assert_eq!(round.get(Point::new(2, 2)), Some(Rgba8::TRANSPARENT));
        assert_eq!(round.get(Point::new(9, 9)), Some(Rgba8::WHITE));

        let mut nan = Surface::transparent(24, 24);
        paint_rounded_rect(&mut nan, None, rect, Rgba8::WHITE, filled, f32::NAN);
        assert_eq!(nan.get(Point::new(2, 2)), Some(Rgba8::WHITE));

        let outline = ShapeOptions {
            style: ShapeStyle::Outline,
            stroke_width: 2.0,
        };
        let mut stroked = Surface::transparent(24, 24);
        paint_rounded_rect(&mut stroked, None, rect, Rgba8::WHITE, outline, 4.0);
        assert_eq!(stroked.get(Point::new(9, 9)), Some(Rgba8::TRANSPARENT));
        assert!(stroked.get(Point::new(2, 8)).unwrap().a > 0);
    }
}
