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
}

impl Default for BrushSettings {
    fn default() -> Self {
        Self {
            radius: 8.0,
            hardness: 0.8,
            opacity: 0.9,
            spacing: 0.25,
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
            opacity: settings.opacity,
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
                        surface.blend_pixel(p, color, BlendMode::Normal, coverage)
                    }
                }
                BrushKind::Erase => {
                    let Some(i) = surface.index(p) else {
                        continue;
                    };
                    let px = &mut surface.pixels_mut()[i];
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

#[cfg(test)]
mod tests {
    use super::*;

    fn hard(radius: f32) -> BrushSettings {
        BrushSettings {
            radius,
            hardness: 1.0,
            opacity: 1.0,
            spacing: 0.5,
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
}
