//! Dokument-Mutationen, Datei-I/O und History-Integration.
//!
//! Alle Mutationen laufen hier durch, damit die Regel „vor jeder Mutation
//! `history.record(before)`" an einer Stelle durchgesetzt ist.

use std::path::{Path, PathBuf};

use eframe::egui;
use vpaint_core::{
    CanvasAnchor, Document, Point, Rgba8, SelectionCombineMode, ShapeOptions, Surface, Tool,
    blend::BlendMode,
    brush::{BrushKind, paint_line},
    geom::Rect,
    paint_ellipse, paint_line_shape, paint_rect,
    selection::Selection,
    surface::ResampleFilter,
};

use crate::app::{DragState, EditorApp, FileDialog, PendingAction};
use crate::{ops, selection_ui};

/// Lädt abhängig von der Endung ein Projekt (`.vpaint`) oder ein Bild.
pub(crate) fn load_document(path: &Path) -> anyhow::Result<Document> {
    let mut doc = if is_project_path(path) {
        vpaint_io::load_project(path)?
    } else {
        vpaint_io::load_image(path)?
    };
    if let Some(stem) = path.file_stem() {
        doc.name = stem.to_string_lossy().into_owned();
    }
    Ok(doc)
}

pub(crate) fn is_project_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("vpaint"))
}

pub(crate) fn sanitize_stem(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "unbenannt".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Rechteck aus zwei Drag-Punkten; `None` bei leerer Breite oder Höhe.
pub(crate) fn shape_rect(start: Point, current: Point) -> Option<Rect> {
    let rect = Rect::from_points(start, current);
    (!rect.is_empty()).then_some(rect)
}

/// Linie aus zwei Drag-Punkten; `None`, wenn Anfang und Ende gleich sind.
pub(crate) fn shape_line(start: Point, current: Point) -> Option<(Point, Point)> {
    (start != current).then_some((start, current))
}

fn clamp_stroke_width(width: f32) -> f32 {
    if width.is_nan() {
        1.0
    } else {
        width.clamp(1.0, 64.0)
    }
}

impl EditorApp {
    // ------------------------------------------------------------ History

    /// Snapshot vor einer Mutation ablegen und Dirty-Flags setzen.
    pub(crate) fn record_before(&mut self) {
        self.history.record(self.doc.snapshot());
        self.dirty = true;
        self.gpu_dirty = true;
    }

    pub(crate) fn undo(&mut self) {
        let old_size = (self.doc.width(), self.doc.height());
        match self.history.undo(&self.doc) {
            Some(snapshot) => {
                self.doc.restore(snapshot);
                self.dirty = true;
                self.gpu_dirty = true;
                self.fit_pending = old_size != (self.doc.width(), self.doc.height());
                self.status = "Rückgängig".to_owned();
                self.error = None;
            }
            None => self.status = "Nichts rückgängig zu machen.".to_owned(),
        }
    }

    pub(crate) fn redo(&mut self) {
        let old_size = (self.doc.width(), self.doc.height());
        match self.history.redo(&self.doc) {
            Some(snapshot) => {
                self.doc.restore(snapshot);
                self.dirty = true;
                self.gpu_dirty = true;
                self.fit_pending = old_size != (self.doc.width(), self.doc.height());
                self.status = "Wiederhergestellt".to_owned();
                self.error = None;
            }
            None => self.status = "Nichts wiederherzustellen.".to_owned(),
        }
    }

    // -------------------------------------------------------- Pinsel/Tools

    pub(crate) fn begin_paint(&mut self, p: Point, kind: BrushKind, color: Rgba8) {
        self.record_before();
        self.stroke = Some(crate::app::Stroke {
            last: p,
            kind,
            color,
        });
        self.paint_segment(p, p);
        self.status = match kind {
            BrushKind::Paint => "Pinselstrich".to_owned(),
            BrushKind::Erase => "Radieren".to_owned(),
        };
    }

    pub(crate) fn paint_segment(&mut self, from: Point, to: Point) {
        let Some(stroke) = self.stroke.as_ref() else {
            return;
        };
        let kind = stroke.kind;
        let color = stroke.color;
        let settings = self.brush.clone();
        let selection = self.doc.selection().cloned();
        paint_line(
            &mut self.doc.active_layer_mut().surface,
            selection.as_ref(),
            color,
            &settings,
            kind,
            from,
            to,
        );
        self.dirty = true;
        self.gpu_dirty = true;
    }

    pub(crate) fn continue_paint(&mut self, p: Point) {
        let Some(last) = self.stroke.as_ref().map(|s| s.last) else {
            return;
        };
        if let Some(stroke) = self.stroke.as_mut() {
            stroke.last = p;
        }
        self.paint_segment(last, p);
    }

    pub(crate) fn end_stroke(&mut self) {
        if self.stroke.take().is_some() {
            self.status = "Strich beendet".to_owned();
        }
    }

    pub(crate) fn flood_fill_at(&mut self, p: Point) {
        let color = self.color;
        let Some(px) = self.doc.active_layer().surface.get(p) else {
            return;
        };
        if px == color {
            self.status = "Füllen: Fläche hat bereits diese Farbe.".to_owned();
            return;
        }
        if self.doc.selection().is_some_and(|s| s.coverage(p) == 0) {
            self.status = "Füllen: Startpunkt liegt außerhalb der Auswahl.".to_owned();
            return;
        }
        self.record_before();
        let selection = self.doc.selection().cloned();
        let changed = ops::flood_fill(
            &mut self.doc.active_layer_mut().surface,
            selection.as_ref(),
            p,
            color,
        );
        if changed {
            self.status = format!("Gefüllt bei ({}, {})", p.x, p.y);
        } else {
            self.status = "Füllen: keine Änderung.".to_owned();
        }
    }

    pub(crate) fn pick_color_at(&mut self, p: Point) {
        let composite = self.doc.composite();
        let Some(color) = composite.get(p) else {
            return;
        };
        if color.a == 0 {
            self.status = "Pipette: Pixel ist transparent.".to_owned();
            return;
        }
        self.color = color;
        self.status = format!(
            "Pipette: #{:02X}{:02X}{:02X} (Alpha {})",
            color.r, color.g, color.b, color.a
        );
    }

    // ------------------------------------------------------------ Auswahl

    /// Kombiniert eine neu aufgezogene Auswahl mit der bestehenden Auswahl.
    ///
    /// `shape` ist nur der Anzeigename („Rechteck“, „Ellipse“, „Lasso“).
    /// Record/Undo passiert nur, wenn sich die Auswahl tatsächlich ändert; ein
    /// leeres Ergebnis hebt die Auswahl auf (statt eine leere Maske zu halten).
    pub(crate) fn apply_selection_shape(
        &mut self,
        candidate: Selection,
        shape: &str,
        mode: SelectionCombineMode,
    ) {
        if candidate.width() != self.doc.width() || candidate.height() != self.doc.height() {
            self.error = Some("Auswahl: Größe passt nicht zum Dokument.".to_owned());
            return;
        }
        let mode_label = selection_ui::combine_label(mode);
        let current = self.doc.selection().cloned();
        let Some(combined) = selection_ui::combine_selection(current.as_ref(), &candidate, mode)
        else {
            // Leeres Ergebnis: nur relevant, wenn vorher eine Auswahl existierte.
            if current.is_none() {
                self.status = format!("Auswahl: {mode_label} ({shape}) — keine Auswahl");
                return;
            }
            self.record_before();
            self.doc.set_selection(None);
            self.status = format!("Auswahl: {mode_label} ({shape}) — aufgehoben");
            return;
        };
        if current.as_ref() == Some(&combined) {
            self.status = format!("Auswahl: {mode_label} ({shape}) — unverändert");
            return;
        }
        self.record_before();
        self.doc.set_selection(Some(combined));
        self.status = format!("Auswahl: {mode_label} ({shape})");
    }

    pub(crate) fn commit_selection(&mut self, ellipse: bool, mode: SelectionCombineMode) {
        let Some(DragState::Select { start, current }) = self.drag.take() else {
            return;
        };
        let rect = Rect::from_points(start, current);
        if rect.is_empty() {
            self.status = "Auswahl: kein Bereich aufgezogen.".to_owned();
            return;
        }
        let (width, height) = (self.doc.width(), self.doc.height());
        let selection = if ellipse {
            Selection::ellipse(width, height, rect)
        } else {
            Selection::rectangle(width, height, rect)
        };
        let shape = if ellipse { "Ellipse" } else { "Rechteck" };
        self.apply_selection_shape(selection, shape, mode);
    }

    /// Lasso-Auswahl aus den gesammelten Punkten abschließen.
    pub(crate) fn commit_lasso(&mut self, mode: SelectionCombineMode) {
        let Some(DragState::Lasso { points, current }) = self.drag.take() else {
            return;
        };
        let mut polygon = points;
        if polygon.last().is_none_or(|p| *p != current) {
            polygon.push(current);
        }
        if polygon.len() < 3 {
            self.status = "Lasso: zu wenig Punkte für eine Auswahl.".to_owned();
            return;
        }
        let selection = Selection::from_polygon(self.doc.width(), self.doc.height(), &polygon);
        self.apply_selection_shape(selection, "Lasso", mode);
    }

    /// Feather (weiche Kante) auf die aktuelle Auswahl anwenden.
    pub(crate) fn feather_selection(&mut self) {
        let Some(current) = self.doc.selection().cloned() else {
            self.status = "Weichzeichnen: keine Auswahl vorhanden.".to_owned();
            return;
        };
        let radius = selection_ui::feather_radius_sanitized(self.feather_radius);
        if radius <= 0.0 {
            self.status = "Weichzeichnen: Radius 0, keine Änderung.".to_owned();
            return;
        }
        let feathered = selection_ui::feathered_selection(&current, radius);
        self.record_before();
        if feathered.is_empty() {
            self.doc.set_selection(None);
            self.status = format!("Auswahl weichgezeichnet (Radius {radius:.1}) — leer");
        } else {
            self.doc.set_selection(Some(feathered));
            self.status = format!("Auswahl weichgezeichnet (Radius {radius:.1})");
        }
    }

    /// Zauberstab-Auswahl auf der aktiven Ebene, kombiniert mit dem Modus.
    pub(crate) fn apply_magic_wand(&mut self, seed: Point, mode: SelectionCombineMode) {
        let tolerance = self.magic_wand_tolerance;
        let contiguous = self.magic_wand_contiguous;
        let candidate = {
            let surface = &self.doc.active_layer().surface;
            selection_ui::magic_wand_candidate(surface, seed, tolerance, contiguous)
        };
        let Some(candidate) = candidate else {
            self.status = "Zauberstab: kein Bereich getroffen (Startpunkt außerhalb?).".to_owned();
            return;
        };
        self.apply_selection_shape(candidate, "Zauberstab", mode);
    }

    // -------------------------------------------------- Formen / Text

    /// Schließt einen Shape-Drag ab und malt die Form auf die aktive Ebene.
    pub(crate) fn commit_shape(&mut self) {
        let Some(DragState::Shape { start, current }) = self.drag.take() else {
            return;
        };
        let tool = self.tool;
        let color = self.color;
        let selection = self.doc.selection().cloned();
        let options = ShapeOptions {
            style: self.shape_style,
            stroke_width: clamp_stroke_width(self.shape_stroke_width),
        };
        let style_label = crate::app::shape_style_label(options.style);
        match tool {
            Tool::RectangleShape => {
                let Some(rect) = shape_rect(start, current) else {
                    self.status = "Rechteck: leere Fläche — nichts gezeichnet.".to_owned();
                    return;
                };
                self.record_before();
                let surface = &mut self.doc.active_layer_mut().surface;
                paint_rect(surface, selection.as_ref(), rect, color, options);
                self.status = format!(
                    "Rechteck gezeichnet ({}×{}, {}, Kontur {:.1})",
                    rect.width, rect.height, style_label, options.stroke_width
                );
            }
            Tool::EllipseShape => {
                let Some(rect) = shape_rect(start, current) else {
                    self.status = "Ellipse: leere Fläche — nichts gezeichnet.".to_owned();
                    return;
                };
                self.record_before();
                let surface = &mut self.doc.active_layer_mut().surface;
                paint_ellipse(surface, selection.as_ref(), rect, color, options);
                self.status = format!(
                    "Ellipse gezeichnet ({}×{}, {}, Kontur {:.1})",
                    rect.width, rect.height, style_label, options.stroke_width
                );
            }
            Tool::LineShape => {
                let Some((from, to)) = shape_line(start, current) else {
                    self.status = "Linie: Anfang und Ende sind gleich.".to_owned();
                    return;
                };
                let width = clamp_stroke_width(self.shape_stroke_width);
                self.record_before();
                let surface = &mut self.doc.active_layer_mut().surface;
                paint_line_shape(surface, selection.as_ref(), from, to, color, width);
                self.status = format!("Linie gezeichnet (Breite {width:.1})");
            }
            _ => {
                self.status = "Form: kein passendes Werkzeug aktiv.".to_owned();
            }
        }
    }

    /// Stempelt den Text aus dem Text-Dialog in die aktive Ebene.
    pub(crate) fn stamp_text(&mut self) {
        let params = self.text_params.sanitized();
        if params.text.trim().is_empty() {
            self.status = "Text: leer — keine Änderung.".to_owned();
            return;
        }
        if !crate::text::font_loaded() {
            self.error = Some(
                "Text: eingebettete Schrift (DejaVuSans.ttf) konnte nicht geladen werden."
                    .to_owned(),
            );
            return;
        }
        let selection = self.doc.selection().cloned();
        let position = self.text_position;
        let snapshot = self.doc.snapshot();
        let painted = {
            let surface = &mut self.doc.active_layer_mut().surface;
            crate::text::render_text(
                surface,
                selection.as_ref(),
                &params.text,
                position,
                params.size,
                params.color,
            )
        };
        if painted {
            self.history.record(snapshot);
            self.dirty = true;
            self.gpu_dirty = true;
            self.error = None;
            self.status = format!(
                "Text platziert ({} Zeichen, Größe {:.0}, {})",
                params.text.chars().count(),
                params.size,
                if selection.is_some() {
                    "maskiert"
                } else {
                    "ohne Maske"
                }
            );
        } else {
            self.status =
                "Text: keine sichtbaren Pixel (Position außerhalb des Canvas?).".to_owned();
        }
    }

    pub(crate) fn deselect(&mut self) {
        if self.doc.selection().is_some() {
            self.record_before();
            self.doc.set_selection(None);
            self.status = "Auswahl aufgehoben".to_owned();
        }
    }

    pub(crate) fn delete_selection(&mut self) {
        let selection = self.doc.selection().cloned();
        let will_change = match &selection {
            None => self
                .doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .any(|p| *p != Rgba8::TRANSPARENT),
            Some(sel) => {
                let Some(bounds) = sel.bounds() else {
                    return;
                };
                let surface = &self.doc.active_layer().surface;
                (bounds.y..bounds.bottom()).any(|y| {
                    (bounds.x..bounds.right()).any(|x| {
                        sel.coverage(Point::new(x, y)) > 0
                            && surface.get(Point::new(x, y)).is_some_and(|p| p.a > 0)
                    })
                })
            }
        };
        if !will_change {
            self.status = "Löschen: nichts zu löschen.".to_owned();
            return;
        }
        self.record_before();
        let changed =
            ops::clear_surface(&mut self.doc.active_layer_mut().surface, selection.as_ref());
        self.status = if changed {
            "Bereich gelöscht".to_owned()
        } else {
            "Löschen: nichts geändert.".to_owned()
        };
    }

    // -------------------------------------------------------------- Ebenen

    pub(crate) fn set_active_layer(&mut self, index: usize) {
        self.doc.set_active_index(index);
    }

    pub(crate) fn add_layer(&mut self) {
        self.record_before();
        let index = self.doc.add_layer("Ebene");
        self.doc.set_active_index(index);
        self.status = format!("Ebene {} hinzugefügt", index + 1);
    }

    pub(crate) fn delete_layer(&mut self, index: usize) {
        if self.doc.layers().len() <= 1 {
            self.status = "Die letzte Ebene kann nicht gelöscht werden.".to_owned();
            return;
        }
        self.record_before();
        if self.doc.remove_layer(index) {
            self.status = format!("Ebene {} gelöscht", index + 1);
        }
    }

    pub(crate) fn duplicate_layer(&mut self, index: usize) {
        self.record_before();
        if let Some(new_index) = self.doc.duplicate_layer(index) {
            self.doc.set_active_index(new_index);
            self.status = "Ebene dupliziert".to_owned();
        }
    }

    pub(crate) fn move_layer(&mut self, index: usize, delta: i32) {
        let len = self.doc.layers().len() as i32;
        let to = index as i32 + delta;
        if to < 0 || to >= len {
            return;
        }
        self.record_before();
        if self.doc.move_layer(index, to as usize) {
            self.status = "Ebene verschoben".to_owned();
        }
    }

    pub(crate) fn flatten_document(&mut self) {
        if self.doc.layers().len() <= 1 {
            self.status = "Nur eine Ebene vorhanden.".to_owned();
            return;
        }
        self.record_before();
        self.doc.flatten();
        self.status = "Ebenen zusammengeführt".to_owned();
    }

    /// Sichtbarkeit setzen; der Aufrufer legt den History-Eintrag an.
    pub(crate) fn set_layer_visible(&mut self, index: usize, visible: bool) {
        if let Some(layer) = self.doc.layers_mut().get_mut(index) {
            layer.visible = visible;
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    /// Deckkraft setzen (kontinuierlich, History übernimmt der Aufrufer).
    pub(crate) fn set_layer_opacity(&mut self, index: usize, opacity: f32) {
        if let Some(layer) = self.doc.layers_mut().get_mut(index) {
            layer.opacity = opacity.clamp(0.0, 1.0);
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    /// Blend-Modus setzen; der Aufrufer legt den History-Eintrag an.
    pub(crate) fn set_layer_blend(&mut self, index: usize, mode: BlendMode) {
        if let Some(layer) = self.doc.layers_mut().get_mut(index) {
            layer.blend_mode = mode;
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    // ------------------------------------------------------ Bildoperationen

    /// Aktive Ebene mit der darunterliegenden zusammenführen (Merge Down).
    pub(crate) fn merge_down_active(&mut self) {
        let index = self.doc.active_index();
        let visibility: Vec<bool> = self
            .doc
            .layers()
            .iter()
            .map(|layer| layer.visible)
            .collect();
        if let Some(reason) = crate::app::merge_down_block_reason(index, &visibility) {
            // Kein `record_before`: bei gemischter Sichtbarkeit lehnt der Core
            // ab und die History soll sauber bleiben.
            self.status = format!("Zusammenführen nicht möglich: {reason}.");
            return;
        }
        self.record_before();
        if self.doc.merge_down(index) {
            self.status = format!(
                "Ebene {} mit der darunterliegenden zusammengeführt",
                index + 1
            );
        } else {
            self.status = "Zusammenführen: vom Core abgelehnt (Sichtbarkeit geändert?).".to_owned();
        }
    }

    /// Alle Ebenen auf die Bounds der aktuellen Auswahl zuschneiden.
    pub(crate) fn crop_to_selection(&mut self) {
        if self.doc.selection().is_none() {
            self.status = "Zuschneiden: keine Auswahl vorhanden.".to_owned();
            return;
        }
        self.record_before();
        let old_size = (self.doc.width(), self.doc.height());
        if self.doc.crop_to_selection() {
            let new_size = (self.doc.width(), self.doc.height());
            self.fit_pending = old_size != new_size;
            self.status = format!(
                "Auf Auswahl zugeschnitten: {}×{} (Auswahl aufgehoben)",
                new_size.0, new_size.1
            );
        } else {
            self.status = "Zuschneiden nicht möglich (leere Auswahl?).".to_owned();
        }
    }

    /// Alle Ebenen um 90° drehen; tauscht die Dokumentdimensionen.
    pub(crate) fn rotate_quarter(&mut self, clockwise: bool) {
        self.record_before();
        let old_size = (self.doc.width(), self.doc.height());
        let ok = if clockwise {
            self.doc.rotate_90_cw()
        } else {
            self.doc.rotate_90_ccw()
        };
        if ok {
            let new_size = (self.doc.width(), self.doc.height());
            self.fit_pending = old_size != new_size;
            self.status = format!(
                "Um 90° {} gedreht ({}×{})",
                if clockwise {
                    "im Uhrzeigersinn"
                } else {
                    "gegen den Uhrzeigersinn"
                },
                new_size.0,
                new_size.1
            );
        } else {
            self.status = "Drehen nicht möglich.".to_owned();
        }
    }

    /// Alle Ebenen horizontal oder vertikal spiegeln.
    pub(crate) fn flip_image(&mut self, horizontal: bool) {
        self.record_before();
        let ok = if horizontal {
            self.doc.flip_horizontal()
        } else {
            self.doc.flip_vertical()
        };
        self.status = if ok {
            if horizontal {
                "Horizontal gespiegelt".to_owned()
            } else {
                "Vertikal gespiegelt".to_owned()
            }
        } else {
            "Spiegeln nicht möglich.".to_owned()
        };
    }

    /// Bild auf eine neue Größe resamplen (Nearest/Bilinear).
    pub(crate) fn resize_image_to(&mut self, width: u32, height: u32, filter: ResampleFilter) {
        let max = vpaint_io::MAX_IMAGE_DIMENSION;
        let width = width.clamp(1, max);
        let height = height.clamp(1, max);
        if (width, height) == (self.doc.width(), self.doc.height()) {
            self.status = format!("Bild skalieren: Größe bleibt {}×{}.", width, height);
            return;
        }
        self.record_before();
        if self.doc.resize_image(width, height, filter) {
            self.fit_pending = true;
            self.status = format!("Bild skaliert: {}×{} ({})", width, height, filter.label());
        } else {
            self.status = "Bild skalieren nicht möglich.".to_owned();
        }
    }

    /// Canvas-Größe ändern; vorhandene Pixel bleiben am gewählten Anker.
    pub(crate) fn resize_canvas_anchored(&mut self, width: u32, height: u32, anchor: CanvasAnchor) {
        let max = vpaint_io::MAX_IMAGE_DIMENSION;
        let width = width.clamp(1, max);
        let height = height.clamp(1, max);
        if (width, height) == (self.doc.width(), self.doc.height()) {
            self.status = format!("Canvas-Größe: bleibt {}×{}.", width, height);
            return;
        }
        // Snapshot erst nach erfolgreicher Änderung in die History legen, damit
        // ein `false` des Cores keinen leeren Undo-Schritt erzeugt.
        let before = self.doc.snapshot();
        if self.doc.resize_canvas_anchored(width, height, anchor) {
            self.history.record(before);
            self.dirty = true;
            self.gpu_dirty = true;
            self.fit_pending = true;
            self.status = format!(
                "Canvas-Größe: {}×{} (Anker: {})",
                width,
                height,
                crate::app::canvas_anchor_label(anchor)
            );
        } else {
            self.status = "Canvas-Größe ändern nicht möglich.".to_owned();
        }
    }

    /// Alle Ebenen um einen freien Winkel drehen (Canvas wächst, Ecken transparent).
    pub(crate) fn rotate_image_degrees(&mut self, degrees: f32) {
        let degrees = crate::app::sanitize_rotation_degrees(degrees);
        if crate::app::rotation_is_noop(degrees) {
            self.status = "Drehen: 0° — keine Änderung.".to_owned();
            return;
        }
        let old_size = (self.doc.width(), self.doc.height());
        let before = self.doc.snapshot();
        if self.doc.rotate(degrees) {
            self.history.record(before);
            self.dirty = true;
            self.gpu_dirty = true;
            let new_size = (self.doc.width(), self.doc.height());
            self.fit_pending = old_size != new_size;
            self.status = format!("Um {degrees:.1}° gedreht ({}×{})", new_size.0, new_size.1);
        } else {
            self.status = "Drehen nicht möglich.".to_owned();
        }
    }

    // ------------------------------------------------------- Move-Werkzeug

    pub(crate) fn begin_move(&mut self, p: Point) {
        let index = self.doc.active_index();
        let base: Surface = self.doc.active_layer().surface.clone();
        self.drag = Some(DragState::Move {
            start: p,
            layer: index,
            base,
            recorded: false,
        });
    }

    pub(crate) fn update_move(&mut self, p: Point) {
        let (start, layer_index, recorded) = match &mut self.drag {
            Some(DragState::Move {
                start,
                layer,
                recorded,
                ..
            }) => (*start, *layer, recorded),
            _ => return,
        };
        let (dx, dy) = (p.x - start.x, p.y - start.y);
        if dx == 0 && dy == 0 {
            return;
        }
        if !*recorded {
            *recorded = true;
            self.history.record(self.doc.snapshot());
            self.dirty = true;
        }
        let Some(DragState::Move { base, .. }) = &self.drag else {
            return;
        };
        let translated = ops::translated_surface(base, dx, dy);
        if let Some(layer) = self.doc.layers_mut().get_mut(layer_index) {
            layer.surface = translated;
        }
        self.gpu_dirty = true;
        self.status = format!("Ebene verschoben um ({dx}, {dy})");
    }

    pub(crate) fn end_move(&mut self) {
        if self.drag.take().is_some() {
            self.status = "Verschieben beendet".to_owned();
        }
    }

    // ----------------------------------------------------------- Datei-I/O

    pub(crate) fn load_path(&mut self, path: PathBuf) {
        match load_document(&path) {
            Ok(doc) => {
                self.doc = doc;
                self.history.clear();
                self.path = Some(path.clone());
                self.dirty = false;
                self.gpu_dirty = true;
                self.fit_pending = true;
                self.stroke = None;
                self.drag = None;
                self.error = None;
                self.status = format!("Geöffnet: {}", path.display());
            }
            Err(err) => {
                self.status = "Öffnen fehlgeschlagen.".to_owned();
                self.error = Some(format!(
                    "Öffnen fehlgeschlagen ({}): {err:#}",
                    path.display()
                ));
            }
        }
    }

    pub(crate) fn save_current(&mut self) {
        match self.path.clone() {
            Some(path) => self.save_to(&path),
            None => self.save_as_dialog(),
        }
    }

    pub(crate) fn save_to(&mut self, path: &Path) {
        let result = if is_project_path(path) {
            vpaint_io::save_project(&self.doc, path)
        } else {
            vpaint_io::save_image(&self.doc, path)
        };
        match result {
            Ok(()) => {
                self.path = Some(path.to_path_buf());
                self.dirty = false;
                self.error = None;
                if let Some(stem) = path.file_stem() {
                    self.doc.name = stem.to_string_lossy().into_owned();
                }
                self.status = format!("Gespeichert: {}", path.display());
            }
            Err(err) => {
                self.error = Some(format!(
                    "Speichern fehlgeschlagen ({}): {err:#}",
                    path.display()
                ));
            }
        }
    }

    pub(crate) fn export_to(&mut self, path: &Path) {
        match vpaint_io::save_image(&self.doc, path) {
            Ok(()) => {
                self.error = None;
                self.status = format!("Exportiert: {}", path.display());
            }
            Err(err) => {
                self.error = Some(format!(
                    "Export fehlgeschlagen ({}): {err:#}",
                    path.display()
                ));
            }
        }
    }

    pub(crate) fn open_dialog(&mut self, kind: FileDialog) {
        self.path_input = match kind {
            FileDialog::Open => self
                .path
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            FileDialog::SaveAs => self.default_save_path(),
            FileDialog::Export => self.default_export_path(),
        };
        self.dialog = Some(kind);
    }

    pub(crate) fn save_as_dialog(&mut self) {
        self.open_dialog(FileDialog::SaveAs);
    }

    pub(crate) fn export_dialog(&mut self) {
        self.open_dialog(FileDialog::Export);
    }

    fn default_save_path(&self) -> String {
        match &self.path {
            Some(path) => path.display().to_string(),
            None => format!("{}.vpaint", sanitize_stem(&self.doc.name)),
        }
    }

    fn default_export_path(&self) -> String {
        match &self.path {
            Some(path) => {
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| sanitize_stem(&self.doc.name));
                let dir = path.parent().unwrap_or_else(|| Path::new(""));
                dir.join(format!("{stem}_export.png")).display().to_string()
            }
            None => format!("{}.png", sanitize_stem(&self.doc.name)),
        }
    }

    pub(crate) fn perform_dialog(&mut self, kind: FileDialog) {
        let raw = self.path_input.trim().to_owned();
        if raw.is_empty() {
            self.error = Some("Kein Pfad angegeben.".to_owned());
            return;
        }
        self.dialog = None;
        let mut path = PathBuf::from(raw);
        match kind {
            FileDialog::Open => self.request_open(path),
            FileDialog::SaveAs => {
                if path.extension().is_none() {
                    path.set_extension("vpaint");
                }
                self.save_to(&path);
            }
            FileDialog::Export => {
                if path.extension().is_none() {
                    path.set_extension("png");
                }
                self.export_to(&path);
            }
        }
    }

    // ------------------------------------------------------ Neue Dokumente

    pub(crate) fn new_document(&mut self, width: u32, height: u32) {
        let width = width.clamp(1, 16384);
        let height = height.clamp(1, 16384);
        self.doc = Document::new(width, height);
        self.doc.name = "Unbenannt".to_owned();
        self.history.clear();
        self.path = None;
        self.dirty = false;
        self.gpu_dirty = true;
        self.fit_pending = true;
        self.stroke = None;
        self.drag = None;
        self.error = None;
        self.status = format!("Neues Dokument {width}×{height}");
    }

    pub(crate) fn open_new_dialog(&mut self) {
        self.new_width = self.doc.width().max(1);
        self.new_height = self.doc.height().max(1);
        self.show_new_dialog = true;
    }

    // ------------------------------------------- Ungespeicherte Änderungen

    pub(crate) fn request_new(&mut self) {
        if self.dirty {
            self.pending = Some(PendingAction::New);
        } else {
            self.open_new_dialog();
        }
    }

    pub(crate) fn request_open(&mut self, path: PathBuf) {
        if self.dirty {
            self.pending = Some(PendingAction::Open(path));
        } else {
            self.load_path(path);
        }
    }

    pub(crate) fn request_quit(&mut self, ctx: &egui::Context) {
        if self.dirty {
            self.pending = Some(PendingAction::Quit);
        } else {
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub(crate) fn perform_pending(&mut self, ctx: &egui::Context) {
        match self.pending.take() {
            Some(PendingAction::New) => self.open_new_dialog(),
            Some(PendingAction::Open(path)) => self.load_path(path),
            Some(PendingAction::Quit) => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            None => {}
        }
    }

    /// „Speichern und fortfahren" im Bestätigungsdialog.
    pub(crate) fn save_then_continue(&mut self, ctx: &egui::Context) {
        if self.path.is_some() {
            self.save_current();
            if self.error.is_none() && !self.dirty {
                self.perform_pending(ctx);
            }
        } else {
            self.pending = None;
            self.save_as_dialog();
            self.status = "Bitte zuerst speichern; die Aktion danach erneut auslösen.".to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_extension_detection_is_case_insensitive() {
        assert!(is_project_path(Path::new("a.vpaint")));
        assert!(is_project_path(Path::new("a.VPAINT")));
        assert!(!is_project_path(Path::new("a.png")));
        assert!(!is_project_path(Path::new("a")));
    }

    #[test]
    fn sanitize_stem_removes_path_separators() {
        assert_eq!(sanitize_stem("Bild / 01"), "Bild _ 01");
        assert_eq!(sanitize_stem("***"), "___");
        assert_eq!(sanitize_stem("  "), "unbenannt");
    }

    #[test]
    fn shape_rect_normalizes_drag_and_rejects_degenerate() {
        assert_eq!(
            shape_rect(Point::new(5, 4), Point::new(2, 1)),
            Some(Rect::new(2, 1, 3, 3))
        );
        assert_eq!(
            shape_rect(Point::new(2, 1), Point::new(5, 4)),
            Some(Rect::new(2, 1, 3, 3))
        );
        // Null Breite/Höhe = kein Rechteck.
        assert_eq!(shape_rect(Point::new(3, 3), Point::new(3, 7)), None);
        assert_eq!(shape_rect(Point::new(3, 3), Point::new(7, 3)), None);
        assert_eq!(shape_rect(Point::new(3, 3), Point::new(3, 3)), None);
    }

    #[test]
    fn shape_line_rejects_zero_length() {
        let a = Point::new(1, 2);
        let b = Point::new(9, 2);
        assert_eq!(shape_line(a, b), Some((a, b)));
        assert!(shape_line(a, a).is_none());
    }
}
