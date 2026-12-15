//! Fläche statt Kisten: keine hellen Trennlinien, Auswahl nur als Cyan-Strich,
//! Buttons nur mit unterer Kante und rechter Kante auf halber Höhe.

use eframe::egui;

use crate::settings::Theme;

pub(crate) const CYAN: egui::Color32 = egui::Color32::from_rgb(64, 224, 255);
const CYAN_DIM: egui::Color32 = egui::Color32::from_rgb(28, 120, 148);

pub(crate) fn surface_fill(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Dark => egui::Color32::from_gray(26),
        Theme::Light => egui::Color32::from_gray(244),
    }
}

pub(crate) fn toolbar_fill(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Dark => egui::Color32::from_gray(14),
        Theme::Light => egui::Color32::from_gray(226),
    }
}

fn text_color(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Dark => egui::Color32::WHITE,
        Theme::Light => egui::Color32::from_rgb(28, 32, 36),
    }
}

fn track_fill(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Dark => egui::Color32::from_gray(40),
        Theme::Light => egui::Color32::from_gray(214),
    }
}

fn field_fill(theme: Theme) -> egui::Color32 {
    match theme {
        Theme::Dark => egui::Color32::from_gray(18),
        Theme::Light => egui::Color32::from_gray(236),
    }
}

fn flat_widget(fill: egui::Color32, fg: egui::Color32) -> egui::style::WidgetVisuals {
    egui::style::WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: egui::Color32::TRANSPARENT,
        bg_stroke: egui::Stroke::NONE,
        corner_radius: egui::CornerRadius::ZERO,
        fg_stroke: egui::Stroke::new(1.0_f32, fg),
        expansion: 0.0,
    }
}

/// Flacht die egui-Visuals ab und setzt Cyan als Akzent. `dark_mode` bleibt.
pub(crate) fn apply(visuals: &mut egui::Visuals, theme: Theme) {
    let text = text_color(theme);
    let surface = surface_fill(theme);
    let field = field_fill(theme);
    let track = track_fill(theme);
    visuals.panel_fill = surface;
    visuals.window_fill = surface;
    visuals.faint_bg_color = surface;
    visuals.extreme_bg_color = field;
    visuals.code_bg_color = field;
    visuals.hyperlink_color = CYAN;
    visuals.warn_fg_color = egui::Color32::from_rgb(255, 196, 64);
    visuals.error_fg_color = egui::Color32::from_rgb(255, 96, 96);
    visuals.window_stroke = egui::Stroke::NONE;
    visuals.window_corner_radius = egui::CornerRadius::ZERO;
    visuals.menu_corner_radius = egui::CornerRadius::ZERO;
    visuals.selection.bg_fill = egui::Color32::TRANSPARENT;
    visuals.selection.stroke = egui::Stroke::new(2.0_f32, CYAN);
    visuals.widgets.noninteractive = flat_widget(surface, text);
    // gray_out mischt auf weak_bg_fill. Dieselbe Farbe wie der Text lässt
    // schwache und deaktivierte Schrift weiß, statt sie auszugrauen.
    visuals.widgets.noninteractive.weak_bg_fill = text;
    visuals.widgets.inactive = flat_widget(track, text);
    visuals.widgets.hovered = flat_widget(track, CYAN);
    visuals.widgets.active = flat_widget(track, CYAN);
    visuals.widgets.open = flat_widget(track, CYAN);
}

pub(crate) fn toolbar_frame(style: &egui::Style, theme: Theme) -> egui::Frame {
    egui::Frame::side_top_panel(style)
        .fill(toolbar_fill(theme))
        .stroke(egui::Stroke::NONE)
}

pub(crate) fn surface_frame(style: &egui::Style, theme: Theme) -> egui::Frame {
    egui::Frame::side_top_panel(style)
        .fill(surface_fill(theme))
        .stroke(egui::Stroke::NONE)
}

pub(crate) fn heading(ui: &mut egui::Ui, text: impl Into<String>) {
    ui.label(egui::RichText::new(text.into()).heading().color(CYAN));
}

/// Ebenen-Leiste: Buttons und Namen eine Stufe größer als der Rest.
pub(crate) fn enlarge_layers_text(ui: &mut egui::Ui) {
    let style = ui.style_mut();
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional(16.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(18.0),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional(18.0),
    );
}

/// Reglerknopf ist bei egui Füllung = Schiene, Rand = Textfarbe. Danach nur
/// Kreise mit genau dieser Kombination auf einfarbiges Cyan setzen.
pub(crate) fn solid_slider_handles(ctx: &egui::Context, theme: Theme) {
    let rail = track_fill(theme);
    let layers: Vec<egui::LayerId> = ctx.memory(|memory| memory.layer_ids().collect());
    ctx.graphics_mut(|graphics| {
        for layer_id in layers {
            let Some(list) = graphics.get_mut(layer_id) else {
                continue;
            };
            let end = list.next_idx().0;
            for index in 0..end {
                list.mutate_shape(egui::layers::ShapeIdx(index), |clipped| {
                    recolor_slider_knob(&mut clipped.shape, rail);
                });
            }
        }
    });
}

fn recolor_slider_knob(shape: &mut egui::Shape, rail: egui::Color32) {
    match shape {
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                recolor_slider_knob(shape, rail);
            }
        }
        egui::Shape::Circle(circle) if circle.fill == rail && circle.stroke.width > 0.0 => {
            circle.fill = CYAN;
            circle.stroke = egui::Stroke::NONE;
        }
        _ => {}
    }
}

pub(crate) fn button(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(CornerButton::new(text))
}

pub(crate) fn small_button(ui: &mut egui::Ui, text: impl Into<egui::WidgetText>) -> egui::Response {
    ui.add(CornerButton::new(text).small())
}

pub(crate) fn selectable(
    ui: &mut egui::Ui,
    selected: bool,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    ui.add(UnderlineSelect::new(selected, text))
}

pub(crate) fn tool_selectable(
    ui: &mut egui::Ui,
    selected: bool,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    ui.add(UnderlineSelect::new(selected, text).keep_text())
}

pub(crate) fn selectable_value<Value: PartialEq>(
    ui: &mut egui::Ui,
    current: &mut Value,
    value: Value,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    let selected = *current == value;
    let response = selectable(ui, selected, text);
    if response.clicked() && ui.is_enabled() {
        *current = value;
    }
    response
}

/// Button ohne Füllung: nur die linke und die untere Kante, in Cyan.
pub(crate) struct CornerButton {
    text: egui::WidgetText,
    small: bool,
}

impl CornerButton {
    pub(crate) fn new(text: impl Into<egui::WidgetText>) -> Self {
        Self {
            text: text.into(),
            small: false,
        }
    }

    pub(crate) fn small(mut self) -> Self {
        self.small = true;
        self
    }
}

impl egui::Widget for CornerButton {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let padding = if self.small {
            egui::vec2(6.0, 1.0)
        } else {
            ui.spacing().button_padding
        };
        let wrap = (ui.available_width() - padding.x * 2.0).max(0.0);
        let style = if self.small {
            egui::TextStyle::Small
        } else {
            egui::TextStyle::Button
        };
        let galley = self.text.into_galley(ui, None, wrap, style);
        let mut size = galley.size() + padding * 2.0;
        if !self.small {
            size.y = size.y.max(ui.spacing().interact_size.y);
        }
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let color = corner_color(ui, &response);
            let stroke = egui::Stroke::new(if self.small { 1.0_f32 } else { 1.5_f32 }, color);
            let painter = ui.painter();
            for (a, b) in corner_mark(rect) {
                painter.line_segment([a, b], stroke);
            }
            let text_color = if ui.is_enabled() {
                if response.hovered() || response.highlighted() {
                    CYAN
                } else {
                    ui.visuals().text_color()
                }
            } else {
                ui.visuals().text_color()
            };
            let pos = egui::Align2::LEFT_CENTER
                .align_size_within_rect(galley.size(), rect.shrink2(padding))
                .min;
            painter.galley(pos, galley, text_color);
        }
        response
    }
}

fn corner_color(ui: &egui::Ui, response: &egui::Response) -> egui::Color32 {
    if !ui.is_enabled() {
        return ui.visuals().text_color();
    }
    if response.hovered() || response.highlighted() {
        CYAN
    } else {
        CYAN_DIM
    }
}

/// Auswahl ohne Fläche: nur eine Cyan-Linie unter dem Text.
struct UnderlineSelect {
    selected: bool,
    text: egui::WidgetText,
    keep_text: bool,
}

impl UnderlineSelect {
    fn new(selected: bool, text: impl Into<egui::WidgetText>) -> Self {
        Self {
            selected,
            text: text.into(),
            keep_text: false,
        }
    }

    fn keep_text(mut self) -> Self {
        self.keep_text = true;
        self
    }
}

impl egui::Widget for UnderlineSelect {
    fn ui(self, ui: &mut egui::Ui) -> egui::Response {
        let padding = ui.spacing().button_padding;
        let wrap = (ui.available_width() - padding.x * 2.0).max(0.0);
        let galley = self.text.into_galley(ui, None, wrap, egui::TextStyle::Button);
        let mut size = galley.size() + padding * 2.0;
        size.y = (size.y + 3.0).max(ui.spacing().interact_size.y);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        if ui.is_rect_visible(rect) {
            let text_color = if self.keep_text || !ui.is_enabled() {
                ui.visuals().text_color()
            } else if self.selected || response.hovered() {
                CYAN
            } else {
                ui.visuals().text_color()
            };
            let text_rect =
                egui::Align2::LEFT_CENTER.align_size_within_rect(galley.size(), rect.shrink2(padding));
            ui.painter().galley(text_rect.min, galley, text_color);
            if self.selected {
                let y = (text_rect.bottom() + 2.0).min(rect.bottom() - 1.0);
                ui.painter().hline(
                    text_rect.x_range(),
                    y,
                    egui::Stroke::new(2.0_f32, CYAN),
                );
            }
        }
        response
    }
}

/// Untere Kante voll, rechte Kante nur die halbe Höhe, am unteren Eck angesetzt.
pub(crate) fn corner_mark(rect: egui::Rect) -> [(egui::Pos2, egui::Pos2); 2] {
    let mid_y = rect.center().y;
    [
        (rect.left_bottom(), rect.right_bottom()),
        (rect.right_bottom(), egui::pos2(rect.right(), mid_y)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apply_keeps_mode_and_drops_selection_fill() {
        let mut dark = egui::Visuals::dark();
        apply(&mut dark, Theme::Dark);
        assert!(dark.dark_mode);
        assert_eq!(dark.selection.bg_fill, egui::Color32::TRANSPARENT);
        assert_eq!(dark.selection.stroke.color, CYAN);
        assert_eq!(dark.window_stroke, egui::Stroke::NONE);
        assert_eq!(dark.widgets.noninteractive.bg_stroke, egui::Stroke::NONE);
        assert_eq!(dark.text_color(), egui::Color32::WHITE);
        assert!(dark.weak_text_color().r() >= 250);
        assert!(toolbar_fill(Theme::Dark).r() < surface_fill(Theme::Dark).r());

        let mut light = egui::Visuals::light();
        apply(&mut light, Theme::Light);
        assert!(!light.dark_mode);
        assert_eq!(light.selection.bg_fill, egui::Color32::TRANSPARENT);
    }

    #[test]
    fn corner_mark_keeps_the_bottom_and_halves_the_right_edge() {
        let rect = egui::Rect::from_min_max(egui::pos2(10.0, 20.0), egui::pos2(50.0, 60.0));
        let [bottom, right] = corner_mark(rect);
        assert_eq!(bottom.0, rect.left_bottom());
        assert_eq!(bottom.1, rect.right_bottom());
        assert_eq!(right.0, rect.right_bottom());
        assert_eq!(right.1.x, rect.right());
        assert!((right.1.y - rect.center().y).abs() < 1e-4);
        let right_len = (right.1.y - right.0.y).abs();
        assert!((right_len - rect.height() * 0.5).abs() < 1e-4);
        assert!(right_len < rect.height());
    }
}
