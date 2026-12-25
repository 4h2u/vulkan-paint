//! Toolbar icons. Strokes in the theme color, no icon font and no files.
//!
//! `paint` matches `Tool` exhaustively: a tool without an icon does not compile.

use vpaint_core::Tool;

/// One tool row: icon on the left, name on the right, accent underline when selected.
pub(crate) fn tool_row(ui: &mut egui::Ui, selected: bool, tool: Tool) -> egui::Response {
    let width = ui.available_width();
    let text_color = ui.visuals().text_color();
    let accent = ui.visuals().selection.stroke.color;
    let scale = crate::theme::configured_ui_font_size(ui.ctx()) / 18.0;
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(width, 22.0 * scale), egui::Sense::click());
    let icon_color = if selected || response.hovered() {
        accent
    } else {
        text_color
    };
    let icon = egui::Rect::from_min_size(
        rect.min + egui::vec2(2.0 * scale, 3.0 * scale),
        egui::vec2(16.0 * scale, 16.0 * scale),
    );
    paint(ui.painter(), icon, tool, icon_color);
    ui.painter().text(
        rect.min + egui::vec2(22.0 * scale, 3.0 * scale),
        egui::Align2::LEFT_TOP,
        tool.label(),
        egui::FontId::proportional(12.5 * scale),
        text_color,
    );
    // Show the keyboard shortcut next to the tool while hovering. Tooltips
    // already carry the full explanation (including group cycling).
    if response.hovered()
        && let Some(key) = tool.shortcut()
    {
        let label = if tool.shortcut_group().is_some() {
            format!("{} ⇄", key.to_ascii_uppercase())
        } else {
            key.to_ascii_uppercase().to_string()
        };
        let font = egui::FontId::proportional(11.0 * scale);
        let galley = ui
            .painter()
            .layout_no_wrap(label.clone(), font.clone(), accent);
        let badge = egui::Rect::from_center_size(
            egui::pos2(rect.right() - 5.0 * scale - galley.size().x / 2.0, rect.center().y),
            galley.size() + egui::vec2(8.0 * scale, 4.0 * scale),
        );
        ui.painter()
            .rect_filled(badge, 3.0 * scale, accent.gamma_multiply(0.16));
        ui.painter().text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            label,
            font,
            accent,
        );
    }
    if selected {
        let y = rect.bottom() - 1.0;
        ui.painter().line_segment(
            [
                egui::pos2(rect.left() + 22.0 * scale, y),
                egui::pos2(rect.right() - 4.0 * scale, y),
            ],
            egui::Stroke::new((2.0 * scale).max(1.0), accent),
        );
    }
    response
}

/// Compact, label-free icon button used by the narrow floating toolbar.
pub(crate) fn tool_icon_button(ui: &mut egui::Ui, selected: bool, tool: Tool) -> egui::Response {
    let scale = crate::theme::configured_ui_font_size(ui.ctx()) / 18.0;
    let cell = 26.0 * scale;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(cell, cell), egui::Sense::click());
    let accent = ui.visuals().selection.stroke.color;
    let color = if selected || response.hovered() {
        accent
    } else {
        ui.visuals().text_color()
    };
    if selected {
        ui.painter()
            .rect_filled(rect, 4.0 * scale, accent.gamma_multiply(0.16));
        ui.painter().rect_stroke(
            rect,
            4.0 * scale,
            egui::Stroke::new((1.0 * scale).max(1.0), accent),
            egui::StrokeKind::Inside,
        );
    }
    let icon = egui::Rect::from_center_size(rect.center(), egui::vec2(16.0 * scale, 16.0 * scale));
    paint(ui.painter(), icon, tool, color);
    response
}

fn at(rect: egui::Rect, x: f32, y: f32) -> egui::Pos2 {
    rect.min + egui::vec2(rect.width() * x / 16.0, rect.height() * y / 16.0)
}

fn ink(color: egui::Color32) -> egui::Stroke {
    egui::Stroke::new(1.35_f32, color)
}

fn line(
    painter: &egui::Painter,
    rect: egui::Rect,
    a: (f32, f32),
    b: (f32, f32),
    color: egui::Color32,
) {
    painter.line_segment([at(rect, a.0, a.1), at(rect, b.0, b.1)], ink(color));
}

fn circle(
    painter: &egui::Painter,
    rect: egui::Rect,
    c: (f32, f32),
    radius: f32,
    color: egui::Color32,
) {
    painter.circle_stroke(at(rect, c.0, c.1), radius, ink(color));
}

fn box_stroke(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32, rounding: f32) {
    painter.rect_stroke(rect, rounding, ink(color), egui::StrokeKind::Inside);
}

/// Draws the icon of `tool` into `rect`. Each variant has its own arm.
pub(crate) fn paint(painter: &egui::Painter, rect: egui::Rect, tool: Tool, color: egui::Color32) {
    match tool {
        Tool::Brush => {
            line(painter, rect, (4.0, 12.0), (11.0, 5.0), color);
            painter.circle_filled(at(rect, 12.0, 4.0), 1.6, color);
        }
        Tool::Eraser => {
            let body = egui::Rect::from_min_max(at(rect, 3.0, 6.0), at(rect, 13.0, 12.0));
            box_stroke(painter, body, color, 1.0);
            line(painter, rect, (5.0, 8.0), (11.0, 10.0), color);
        }
        Tool::RectSelect => corners(painter, rect, color),
        Tool::EllipseSelect => circle(painter, rect, (8.0, 8.0), 5.0, color),
        Tool::LassoSelect => {
            line(painter, rect, (3.0, 12.0), (6.0, 3.0), color);
            line(painter, rect, (6.0, 3.0), (13.0, 6.0), color);
            line(painter, rect, (13.0, 6.0), (9.0, 13.0), color);
            line(painter, rect, (9.0, 13.0), (3.0, 12.0), color);
        }
        Tool::MagicWand => {
            line(painter, rect, (3.0, 13.0), (11.0, 5.0), color);
            line(painter, rect, (11.0, 2.0), (11.0, 6.0), color);
            line(painter, rect, (9.0, 4.0), (13.0, 4.0), color);
        }
        Tool::Move => {
            line(painter, rect, (8.0, 2.0), (8.0, 14.0), color);
            line(painter, rect, (2.0, 8.0), (14.0, 8.0), color);
            line(painter, rect, (8.0, 2.0), (6.0, 4.0), color);
            line(painter, rect, (8.0, 2.0), (10.0, 4.0), color);
            line(painter, rect, (14.0, 8.0), (12.0, 6.0), color);
            line(painter, rect, (14.0, 8.0), (12.0, 10.0), color);
        }
        Tool::Fill => {
            line(painter, rect, (5.0, 3.0), (11.0, 3.0), color);
            line(painter, rect, (5.0, 3.0), (4.0, 8.0), color);
            line(painter, rect, (11.0, 3.0), (12.0, 8.0), color);
            line(painter, rect, (4.0, 8.0), (12.0, 8.0), color);
            painter.circle_filled(at(rect, 8.0, 12.0), 1.5, color);
        }
        Tool::Gradient => {
            let body = egui::Rect::from_min_max(at(rect, 3.0, 3.0), at(rect, 13.0, 13.0));
            box_stroke(painter, body, color, 0.0);
            line(painter, rect, (4.0, 12.0), (12.0, 4.0), color);
        }
        Tool::CloneStamp => {
            circle(painter, rect, (6.0, 6.0), 3.2, color);
            circle(painter, rect, (10.0, 10.0), 3.2, color);
        }
        Tool::Recolor => {
            circle(painter, rect, (8.0, 8.0), 5.0, color);
            painter.circle_filled(at(rect, 8.0, 8.0), 1.6, color);
        }
        Tool::Eyedropper => {
            line(painter, rect, (4.0, 12.0), (11.0, 5.0), color);
            line(painter, rect, (10.0, 3.0), (13.0, 6.0), color);
            line(painter, rect, (10.0, 3.0), (10.0, 6.0), color);
        }
        Tool::RectangleShape => {
            let body = egui::Rect::from_min_max(at(rect, 3.0, 4.0), at(rect, 13.0, 12.0));
            box_stroke(painter, body, color, 0.0);
        }
        Tool::EllipseShape => circle(painter, rect, (8.0, 8.0), 5.0, color),
        Tool::LineShape => line(painter, rect, (3.0, 13.0), (13.0, 3.0), color),
        Tool::Text => {
            line(painter, rect, (4.0, 3.0), (12.0, 3.0), color);
            line(painter, rect, (8.0, 3.0), (8.0, 13.0), color);
        }
        Tool::Pencil => {
            line(painter, rect, (3.0, 13.0), (12.0, 4.0), color);
            line(painter, rect, (10.0, 3.0), (13.0, 6.0), color);
        }
        Tool::FreeformShape => {
            line(painter, rect, (8.0, 3.0), (13.0, 13.0), color);
            line(painter, rect, (13.0, 13.0), (3.0, 13.0), color);
            line(painter, rect, (3.0, 13.0), (8.0, 3.0), color);
        }
        Tool::Zoom => {
            circle(painter, rect, (7.0, 7.0), 4.0, color);
            line(painter, rect, (10.0, 10.0), (13.0, 13.0), color);
            line(painter, rect, (5.0, 7.0), (9.0, 7.0), color);
            line(painter, rect, (7.0, 5.0), (7.0, 9.0), color);
        }
        Tool::Pan => {
            line(painter, rect, (3.0, 8.0), (13.0, 8.0), color);
            line(painter, rect, (8.0, 3.0), (8.0, 13.0), color);
            line(painter, rect, (3.0, 8.0), (5.0, 6.0), color);
            line(painter, rect, (3.0, 8.0), (5.0, 10.0), color);
            line(painter, rect, (13.0, 8.0), (11.0, 6.0), color);
            line(painter, rect, (13.0, 8.0), (11.0, 10.0), color);
        }
        Tool::MoveSelection => {
            corners(painter, rect, color);
            line(painter, rect, (6.0, 8.0), (12.0, 8.0), color);
            line(painter, rect, (12.0, 8.0), (10.0, 6.0), color);
            line(painter, rect, (12.0, 8.0), (10.0, 10.0), color);
        }
        Tool::CurveShape => {
            line(painter, rect, (3.0, 12.0), (8.0, 4.0), color);
            line(painter, rect, (8.0, 4.0), (13.0, 12.0), color);
        }
        Tool::RoundedRect => {
            let body = egui::Rect::from_min_max(at(rect, 3.0, 4.0), at(rect, 13.0, 12.0));
            box_stroke(painter, body, color, 3.0);
        }
        Tool::Crop => corners(painter, rect, color),
        Tool::Smudge => {
            line(painter, rect, (3.0, 8.0), (6.0, 5.0), color);
            line(painter, rect, (6.0, 5.0), (10.0, 11.0), color);
            line(painter, rect, (10.0, 11.0), (13.0, 7.0), color);
        }
        Tool::BlurBrush => {
            circle(painter, rect, (5.0, 8.0), 2.2, color);
            circle(painter, rect, (9.0, 8.0), 2.8, color);
            circle(painter, rect, (12.5, 8.0), 1.6, color);
        }
        Tool::SharpenBrush => {
            line(painter, rect, (8.0, 2.0), (13.0, 13.0), color);
            line(painter, rect, (13.0, 13.0), (3.0, 13.0), color);
            line(painter, rect, (3.0, 13.0), (8.0, 2.0), color);
        }
        Tool::Dodge => {
            circle(painter, rect, (8.0, 8.0), 4.0, color);
            line(painter, rect, (8.0, 2.0), (8.0, 4.0), color);
            line(painter, rect, (8.0, 12.0), (8.0, 14.0), color);
            line(painter, rect, (2.0, 8.0), (4.0, 8.0), color);
            line(painter, rect, (12.0, 8.0), (14.0, 8.0), color);
        }
        Tool::Burn => {
            circle(painter, rect, (8.0, 9.0), 3.4, color);
            line(painter, rect, (8.0, 2.0), (8.0, 5.0), color);
            line(painter, rect, (6.0, 3.5), (10.0, 3.5), color);
        }
        Tool::Measure => {
            line(painter, rect, (2.0, 12.0), (14.0, 4.0), color);
            line(painter, rect, (3.0, 8.0), (7.0, 12.0), color);
            line(painter, rect, (9.0, 4.0), (13.0, 8.0), color);
        }
        Tool::Healing => {
            circle(painter, rect, (8.0, 8.0), 5.0, color);
            line(painter, rect, (8.0, 5.0), (8.0, 11.0), color);
            line(painter, rect, (5.0, 8.0), (11.0, 8.0), color);
        }
        Tool::Path => {
            line(painter, rect, (3.0, 12.0), (8.0, 3.0), color);
            line(painter, rect, (8.0, 3.0), (13.0, 12.0), color);
            circle(painter, rect, (3.0, 12.0), 1.5, color);
            circle(painter, rect, (8.0, 3.0), 1.5, color);
            circle(painter, rect, (13.0, 12.0), 1.5, color);
        }
        Tool::Liquify => {
            circle(painter, rect, (8.0, 8.0), 5.0, color);
            line(painter, rect, (4.0, 8.0), (12.0, 8.0), color);
            line(painter, rect, (8.0, 4.0), (8.0, 12.0), color);
        }
    }
}

fn corners(painter: &egui::Painter, rect: egui::Rect, color: egui::Color32) {
    line(painter, rect, (3.0, 3.0), (7.0, 3.0), color);
    line(painter, rect, (3.0, 3.0), (3.0, 7.0), color);
    line(painter, rect, (13.0, 3.0), (9.0, 3.0), color);
    line(painter, rect, (13.0, 3.0), (13.0, 7.0), color);
    line(painter, rect, (3.0, 13.0), (7.0, 13.0), color);
    line(painter, rect, (3.0, 13.0), (3.0, 9.0), color);
    line(painter, rect, (13.0, 13.0), (9.0, 13.0), color);
    line(painter, rect, (13.0, 13.0), (13.0, 9.0), color);
}
