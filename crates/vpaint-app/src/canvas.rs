//! Central canvas: GPU texture, zoom/pan, pointer mapping and tool input.

use eframe::egui;
use vpaint_core::{SelectionCombineMode, ShapeStyle, Tool, brush::BrushKind, geom::Rect};

use crate::app::{DragState, EditorApp};

fn midpoint(a: egui::Pos2, b: egui::Pos2) -> egui::Pos2 {
    egui::pos2((a.x + b.x) / 2.0, (a.y + b.y) / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brush_cursor_geometry_is_scaled_and_tool_scoped() {
        assert_eq!(brush_cursor_screen_radius(8.0, 2.0), Some(16.0));
        assert_eq!(brush_cursor_screen_radius(0.01, 1.0), Some(0.5));
        assert_eq!(brush_cursor_screen_radius(0.0, 1.0), None);
        assert_eq!(brush_cursor_screen_radius(f32::NAN, 1.0), None);
        assert!(tool_brush_cursor_radius(Tool::Brush, 8.0).is_some());
        assert!(tool_brush_cursor_radius(Tool::Eraser, 8.0).is_some());
        assert!(tool_brush_cursor_radius(Tool::BlurBrush, 8.0).is_some());
        assert!(tool_brush_cursor_radius(Tool::RectSelect, 8.0).is_none());
        assert!(tool_brush_cursor_radius(Tool::Fill, 8.0).is_none());
    }
}

fn brush_cursor_screen_radius(radius: f32, zoom: f32) -> Option<f32> {
    if radius.is_finite() && zoom.is_finite() && radius > 0.0 && zoom > 0.0 {
        Some((radius * zoom).max(0.5))
    } else {
        None
    }
}
fn tool_brush_cursor_radius(tool: Tool, radius: f32) -> Option<f32> {
    match tool {
        Tool::Brush
        | Tool::Eraser
        | Tool::Smudge
        | Tool::BlurBrush
        | Tool::SharpenBrush
        | Tool::Dodge
        | Tool::Burn
        | Tool::Healing
        | Tool::CloneStamp
        | Tool::Recolor => brush_cursor_screen_radius(radius, 1.0),
        _ => None,
    }
}

impl EditorApp {
    /// Rebuilds the fill runs when the mask has changed.
    ///
    /// The selection reference and the cache must not be borrowed at once,
    /// so the new cache is built only after the borrow ends
    /// eingesetzt.
    fn sync_selection_fill_cache(&mut self) {
        enum Update {
            Keep,
            Clear,
            Replace(crate::selection_fill::SelectionFillCache),
        }
        let update = if let Some(selection) = self.doc.selection() {
            if self.selection_fill_cache.matches_selection(selection) {
                Update::Keep
            } else {
                Update::Replace(crate::selection_fill::SelectionFillCache::from_selection(
                    selection,
                ))
            }
        } else if self.selection_fill_cache.is_ready() {
            Update::Clear
        } else {
            Update::Keep
        };
        match update {
            Update::Keep => {}
            Update::Clear => {
                self.selection_fill_cache = crate::selection_fill::SelectionFillCache::default();
            }
            Update::Replace(cache) => self.selection_fill_cache = cache,
        }
    }

    pub(crate) fn canvas(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let available = ui.available_size();
                let (response, painter) =
                    ui.allocate_painter(available, egui::Sense::click_and_drag());
                let rect = response.rect;
                self.canvas_rect = rect;
                // `ctx.set_zoom_factor` becomes active at the start of the
                // following pass. The first fit can therefore run with the
                // old pixels_per_point and leave the document off-centre once
                // the new scale takes effect. Re-fit whenever the effective
                // UI scale changes.
                let pixels_per_point = ctx.pixels_per_point();
                let ppp_id = egui::Id::new("vpaint_canvas_pixels_per_point");
                let last_ppp = ctx.data(|data| data.get_temp::<f32>(ppp_id));
                if last_ppp != Some(pixels_per_point) {
                    ctx.data_mut(|data| data.insert_temp(ppp_id, pixels_per_point));
                    self.fit_pending = true;
                }
                // On the first pass eframe/winit can report a provisional,
                // enormous window/canvas rect. Keep fitting for a few frames
                // so the document is centred once the window geometry settles.
                if self.fit_retry_frames > 0 {
                    self.fit_pending = true;
                    self.fit_retry_frames -= 1;
                }
                if self.fit_pending {
                    self.fit_to(rect);
                    self.fit_pending = false;
                }
                self.draw_canvas(ctx, ui, &painter, rect);
                self.interact_canvas(ctx, &response, rect);
            });
    }

    fn draw_canvas(
        &mut self,
        ctx: &egui::Context,
        _ui: &egui::Ui,
        painter: &egui::Painter,
        rect: egui::Rect,
    ) {
        let plugin_texture = self.plugin_canvas_texture(ctx);
        let doc_size = egui::vec2(
            self.doc.width().max(1) as f32,
            self.doc.height().max(1) as f32,
        ) * self.zoom;
        let image_rect = egui::Rect::from_min_size(rect.min + self.offset, doc_size);

        // Washi work surface, seigaiha + cherry branch behind the image,
        // double frame with corner marks around the document (only Sakura decorates).
        crate::theme::paint_canvas_backdrop(
            ctx,
            painter,
            rect,
            image_rect,
            self.theme,
            self.accent_color(),
        );

        if image_rect.intersects(rect) {
            // Transparency background: optional checkerboard (repeat texture),
            // otherwise a solid “paper”.
            if self.checkerboard {
                let cell = crate::app::checker_screen_cell_size(self.checker_size, self.zoom);
                let uv = egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(
                        image_rect.width() / (2.0 * cell),
                        image_rect.height() / (2.0 * cell),
                    ),
                );
                painter.image(
                    self.checker_texture.id(),
                    image_rect,
                    uv,
                    egui::Color32::WHITE,
                );
            } else {
                painter.rect_filled(image_rect, 0.0, crate::theme::canvas_paper_fill(self.theme));
            }
            let filter = crate::image_zoom::ImageFilter::from_settings(
                self.vector_zoom,
                self.vector_zoom_mode,
            );
            let enhanced_texture = if plugin_texture.is_none() {
                let display_revision = crate::image_zoom::display_revision(
                    self.softproof,
                    self.onion_skin,
                    self.animation_index,
                    self.onion_opacity,
                    self.softproof_profile.as_deref(),
                    self.display_profile.as_deref(),
                    self.rendering_intent,
                );
                let rebuild = self.vector_zoom_cache.needs_rebuild(
                    &self.doc,
                    self.zoom,
                    filter,
                    &display_revision,
                );
                let display = rebuild.then(|| self.enhanced_display_source()).flatten();
                self.vector_zoom_cache.texture(
                    ctx,
                    &self.doc,
                    self.texture_id,
                    self.zoom,
                    filter,
                    display_revision,
                    display.as_ref(),
                )
            } else {
                None
            };
            if let Some(texture) = plugin_texture.or(enhanced_texture).or(self.texture_id) {
                painter.image(
                    texture,
                    image_rect,
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
            let edge = self.accent_color();
            painter.rect_stroke(
                image_rect,
                0.0,
                egui::Stroke::new(1.0_f32, edge),
                egui::StrokeKind::Outside,
            );
        }

        // Document grid: scaled with zoom, anchored at the image origin and
        // clipped to the visible image area.
        if self.show_grid && image_rect.intersects(rect) {
            let screen_step = self.grid_size.max(1) as f32 * self.zoom;
            if screen_step >= 3.0 {
                let clip = image_rect.intersect(rect);
                if clip.width() > 0.0 && clip.height() > 0.0 {
                    let grid_painter = painter.with_clip_rect(clip);
                    let stroke = egui::Stroke::new(1.0_f32, egui::Color32::from_white_alpha(70));
                    let start_doc_x =
                        ((clip.left() - image_rect.left()) / self.zoom).floor() as i32;
                    let end_doc_x = ((clip.right() - image_rect.left()) / self.zoom).ceil() as i32;
                    for doc_x in crate::app::grid_lines_doc(start_doc_x, end_doc_x, self.grid_size)
                    {
                        let x = image_rect.left() + doc_x as f32 * self.zoom;
                        grid_painter.line_segment(
                            [egui::pos2(x, clip.top()), egui::pos2(x, clip.bottom())],
                            stroke,
                        );
                    }
                    let start_doc_y = ((clip.top() - image_rect.top()) / self.zoom).floor() as i32;
                    let end_doc_y = ((clip.bottom() - image_rect.top()) / self.zoom).ceil() as i32;
                    for doc_y in crate::app::grid_lines_doc(start_doc_y, end_doc_y, self.grid_size)
                    {
                        let y = image_rect.top() + doc_y as f32 * self.zoom;
                        grid_painter.line_segment(
                            [egui::pos2(clip.left(), y), egui::pos2(clip.right(), y)],
                            stroke,
                        );
                    }
                }
            }
        }

        // Active selection: first the fill (accent color, weak alpha), then
        // the outline on top. Both are clipped to the visible image area.
        if self.doc.selection().is_some() {
            let clip = image_rect.intersect(rect);
            if clip.width() > 0.0 && clip.height() > 0.0 {
                let accent = self.accent_color();
                self.sync_selection_fill_cache();
                let tint = egui::Color32::from_rgba_unmultiplied(
                    accent.r(),
                    accent.g(),
                    accent.b(),
                    crate::selection_fill::selection_fill_alpha(self.selection_fill_transparency),
                );
                if let Some(mesh) = crate::selection_fill::mesh_for_view(
                    &self.selection_fill_cache,
                    clip,
                    image_rect.min,
                    self.zoom,
                    tint,
                ) {
                    painter.with_clip_rect(clip).add(egui::Shape::mesh(mesh));
                }
                let stroke = egui::Stroke::new(1.5_f32, accent);
                let outline_painter = painter.with_clip_rect(clip);
                if let Some(selection) = self.doc.selection() {
                    for segment in crate::app::selection_outline_screen(selection, |point| {
                        self.doc_to_screen(point)
                    }) {
                        outline_painter.line_segment(segment, stroke);
                    }
                }
            }
        } else if self.selection_fill_cache.is_ready() {
            self.selection_fill_cache = crate::selection_fill::SelectionFillCache::default();
        }

        // Preview of the selection while it is being dragged.
        if let Some(DragState::Select { start, current }) = &self.drag {
            let preview = self.screen_rect(Rect::from_points(*start, *current));
            let accent = self.accent_color();
            let tint =
                egui::Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 48);
            painter.rect_filled(preview, 0.0, tint);
            painter.rect_stroke(
                preview,
                0.0,
                egui::Stroke::new(1.0_f32, accent),
                egui::StrokeKind::Middle,
            );
        }

        // Preview of the lasso selection.
        if let Some(DragState::Lasso { points, current }) = &self.drag {
            let mut screen: Vec<egui::Pos2> =
                points.iter().map(|p| self.doc_to_screen(*p)).collect();
            screen.push(self.doc_to_screen(*current));
            if screen.len() >= 2 {
                let line = self.accent_color();
                painter.add(egui::Shape::closed_line(
                    screen,
                    egui::Stroke::new(1.0_f32, line),
                ));
            }
        }

        // Preview of the freeform polygon (points + cursor, closed outline
        // once there are enough points).
        if self.tool == Tool::FreeformShape && !self.freeform_points.is_empty() {
            let color = self.color;
            let tint = egui::Color32::from_rgba_unmultiplied(color.r, color.g, color.b, 90);
            let stroke = egui::Stroke::new(
                self.shape_stroke_width.max(1.0),
                egui::Color32::from_rgba_unmultiplied(color.r, color.g, color.b, 220),
            );
            let mut screen: Vec<egui::Pos2> = self
                .freeform_points
                .iter()
                .map(|point| self.doc_to_screen(*point))
                .collect();
            if let Some(cursor) = self.freeform_cursor {
                screen.push(self.doc_to_screen(cursor));
            }
            if screen.len() >= 3 {
                if crate::app::freeform_fill_enabled(self.shape_style) {
                    painter.add(egui::Shape::Path(egui::epaint::PathShape {
                        points: screen.clone(),
                        closed: true,
                        fill: tint,
                        stroke: stroke.into(),
                    }));
                } else {
                    painter.add(egui::Shape::closed_line(screen.clone(), stroke));
                }
            } else if screen.len() == 2 {
                painter.line_segment([screen[0], screen[1]], stroke);
            }
            for (index, point) in self.freeform_points.iter().enumerate() {
                let pos = self.doc_to_screen(*point);
                painter.circle_filled(pos, 3.5, self.accent_color());
                painter.text(
                    pos + egui::vec2(6.0, -6.0),
                    egui::Align2::LEFT_BOTTOM,
                    format!("{}", index + 1),
                    egui::FontId::monospace(crate::theme::scaled_font_size(
                        11.0,
                        self.ui_font_size,
                    )),
                    self.accent_color(),
                );
            }
        }

        // Preview of the shape tools (rectangle/ellipse/line).
        if let Some(DragState::Shape { start, current }) = &self.drag {
            let from = self.doc_to_screen(*start);
            let to = self.doc_to_screen(*current);
            let preview_rect = egui::Rect::from_two_pos(from, to);
            let color = self.color;
            let tint = egui::Color32::from_rgba_unmultiplied(color.r, color.g, color.b, 90);
            let stroke = egui::Stroke::new(
                self.shape_stroke_width.max(1.0),
                egui::Color32::from_rgba_unmultiplied(color.r, color.g, color.b, 220),
            );
            match self.tool {
                Tool::RectangleShape => {
                    if self.shape_style == vpaint_core::ShapeStyle::Filled {
                        painter.rect_filled(preview_rect, 0.0, tint);
                    } else {
                        painter.rect_stroke(preview_rect, 0.0, stroke, egui::StrokeKind::Middle);
                    }
                }
                Tool::EllipseShape => {
                    let center = preview_rect.center();
                    let radius = preview_rect.size() / 2.0;
                    if self.shape_style == vpaint_core::ShapeStyle::Filled {
                        painter.add(egui::Shape::ellipse_filled(center, radius, tint));
                    } else {
                        painter.add(egui::Shape::ellipse_stroke(center, radius, stroke));
                    }
                }
                Tool::LineShape => {
                    if self.shape_style == ShapeStyle::Filled {
                        painter.line_segment([from, to], stroke);
                    } else {
                        let delta = to - from;
                        let length = delta.length();
                        if length > 0.0 {
                            let normal = egui::vec2(-delta.y, delta.x) / length
                                * (self.shape_stroke_width * self.zoom / 2.0).max(1.0);
                            let thin = egui::Stroke::new(1.0_f32, stroke.color);
                            painter.line_segment([from + normal, to + normal], thin);
                            painter.line_segment([from - normal, to - normal], thin);
                        }
                    }
                }
                Tool::RoundedRect => {
                    let radius = self.shape_corner_radius.max(0.0) * self.zoom;
                    if self.shape_style == vpaint_core::ShapeStyle::Filled {
                        painter.rect_filled(preview_rect, radius, tint);
                    } else {
                        painter.rect_stroke(preview_rect, radius, stroke, egui::StrokeKind::Middle);
                    }
                }
                Tool::CurveShape => {
                    let preview: Vec<egui::Pos2> =
                        crate::app::curve_preview_points(*start, *current, self.curve_bend)
                            .into_iter()
                            .map(|point| self.doc_to_screen(point))
                            .collect();
                    if preview.len() >= 2 {
                        painter.add(egui::Shape::line(
                            preview,
                            if self.shape_style == ShapeStyle::Outline {
                                egui::Stroke::new(1.0_f32, stroke.color)
                            } else {
                                stroke
                            },
                        ));
                    }
                }
                _ => {}
            }
        }

        if let Some(DragState::Crop { start, current }) = &self.drag {
            let preview =
                egui::Rect::from_two_pos(self.doc_to_screen(*start), self.doc_to_screen(*current));
            painter.rect_stroke(
                preview,
                0.0,
                egui::Stroke::new(1.5_f32, self.accent_color()),
                egui::StrokeKind::Inside,
            );
        }

        // Live preview of the gradient drag (line + color points).
        if let Some(DragState::Gradient { start, current }) = &self.drag {
            let from = self.doc_to_screen(*start);
            let to = self.doc_to_screen(*current);
            painter.line_segment(
                [from, to],
                egui::Stroke::new(2.0_f32, egui::Color32::from_gray(230)),
            );
            let start_color = self.color;
            let end_color = self.color2;
            painter.circle_filled(
                from,
                5.0,
                egui::Color32::from_rgba_unmultiplied(
                    start_color.r,
                    start_color.g,
                    start_color.b,
                    start_color.a,
                ),
            );
            painter.circle_filled(
                to,
                5.0,
                egui::Color32::from_rgba_unmultiplied(
                    end_color.r,
                    end_color.g,
                    end_color.b,
                    end_color.a,
                ),
            );
        }

        // Clone stamp: anchor marker + source crosshair (source of the stroke).
        if self.tool == Tool::CloneStamp {
            if let Some(anchor) = self.clone_source_anchor {
                let anchor_screen = self.doc_to_screen(anchor);
                painter.circle_stroke(
                    anchor_screen,
                    6.0,
                    egui::Stroke::new(
                        1.0_f32,
                        egui::Color32::from_rgba_unmultiplied(130, 230, 140, 170),
                    ),
                );
            }
            if let Some(clone) = &self.clone_stroke {
                let source = crate::app::clone_source_position(clone.last, clone.offset);
                let pos = self.doc_to_screen(source);
                let crosshair_color = match self.theme {
                    crate::settings::Theme::Sakura => crate::theme::MATCHA,
                    _ => egui::Color32::from_rgb(130, 255, 150),
                };
                let crosshair = egui::Stroke::new(1.5_f32, crosshair_color);
                painter.line_segment(
                    [
                        egui::pos2(pos.x - 8.0, pos.y),
                        egui::pos2(pos.x + 8.0, pos.y),
                    ],
                    crosshair,
                );
                painter.line_segment(
                    [
                        egui::pos2(pos.x, pos.y - 8.0),
                        egui::pos2(pos.x, pos.y + 8.0),
                    ],
                    crosshair,
                );
            }
        }

        // Drag&Drop-Overlay.
        let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
        if hovering_files {
            painter.rect_filled(
                rect,
                0.0,
                egui::Color32::from_rgba_unmultiplied(0, 0, 0, 150),
            );
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Drop a file here to open it",
                egui::FontId::proportional(crate::theme::scaled_font_size(24.0, self.ui_font_size)),
                egui::Color32::WHITE,
            );
        }

        self.draw_guides_measure(painter, image_rect);
        self.draw_path(painter);
        self.draw_paste_transform(painter);
        self.draw_rulers(painter, rect, image_rect);
        if let Some(radius) = tool_brush_cursor_radius(self.tool, self.brush.radius * self.zoom)
            && let Some(pointer) = ctx
                .input(|input| input.pointer.hover_pos())
                .filter(|p| rect.contains(*p))
        {
            painter.circle_stroke(
                pointer,
                radius,
                egui::Stroke::new(1.5_f32, self.accent_color()),
            );
        }
    }

    fn plugin_canvas_texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        let index = self.plugin_dialog?;
        let effect = self.plugin_host.effects().get(index)?.clone();
        if !effect.preview_composite && !effect.preview_only {
            return None;
        }
        let params = self.plugin_params.clone();
        self.plugin_preview
            .texture_document(ctx, &self.doc, &effect, &params)
            .map(|(texture, _)| texture)
    }

    fn draw_guides_measure(&self, painter: &egui::Painter, image_rect: egui::Rect) {
        if self.show_guides {
            let color = egui::Color32::from_rgb(
                self.guide_color[0],
                self.guide_color[1],
                self.guide_color[2],
            );
            for guide in &self.guides {
                if guide.vertical {
                    let x = self.doc_pos_to_screen(guide.position, 0.0).x;
                    painter.line_segment(
                        [
                            egui::pos2(x, image_rect.top()),
                            egui::pos2(x, image_rect.bottom()),
                        ],
                        egui::Stroke::new(1.0_f32, color),
                    );
                } else {
                    let y = self.doc_pos_to_screen(0.0, guide.position).y;
                    painter.line_segment(
                        [
                            egui::pos2(image_rect.left(), y),
                            egui::pos2(image_rect.right(), y),
                        ],
                        egui::Stroke::new(1.0_f32, color),
                    );
                }
            }
        }
        if let Some((start, end)) = self.measurement {
            let a = self.doc_to_screen(start);
            let b = self.doc_to_screen(end);
            let accent = self.accent_color();
            painter.line_segment([a, b], egui::Stroke::new(1.5_f32, accent));
            let (distance, angle) =
                crate::ops::measure_line(start, end, self.doc.dpi().0, self.measure_unit);
            painter.text(
                b + egui::vec2(10.0, -10.0),
                egui::Align2::LEFT_BOTTOM,
                format!("{distance:.2} {} · {angle:.1}°", self.measure_unit.label()),
                egui::FontId::proportional(crate::theme::scaled_font_size(12.0, self.ui_font_size)),
                match self.theme {
                    crate::settings::Theme::Dark => egui::Color32::WHITE,
                    _ => egui::Color32::BLACK,
                },
            );
        }
    }

    fn draw_path(&self, painter: &egui::Painter) {
        if self.path_points.is_empty() {
            return;
        }
        let points: Vec<egui::Pos2> = self
            .path_points
            .iter()
            .map(|point| self.doc_to_screen(*point))
            .collect();
        let accent = self.accent_color();
        for segment in points.windows(2) {
            painter.line_segment([segment[0], segment[1]], egui::Stroke::new(1.5_f32, accent));
        }
        // Live preview of optional text along the current polyline. The final
        // commit uses the same character spacing and offset with fontdue.
        if !self.path_text.is_empty() && self.path_points.len() >= 2 {
            let mut lengths = Vec::with_capacity(self.path_points.len());
            let mut total = 0.0f32;
            lengths.push(0.0f32);
            for segment in self.path_points.windows(2) {
                total += ((segment[1].x - segment[0].x) as f32)
                    .hypot((segment[1].y - segment[0].y) as f32);
                lengths.push(total);
            }
            let count = self.path_text.chars().count().max(1);
            let color = egui::Color32::from_rgba_unmultiplied(
                self.color.r,
                self.color.g,
                self.color.b,
                235,
            );
            let font = egui::FontId::proportional((self.path_text_size * self.zoom).max(1.0));
            for (index, ch) in self.path_text.chars().enumerate() {
                let distance = if count == 1 {
                    0.0
                } else {
                    total * index as f32 / (count - 1) as f32
                };
                let mut doc_position = self.path_points[0];
                for (segment_index, segment) in self.path_points.windows(2).enumerate() {
                    let a = lengths[segment_index];
                    let b = a
                        + ((segment[1].x - segment[0].x) as f32)
                            .hypot((segment[1].y - segment[0].y) as f32);
                    if distance <= b || segment_index + 2 == self.path_points.len() {
                        let t = ((distance - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
                        doc_position = vpaint_core::geom::Point::new(
                            (segment[0].x as f32 + (segment[1].x - segment[0].x) as f32 * t).round()
                                as i32,
                            (segment[0].y as f32 + (segment[1].y - segment[0].y) as f32 * t
                                - self.path_offset)
                                .round() as i32,
                        );
                        break;
                    }
                }
                painter.text(
                    self.doc_to_screen(doc_position),
                    egui::Align2::LEFT_BOTTOM,
                    ch.to_string(),
                    font.clone(),
                    color,
                );
            }
        }
        for point in points {
            painter.circle_filled(point, 4.0, egui::Color32::WHITE);
            painter.circle_stroke(point, 4.0, egui::Stroke::new(1.5_f32, accent));
        }
    }

    /// Visible paste/move mode: frame, eight scale handles and a
    /// rotation handle above the selection currently being transformed.
    fn draw_paste_transform(&self, painter: &egui::Painter) {
        let Some(state) = self.paste_transform.as_ref() else {
            return;
        };
        let accent = self.accent_color();
        let frame: Vec<egui::Pos2> = state
            .corners()
            .iter()
            .map(|(x, y)| self.doc_pos_to_screen(*x, *y))
            .collect();
        painter.add(egui::Shape::closed_line(
            frame.clone(),
            egui::Stroke::new(3.0_f32, egui::Color32::WHITE),
        ));
        painter.add(egui::Shape::closed_line(
            frame.clone(),
            egui::Stroke::new(1.5_f32, accent),
        ));
        let mut handles = frame.clone();
        for index in 0..4 {
            handles.push(midpoint(frame[index], frame[(index + 1) % 4]));
        }
        for center in handles {
            let rect = egui::Rect::from_center_size(center, egui::vec2(11.0, 11.0));
            painter.rect_filled(rect, 1.0, egui::Color32::WHITE);
            painter.rect_stroke(
                rect,
                1.0,
                egui::Stroke::new(1.5_f32, accent),
                egui::StrokeKind::Inside,
            );
        }
        let (hx, hy) = state.rotate_handle(26.0 / self.zoom.max(0.01));
        let handle = self.doc_pos_to_screen(hx, hy);
        let mid_top = midpoint(frame[0], frame[1]);
        painter.line_segment([mid_top, handle], egui::Stroke::new(1.5_f32, accent));
        painter.circle_filled(handle, 7.0, egui::Color32::WHITE);
        painter.circle_stroke(handle, 7.0, egui::Stroke::new(1.5_f32, accent));
        painter.text(
            handle,
            egui::Align2::CENTER_CENTER,
            "↻",
            egui::FontId::proportional(crate::theme::scaled_font_size(10.0, self.ui_font_size)),
            accent,
        );
    }

    /// Draws the 18 px rulers at the top/left, with ticks, labels and the mouse marker.
    /// Extends the top ruler across the right settings bar so
    /// the bar starts under the ruler and does not clip it.
    pub(crate) fn side_ruler_extension(&self, ctx: &egui::Context) {
        if !self.show_rulers {
            return;
        }
        let canvas = self.canvas_rect;
        let right = ctx.screen_rect().right();
        let thickness = crate::app::RULER_THICKNESS;
        if !canvas.right().is_finite() || canvas.right() >= right - 1.0 || canvas.top() < 0.0 {
            return;
        }
        let band = egui::Rect::from_min_max(
            egui::pos2(canvas.right(), canvas.top()),
            egui::pos2(right, canvas.top() + thickness),
        );
        let image_left = canvas.left() + self.offset.x;
        egui::Area::new(egui::Id::new("vpaint_side_ruler_extension"))
            .order(egui::Order::Middle)
            .interactable(false)
            .fixed_pos(band.min)
            .show(ctx, |ui| {
                let painter = ui.painter_at(band);
                let colors = crate::theme::ruler_colors(self.theme, self.accent_color());
                painter.rect_filled(band, 0.0, colors.background);
                painter.line_segment(
                    [
                        egui::pos2(band.left(), band.bottom()),
                        egui::pos2(band.right(), band.bottom()),
                    ],
                    egui::Stroke::new(1.0_f32, colors.border),
                );
                let font =
                    egui::FontId::monospace(crate::theme::scaled_font_size(9.0, self.ui_font_size));
                let step = crate::app::ruler_step_doc(self.zoom, 50.0);
                let start_doc = ((band.left() - image_left) / self.zoom).floor() as i32;
                let end_doc = ((band.right() - image_left) / self.zoom).ceil() as i32;
                let top_painter = painter.with_clip_rect(band);
                for doc_x in crate::app::ruler_ticks(start_doc, end_doc, step) {
                    let x = image_left + doc_x as f32 * self.zoom;
                    if x < band.left() || x > band.right() {
                        continue;
                    }
                    top_painter.line_segment(
                        [
                            egui::pos2(x, band.bottom() - 6.0),
                            egui::pos2(x, band.bottom()),
                        ],
                        egui::Stroke::new(1.0_f32, colors.tick),
                    );
                    top_painter.text(
                        egui::pos2(x + 2.0, band.top() + 1.0),
                        egui::Align2::LEFT_TOP,
                        crate::app::ruler_label(doc_x),
                        font.clone(),
                        colors.label,
                    );
                }
                if let Some(cursor) = self.cursor_doc {
                    let x = image_left + cursor.x as f32 * self.zoom;
                    if x >= band.left() && x <= band.right() {
                        painter.line_segment(
                            [egui::pos2(x, band.top()), egui::pos2(x, band.bottom())],
                            egui::Stroke::new(1.0_f32, colors.marker),
                        );
                    }
                }
            });
    }

    fn draw_rulers(&self, painter: &egui::Painter, rect: egui::Rect, image_rect: egui::Rect) {
        if !self.show_rulers {
            return;
        }
        let thickness = crate::app::RULER_THICKNESS;
        if rect.width() <= thickness || rect.height() <= thickness {
            return;
        }
        let colors = crate::theme::ruler_colors(self.theme, self.accent_color());
        let background = colors.background;
        let border = colors.border;
        let tick_color = colors.tick;
        let label_color = colors.label;
        let font = egui::FontId::monospace(crate::theme::scaled_font_size(9.0, self.ui_font_size));

        let top_band = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), thickness));
        let left_band = egui::Rect::from_min_size(
            egui::pos2(rect.left(), rect.top() + thickness),
            egui::vec2(thickness, rect.height() - thickness),
        );
        painter.rect_filled(top_band, 0.0, background);
        painter.rect_filled(left_band, 0.0, background);
        painter.line_segment(
            [
                egui::pos2(top_band.left(), top_band.bottom()),
                egui::pos2(top_band.right(), top_band.bottom()),
            ],
            egui::Stroke::new(1.0_f32, border),
        );
        painter.line_segment(
            [
                egui::pos2(left_band.left(), left_band.top()),
                egui::pos2(left_band.left(), left_band.bottom()),
            ],
            egui::Stroke::new(1.0_f32, border),
        );

        let step = crate::app::ruler_step_doc(self.zoom, 50.0);
        let top_painter = painter.with_clip_rect(top_band);
        let start_doc_x = ((rect.left() - image_rect.left()) / self.zoom).floor() as i32;
        let end_doc_x = ((rect.right() - image_rect.left()) / self.zoom).ceil() as i32;
        for doc_x in crate::app::ruler_ticks(start_doc_x, end_doc_x, step) {
            let x = image_rect.left() + doc_x as f32 * self.zoom;
            if x < rect.left() || x > rect.right() {
                continue;
            }
            top_painter.line_segment(
                [
                    egui::pos2(x, top_band.bottom() - 6.0),
                    egui::pos2(x, top_band.bottom()),
                ],
                egui::Stroke::new(1.0_f32, tick_color),
            );
            top_painter.text(
                egui::pos2(x + 2.0, top_band.top() + 1.0),
                egui::Align2::LEFT_TOP,
                crate::app::ruler_label(doc_x),
                font.clone(),
                label_color,
            );
        }

        let left_painter = painter.with_clip_rect(left_band);
        let start_doc_y = ((rect.top() - image_rect.top()) / self.zoom).floor() as i32;
        let end_doc_y = ((rect.bottom() - image_rect.top()) / self.zoom).ceil() as i32;
        for doc_y in crate::app::ruler_ticks(start_doc_y, end_doc_y, step) {
            let y = image_rect.top() + doc_y as f32 * self.zoom;
            if y < left_band.top() || y > left_band.bottom() {
                continue;
            }
            left_painter.line_segment(
                [
                    egui::pos2(left_band.right() - 6.0, y),
                    egui::pos2(left_band.right(), y),
                ],
                egui::Stroke::new(1.0_f32, tick_color),
            );
            left_painter.text(
                egui::pos2(left_band.left() + 1.0, y + 1.0),
                egui::Align2::LEFT_TOP,
                crate::app::ruler_label(doc_y),
                font.clone(),
                label_color,
            );
        }

        // Mouse-position marker on both rulers.
        if let Some(cursor) = self.cursor_doc {
            let marker = colors.marker;
            let x = image_rect.left() + cursor.x as f32 * self.zoom;
            if x >= rect.left() && x <= rect.right() {
                painter.line_segment(
                    [
                        egui::pos2(x, top_band.top()),
                        egui::pos2(x, top_band.bottom()),
                    ],
                    egui::Stroke::new(1.0_f32, marker),
                );
            }
            let y = image_rect.top() + cursor.y as f32 * self.zoom;
            if y >= left_band.top() && y <= left_band.bottom() {
                painter.line_segment(
                    [
                        egui::pos2(left_band.left(), y),
                        egui::pos2(left_band.right(), y),
                    ],
                    egui::Stroke::new(1.0_f32, marker),
                );
            }
        }
    }

    fn interact_canvas(
        &mut self,
        ctx: &egui::Context,
        response: &egui::Response,
        rect: egui::Rect,
    ) {
        // Pan per Mittelmaustaste.
        if response.dragged_by(egui::PointerButton::Middle) {
            self.pan_by(response.drag_delta());
        }

        // Vertical: two-finger zoom. Horizontal: pan the surface.
        // A single mouse-wheel tick pans once it is clear that no gesture stream follows.
        let now = ctx.input(|i| i.time);
        let (zoom_delta, point, line) = if response.hovered() {
            ctx.input(|i| {
                let mut point = egui::Vec2::ZERO;
                let mut line = egui::Vec2::ZERO;
                for event in &i.events {
                    let egui::Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                    } = event
                    else {
                        continue;
                    };
                    if modifiers.ctrl || modifiers.command || modifiers.mac_cmd {
                        continue;
                    }
                    match unit {
                        egui::MouseWheelUnit::Point => point += *delta,
                        egui::MouseWheelUnit::Line | egui::MouseWheelUnit::Page => line += *delta,
                    }
                }
                (i.zoom_delta(), (point.x, point.y), (line.x, line.y))
            })
        } else {
            (1.0, (0.0, 0.0), (0.0, 0.0))
        };
        let step = crate::ops::step_scroll(now, self.scroll_hold, zoom_delta, point, line);
        self.scroll_hold = step.hold;
        if let Some(factor) = step.zoom {
            if let Some(pointer) = response.hover_pos() {
                self.zoom_at(pointer, rect, factor);
            }
        }
        if let Some((x, y)) = step.pan {
            self.offset += egui::vec2(x, y);
        }
        if step.hold.is_some() {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                crate::ops::TRACKPAD_HOLD_SECS,
            ));
        }

        // Remember the cursor position in document coordinates.
        self.cursor_doc = response.hover_pos().map(|pos| self.screen_to_doc(pos));

        if self.paste_transform.is_some() {
            self.interact_paste_transform(ctx, response);
            return;
        }

        // Cursor-Icon.
        if response.hovered() {
            let moved = response.dragged_by(egui::PointerButton::Middle);
            let icon = if moved {
                egui::CursorIcon::Grabbing
            } else {
                match self.tool {
                    Tool::Brush
                    | Tool::Eraser
                    | Tool::RectSelect
                    | Tool::EllipseSelect
                    | Tool::LassoSelect
                    | Tool::MagicWand
                    | Tool::CloneStamp
                    | Tool::Recolor
                    | Tool::Pencil
                    | Tool::FreeformShape
                    | Tool::Fill => egui::CursorIcon::Crosshair,
                    Tool::RectangleShape
                    | Tool::EllipseShape
                    | Tool::LineShape
                    | Tool::CurveShape => egui::CursorIcon::Crosshair,
                    Tool::Text => egui::CursorIcon::Text,
                    Tool::Gradient => egui::CursorIcon::Crosshair,
                    Tool::Move => egui::CursorIcon::Grab,
                    Tool::Eyedropper => egui::CursorIcon::Crosshair,
                    Tool::Zoom => egui::CursorIcon::ZoomIn,
                    Tool::Pan => {
                        if response.dragged_by(egui::PointerButton::Primary) {
                            egui::CursorIcon::Grabbing
                        } else {
                            egui::CursorIcon::Grab
                        }
                    }
                    Tool::MoveSelection => egui::CursorIcon::Move,
                    Tool::RoundedRect
                    | Tool::Crop
                    | Tool::Smudge
                    | Tool::BlurBrush
                    | Tool::SharpenBrush
                    | Tool::Dodge
                    | Tool::Burn
                    | Tool::Measure
                    | Tool::Healing
                    | Tool::Path
                    | Tool::Liquify => egui::CursorIcon::Crosshair,
                }
            };
            ctx.set_cursor_icon(icon);
        }

        let Some(pointer) = response.interact_pointer_pos() else {
            self.finish_released(ctx);
            return;
        };
        let pointer_doc_point = self.screen_to_doc(pointer);
        let point_inside = crate::ops::document_contains_point(
            pointer_doc_point,
            self.doc.width(),
            self.doc.height(),
        );
        let raw_doc_point = if self.snap_to_guides {
            crate::ops::snap_point_to_guides(pointer_doc_point, &self.guides, self.zoom)
        } else {
            pointer_doc_point
        };
        let doc_point =
            crate::ops::clamp_point_to_document(raw_doc_point, self.doc.width(), self.doc.height());
        let selection_mode = self.current_selection_mode(ctx);

        let primary = egui::PointerButton::Primary;
        let secondary = egui::PointerButton::Secondary;

        let ruler = crate::app::RULER_THICKNESS;
        if matches!(self.drag, Some(DragState::Guide { .. })) && response.dragged_by(primary) {
            let vertical = matches!(self.drag, Some(DragState::Guide { vertical: true }));
            if let Some(guide) = self.guides.last_mut() {
                guide.position = if vertical {
                    raw_doc_point.x
                } else {
                    raw_doc_point.y
                } as f32;
            }
            self.settings_dirty = true;
            return;
        }
        if self.show_rulers
            && response.drag_started_by(primary)
            && (pointer.x < rect.left() + ruler || pointer.y < rect.top() + ruler)
        {
            let vertical = pointer.x < rect.left() + ruler;
            self.add_guide(
                vertical,
                if vertical {
                    raw_doc_point.x
                } else {
                    raw_doc_point.y
                } as f32,
            );
            self.drag = Some(DragState::Guide { vertical });
            return;
        }

        // Brush/eraser: left = primary color, right (brush only) = secondary color.
        let brush_kind = match self.tool {
            Tool::Brush => Some(BrushKind::Paint),
            Tool::Eraser => Some(BrushKind::Erase),
            _ => None,
        };
        if let Some(kind) = brush_kind {
            let color = self.color;
            if point_inside && response.drag_started_by(primary) {
                self.begin_paint(doc_point, kind, color);
            } else if response.dragged_by(primary) {
                if self.stroke.is_none() && point_inside {
                    self.begin_paint(doc_point, kind, color);
                }
                if self.stroke.is_some() {
                    self.continue_paint(doc_point);
                }
            } else if point_inside && response.clicked_by(primary) {
                self.begin_paint(doc_point, kind, color);
                self.end_stroke();
            }

            if kind == BrushKind::Paint {
                let secondary_color = self.color2;
                if point_inside && response.drag_started_by(secondary) {
                    self.begin_paint(doc_point, BrushKind::Paint, secondary_color);
                } else if response.dragged_by(secondary) {
                    if self.stroke.is_none() && point_inside {
                        self.begin_paint(doc_point, BrushKind::Paint, secondary_color);
                    }
                    if self.stroke.is_some() {
                        self.continue_paint(doc_point);
                    }
                }
            }
        }

        match self.tool {
            Tool::RectSelect | Tool::EllipseSelect => {
                let ellipse = self.tool == Tool::EllipseSelect;
                if response.drag_started_by(primary) {
                    self.drag = Some(DragState::Select {
                        start: doc_point,
                        current: doc_point,
                    });
                } else if response.dragged_by(primary)
                    && let Some(DragState::Select { current, .. }) = self.drag.as_mut()
                {
                    *current = doc_point;
                }
                if response.drag_stopped_by(primary) {
                    self.commit_selection(ellipse, selection_mode);
                } else if response.clicked_by(primary)
                    && selection_mode == SelectionCombineMode::Replace
                {
                    // A click without a drag clears the selection (replace mode only).
                    self.deselect();
                }
                if response.clicked_by(secondary) {
                    self.deselect();
                }
            }
            Tool::LassoSelect => {
                if response.drag_started_by(primary) {
                    self.drag = Some(DragState::Lasso {
                        points: vec![doc_point],
                        current: doc_point,
                    });
                } else if response.dragged_by(primary)
                    && let Some(DragState::Lasso { points, current }) = self.drag.as_mut()
                {
                    *current = doc_point;
                    if points.last().is_none_or(|last| *last != doc_point) {
                        points.push(doc_point);
                    }
                }
                if response.drag_stopped_by(primary) {
                    self.commit_lasso(selection_mode);
                } else if response.clicked_by(primary)
                    && selection_mode == SelectionCombineMode::Replace
                {
                    self.deselect();
                }
                if response.clicked_by(secondary) {
                    self.deselect();
                }
            }
            Tool::MagicWand => {
                if point_inside && response.clicked_by(primary) {
                    self.apply_magic_wand(doc_point, selection_mode);
                }
                if response.clicked_by(secondary) {
                    self.deselect();
                }
            }
            Tool::RectangleShape | Tool::EllipseShape | Tool::LineShape | Tool::CurveShape => {
                if point_inside && response.drag_started_by(primary) {
                    self.drag = Some(DragState::Shape {
                        start: doc_point,
                        current: doc_point,
                    });
                } else if response.dragged_by(primary)
                    && let Some(DragState::Shape { current, .. }) = self.drag.as_mut()
                {
                    *current = doc_point;
                }
                if response.drag_stopped_by(primary) {
                    self.commit_shape();
                } else if response.clicked_by(primary) {
                    self.status = "Shape: drag with the mouse button held.".to_owned();
                }
            }
            Tool::Text => {
                if response.clicked_by(primary) {
                    if point_inside {
                        self.open_text_dialog(doc_point);
                    } else {
                        self.status = "Text: click inside the canvas needed.".to_owned();
                    }
                }
            }
            Tool::Gradient => {
                if point_inside && response.drag_started_by(primary) {
                    self.drag = Some(DragState::Gradient {
                        start: doc_point,
                        current: doc_point,
                    });
                } else if response.dragged_by(primary)
                    && let Some(DragState::Gradient { current, .. }) = self.drag.as_mut()
                {
                    *current = doc_point;
                }
                if response.drag_stopped_by(primary) {
                    self.commit_gradient();
                } else if point_inside && response.clicked_by(primary) {
                    // A click without a drag: point fill with the start color.
                    self.paint_gradient_drag(doc_point, doc_point);
                }
            }
            Tool::CloneStamp => {
                let alt = ctx.input(|i| i.modifiers.alt);
                if point_inside
                    && alt
                    && (response.drag_started_by(primary) || response.clicked_by(primary))
                {
                    // Alt+click only sets the source; nothing is painted.
                    self.set_clone_source(doc_point);
                } else if point_inside && response.drag_started_by(primary) {
                    self.begin_clone_stroke(doc_point);
                } else if response.dragged_by(primary) {
                    self.continue_clone_stroke(doc_point);
                }
                if response.drag_stopped_by(primary) {
                    self.end_clone_stroke();
                } else if point_inside && response.clicked_by(primary) && !alt {
                    // A click without a drag = one stamp dab.
                    self.begin_clone_stroke(doc_point);
                    self.end_clone_stroke();
                }
            }
            Tool::Recolor => {
                if point_inside && response.clicked_by(primary) {
                    // The first click samples the target color.
                    self.sample_recolor_target(doc_point);
                }
                if point_inside && response.drag_started_by(primary) {
                    self.begin_recolor_stroke(doc_point);
                } else if response.dragged_by(primary) {
                    self.continue_recolor_stroke(doc_point);
                }
                if response.drag_stopped_by(primary) {
                    self.end_recolor_stroke();
                }
            }
            Tool::Pencil => {
                if point_inside && response.drag_started_by(primary) {
                    self.begin_pencil(doc_point);
                } else if response.dragged_by(primary) {
                    self.continue_pencil(doc_point);
                }
                if response.drag_stopped_by(primary) {
                    self.end_pencil();
                }
            }
            Tool::FreeformShape => {
                self.freeform_cursor = point_inside.then_some(doc_point);
                if point_inside && response.double_clicked_by(primary) {
                    self.close_freeform_shape();
                } else if point_inside && response.clicked_by(primary) {
                    self.add_freeform_point(doc_point);
                }
                if ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                    self.close_freeform_shape();
                }
            }
            Tool::Move => {
                if point_inside && response.drag_started_by(primary) {
                    let selection_started =
                        self.paste_transform.is_none() && self.start_selection_transform();
                    if selection_started {
                        let last = response
                            .interact_pointer_pos()
                            .or_else(|| ctx.input(|input| input.pointer.press_origin()))
                            .unwrap_or(egui::Pos2::ZERO);
                        self.paste_drag = Some(crate::app::PasteTransformDrag::Move { last });
                    } else {
                        self.begin_move(doc_point);
                    }
                } else if response.clicked_by(primary)
                    && point_inside
                    && self.paste_transform.is_none()
                    && self.doc.selection().is_some()
                {
                    let _ = self.start_selection_transform();
                } else if response.dragged_by(primary) && self.paste_transform.is_none() {
                    self.update_move(raw_doc_point);
                }
                if response.drag_stopped_by(primary) && self.paste_transform.is_none() {
                    self.end_move();
                }
            }
            Tool::Fill => {
                if point_inside && response.clicked_by(primary) {
                    self.flood_fill_at(doc_point);
                }
            }
            Tool::Eyedropper => {
                if point_inside
                    && (response.clicked_by(primary) || response.drag_started_by(primary))
                {
                    self.pick_color_at(doc_point);
                }
            }
            Tool::Zoom => {
                if response.clicked_by(primary) {
                    self.zoom_tool_at(pointer, 1.25);
                } else if response.clicked_by(secondary) {
                    self.zoom_tool_at(pointer, 0.8);
                }
            }
            Tool::Pan => {
                if response.dragged_by(primary) {
                    self.pan_by(response.drag_delta());
                }
            }
            Tool::MoveSelection => {
                if point_inside && response.drag_started_by(primary) {
                    self.begin_move_selection(doc_point);
                } else if response.dragged_by(primary) {
                    self.update_move_selection(raw_doc_point);
                }
                if response.drag_stopped_by(primary) {
                    self.end_move_selection();
                }
            }
            Tool::Smudge => {
                if point_inside && response.drag_started_by(primary) {
                    self.begin_smudge(doc_point);
                } else if response.dragged_by(primary) {
                    self.continue_paint(doc_point);
                }
                if response.drag_stopped_by(primary) {
                    self.end_stroke();
                }
            }
            Tool::BlurBrush | Tool::SharpenBrush | Tool::Dodge | Tool::Burn => {
                let filter = match self.tool {
                    Tool::SharpenBrush => vpaint_core::brush::FilterBrush::Sharpen,
                    Tool::Dodge => vpaint_core::brush::FilterBrush::Dodge,
                    Tool::Burn => vpaint_core::brush::FilterBrush::Burn,
                    _ => vpaint_core::brush::FilterBrush::Blur,
                };
                if point_inside && response.drag_started_by(primary) {
                    self.begin_filter(doc_point, filter);
                } else if response.dragged_by(primary) {
                    self.continue_paint(doc_point);
                }
                if response.drag_stopped_by(primary) {
                    self.end_stroke();
                }
            }
            Tool::Measure => {
                if response.drag_started_by(primary) {
                    self.measurement = Some((raw_doc_point, raw_doc_point));
                    self.drag = Some(DragState::Measure {
                        start: raw_doc_point,
                    });
                } else if response.dragged_by(primary)
                    && let Some(DragState::Measure { start, .. }) = self.drag.as_ref()
                {
                    let current =
                        crate::ops::snap_measurement_angle(*start, raw_doc_point, self.angle_snap);
                    self.measurement = Some((*start, current));
                    self.drag = Some(DragState::Measure { start: *start });
                }
            }
            Tool::Healing => {
                if point_inside
                    && response.clicked_by(primary)
                    && ctx.input(|input| input.modifiers.alt)
                {
                    self.clone_source_anchor = Some(doc_point);
                    self.status = "Healing source set".to_owned();
                } else if point_inside && response.drag_started_by(primary) {
                    self.begin_healing(doc_point);
                } else if response.dragged_by(primary) {
                    self.continue_paint(doc_point);
                }
                if response.drag_stopped_by(primary) {
                    self.end_stroke();
                }
            }
            Tool::Path => {
                if point_inside && response.double_clicked_by(primary) {
                    self.commit_path();
                } else if point_inside && response.clicked_by(primary) {
                    self.add_path_point(doc_point);
                }
            }
            Tool::Liquify => {
                if point_inside && response.drag_started_by(primary) {
                    self.begin_liquify(doc_point);
                } else if response.dragged_by(primary) {
                    self.continue_paint(doc_point);
                }
                if response.drag_stopped_by(primary) {
                    self.end_stroke();
                }
            }
            Tool::Crop => {
                if response.drag_started_by(primary) {
                    self.drag = Some(DragState::Crop {
                        start: doc_point,
                        current: doc_point,
                    });
                } else if response.dragged_by(primary)
                    && let Some(DragState::Crop { current, .. }) = self.drag.as_mut()
                {
                    *current = doc_point;
                }
                if response.drag_stopped_by(primary) {
                    self.commit_crop();
                }
            }
            Tool::RoundedRect => {
                if point_inside && response.drag_started_by(primary) {
                    self.drag = Some(DragState::Shape {
                        start: doc_point,
                        current: doc_point,
                    });
                } else if response.dragged_by(primary)
                    && let Some(DragState::Shape { current, .. }) = self.drag.as_mut()
                {
                    *current = doc_point;
                }
                if response.drag_stopped_by(primary) {
                    self.commit_shape();
                }
            }
            Tool::Brush | Tool::Eraser => {}
        }

        // Right-click picks a color for every tool except brush/eraser.
        if !self.tool.is_selection()
            && !matches!(
                self.tool,
                Tool::Brush
                    | Tool::Eraser
                    | Tool::MagicWand
                    | Tool::CloneStamp
                    | Tool::Recolor
                    | Tool::Pencil
                    | Tool::FreeformShape
                    | Tool::Zoom
                    | Tool::Pan
                    | Tool::MoveSelection
            )
            && response.clicked_by(secondary)
            && point_inside
        {
            self.pick_color_at(doc_point);
        }

        self.finish_released(ctx);
    }

    fn interact_paste_transform(&mut self, ctx: &egui::Context, response: &egui::Response) {
        #[derive(Clone, Copy)]
        enum Hit {
            Move,
            Scale(usize),
            Rotate,
        }

        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            self.cancel_paste_transform();
            return;
        }
        let Some(state) = self.paste_transform.as_ref() else {
            return;
        };
        let frame: Vec<egui::Pos2> = state
            .corners()
            .iter()
            .map(|(x, y)| self.doc_pos_to_screen(*x, *y))
            .collect();
        let mut handles = frame.clone();
        for index in 0..4 {
            handles.push(midpoint(frame[index], frame[(index + 1) % 4]));
        }
        let (hx, hy) = state.rotate_handle(26.0 / self.zoom.max(0.01));
        let rotate = self.doc_pos_to_screen(hx, hy);
        let (cx, cy) = state.center();
        let center = self.doc_pos_to_screen(cx, cy);
        let hit = |pointer: egui::Pos2| {
            if pointer.distance(rotate) <= 12.0 {
                return Some(Hit::Rotate);
            }
            if let Some((index, _)) = handles
                .iter()
                .enumerate()
                .find(|(_, handle)| pointer.distance(**handle) <= 12.0)
            {
                return Some(Hit::Scale(index));
            }
            let mut sign = 0.0_f32;
            for index in 0..4 {
                let a = frame[index];
                let b = frame[(index + 1) % 4];
                let cross = (b.x - a.x) * (pointer.y - a.y) - (b.y - a.y) * (pointer.x - a.x);
                if cross != 0.0 {
                    if sign == 0.0 {
                        sign = cross.signum();
                    } else if sign != cross.signum() {
                        return None;
                    }
                }
            }
            Some(Hit::Move)
        };

        if let Some(pointer) = response.hover_pos() {
            let cursor = match hit(pointer) {
                Some(Hit::Rotate) => egui::CursorIcon::PointingHand,
                Some(Hit::Scale(handle)) => {
                    let point = |index: usize| {
                        if index < 4 {
                            frame[index]
                        } else {
                            let edge = index - 4;
                            midpoint(frame[edge], frame[(edge + 1) % 4])
                        }
                    };
                    let opposite = if handle < 4 {
                        (handle + 2) % 4
                    } else {
                        4 + (handle - 4 + 2) % 4
                    };
                    let delta = point(handle) - point(opposite);
                    if handle >= 4 {
                        if delta.x.abs() >= delta.y.abs() {
                            egui::CursorIcon::ResizeHorizontal
                        } else {
                            egui::CursorIcon::ResizeVertical
                        }
                    } else if delta.x * delta.y >= 0.0 {
                        egui::CursorIcon::ResizeNwSe
                    } else {
                        egui::CursorIcon::ResizeNeSw
                    }
                }
                Some(Hit::Move) => egui::CursorIcon::Move,
                None => egui::CursorIcon::Default,
            };
            ctx.set_cursor_icon(cursor);
        }

        let primary = egui::PointerButton::Primary;
        if response.drag_started_by(primary) {
            let current = response.interact_pointer_pos();
            // `drag_started` is reported only after the movement threshold.
            // Hit testing and the start angle/distance therefore belong to the original
            // press point; move starts at the current point without a jump.
            let Some(pointer) = ctx.input(|input| input.pointer.press_origin()).or(current) else {
                return;
            };
            self.paste_drag = match hit(pointer) {
                Some(Hit::Rotate) => Some(crate::app::PasteTransformDrag::Rotate {
                    start_pointer_angle: (pointer.y - center.y).atan2(pointer.x - center.x),
                    start_angle: self
                        .paste_transform
                        .as_ref()
                        .map_or(0.0, |state| state.angle),
                }),
                Some(Hit::Scale(handle)) => {
                    self.begin_paste_handle_drag(handle);
                    self.paste_drag
                }
                Some(Hit::Move) => Some(crate::app::PasteTransformDrag::Move {
                    last: current.unwrap_or(pointer),
                }),
                None => {
                    self.commit_paste_transform();
                    None
                }
            };
        } else if response.dragged_by(primary)
            && let Some(pointer) = response.interact_pointer_pos()
        {
            if matches!(
                self.paste_drag,
                Some(
                    crate::app::PasteTransformDrag::Scale { .. }
                        | crate::app::PasteTransformDrag::Rotate { .. }
                )
            ) {
                if let Some(state) = self.paste_transform.as_mut() {
                    state.coarse_preview = true;
                }
            }
            match self.paste_drag {
                Some(crate::app::PasteTransformDrag::Move { last }) => {
                    let delta = (pointer - last) / self.zoom.max(0.01);
                    self.move_paste_by(delta.x, delta.y);
                    self.paste_drag = Some(crate::app::PasteTransformDrag::Move { last: pointer });
                }
                Some(crate::app::PasteTransformDrag::Scale { .. }) => {
                    self.drag_paste_handle_to(self.screen_to_doc_float(pointer));
                }
                Some(crate::app::PasteTransformDrag::Rotate {
                    start_pointer_angle,
                    start_angle,
                }) => {
                    let angle = (pointer.y - center.y).atan2(pointer.x - center.x);
                    let target = start_angle + (angle - start_pointer_angle).to_degrees();
                    let current = self
                        .paste_transform
                        .as_ref()
                        .map_or(0.0, |state| state.angle);
                    self.rotate_paste_by(target - current);
                }
                None => {}
            }
        }
        if response.drag_stopped_by(primary) {
            let moving = matches!(
                self.paste_drag,
                Some(crate::app::PasteTransformDrag::Move { .. })
            );
            self.paste_drag = None;
            if let Some(state) = self.paste_transform.as_mut() {
                if moving {
                    state.x = state.x.round();
                    state.y = state.y.round();
                }
                state.coarse_preview = false;
            }
            self.apply_paste_transform();
        }
    }

    pub(crate) fn begin_paste_handle_drag(&mut self, handle: usize) {
        let Some(state) = self.paste_transform.as_ref() else {
            return;
        };
        let corners = state.corners();
        let point = |index: usize| {
            if index < 4 {
                corners[index]
            } else {
                let edge = index - 4;
                (
                    (corners[edge].0 + corners[(edge + 1) % 4].0) / 2.0,
                    (corners[edge].1 + corners[(edge + 1) % 4].1) / 2.0,
                )
            }
        };
        let opposite = if handle < 4 {
            (handle + 2) % 4
        } else {
            4 + (handle - 4 + 2) % 4
        };
        let anchor = point(opposite);
        let current = point(handle);
        self.paste_drag = Some(crate::app::PasteTransformDrag::Scale {
            handle,
            anchor,
            start_vector: (current.0 - anchor.0, current.1 - anchor.1),
            start_scale_x: state.scale_x,
            start_scale_y: state.scale_y,
        });
    }

    pub(crate) fn drag_paste_handle_to(&mut self, pointer: (f32, f32)) {
        let Some(crate::app::PasteTransformDrag::Scale {
            handle,
            anchor,
            start_vector,
            start_scale_x,
            start_scale_y,
        }) = self.paste_drag
        else {
            return;
        };
        let current = (pointer.0 - anchor.0, pointer.1 - anchor.1);
        let denominator = start_vector.0 * start_vector.0 + start_vector.1 * start_vector.1;
        if denominator <= 1e-12 {
            return;
        }
        let factor = (current.0 * start_vector.0 + current.1 * start_vector.1) / denominator;
        let (mut scale_x, mut scale_y) = (start_scale_x, start_scale_y);
        if handle < 4 {
            scale_x *= factor;
            scale_y *= factor;
        } else if handle == 5 || handle == 7 {
            scale_x *= factor;
        } else {
            scale_y *= factor;
        }
        self.set_paste_scale_xy_only(scale_x, scale_y);
        self.anchor_paste_handle(handle, anchor);
        self.apply_paste_transform();
    }

    /// Ends a stroke/drag when the mouse button is released outside the canvas
    /// (`drag_stopped` may not fire then).
    fn finish_released(&mut self, ctx: &egui::Context) {
        let primary_down = ctx.input(|i| i.pointer.primary_down());
        let secondary_down = ctx.input(|i| i.pointer.secondary_down());
        if primary_down || secondary_down {
            return;
        }
        self.end_stroke();
        let selection_mode = self.current_selection_mode(ctx);
        if matches!(self.drag, Some(DragState::Select { .. })) {
            let ellipse = self.tool == Tool::EllipseSelect;
            self.commit_selection(ellipse, selection_mode);
        } else if matches!(self.drag, Some(DragState::Lasso { .. })) {
            self.commit_lasso(selection_mode);
        } else if matches!(self.drag, Some(DragState::Move { .. })) {
            self.end_move();
        } else if matches!(self.drag, Some(DragState::Shape { .. })) {
            self.commit_shape();
        } else if matches!(self.drag, Some(DragState::Crop { .. })) {
            self.commit_crop();
        } else if matches!(self.drag, Some(DragState::Gradient { .. })) {
            self.commit_gradient();
        } else if matches!(self.drag, Some(DragState::MoveSelection { .. })) {
            self.end_move_selection();
        } else if matches!(
            self.drag,
            Some(DragState::Guide { .. }) | Some(DragState::Measure { .. })
        ) {
            self.drag = None;
        }
        if self.clone_stroke.is_some() {
            self.end_clone_stroke();
        }
        if self.recolor_stroke.is_some() {
            self.end_recolor_stroke();
        }
        if self.pencil_last.is_some() {
            self.end_pencil();
        }
    }

    /// Effective selection combine mode, including Shift/Alt modifiers.
    fn current_selection_mode(&self, ctx: &egui::Context) -> SelectionCombineMode {
        let modifiers = ctx.input(|i| i.modifiers);
        crate::selection_ui::mode_with_modifiers(self.selection_mode, &modifiers)
    }
}
