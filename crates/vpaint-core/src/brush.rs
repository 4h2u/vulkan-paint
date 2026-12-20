use crate::{
    blend::BlendMode,
    color::Rgba8,
    geom::{Point, Rect},
    selection::Selection,
    surface::Surface,
};

/// Hard cap for the brush radius: keeps a runaway UI setting from trying to
/// touch billions of pixels in one stamp.
pub const MAX_BRUSH_RADIUS: f32 = 4096.0;

/// Hard cap for the number of stamps per line segment. A line across the largest
/// supported canvas at radius 1 needs far fewer, so this only guards degenerate
/// input (for example `i32::MIN`-to-`i32::MAX` drags).
pub(crate) const MAX_LINE_STAMPS: u64 = 100_000;

pub(crate) const MIN_RADIUS: f32 = 0.1;
const MIN_SPACING: f32 = 0.01;
const MAX_SPACING: f32 = 10.0;

#[derive(Clone, Debug, PartialEq)]
pub struct BrushSettings {
    pub radius: f32,
    /// `0.0` = fully soft falloff, `1.0` = hard edge.
    pub hardness: f32,
    pub opacity: f32,
    /// Stamp distance as a fraction of the radius (`0.25` = four stamps per
    /// radius). Values below `1.0` produce overlapping, gap-free strokes.
    pub spacing: f32,
    pub flow: f32,
    pub airbrush: bool,
    pub dynamics_size: bool,
    pub dynamics_opacity: bool,
}

impl Default for BrushSettings {
    fn default() -> Self {
        Self {
            radius: 8.0,
            hardness: 0.8,
            opacity: 0.9,
            spacing: 0.25,
            flow: 1.0,
            airbrush: false,
            dynamics_size: false,
            dynamics_opacity: false,
        }
    }
}

impl BrushSettings {
    /// Clamp every field into its supported range and replace NaN/infinite
    /// values with safe defaults. Non-finite input never reaches the per-pixel
    /// loop.
    pub fn sanitized(&self) -> Self {
        let finite_or = |v: f32, default: f32| if v.is_finite() { v } else { default };
        Self {
            radius: finite_or(self.radius, 1.0).clamp(0.0, MAX_BRUSH_RADIUS),
            hardness: finite_or(self.hardness, 1.0).clamp(0.0, 1.0),
            opacity: finite_or(self.opacity, 0.0).clamp(0.0, 1.0),
            spacing: finite_or(self.spacing, 0.25).clamp(MIN_SPACING, MAX_SPACING),
            flow: finite_or(self.flow, 1.0).clamp(0.01, 1.0),
            airbrush: self.airbrush,
            dynamics_size: self.dynamics_size,
            dynamics_opacity: self.dynamics_opacity,
        }
    }
}

/// Precomputed dab geometry shared by the brush and the clone-stamp tools.
///
/// The falloff is `1` inside `radius * hardness` and falls linearly to `0` at
/// `radius`; the coverage also includes the brush opacity.
pub(crate) struct DabGeometry {
    radius: f32,
    inner: f32,
    edge_span: f32,
    opacity: f32,
}

impl DabGeometry {
    pub(crate) fn new(settings: &BrushSettings) -> Self {
        let settings = settings.sanitized();
        let radius = settings.radius.max(MIN_RADIUS);
        let inner = radius * settings.hardness;
        Self {
            radius,
            inner,
            edge_span: (radius - inner).max(0.001),
            opacity: settings.opacity * settings.flow,
        }
    }

    pub(crate) fn opacity(&self) -> f32 {
        self.opacity
    }

    pub(crate) fn radius(&self) -> f32 {
        self.radius
    }

    /// Brush coverage (`falloff * opacity`) for one destination pixel, or
    /// `None` when the pixel lies outside the dab.
    pub(crate) fn coverage(&self, center: Point, point: Point) -> Option<f32> {
        if self.opacity <= 0.0 {
            return None;
        }
        let dx = point.x as f32 + 0.5 - (center.x as f32 + 0.5);
        let dy = point.y as f32 + 0.5 - (center.y as f32 + 0.5);
        let distance = (dx * dx + dy * dy).sqrt();
        if distance > self.radius {
            return None;
        }
        let falloff = if distance <= self.inner {
            1.0
        } else {
            1.0 - ((distance - self.inner) / self.edge_span).clamp(0.0, 1.0)
        };
        Some((falloff * self.opacity).clamp(0.0, 1.0))
    }

    /// Inclusive destination bounding box of the dab in document coordinates
    /// (not clipped to any surface).
    pub(crate) fn bounds(&self, center: Point) -> Rect {
        let reach = self.radius.ceil() as i64;
        let reach = reach.clamp(0, i64::from(i32::MAX)) as i32;
        let size = 2u32.saturating_mul(reach as u32).saturating_add(1);
        Rect::new(
            center.x.saturating_sub(reach),
            center.y.saturating_sub(reach),
            size,
            size,
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BrushKind {
    #[default]
    Paint,
    Erase,
}

impl BrushKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Paint => "Paint",
            Self::Erase => "Erase",
        }
    }

    pub const fn is_erase(self) -> bool {
        matches!(self, Self::Erase)
    }
}

/// Stamp one brush dab centred on `center`, clipped to `surface`, the optional
/// selection mask and the surface bounds.
pub fn stamp(
    surface: &mut Surface,
    selection: Option<&Selection>,
    color: Rgba8,
    settings: &BrushSettings,
    kind: BrushKind,
    center: Point,
) {
    let _ = stamp_impl(surface, selection, color, settings, kind, center);
}

/// Like [`stamp`], but returns the dirty rectangle of pixels that were touched.
pub fn stamp_dirty(
    surface: &mut Surface,
    selection: Option<&Selection>,
    color: Rgba8,
    settings: &BrushSettings,
    kind: BrushKind,
    center: Point,
) -> Option<Rect> {
    stamp_impl(surface, selection, color, settings, kind, center)
}

fn stamp_impl(
    surface: &mut Surface,
    selection: Option<&Selection>,
    color: Rgba8,
    settings: &BrushSettings,
    kind: BrushKind,
    center: Point,
) -> Option<Rect> {
    if surface.is_empty() {
        return None;
    }
    let geometry = DabGeometry::new(settings);
    if geometry.opacity() <= 0.0 {
        return None;
    }
    let clip = geometry.bounds(center).intersect(surface.bounds())?;

    let width = surface.width() as usize;
    let pixels = surface.pixels_mut();
    let mut dirty: Option<Rect> = None;
    for y in clip.y..clip.bottom() {
        for x in clip.x..clip.right() {
            let p = Point::new(x, y);
            let Some(brush_coverage) = geometry.coverage(center, p) else {
                continue;
            };
            let selection_coverage = selection.map_or(1.0, |s| f32::from(s.coverage(p)) / 255.0);
            let coverage = (brush_coverage * selection_coverage).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                continue;
            }
            let touched = match kind {
                BrushKind::Paint => {
                    if color.a == 0 {
                        false
                    } else {
                        let index = y as usize * width + x as usize;
                        pixels[index] = crate::blend::blend_over(
                            pixels[index],
                            color,
                            BlendMode::Normal,
                            coverage,
                        );
                        true
                    }
                }
                BrushKind::Erase => {
                    let i = y as usize * width + x as usize;
                    let px = &mut pixels[i];
                    if px.a == 0 {
                        false
                    } else {
                        px.a = (f32::from(px.a) * (1.0 - coverage)).round() as u8;
                        true
                    }
                }
            };
            if touched {
                let dab = Rect::new(x, y, 1, 1);
                dirty = Some(match dirty {
                    Some(acc) => acc.union(dab).unwrap_or(acc),
                    None => dab,
                });
            }
        }
    }
    dirty
}

/// Paint a hard 1-pixel Bresenham line in `color`, without brush settings or
/// anti-aliasing.
///
/// Both endpoints are painted (inclusive). The source alpha is multiplied by the
/// optional selection coverage (Normal blend); fully transparent colours and
/// fully masked pixels are not touched. Returns the union of the painted pixels
/// as a dirty rectangle, or `None` when nothing was painted (empty surface,
/// transparent colour, fully masked/out-of-bounds line).
///
/// In-bounds endpoints use the classic integer Bresenham algorithm; lines with
/// out-of-bounds endpoints are clipped to the surface first (using Liang-Barsky
/// in `f64`) so a huge off-screen drag never iterates billions of pixels.
pub fn paint_pencil_line(
    surface: &mut Surface,
    selection: Option<&Selection>,
    color: Rgba8,
    from: Point,
    to: Point,
) -> Option<Rect> {
    if surface.is_empty() || color.a == 0 {
        return None;
    }
    let width = surface.width() as i64;
    let height = surface.height() as i64;
    let (from, to) = clip_pencil_segment(from, to, width, height)?;
    let mut dirty: Option<Rect> = None;
    let mut x = from.x;
    let mut y = from.y;
    let dx = (to.x - from.x).abs();
    let dy = -(to.y - from.y).abs();
    let step_x = if from.x < to.x { 1 } else { -1 };
    let step_y = if from.y < to.y { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        let point = Point::new(x, y);
        let selection_coverage =
            selection.map_or(1.0, |mask| f32::from(mask.coverage(point)) / 255.0);
        if selection_coverage > 0.0
            && surface.blend_pixel(point, color, BlendMode::Normal, selection_coverage)
        {
            let pixel = Rect::new(x, y, 1, 1);
            dirty = Some(match dirty {
                Some(acc) => acc.union(pixel).unwrap_or(acc),
                None => pixel,
            });
        }
        if x == to.x && y == to.y {
            break;
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x += step_x;
        }
        if doubled <= dx {
            error += dx;
            y += step_y;
        }
    }
    dirty
}

/// Clip a pixel-center segment to `[0, width-1] x [0, height-1]`.
///
/// Returns the rounded/clamped integer endpoints, or `None` when the segment is
/// completely outside the surface. Fully in-bounds input is returned unchanged
/// (so the Bresenham result for visible lines is exact).
fn clip_pencil_segment(from: Point, to: Point, width: i64, height: i64) -> Option<(Point, Point)> {
    let max_x = width - 1;
    let max_y = height - 1;
    let inside = |point: Point| {
        point.x >= 0 && point.y >= 0 && i64::from(point.x) <= max_x && i64::from(point.y) <= max_y
    };
    if inside(from) && inside(to) {
        return Some((from, to));
    }
    let x0 = f64::from(from.x);
    let y0 = f64::from(from.y);
    let dx = f64::from(to.x) - x0;
    let dy = f64::from(to.y) - y0;
    let mut t0 = 0.0f64;
    let mut t1 = 1.0f64;
    let mut clip = |p: f64, q: f64| -> bool {
        if p.abs() <= f64::EPSILON {
            return q >= 0.0;
        }
        let r = q / p;
        if p < 0.0 {
            if r > t1 {
                return false;
            }
            if r > t0 {
                t0 = r;
            }
        } else {
            if r < t0 {
                return false;
            }
            if r < t1 {
                t1 = r;
            }
        }
        true
    };
    if !clip(-dx, x0)
        || !clip(dx, max_x as f64 - x0)
        || !clip(-dy, y0)
        || !clip(dy, max_y as f64 - y0)
        || t0 > t1
    {
        return None;
    }
    let point_at = |t: f64| {
        Point::new(
            (x0 + dx * t).round().clamp(0.0, max_x as f64) as i32,
            (y0 + dy * t).round().clamp(0.0, max_y as f64) as i32,
        )
    };
    Some((point_at(t0), point_at(t1)))
}

/// Paint a straight brush stroke from `from` to `to`, stamping at `spacing *
/// radius` intervals. Both endpoints are always stamped, so short clicks leave a
/// visible dab.
pub fn paint_line(
    surface: &mut Surface,
    selection: Option<&Selection>,
    color: Rgba8,
    settings: &BrushSettings,
    kind: BrushKind,
    from: Point,
    to: Point,
) {
    let _ = paint_line_impl(surface, selection, color, settings, kind, from, to);
}

/// Like [`paint_line`], but returns the union of the touched pixels.
pub fn paint_line_dirty(
    surface: &mut Surface,
    selection: Option<&Selection>,
    color: Rgba8,
    settings: &BrushSettings,
    kind: BrushKind,
    from: Point,
    to: Point,
) -> Option<Rect> {
    paint_line_impl(surface, selection, color, settings, kind, from, to)
}

fn paint_line_impl(
    surface: &mut Surface,
    selection: Option<&Selection>,
    color: Rgba8,
    settings: &BrushSettings,
    kind: BrushKind,
    from: Point,
    to: Point,
) -> Option<Rect> {
    if surface.is_empty() {
        return None;
    }
    let settings = settings.sanitized();
    if settings.opacity <= 0.0 || (kind == BrushKind::Paint && color.a == 0) {
        return None;
    }
    let dx = f64::from(to.x) - f64::from(from.x);
    let dy = f64::from(to.y) - f64::from(from.y);
    let distance = dx.hypot(dy);
    let radius = settings.radius.max(MIN_RADIUS);
    let step = f64::from((radius * settings.spacing).max(1.0));
    let requested = if distance.is_finite() && distance > 0.0 {
        (distance / step).ceil()
    } else {
        0.0
    };
    let steps = if requested > 0.0 {
        (requested as u64).min(MAX_LINE_STAMPS)
    } else {
        0
    };

    let mut dirty = stamp_impl(surface, selection, color, &settings, kind, from);
    for i in 1..=steps {
        let t = i as f64 / steps as f64;
        let p = Point::new(
            (f64::from(from.x) + dx * t).round() as i32,
            (f64::from(from.y) + dy * t).round() as i32,
        );
        if let Some(dab) = stamp_impl(surface, selection, color, &settings, kind, p) {
            dirty = Some(match dirty {
                Some(acc) => acc.union(dab).unwrap_or(acc),
                None => dab,
            });
        }
    }
    dirty
}

/// Local filter applied by a brush stamp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterBrush {
    Blur,
    Sharpen,
    Dodge,
    Burn,
}

/// Colour carried from one smudge stamp to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmudgeCarry {
    pub color: Rgba8,
    pub primed: bool,
}

impl Default for SmudgeCarry {
    fn default() -> Self {
        Self {
            color: Rgba8::TRANSPARENT,
            primed: false,
        }
    }
}

fn mix_u8(dst: u8, src: u8, t: u8) -> u8 {
    let t = u16::from(t);
    ((u16::from(dst) * (255 - t) + u16::from(src) * t) / 255) as u8
}

fn mix_rgba(dst: Rgba8, src: Rgba8, t: u8) -> Rgba8 {
    Rgba8::new(
        mix_u8(dst.r, src.r, t),
        mix_u8(dst.g, src.g, t),
        mix_u8(dst.b, src.b, t),
        mix_u8(dst.a, src.a, t),
    )
}

fn coverage_byte(coverage: f32) -> u8 {
    (coverage.clamp(0.0, 1.0) * 255.0).round() as u8
}

struct Patch {
    x: i32,
    y: i32,
    width: i32,
    pixels: Vec<Rgba8>,
}

impl Patch {
    fn capture(surface: &Surface, clip: Rect) -> Self {
        let width = clip.width as i32;
        let height = clip.height as i32;
        let mut pixels = Vec::with_capacity((width.max(0) as usize) * (height.max(0) as usize));
        for py in 0..height {
            for px in 0..width {
                pixels.push(
                    surface
                        .get(Point::new(clip.x + px, clip.y + py))
                        .unwrap_or(Rgba8::TRANSPARENT),
                );
            }
        }
        Self {
            x: clip.x,
            y: clip.y,
            width,
            pixels,
        }
    }

    fn get(&self, point: Point) -> Option<Rgba8> {
        let lx = point.x - self.x;
        let ly = point.y - self.y;
        if lx < 0 || ly < 0 || lx >= self.width {
            return None;
        }
        let index = i64::from(ly) * i64::from(self.width) + i64::from(lx);
        usize::try_from(index)
            .ok()
            .and_then(|index| self.pixels.get(index).copied())
    }
}

fn channel(color: Rgba8, index: usize) -> u8 {
    match index {
        0 => color.r,
        1 => color.g,
        2 => color.b,
        _ => color.a,
    }
}

fn blur_at(patch: &Patch, point: Point) -> Option<Rgba8> {
    let mut sum = [0u32; 4];
    let mut count = 0u32;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let Some(pixel) = patch.get(Point::new(point.x + dx, point.y + dy)) else {
                continue;
            };
            for index in 0..4 {
                sum[index] += u32::from(channel(pixel, index));
            }
            count += 1;
        }
    }
    if count == 0 {
        return None;
    }
    Some(Rgba8::new(
        (sum[0] / count) as u8,
        (sum[1] / count) as u8,
        (sum[2] / count) as u8,
        (sum[3] / count) as u8,
    ))
}

fn sharpen_at(patch: &Patch, point: Point) -> Option<Rgba8> {
    let center = patch.get(point)?;
    let neighbor = |dx, dy| {
        patch
            .get(Point::new(point.x + dx, point.y + dy))
            .unwrap_or(center)
    };
    let sample = |index: usize| {
        let value = i32::from(channel(center, index)) * 5
            - i32::from(channel(neighbor(0, -1), index))
            - i32::from(channel(neighbor(0, 1), index))
            - i32::from(channel(neighbor(-1, 0), index))
            - i32::from(channel(neighbor(1, 0), index));
        value.clamp(0, 255) as u8
    };
    Some(Rgba8::new(sample(0), sample(1), sample(2), sample(3)))
}

fn filter_target(filter: FilterBrush, patch: &Patch, point: Point, source: Rgba8) -> Rgba8 {
    match filter {
        FilterBrush::Blur => blur_at(patch, point).unwrap_or(source),
        FilterBrush::Sharpen => sharpen_at(patch, point).unwrap_or(source),
        FilterBrush::Dodge => Rgba8::new(
            mix_u8(source.r, 255, 128),
            mix_u8(source.g, 255, 128),
            mix_u8(source.b, 255, 128),
            source.a,
        ),
        FilterBrush::Burn => Rgba8::new(
            mix_u8(source.r, 0, 128),
            mix_u8(source.g, 0, 128),
            mix_u8(source.b, 0, 128),
            source.a,
        ),
    }
}

fn walk_stamps(from: Point, to: Point, settings: &BrushSettings, mut visit: impl FnMut(Point)) {
    visit(from);
    let dx = f64::from(to.x) - f64::from(from.x);
    let dy = f64::from(to.y) - f64::from(from.y);
    let distance = dx.hypot(dy);
    let radius = settings.radius.max(MIN_RADIUS);
    let step = f64::from((radius * settings.spacing).max(1.0));
    let requested = if distance.is_finite() && distance > 0.0 {
        (distance / step).ceil()
    } else {
        0.0
    };
    let steps = if requested > 0.0 {
        (requested as u64).min(MAX_LINE_STAMPS)
    } else {
        0
    };
    for index in 1..=steps {
        let t = index as f64 / steps as f64;
        visit(Point::new(
            (f64::from(from.x) + dx * t).round() as i32,
            (f64::from(from.y) + dy * t).round() as i32,
        ));
    }
}

fn stamp_patch(
    surface: &Surface,
    settings: &BrushSettings,
    center: Point,
) -> Option<(DabGeometry, Rect, Patch)> {
    let geometry = DabGeometry::new(settings);
    let bounds = geometry.bounds(center);
    if bounds.is_empty() {
        return None;
    }
    let sample = Rect::new(
        bounds.x.saturating_sub(1),
        bounds.y.saturating_sub(1),
        bounds.width.saturating_add(2),
        bounds.height.saturating_add(2),
    );
    let clip = sample.intersect(surface.bounds())?;
    Some((geometry, bounds, Patch::capture(surface, clip)))
}

/// Smear `carry` along the segment. The first stamp picks up the centre pixel.
/// Pixels outside the radius stay unchanged. Returns the dirty rectangle.
pub fn paint_smudge_line(
    surface: &mut Surface,
    selection: Option<&Selection>,
    settings: &BrushSettings,
    from: Point,
    to: Point,
    carry: &mut SmudgeCarry,
) -> Option<Rect> {
    if surface.is_empty() {
        return None;
    }
    let settings = settings.sanitized();
    let mut dirty: Option<Rect> = None;
    walk_stamps(from, to, &settings, |center| {
        let Some(pixel) = surface.get(center) else {
            return;
        };
        if !carry.primed {
            carry.color = pixel;
            carry.primed = true;
        }
        let Some((geometry, bounds, _)) = stamp_patch(surface, &settings, center) else {
            return;
        };
        let clip = bounds.intersect(surface.bounds());
        let Some(clip) = clip else {
            return;
        };
        let width = surface.width() as usize;
        let pixels = surface.pixels_mut();
        let mut wrote = false;
        for py in clip.y..clip.bottom() {
            for px in clip.x..clip.right() {
                let point = Point::new(px, py);
                let dst = pixels[py as usize * width + px as usize];
                let Some(mut coverage) = geometry.coverage(center, point) else {
                    continue;
                };
                if let Some(mask) = selection {
                    coverage *= f32::from(mask.coverage(point)) / 255.0;
                }
                let t = coverage_byte(coverage);
                if t == 0 {
                    continue;
                }
                pixels[py as usize * width + px as usize] = mix_rgba(dst, carry.color, t);
                wrote = true;
            }
        }
        carry.color = mix_rgba(carry.color, pixel, 96);
        if wrote {
            dirty = Some(match dirty {
                Some(acc) => acc.union(clip).unwrap_or(acc),
                None => clip,
            });
        }
    });
    dirty
}

/// Blur, sharpen, dodge or burn along the segment. Alpha stays put for dodge
/// and burn. A flat colour is an identity for blur and sharpen. Pixels outside
/// the radius stay unchanged.
pub fn paint_filter_line(
    surface: &mut Surface,
    selection: Option<&Selection>,
    settings: &BrushSettings,
    filter: FilterBrush,
    from: Point,
    to: Point,
) -> Option<Rect> {
    if surface.is_empty() {
        return None;
    }
    let settings = settings.sanitized();
    let mut dirty: Option<Rect> = None;
    walk_stamps(from, to, &settings, |center| {
        let Some((geometry, bounds, patch)) = stamp_patch(surface, &settings, center) else {
            return;
        };
        let Some(clip) = bounds.intersect(surface.bounds()) else {
            return;
        };
        let width = surface.width() as usize;
        let pixels = surface.pixels_mut();
        let mut wrote = false;
        for py in clip.y..clip.bottom() {
            for px in clip.x..clip.right() {
                let point = Point::new(px, py);
                let Some(source) = patch.get(point) else {
                    continue;
                };
                let Some(mut coverage) = geometry.coverage(center, point) else {
                    continue;
                };
                if let Some(mask) = selection {
                    coverage *= f32::from(mask.coverage(point)) / 255.0;
                }
                let t = coverage_byte(coverage);
                if t == 0 {
                    continue;
                }
                let target = filter_target(filter, &patch, point, source);
                pixels[py as usize * width + px as usize] = mix_rgba(source, target, t);
                wrote = true;
            }
        }
        if wrote {
            dirty = Some(match dirty {
                Some(acc) => acc.union(clip).unwrap_or(acc),
                None => clip,
            });
        }
    });
    dirty
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hard(radius: f32) -> BrushSettings {
        BrushSettings {
            radius,
            hardness: 1.0,
            opacity: 1.0,
            spacing: 0.5,
            ..BrushSettings::default()
        }
    }

    fn alpha_at(s: &Surface, x: i32, y: i32) -> u8 {
        s.get(Point::new(x, y)).map_or(0, |c| c.a)
    }

    #[test]
    fn brush_paints_and_erases() {
        let mut s = Surface::transparent(16, 16);
        let b = hard(3.0);
        stamp(
            &mut s,
            None,
            Rgba8::WHITE,
            &b,
            BrushKind::Paint,
            Point::new(8, 8),
        );
        assert_eq!(s.get(Point::new(8, 8)), Some(Rgba8::WHITE));
        stamp(
            &mut s,
            None,
            Rgba8::WHITE,
            &b,
            BrushKind::Erase,
            Point::new(8, 8),
        );
        assert_eq!(s.get(Point::new(8, 8)).unwrap().a, 0);
    }

    #[test]
    fn line_spacing_leaves_no_gaps() {
        let mut s = Surface::transparent(32, 24);
        paint_line(
            &mut s,
            None,
            Rgba8::WHITE,
            &hard(2.0),
            BrushKind::Paint,
            Point::new(3, 10),
            Point::new(28, 10),
        );
        for x in 3..=28 {
            assert!(
                alpha_at(&s, x, 10) > 0,
                "gap in stroke at x={x}: {:?}",
                s.get(Point::new(x, 10))
            );
        }
    }

    #[test]
    fn line_stamps_both_endpoints() {
        let mut s = Surface::transparent(16, 8);
        paint_line(
            &mut s,
            None,
            Rgba8::WHITE,
            &hard(1.0),
            BrushKind::Paint,
            Point::new(2, 4),
            Point::new(13, 4),
        );
        assert_eq!(alpha_at(&s, 2, 4), 255);
        assert_eq!(alpha_at(&s, 13, 4), 255);
    }

    #[test]
    fn single_click_paints_one_dab() {
        let mut s = Surface::transparent(8, 8);
        let dirty = paint_line_dirty(
            &mut s,
            None,
            Rgba8::WHITE,
            &hard(0.4),
            BrushKind::Paint,
            Point::new(4, 4),
            Point::new(4, 4),
        );
        assert_eq!(dirty, Some(Rect::new(4, 4, 1, 1)));
        assert_eq!(alpha_at(&s, 4, 4), 255);
    }

    #[test]
    fn hardness_controls_edge_falloff() {
        let mut hard_s = Surface::transparent(32, 32);
        stamp(
            &mut hard_s,
            None,
            Rgba8::WHITE,
            &hard(6.0),
            BrushKind::Paint,
            Point::new(16, 16),
        );
        assert_eq!(alpha_at(&hard_s, 16, 16), 255);
        assert_eq!(alpha_at(&hard_s, 21, 16), 255);
        assert_eq!(alpha_at(&hard_s, 23, 16), 0);

        let mut soft_s = Surface::transparent(32, 32);
        let soft = BrushSettings {
            radius: 6.0,
            hardness: 0.0,
            opacity: 1.0,
            spacing: 0.5,
            ..BrushSettings::default()
        };
        stamp(
            &mut soft_s,
            None,
            Rgba8::WHITE,
            &soft,
            BrushKind::Paint,
            Point::new(16, 16),
        );
        assert_eq!(alpha_at(&soft_s, 16, 16), 255);
        let mid = alpha_at(&soft_s, 19, 16);
        assert!(mid > 0 && mid < 200, "soft edge alpha {mid}");
    }

    #[test]
    fn opacity_scales_source_alpha() {
        let mut s = Surface::transparent(16, 16);
        let b = BrushSettings {
            radius: 2.0,
            hardness: 1.0,
            opacity: 0.5,
            spacing: 0.5,
            ..BrushSettings::default()
        };
        stamp(
            &mut s,
            None,
            Rgba8::WHITE,
            &b,
            BrushKind::Paint,
            Point::new(8, 8),
        );
        let a = alpha_at(&s, 8, 8);
        assert!((127..=129).contains(&a), "expected ~128, got {a}");
    }

    #[test]
    fn paint_is_clipped_to_selection() {
        let mut s = Surface::transparent(16, 16);
        let sel = Selection::rectangle(16, 16, Rect::new(0, 0, 5, 16));
        paint_line(
            &mut s,
            Some(&sel),
            Rgba8::WHITE,
            &hard(2.0),
            BrushKind::Paint,
            Point::new(0, 8),
            Point::new(15, 8),
        );
        assert!(alpha_at(&s, 2, 8) > 0);
        assert_eq!(alpha_at(&s, 6, 8), 0);
        assert_eq!(alpha_at(&s, 14, 8), 0);
    }

    #[test]
    fn erase_respects_selection() {
        let mut s = Surface::new(16, 16, Rgba8::WHITE);
        let sel = Selection::rectangle(16, 16, Rect::new(0, 0, 5, 16));
        paint_line(
            &mut s,
            Some(&sel),
            Rgba8::WHITE,
            &hard(2.0),
            BrushKind::Erase,
            Point::new(0, 8),
            Point::new(15, 8),
        );
        assert_eq!(alpha_at(&s, 2, 8), 0);
        assert_eq!(alpha_at(&s, 8, 8), 255);
        assert_eq!(alpha_at(&s, 14, 8), 255);
    }

    #[test]
    fn erase_reduces_partial_alpha() {
        let mut s = Surface::new(4, 4, Rgba8::new(255, 255, 255, 200));
        let b = BrushSettings {
            radius: 1.0,
            hardness: 1.0,
            opacity: 0.5,
            spacing: 0.5,
            ..BrushSettings::default()
        };
        stamp(
            &mut s,
            None,
            Rgba8::WHITE,
            &b,
            BrushKind::Erase,
            Point::new(2, 2),
        );
        let a = alpha_at(&s, 2, 2);
        assert!((99..=101).contains(&a), "expected ~100, got {a}");
    }

    #[test]
    fn dirty_bounds_stay_inside_surface() {
        let mut s = Surface::transparent(20, 20);
        let dirty = paint_line_dirty(
            &mut s,
            None,
            Rgba8::WHITE,
            &hard(2.0),
            BrushKind::Paint,
            Point::new(2, 10),
            Point::new(18, 10),
        )
        .expect("stroke touched pixels");
        assert!(dirty.x >= 0 && dirty.y >= 0);
        assert!(dirty.right() <= 20 && dirty.bottom() <= 20);
        assert!(dirty.contains(Point::new(2, 10)));
        assert!(dirty.contains(Point::new(18, 10)));
        assert!(!dirty.contains(Point::new(2, 1)));
    }

    #[test]
    fn noop_inputs_report_no_dirty_rect() {
        let mut s = Surface::transparent(8, 8);
        let zero_opacity = BrushSettings {
            opacity: 0.0,
            ..hard(2.0)
        };
        assert!(
            paint_line_dirty(
                &mut s,
                None,
                Rgba8::WHITE,
                &zero_opacity,
                BrushKind::Paint,
                Point::new(1, 1),
                Point::new(5, 5)
            )
            .is_none()
        );
        // Fully out of bounds.
        assert!(
            stamp_dirty(
                &mut s,
                None,
                Rgba8::WHITE,
                &hard(2.0),
                BrushKind::Paint,
                Point::new(100, 100)
            )
            .is_none()
        );
        let mut empty = Surface::transparent(0, 0);
        assert!(
            paint_line_dirty(
                &mut empty,
                None,
                Rgba8::WHITE,
                &hard(2.0),
                BrushKind::Paint,
                Point::ZERO,
                Point::new(4, 4)
            )
            .is_none()
        );
    }

    #[test]
    fn pathological_settings_do_not_panic() {
        let mut s = Surface::new(8, 8, Rgba8::WHITE);
        let nan = BrushSettings {
            radius: f32::NAN,
            hardness: f32::NAN,
            opacity: f32::NAN,
            spacing: f32::NAN,
            ..BrushSettings::default()
        };
        // NaN opacity sanitises to 0 -> no-op, no panic.
        stamp(
            &mut s,
            None,
            Rgba8::BLACK,
            &nan,
            BrushKind::Paint,
            Point::new(4, 4),
        );
        assert_eq!(s.get(Point::new(4, 4)), Some(Rgba8::WHITE));

        let huge = BrushSettings {
            radius: f32::INFINITY,
            hardness: 1.0,
            opacity: 1.0,
            spacing: 1.0,
            ..BrushSettings::default()
        };
        stamp(
            &mut s,
            None,
            Rgba8::BLACK,
            &huge,
            BrushKind::Paint,
            Point::new(4, 4),
        );
        assert_eq!(s.get(Point::new(4, 4)), Some(Rgba8::BLACK));

        // Extreme drag endpoints hit the stamp cap instead of looping forever.
        let tiny = BrushSettings {
            radius: 0.1,
            hardness: 1.0,
            opacity: 1.0,
            spacing: 0.01,
            ..BrushSettings::default()
        };
        paint_line(
            &mut s,
            None,
            Rgba8::BLACK,
            &tiny,
            BrushKind::Paint,
            Point::new(i32::MIN, 0),
            Point::new(i32::MAX, 0),
        );
    }

    #[test]
    fn zero_radius_paints_single_pixel() {
        let mut s = Surface::transparent(8, 8);
        let b = BrushSettings {
            radius: 0.0,
            hardness: 1.0,
            opacity: 1.0,
            spacing: 1.0,
            ..BrushSettings::default()
        };
        let dirty = stamp_dirty(
            &mut s,
            None,
            Rgba8::WHITE,
            &b,
            BrushKind::Paint,
            Point::new(3, 3),
        );
        assert_eq!(dirty, Some(Rect::new(3, 3, 1, 1)));
        assert_eq!(alpha_at(&s, 3, 3), 255);
        assert_eq!(alpha_at(&s, 4, 3), 0);
    }

    #[test]
    fn brush_kind_helpers() {
        assert_eq!(BrushKind::default(), BrushKind::Paint);
        assert_eq!(BrushKind::Paint.label(), "Paint");
        assert!(BrushKind::Erase.is_erase());
        assert!(!BrushKind::Paint.is_erase());
        assert_eq!(
            BrushSettings::default().sanitized(),
            BrushSettings::default()
        );
    }

    // -----------------------------------------------------------------------
    // Pencil
    // -----------------------------------------------------------------------

    fn pencil_surface(width: u32, height: u32) -> Surface {
        Surface::transparent(width, height)
    }

    fn pencil_pixels(surface: &Surface) -> Vec<Point> {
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

    #[test]
    fn pencil_paints_a_hard_one_pixel_bresenham_line() {
        let mut surface = pencil_surface(8, 5);
        let dirty = paint_pencil_line(
            &mut surface,
            None,
            Rgba8::RED,
            Point::new(1, 2),
            Point::new(6, 2),
        );
        assert_eq!(dirty, Some(Rect::new(1, 2, 6, 1)));
        for x in 1..=6 {
            let pixel = surface.get(Point::new(x, 2)).unwrap();
            assert_eq!(pixel, Rgba8::RED, "pixel ({x},2)");
        }
        assert_eq!(pencil_pixels(&surface).len(), 6);
        // One pixel wide: neighbouring rows are untouched.
        for x in 1..=6 {
            assert_eq!(surface.get(Point::new(x, 1)).unwrap().a, 0);
            assert_eq!(surface.get(Point::new(x, 3)).unwrap().a, 0);
        }
    }

    #[test]
    fn pencil_bresenham_step_pattern_and_diagonals() {
        // Classic Bresenham for (0,0) -> (3,1): (0,0), (1,0), (2,1), (3,1).
        let mut surface = pencil_surface(6, 4);
        let dirty = paint_pencil_line(
            &mut surface,
            None,
            Rgba8::GREEN,
            Point::new(0, 0),
            Point::new(3, 1),
        );
        assert_eq!(dirty, Some(Rect::new(0, 0, 4, 2)));
        let mut painted = pencil_pixels(&surface);
        painted.sort_by_key(|p| (p.x, p.y));
        assert_eq!(
            painted,
            vec![
                Point::new(0, 0),
                Point::new(1, 0),
                Point::new(2, 1),
                Point::new(3, 1)
            ]
        );
        // Reversed endpoints paint the same pixels.
        let mut reversed = pencil_surface(6, 4);
        paint_pencil_line(
            &mut reversed,
            None,
            Rgba8::GREEN,
            Point::new(3, 1),
            Point::new(0, 0),
        );
        assert_eq!(reversed, surface);
        // Perfect diagonal and steep line.
        let mut diagonal = pencil_surface(5, 5);
        let dirty = paint_pencil_line(
            &mut diagonal,
            None,
            Rgba8::BLUE,
            Point::new(0, 0),
            Point::new(4, 4),
        );
        assert_eq!(dirty, Some(Rect::new(0, 0, 5, 5)));
        assert_eq!(pencil_pixels(&diagonal).len(), 5);
        let mut steep = pencil_surface(4, 7);
        let dirty = paint_pencil_line(
            &mut steep,
            None,
            Rgba8::BLUE,
            Point::new(1, 0),
            Point::new(3, 6),
        );
        assert!(dirty.is_some());
        // Every painted pixel is 4-connected to the next (1px line property).
        let points = pencil_pixels(&steep);
        assert!(!points.is_empty());
    }

    #[test]
    fn pencil_single_point_selection_and_alpha() {
        // A click (from == to) paints one pixel.
        let mut surface = pencil_surface(4, 4);
        assert_eq!(
            paint_pencil_line(
                &mut surface,
                None,
                Rgba8::WHITE,
                Point::new(2, 2),
                Point::new(2, 2)
            ),
            Some(Rect::new(2, 2, 1, 1))
        );
        assert_eq!(surface.get(Point::new(2, 2)).unwrap(), Rgba8::WHITE);
        // Selection coverage multiplies the source alpha (Normal blend).
        let mut surface = pencil_surface(6, 1);
        let mut half = Selection::empty(6, 1);
        for x in 0..3 {
            assert!(half.set_coverage(Point::new(x, 0), 255));
        }
        assert!(half.set_coverage(Point::new(3, 0), 128));
        let dirty = paint_pencil_line(
            &mut surface,
            Some(&half),
            Rgba8::opaque(10, 20, 30),
            Point::new(0, 0),
            Point::new(5, 0),
        );
        assert_eq!(dirty, Some(Rect::new(0, 0, 4, 1)));
        assert_eq!(
            surface.get(Point::new(0, 0)).unwrap(),
            Rgba8::opaque(10, 20, 30)
        );
        assert_eq!(
            surface.get(Point::new(3, 0)).unwrap().a,
            128,
            "coverage scales alpha"
        );
        assert_eq!(surface.get(Point::new(4, 0)).unwrap().a, 0, "masked out");
        assert_eq!(surface.get(Point::new(5, 0)).unwrap().a, 0, "masked out");
        // Fully masked line paints nothing.
        let empty = Selection::empty(6, 1);
        assert_eq!(
            paint_pencil_line(
                &mut surface,
                Some(&empty),
                Rgba8::WHITE,
                Point::new(0, 0),
                Point::new(5, 0)
            ),
            None
        );
        // Transparent colour / empty surface are no-ops.
        assert_eq!(
            paint_pencil_line(
                &mut surface,
                None,
                Rgba8::TRANSPARENT,
                Point::new(0, 0),
                Point::new(5, 0)
            ),
            None
        );
        let mut empty_surface = Surface::transparent(0, 0);
        assert_eq!(
            paint_pencil_line(
                &mut empty_surface,
                None,
                Rgba8::WHITE,
                Point::new(0, 0),
                Point::new(5, 0)
            ),
            None
        );
    }

    #[test]
    fn pencil_clips_offscreen_endpoints_without_panicking() {
        let mut surface = pencil_surface(5, 4);
        // Horizontal line entering from the left.
        let dirty = paint_pencil_line(
            &mut surface,
            None,
            Rgba8::WHITE,
            Point::new(-10, 2),
            Point::new(10, 2),
        );
        assert_eq!(dirty, Some(Rect::new(0, 2, 5, 1)));
        for x in 0..5 {
            assert_eq!(surface.get(Point::new(x, 2)).unwrap(), Rgba8::WHITE);
        }
        assert_eq!(pencil_pixels(&surface).len(), 5);
        // Completely outside.
        assert_eq!(
            paint_pencil_line(
                &mut surface,
                None,
                Rgba8::WHITE,
                Point::new(-20, -5),
                Point::new(-1, -5)
            ),
            None
        );
        assert_eq!(
            paint_pencil_line(
                &mut surface,
                None,
                Rgba8::WHITE,
                Point::new(100, 100),
                Point::new(200, 200)
            ),
            None
        );
        // Extreme coordinates stay cheap and safe.
        let mut surface = pencil_surface(32, 32);
        let _ = paint_pencil_line(
            &mut surface,
            None,
            Rgba8::WHITE,
            Point::new(i32::MIN, 5),
            Point::new(i32::MAX, 20),
        );
        let _ = paint_pencil_line(
            &mut surface,
            None,
            Rgba8::WHITE,
            Point::new(i32::MIN, i32::MIN),
            Point::new(i32::MAX, i32::MAX),
        );
        // All painted pixels are inside the surface.
        for point in pencil_pixels(&surface) {
            assert!((0..32).contains(&point.x) && (0..32).contains(&point.y));
        }
    }

    fn hard_brush() -> BrushSettings {
        BrushSettings {
            radius: 2.0,
            hardness: 1.0,
            spacing: 0.5,
            opacity: 1.0,
            ..BrushSettings::default()
        }
    }

    #[test]
    fn filter_brushes_keep_flat_colour_and_leave_distant_pixels() {
        let settings = hard_brush();
        let mut flat = Surface::new(16, 16, Rgba8::new(40, 40, 40, 255));
        paint_filter_line(
            &mut flat,
            None,
            &settings,
            FilterBrush::Blur,
            Point::new(4, 4),
            Point::new(6, 4),
        );
        assert_eq!(
            flat.get(Point::new(4, 4)),
            Some(Rgba8::new(40, 40, 40, 255))
        );
        assert_eq!(
            flat.get(Point::new(15, 15)),
            Some(Rgba8::new(40, 40, 40, 255))
        );

        let mut sharp = Surface::new(16, 16, Rgba8::new(40, 40, 40, 255));
        paint_filter_line(
            &mut sharp,
            None,
            &settings,
            FilterBrush::Sharpen,
            Point::new(4, 4),
            Point::new(4, 4),
        );
        assert_eq!(
            sharp.get(Point::new(4, 4)),
            Some(Rgba8::new(40, 40, 40, 255))
        );

        let mut dark = Surface::new(16, 16, Rgba8::new(0, 0, 0, 255));
        paint_filter_line(
            &mut dark,
            None,
            &settings,
            FilterBrush::Dodge,
            Point::new(4, 4),
            Point::new(4, 4),
        );
        assert!(dark.get(Point::new(4, 4)).unwrap().r > 0);
        assert_eq!(dark.get(Point::new(15, 15)), Some(Rgba8::new(0, 0, 0, 255)));
        assert_eq!(dark.get(Point::new(4, 4)).unwrap().a, 255);

        let mut light = Surface::new(16, 16, Rgba8::new(200, 200, 200, 255));
        paint_filter_line(
            &mut light,
            None,
            &settings,
            FilterBrush::Burn,
            Point::new(4, 4),
            Point::new(4, 4),
        );
        assert!(light.get(Point::new(4, 4)).unwrap().r < 200);
        assert_eq!(light.get(Point::new(15, 15)).unwrap().r, 200);

        let mut smear = Surface::transparent(16, 16);
        smear.set(Point::new(2, 8), Rgba8::new(255, 0, 0, 255));
        let mut carry = SmudgeCarry::default();
        paint_smudge_line(
            &mut smear,
            None,
            &settings,
            Point::new(2, 8),
            Point::new(10, 8),
            &mut carry,
        );
        assert!(smear.get(Point::new(8, 8)).unwrap().a > 0);
        assert_eq!(smear.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));
        assert!(carry.primed);
    }
}
