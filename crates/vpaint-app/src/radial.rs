//! Einzelne radiale Panel-Menüs: Geometrie, Trefferprüfung und Aktionsmodell.
//! Es gibt bewusst kein globales Window-Wheel und keinen Scrim.

use eframe::egui;
use vpaint_core::{Rgba8, Tool};

pub(crate) const INNER_RADIUS: f32 = 48.0;
pub(crate) const OUTER_RADIUS: f32 = 140.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RadialWheel {
    pub(crate) center: egui::Pos2,
    pub(crate) inner_radius: f32,
    pub(crate) outer_radius: f32,
    pub(crate) segments: usize,
    pub(crate) start_angle: f32,
}

impl RadialWheel {
    #[cfg(test)]
    pub(crate) fn for_items(center: egui::Pos2, segments: usize) -> Self {
        Self::with_outer_radius(center, segments, OUTER_RADIUS)
    }

    pub(crate) fn with_outer_radius(center: egui::Pos2, segments: usize, outer: f32) -> Self {
        let outer = if outer.is_finite() {
            outer.max(1.0)
        } else {
            OUTER_RADIUS
        };
        Self {
            center,
            inner_radius: outer * (INNER_RADIUS / OUTER_RADIUS),
            outer_radius: outer,
            segments,
            start_angle: -std::f32::consts::FRAC_PI_2,
        }
    }

    #[cfg(test)]
    pub(crate) fn standard(center: egui::Pos2) -> Self {
        Self::for_items(center, 5)
    }

    pub(crate) fn segment_span(self) -> f32 {
        if self.segments == 0 {
            return 0.0;
        }
        std::f32::consts::TAU / self.segments as f32
    }

    pub(crate) fn segment_angles(self, index: usize) -> Option<(f32, f32)> {
        if index >= self.segments || self.segment_span() <= 0.0 {
            return None;
        }
        let start = self.start_angle + self.segment_span() * index as f32;
        Some((start, start + self.segment_span()))
    }

    pub(crate) fn point_at(self, angle: f32, radius: f32) -> egui::Pos2 {
        egui::pos2(
            self.center.x + angle.cos() * radius,
            self.center.y + angle.sin() * radius,
        )
    }

    pub(crate) fn segment_midpoint(self, index: usize, radius: f32) -> Option<egui::Pos2> {
        let (start, end) = self.segment_angles(index)?;
        Some(self.point_at((start + end) * 0.5, radius))
    }
}

pub(crate) struct RadialToolLayout {
    pub(crate) icon: egui::Rect,
    pub(crate) label: egui::Pos2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RadialRing {
    Outer,
    Inner,
}

/// Innen- und Außenring haben getrennte Radien und Segmentzahlen. Der Gap ist
/// auch die No-Hit-Zone, damit visuelle und interaktive Geometrie übereinstimmen.
pub(crate) fn ring_wheel(wheel: RadialWheel, ring: RadialRing, segments: usize) -> RadialWheel {
    let split = wheel.inner_radius + (wheel.outer_radius - wheel.inner_radius) * 0.58;
    match ring {
        RadialRing::Inner => RadialWheel {
            outer_radius: (split - 1.5).max(wheel.inner_radius + 1.0),
            segments,
            ..wheel
        },
        RadialRing::Outer => RadialWheel {
            inner_radius: (split + 1.5).min(wheel.outer_radius - 1.0),
            segments,
            ..wheel
        },
    }
}

/// Schrift fuer radiale Labels: immer regulaeres Lato/DejaVu, ganzzahlige
/// Groesse, damit Text auch bei duennen UI-Fonts klar lesbar bleibt.
fn radial_family() -> egui::FontFamily {
    use std::sync::OnceLock;
    static FAMILY: OnceLock<egui::FontFamily> = OnceLock::new();
    FAMILY
        .get_or_init(|| egui::FontFamily::Name("vpaint-radial".into()))
        .clone()
}

pub(crate) fn radial_font(size: f32) -> egui::FontId {
    egui::FontId::new(size.round().max(9.0), radial_family())
}

pub(crate) struct ArcGlyph {
    pub pos: egui::Pos2,
    pub angle: f32,
}

/// Places already-measured glyphs on an arc. One measurement, no second layout.
pub(crate) fn arc_glyph_layout(
    center: egui::Pos2,
    radius: f32,
    center_angle: f32,
    advances: &[f32],
    heights: &[f32],
    bottom: bool,
    ppp: f32,
) -> Vec<ArcGlyph> {
    let total: f32 = advances.iter().copied().sum();
    if total <= 0.0 || !total.is_finite() || !radius.is_finite() || radius <= 1.0 {
        return Vec::new();
    }
    let span = total / radius;
    let start = if bottom {
        center_angle + span * 0.5
    } else {
        center_angle - span * 0.5
    };
    let ppp = if ppp.is_finite() && ppp > 0.0 { ppp } else { 1.0 };
    let mut cursor = 0.0;
    let mut placed = Vec::with_capacity(advances.len());
    for (index, advance) in advances.iter().copied().enumerate() {
        let height = heights.get(index).copied().unwrap_or(advance);
        let mid = cursor + advance * 0.5;
        let theta = if bottom {
            start - mid / radius
        } else {
            start + mid / radius
        };
        let pos = center + egui::vec2(theta.cos(), theta.sin()) * radius;
        let angle = if bottom {
            theta - std::f32::consts::FRAC_PI_2
        } else {
            theta + std::f32::consts::FRAC_PI_2
        };
        let half = egui::vec2(advance * 0.5, height * 0.5);
        let rotated = egui::vec2(
            half.x * angle.cos() - half.y * angle.sin(),
            half.x * angle.sin() + half.y * angle.cos(),
        );
        let text_pos = pos - rotated;
        placed.push(ArcGlyph {
            pos: egui::pos2(
                (text_pos.x * ppp).round() / ppp,
                (text_pos.y * ppp).round() / ppp,
            ),
            angle,
        });
        cursor += advance;
    }
    placed
}

/// Schreibt Text als Bogen entlang des Kreises. `bottom` dreht die
/// Laufrichtung um, damit Titel unten ebenfalls von links nach rechts lesbar
/// sind; jedes Zeichen wird tangential rotiert.
pub(crate) fn paint_arc_text(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    center_angle: f32,
    text: &str,
    font_size: f32,
    color: egui::Color32,
    bottom: bool,
) {
    if text.is_empty() || !radius.is_finite() || radius <= 1.0 {
        return;
    }
    let font = radial_font(font_size);
    let galleys: Vec<_> = text
        .chars()
        .map(|ch| painter.layout_no_wrap(ch.to_string(), font.clone(), color))
        .collect();
    let advances: Vec<f32> = galleys.iter().map(|galley| galley.size().x).collect();
    let heights: Vec<f32> = galleys.iter().map(|galley| galley.size().y).collect();
    let placed = arc_glyph_layout(
        center,
        radius,
        center_angle,
        &advances,
        &heights,
        bottom,
        painter.ctx().pixels_per_point(),
    );
    for (galley, glyph) in galleys.into_iter().zip(placed) {
        let mut shape = egui::epaint::TextShape::new(glyph.pos, galley, color);
        shape.angle = glyph.angle;
        painter.add(egui::Shape::Text(shape));
    }
}

/// Kuerzt einen Text auf eine Breite (gemessen mit der egui-Galley), damit
/// Labels nicht aus ihrem Kreis/Segment herauslaufen.
pub(crate) fn fit_label(
    painter: &egui::Painter,
    label: &str,
    max_width: f32,
    font_size: f32,
    color: egui::Color32,
) -> (String, egui::FontId) {
    let font = radial_font(font_size);
    let max_width = if max_width.is_finite() {
        max_width.max(8.0)
    } else {
        1000.0
    };
    let mut text = label.to_owned();
    while text.chars().count() > 1 {
        if painter
            .layout_no_wrap(text.clone(), font.clone(), color)
            .size()
            .x
            <= max_width
        {
            break;
        }
        text.pop();
    }
    (text, font)
}

/// Ziel-Startwinkel, damit Segment `index` eines Rings mittig oben steht.
/// `current` wird fuer den kuerzesten Drehweg beruecksichtigt.
pub(crate) fn radial_top_angle(current: f32, index: usize, segments: usize) -> f32 {
    if segments == 0 {
        return current;
    }
    let span = std::f32::consts::TAU / segments as f32;
    let raw = -std::f32::consts::FRAC_PI_2 - (index as f32 + 0.5) * span;
    raw + ((current - raw) / std::f32::consts::TAU).round() * std::f32::consts::TAU
}

pub(crate) fn radial_ring_hit(
    wheel: RadialWheel,
    point: egui::Pos2,
    outer_segments: usize,
    inner_segments: usize,
) -> Option<(RadialRing, usize)> {
    radial_hit(ring_wheel(wheel, RadialRing::Inner, inner_segments), point)
        .map(|index| (RadialRing::Inner, index))
        .or_else(|| {
            radial_hit(ring_wheel(wheel, RadialRing::Outer, outer_segments), point)
                .map(|index| (RadialRing::Outer, index))
        })
}

/// Icon und Label liegen auf getrennten Radien desselben Segments; beide folgen
/// dem Size-Regler, ohne bei acht Segmenten zu kollidieren.
pub(crate) fn tool_layout(wheel: RadialWheel, index: usize) -> Option<RadialToolLayout> {
    wheel.segment_angles(index)?;
    let thickness = wheel.outer_radius - wheel.inner_radius;
    let icon_center = wheel.segment_midpoint(index, wheel.inner_radius + thickness * 0.30)?;
    let label = wheel.segment_midpoint(index, wheel.inner_radius + thickness * 0.70)?;
    let size = (wheel.outer_radius * 0.14).clamp(12.0, 24.0);
    Some(RadialToolLayout {
        icon: egui::Rect::from_center_size(icon_center, egui::vec2(size, size)),
        label,
    })
}

/// Segment unter `point`; Mitte, außerhalb und ungültige Werte sind kein Treffer.
pub(crate) fn radial_hit(wheel: RadialWheel, point: egui::Pos2) -> Option<usize> {
    if wheel.segments == 0
        || !(wheel.inner_radius.is_finite()
            && wheel.outer_radius.is_finite()
            && wheel.inner_radius >= 0.0
            && wheel.outer_radius > wheel.inner_radius
            && wheel.center.x.is_finite()
            && wheel.center.y.is_finite()
            && point.x.is_finite()
            && point.y.is_finite())
    {
        return None;
    }
    let dx = point.x - wheel.center.x;
    let dy = point.y - wheel.center.y;
    let distance = dx.hypot(dy);
    if !distance.is_finite() || distance < wheel.inner_radius || distance > wheel.outer_radius {
        return None;
    }
    let span = wheel.segment_span();
    if !(span.is_finite() && span > 0.0) {
        return None;
    }
    let from_start = (dy.atan2(dx) - wheel.start_angle).rem_euclid(std::f32::consts::TAU);
    if !from_start.is_finite() {
        return None;
    }
    let index = (from_start / span).floor() as usize;
    (index < wheel.segments).then_some(index)
}

pub(crate) fn radial_center_hit(wheel: RadialWheel, point: egui::Pos2) -> bool {
    let dx = point.x - wheel.center.x;
    let dy = point.y - wheel.center.y;
    dx.is_finite() && dy.is_finite() && dx.hypot(dy) < wheel.inner_radius
}

pub(crate) fn page_count(total: usize, per_page: usize) -> usize {
    if per_page == 0 {
        return 1;
    }
    total.div_ceil(per_page).max(1)
}

pub(crate) fn page_bounds(total: usize, per_page: usize, page: usize) -> (usize, usize, usize) {
    let pages = page_count(total, per_page);
    let page = page % pages;
    let start = page.saturating_mul(per_page).min(total);
    (start, start.saturating_add(per_page).min(total), page)
}

pub(crate) fn sector_points(wheel: RadialWheel, index: usize, steps: usize) -> Vec<egui::Pos2> {
    sector_fraction_points(wheel, index, 1.0, steps)
}

/// Teilsektor fuer die Füllanimation: `fraction` 0..=1 laeuft in
/// Leserichtung des Segments von Start zu Ende.
pub(crate) fn sector_fraction_points(
    wheel: RadialWheel,
    index: usize,
    fraction: f32,
    steps: usize,
) -> Vec<egui::Pos2> {
    let Some((start, end)) = wheel.segment_angles(index) else {
        return Vec::new();
    };
    let fraction = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if fraction <= 0.0 {
        return Vec::new();
    }
    let end = start + (end - start) * fraction;
    let steps = steps.max(1);
    let mut points = Vec::with_capacity(steps * 2 + 2);
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        points.push(wheel.point_at(start + (end - start) * t, wheel.outer_radius - 1.5));
    }
    for step in (0..=steps).rev() {
        let t = step as f32 / steps as f32;
        points.push(wheel.point_at(start + (end - start) * t, wheel.inner_radius + 1.0));
    }
    points
}

/// Normaler Theme-Fill → Akzent-Fill; Textfarbe wird separat nicht verändert.
#[cfg(test)]
pub(crate) fn blend_fill(base: egui::Color32, accent: egui::Color32, amount: f32) -> egui::Color32 {
    let amount = if amount.is_finite() {
        amount.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let channel = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
    egui::Color32::from_rgba_unmultiplied(
        channel(base.r(), accent.r()),
        channel(base.g(), accent.g()),
        channel(base.b(), accent.b()),
        channel(base.a(), accent.a()),
    )
}

#[derive(Clone)]
pub(crate) struct RadialItem {
    pub(crate) label: String,
    pub(crate) selected: bool,
    pub(crate) enabled: bool,
    pub(crate) color: Option<Rgba8>,
    pub(crate) ring: RadialRing,
    pub(crate) action: RadialAction,
}

impl RadialItem {
    pub(crate) fn new(label: impl Into<String>, action: RadialAction, ring: RadialRing) -> Self {
        Self {
            label: label.into(),
            selected: false,
            enabled: true,
            color: None,
            ring,
            action,
        }
    }
}

#[derive(Clone)]
pub(crate) struct RadialPanelModel {
    pub(crate) items: Vec<RadialItem>,
    pub(crate) center_label: String,
    pub(crate) center_action: RadialAction,
    pub(crate) top_title: &'static str,
    pub(crate) bottom_title: &'static str,
}

impl RadialPanelModel {
    pub(crate) fn new(center_label: impl Into<String>) -> Self {
        Self {
            items: Vec::new(),
            center_label: center_label.into(),
            center_action: RadialAction::NoAction,
            top_title: "",
            bottom_title: "",
        }
    }
}

#[derive(Clone)]
pub(crate) enum RadialAction {
    NoAction,
    NextPage,
    Tool(Tool),
    Undo,
    Redo,
    UndoSteps(usize),
    RedoSteps(usize),
    Primary(Rgba8),
    SelectColorTarget(crate::color_ui::ColorTarget),
    SelectLayer(Vec<usize>),
    AddLayer,
    AddGroup,
    AddChild,
    GroupLayer,
    UngroupLayer,
    DuplicateLayer,
    DeleteLayer,
    FlattenLayers,
    ToggleLayerVisibility,
    LayerProperties,
    ThemeNext,
    AccentReset,
    FontDialog,
    SettingsDialog,
    DesignNext,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel() -> RadialWheel {
        RadialWheel::standard(egui::pos2(200.0, 200.0))
    }

    #[test]
    fn center_outside_and_invalid_points_miss() {
        let wheel = wheel();
        assert_eq!(radial_hit(wheel, wheel.center), None);
        assert!(radial_center_hit(wheel, wheel.center));
        assert_eq!(
            radial_hit(wheel, wheel.point_at(0.0, wheel.inner_radius - 1.0)),
            None
        );
        assert_eq!(
            radial_hit(wheel, wheel.point_at(0.0, wheel.outer_radius + 2.0)),
            None
        );
        assert_eq!(radial_hit(wheel, egui::pos2(f32::NAN, 200.0)), None);
        assert!(!radial_center_hit(wheel, egui::pos2(f32::INFINITY, 0.0)));
        let mut empty = wheel;
        empty.segments = 0;
        assert_eq!(radial_hit(empty, wheel.point_at(0.0, 80.0)), None);
    }

    #[test]
    fn each_segment_hits_its_midpoint_and_center_is_separate() {
        let wheel = wheel();
        let radius = (wheel.inner_radius + wheel.outer_radius) * 0.5;
        for index in 0..wheel.segments {
            let point = wheel.segment_midpoint(index, radius).expect("midpoint");
            assert_eq!(radial_hit(wheel, point), Some(index));
            assert!(!radial_center_hit(wheel, point));
        }
    }

    #[test]
    fn start_ray_belongs_to_the_segment_and_end_ray_to_the_next() {
        let wheel = wheel();
        let radius = 80.0;
        let (start, end) = wheel.segment_angles(0).expect("angles");
        assert_eq!(radial_hit(wheel, wheel.point_at(start, radius)), Some(0));
        assert_eq!(radial_hit(wheel, wheel.point_at(end, radius)), Some(1));
    }

    #[test]
    fn arbitrary_item_counts_and_pages_are_supported() {
        let wheel = RadialWheel::for_items(egui::pos2(0.0, 0.0), 29);
        assert_eq!(wheel.segments, 29);
        assert_eq!(page_count(Tool::COUNT, 8), Tool::COUNT.div_ceil(8));
        let mut visited = Vec::new();
        for page in 0..page_count(Tool::COUNT, 8) {
            let (start, end, normalized) = page_bounds(Tool::COUNT, 8, page);
            assert_eq!(normalized, page);
            visited.extend(start..end);
        }
        assert_eq!(visited, (0..Tool::COUNT).collect::<Vec<_>>());
        assert_eq!(page_bounds(3, 8, 1), (0, 3, 0));
    }

    #[test]
    fn arc_glyphs_stay_on_the_circle_and_flip_when_bottom() {
        let center = egui::pos2(100.0, 80.0);
        let advances = [8.0, 10.0, 6.0];
        let heights = [12.0, 12.0, 12.0];
        let top = arc_glyph_layout(center, 40.0, -1.2, &advances, &heights, false, 1.0);
        let bottom = arc_glyph_layout(center, 40.0, -1.2, &advances, &heights, true, 1.0);
        assert_eq!(top.len(), 3);
        assert_eq!(bottom.len(), 3);
        assert!(top[0].angle < top[2].angle);
        assert!(bottom[0].angle > bottom[2].angle);
        assert!((top[1].pos.distance(center) - 40.0).abs() < 12.0);
        assert_ne!(top[0].pos, bottom[0].pos);
    }

    #[test]
    fn animated_fill_interpolates_without_touching_text() {
        let base = egui::Color32::from_rgb(20, 40, 60);
        let accent = egui::Color32::from_rgb(200, 100, 120);
        assert_eq!(blend_fill(base, accent, 0.0), base);
        assert_eq!(blend_fill(base, accent, 1.0), accent);
        assert_eq!(blend_fill(base, accent, f32::NAN), base);
        assert_eq!(
            blend_fill(base, accent, 0.5),
            egui::Color32::from_rgb(110, 70, 90)
        );
    }

    #[test]
    fn radial_size_scales_inner_radius_and_tool_layout() {
        let small = RadialWheel::with_outer_radius(egui::pos2(200.0, 200.0), 8, 70.0);
        let large = RadialWheel::with_outer_radius(egui::pos2(200.0, 200.0), 8, 220.0);
        assert_eq!(small.inner_radius, 70.0 * (INNER_RADIUS / OUTER_RADIUS));
        assert_eq!(large.inner_radius, 220.0 * (INNER_RADIUS / OUTER_RADIUS));
        let small_layout = tool_layout(small, 0).expect("small layout");
        let large_layout = tool_layout(large, 0).expect("large layout");
        assert_eq!(small_layout.icon.width(), 12.0);
        assert_eq!(large_layout.icon.width(), 24.0);
        assert!(
            small_layout.icon.center().distance(small_layout.label)
                > small_layout.icon.width() / 2.0
        );
        assert!(
            large_layout.icon.center().distance(large_layout.label)
                > large_layout.icon.width() / 2.0
        );
        assert_eq!(
            radial_hit(small, large.segment_midpoint(0, 100.0).unwrap()),
            None
        );
    }

    #[test]
    fn multi_ring_hit_testing_matches_outer_inner_and_gap() {
        for radius in [70.0, 140.0, 220.0] {
            let wheel = RadialWheel::with_outer_radius(egui::pos2(200.0, 200.0), 18, radius);
            for (ring, count) in [(RadialRing::Outer, 10), (RadialRing::Inner, 8)] {
                let ring_wheel = ring_wheel(wheel, ring, count);
                let point = ring_wheel
                    .segment_midpoint(0, (ring_wheel.inner_radius + ring_wheel.outer_radius) / 2.0)
                    .expect("ring midpoint");
                assert_eq!(radial_ring_hit(wheel, point, 10, 8), Some((ring, 0)));
            }
            let inner = ring_wheel(wheel, RadialRing::Inner, 8);
            let outer = ring_wheel(wheel, RadialRing::Outer, 10);
            let gap = inner.outer_radius + (outer.inner_radius - inner.outer_radius) / 2.0;
            assert_eq!(
                radial_ring_hit(wheel, wheel.point_at(0.0, gap), 10, 8),
                None
            );
        }
    }
}
