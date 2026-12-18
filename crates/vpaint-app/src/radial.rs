//! Radiales Window-Menü: reine Trefferprüfung und Segmentgeometrie.
//!
//! Winkel 0 zeigt nach Osten. Positiv ist im Bildschirmraum (y nach unten)
//! im Uhrzeigersinn. Segment 0 beginnt oben.

use eframe::egui;

use crate::app::PanelKind;

pub(crate) const INNER_RADIUS: f32 = 46.0;
pub(crate) const OUTER_RADIUS: f32 = 124.0;
const SEGMENTS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RadialWheel {
    pub(crate) center: egui::Pos2,
    pub(crate) inner_radius: f32,
    pub(crate) outer_radius: f32,
    pub(crate) segments: usize,
    /// Startwinkel von Segment 0, Radiant.
    pub(crate) start_angle: f32,
}

impl RadialWheel {
    pub(crate) fn standard(center: egui::Pos2) -> Self {
        Self {
            center,
            inner_radius: INNER_RADIUS,
            outer_radius: OUTER_RADIUS,
            segments: SEGMENTS,
            start_angle: -std::f32::consts::FRAC_PI_2,
        }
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

/// Segment unter `point`, oder `None` in der Mitte, außerhalb und bei ungültigen Werten.
/// Der Startstrahl gehört zum Segment, der Endstrahl zum nächsten.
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

/// Der Öffnungsklick darf das Menü nicht im selben Frame wieder schließen.
pub(crate) fn radial_should_dismiss(
    opened_this_interaction: bool,
    escape: bool,
    clicked_outside: bool,
) -> bool {
    if opened_this_interaction {
        return false;
    }
    escape || clicked_outside
}

/// Klappt genau das getroffene Panel um. `None` und ungültige Indizes ändern nichts.
pub(crate) fn apply_radial_toggle(mut visible: [bool; SEGMENTS], index: Option<usize>) -> [bool; SEGMENTS] {
    if let Some(index) = index.filter(|index| *index < visible.len()) {
        visible[index] = !visible[index];
    }
    visible
}

pub(crate) fn panel_for_segment(index: usize) -> Option<PanelKind> {
    PanelKind::ALL.get(index).copied()
}

/// Setzt das Rad unter den Window-Knopf und hält es im Bildschirm.
pub(crate) fn place_wheel(anchor: egui::Rect, screen: egui::Rect, outer: f32) -> RadialWheel {
    let outer = if outer.is_finite() && outer > 0.0 {
        outer
    } else {
        OUTER_RADIUS
    };
    let margin = outer + 16.0;
    let mut center = egui::pos2(anchor.center().x, anchor.bottom() + outer + 18.0);
    if !center.x.is_finite() {
        center.x = screen.center().x;
    }
    if !center.y.is_finite() {
        center.y = screen.center().y;
    }
    if screen.width() > margin * 2.0 {
        center.x = center.x.clamp(screen.left() + margin, screen.right() - margin);
    } else if screen.width().is_finite() {
        center.x = screen.center().x;
    }
    if screen.height() > margin * 2.0 {
        center.y = center.y.clamp(screen.top() + margin, screen.bottom() - margin);
    } else if screen.height().is_finite() {
        center.y = screen.center().y;
    }
    let mut wheel = RadialWheel::standard(center);
    wheel.outer_radius = outer;
    wheel
}

pub(crate) fn sector_points(wheel: RadialWheel, index: usize, steps: usize) -> Vec<egui::Pos2> {
    let Some((start, end)) = wheel.segment_angles(index) else {
        return Vec::new();
    };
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

pub(crate) fn paint_glyph(painter: &egui::Painter, rect: egui::Rect, panel: PanelKind, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.6_f32, color);
    let p = |x: f32, y: f32| rect.min + egui::vec2(rect.width() * x, rect.height() * y);
    match panel {
        PanelKind::Tools => {
            painter.line_segment([p(0.22, 0.78), p(0.72, 0.28)], stroke);
            painter.circle_filled(p(0.78, 0.22), rect.width() * 0.12, color);
        }
        PanelKind::History => {
            painter.circle_stroke(rect.center(), rect.width() * 0.28, stroke);
            painter.line_segment([p(0.50, 0.18), p(0.50, 0.38)], stroke);
            painter.line_segment([p(0.50, 0.18), p(0.68, 0.28)], stroke);
        }
        PanelKind::Layers => {
            for offset in [0.18_f32, 0.38, 0.58] {
                painter.rect_stroke(
                    egui::Rect::from_min_size(p(0.18, offset), egui::vec2(rect.width() * 0.64, rect.height() * 0.16)),
                    1.0,
                    stroke,
                    egui::StrokeKind::Outside,
                );
            }
        }
        PanelKind::Colors => {
            painter.circle_stroke(rect.center(), rect.width() * 0.32, stroke);
            painter.circle_filled(p(0.38, 0.42), rect.width() * 0.12, color);
        }
        PanelKind::Settings => {
            painter.circle_stroke(rect.center(), rect.width() * 0.16, stroke);
            for index in 0..6 {
                let angle = index as f32 * std::f32::consts::FRAC_PI_3;
                let inner = rect.center() + egui::vec2(angle.cos(), angle.sin()) * rect.width() * 0.22;
                let outer = rect.center() + egui::vec2(angle.cos(), angle.sin()) * rect.width() * 0.40;
                painter.line_segment([inner, outer], stroke);
            }
        }
    }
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
        assert_eq!(
            radial_hit(wheel, wheel.point_at(0.0, wheel.inner_radius - 1.0)),
            None
        );
        assert_eq!(
            radial_hit(wheel, wheel.point_at(0.0, wheel.outer_radius + 2.0)),
            None
        );
        assert_eq!(radial_hit(wheel, egui::pos2(f32::NAN, 200.0)), None);
        assert_eq!(radial_hit(wheel, egui::pos2(f32::INFINITY, 0.0)), None);
        let mut empty = wheel;
        empty.segments = 0;
        assert_eq!(radial_hit(empty, wheel.point_at(0.0, 80.0)), None);
    }

    #[test]
    fn each_segment_hits_its_midpoint_and_maps_to_a_panel() {
        let wheel = wheel();
        let radius = (wheel.inner_radius + wheel.outer_radius) * 0.5;
        for index in 0..wheel.segments {
            let point = wheel.segment_midpoint(index, radius).expect("midpoint");
            assert_eq!(radial_hit(wheel, point), Some(index));
            assert_eq!(panel_for_segment(index), Some(PanelKind::ALL[index]));
        }
        assert_eq!(panel_for_segment(5), None);
        assert_eq!(panel_for_segment(0), Some(PanelKind::Tools));
        assert_eq!(panel_for_segment(4), Some(PanelKind::Settings));
    }

    #[test]
    fn start_ray_belongs_to_the_segment_and_end_ray_to_the_next() {
        let wheel = wheel();
        let radius = 80.0;
        let (start, end) = wheel.segment_angles(0).expect("angles");
        assert_eq!(radial_hit(wheel, wheel.point_at(start, radius)), Some(0));
        assert_eq!(radial_hit(wheel, wheel.point_at(end, radius)), Some(1));
        let (last_start, last_end) = wheel.segment_angles(4).expect("last");
        assert_eq!(radial_hit(wheel, wheel.point_at(last_start, radius)), Some(4));
        assert_eq!(radial_hit(wheel, wheel.point_at(last_end - 0.001, radius)), Some(4));
    }

    #[test]
    fn opening_click_does_not_dismiss_the_pie() {
        assert!(!radial_should_dismiss(true, false, true));
        assert!(!radial_should_dismiss(true, true, true));
        assert!(radial_should_dismiss(false, true, false));
        assert!(radial_should_dismiss(false, false, true));
        assert!(!radial_should_dismiss(false, false, false));
    }

    #[test]
    fn toggle_flips_only_the_hit_segment() {
        let visible = [true, true, false, true, false];
        assert_eq!(
            apply_radial_toggle(visible, Some(2)),
            [true, true, true, true, false]
        );
        assert_eq!(
            apply_radial_toggle(visible, Some(0)),
            [false, true, false, true, false]
        );
        assert_eq!(apply_radial_toggle(visible, None), visible);
        assert_eq!(apply_radial_toggle(visible, Some(9)), visible);
    }

    #[test]
    fn place_wheel_sits_under_the_anchor_and_stays_on_screen() {
        let screen = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1280.0, 800.0));
        let anchor = egui::Rect::from_min_max(egui::pos2(400.0, 4.0), egui::pos2(470.0, 28.0));
        let placed = place_wheel(anchor, screen, OUTER_RADIUS);
        assert!(placed.center.y > anchor.bottom());
        assert!(placed.center.x > screen.left() + OUTER_RADIUS);
        assert!(placed.center.x < screen.right() - OUTER_RADIUS);

        let edge = egui::Rect::from_min_max(egui::pos2(1240.0, 0.0), egui::pos2(1276.0, 24.0));
        let clamped = place_wheel(edge, screen, OUTER_RADIUS);
        assert!(clamped.center.x <= screen.right() - OUTER_RADIUS - 16.0 + 0.1);
        assert!(clamped.center.y.is_finite() && clamped.center.x.is_finite());
    }
}
