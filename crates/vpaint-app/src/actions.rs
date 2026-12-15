//! Dokument-Mutationen, Datei-I/O und History-Integration.
//!
//! Alle Mutationen laufen hier durch, damit die Regel „vor jeder Mutation
//! `history.record_labeled(before, label)`" an einer Stelle durchgesetzt ist.

use std::path::{Path, PathBuf};

use eframe::egui;
use vpaint_core::{
    CanvasAnchor, Document, GradientOptions, History, Point, Rgba8, SelectionCombineMode,
    ShapeOptions, Surface, Tool,
    blend::BlendMode,
    brush::{BrushKind, paint_line_dirty},
    clone_line, clone_stamp,
    geom::Rect,
    paint_curve_shape, paint_ellipse, paint_gradient, paint_line_shape, paint_pencil_line,
    paint_polygon_shape, paint_rect, recolor_line, recolor_stamp,
    selection::Selection,
    surface::ResampleFilter,
};

use crate::app::{DragState, EditorApp, FileDialog, PendingAction};
use crate::{ops, selection_ui};

/// Lädt abhängig von der Endung ein Projekt (`.vpaint`) oder ein Bild.
pub(crate) fn load_document(path: &Path) -> anyhow::Result<Document> {
    let mut doc = if is_project_path(path) {
        vpaint_io::load_project(path)?
    } else if is_pdn_path(path) {
        // Paint.NET-Container: mehrschichtig über load_pdn; fällt bei nicht
        // unterstützten Varianten auf den normalen Bild-Import zurück.
        match vpaint_io::load_pdn(path) {
            Ok(doc) => doc,
            Err(_) => vpaint_io::load_image(path)?,
        }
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

/// Schreibt ein Dokument je nach Endung als Projekt/PDN/Bild (atomar in vpaint-io).
pub(crate) fn write_document_to(doc: &Document, path: &Path) -> anyhow::Result<()> {
    if is_project_path(path) {
        vpaint_io::save_project(doc, path)
    } else if is_pdn_path(path) {
        vpaint_io::save_pdn(doc, path)
    } else {
        vpaint_io::save_image(doc, path)
    }
}

/// `true` für Paint.NET-Container (`.pdn`, case-insensitiv).
pub(crate) fn is_pdn_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdn"))
}

/// Default-Zielpfad für „Als Paint.NET speichern…“: `<stem>.pdn`.
pub(crate) fn default_pdn_path(current: Option<&Path>, doc_name: &str) -> String {
    match current {
        Some(path) => {
            let stem = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| sanitize_stem(doc_name));
            let dir = path.parent().unwrap_or_else(|| Path::new(""));
            dir.join(format!("{stem}.pdn")).display().to_string()
        }
        None => format!("{}.pdn", sanitize_stem(doc_name)),
    }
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

/// Führt eine Selektionsänderung mit Lazy-History aus: Der Snapshot wird nur
/// dann in die History gelegt, wenn die Änderung tatsächlich etwas verändert.
pub(crate) fn apply_selection_change_with_history(
    doc: &mut Document,
    history: &mut History,
    label: impl Into<String>,
    change: impl FnOnce(&mut Document) -> bool,
) -> bool {
    let before = doc.snapshot();
    if change(doc) {
        history.record_labeled(before, label);
        true
    } else {
        false
    }
}

/// `true`, wenn die Auswahl das ganze Dokument mit voller Deckung umfasst.
pub(crate) fn selection_covers_document(
    selection: Option<&Selection>,
    width: u32,
    height: u32,
) -> bool {
    selection.is_some_and(|selection| {
        selection.width() == width
            && selection.height() == height
            && selection.mask().iter().all(|coverage| *coverage == 255)
    })
}

fn clamp_stroke_width(width: f32) -> f32 {
    if width.is_nan() {
        1.0
    } else {
        width.clamp(1.0, 64.0)
    }
}

/// Ebenen-Name für einen Bild-Import: Dateistamm, sonst "Importiert".
pub(crate) fn import_layer_name(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().trim().to_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "Importiert".to_owned())
}

/// Zentriert `source` auf eine neue Surface der Dokumentgröße; außerhalb der
/// Dokumentgrenzen wird abgeschnitten (transparent aufgefüllt).
pub(crate) fn centered_surface(source: &Surface, width: u32, height: u32) -> Surface {
    let mut out = Surface::transparent(width, height);
    if source.width() == 0 || source.height() == 0 || width == 0 || height == 0 {
        return out;
    }
    let offset_x = (i64::from(width) - i64::from(source.width())) / 2;
    let offset_y = (i64::from(height) - i64::from(source.height())) / 2;
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let source_x = i64::from(x) - offset_x;
            let source_y = i64::from(y) - offset_y;
            if source_x >= 0
                && source_y >= 0
                && source_x < i64::from(source.width())
                && source_y < i64::from(source.height())
                && let Some(pixel) = source.get(Point::new(source_x as i32, source_y as i32))
            {
                out.set(Point::new(x, y), pixel);
            }
        }
    }
    out
}

/// Fügt eine importierte Bitmap-Ebene als Top-Level direkt über der aktiven
/// Top-Level-Ebene ein (bei Gruppen-/Kind-Auswahl über der Gruppe) und macht
/// sie aktiv. Liefert den Index der neuen Ebene.
pub(crate) fn insert_imported_layer(doc: &mut Document, surface: Surface, name: String) -> usize {
    let active_top = doc.active_path().first().copied().unwrap_or(0);
    let appended = doc.add_layer(name);
    let target = (active_top + 1).min(appended);
    if target != appended {
        doc.move_layer(appended, target);
    }
    if let Some(layer) = doc.layers_mut().get_mut(target) {
        layer.surface = surface;
    }
    doc.set_active_index(target);
    target
}

impl EditorApp {
    // ------------------------------------------------------------ History

    /// Snapshot vor einer Mutation ablegen und Dirty-Flags setzen.
    pub(crate) fn record_before_labeled(&mut self, label: impl Into<String>) {
        self.history.record_labeled(self.doc.snapshot(), label);
        self.dirty = true;
        self.gpu_dirty = true;
        // Jede Nicht-Pinsel-Mutation invalidert den Partial-Upload.
        self.clear_partial_upload();
    }

    // ------------------------------------------------------------ Plugins

    /// Öffnet den generischen Plugin-Dialog für den Effekt `index`.
    pub(crate) fn open_plugin_dialog(&mut self, index: usize) {
        let Some(effect) = self.plugin_host.effects().get(index) else {
            self.status = "Plugin-Effekt nicht verfügbar.".to_owned();
            return;
        };
        self.plugin_params = effect.default_params();
        self.plugin_dialog = Some(index);
    }

    /// Setzt die Plugin-Parameter auf ihre Defaults zurück.
    pub(crate) fn reset_plugin_params(&mut self) {
        let Some(index) = self.plugin_dialog else {
            return;
        };
        if let Some(effect) = self.plugin_host.effects().get(index) {
            self.plugin_params = effect.default_params();
        }
    }

    /// Wendet einen Plugin-Effekt mit `params` auf die aktive Bitmap-Ebene an.
    pub(crate) fn apply_plugin_effect(&mut self, index: usize, params: &[f32]) {
        if self.active_bitmap_layer_mut("Plugin").is_none() {
            return;
        }
        let Some(effect) = self.plugin_host.effects().get(index).cloned() else {
            self.status = "Plugin-Effekt nicht verfügbar.".to_owned();
            return;
        };
        let base = self.doc.active_layer().surface.clone();
        let input = crate::plugins::surface_to_rgba(&base);
        let output = match effect.apply_rgba(base.width(), base.height(), &input, params) {
            Ok(output) => output,
            Err(message) => {
                self.status = message.clone();
                self.error = Some(message);
                return;
            }
        };
        let Some(effected) =
            crate::plugins::surface_from_rgba(base.width(), base.height(), &output)
        else {
            self.status = format!("Plugin „{}“: ungültiger Ausgabepuffer.", effect.name);
            return;
        };
        let Some(masked) =
            crate::effects::compose_masked_effect(&base, &effected, self.doc.selection())
        else {
            self.status = format!("Plugin „{}“: Ausgabe passt nicht zur Ebene.", effect.name);
            return;
        };
        if masked == base {
            self.status = format!("Plugin „{}“: keine Änderung.", effect.name);
            return;
        }
        self.record_before_labeled(format!("Plugin: {}", effect.name));
        self.doc.active_layer_mut().surface = masked;
        self.dirty = true;
        self.gpu_dirty = true;
        self.error = None;
        self.status = format!("Plugin angewendet: {}", effect.label());
    }

    pub(crate) fn undo(&mut self) {
        let label = self.history.undo_label().map(str::to_owned);
        self.clear_partial_upload();
        let old_size = (self.doc.width(), self.doc.height());
        match self.history.undo(&self.doc) {
            Some(snapshot) => {
                self.doc.restore(snapshot);
                self.collapsed_groups.clear();
                self.dirty = true;
                self.gpu_dirty = true;
                self.fit_pending = old_size != (self.doc.width(), self.doc.height());
                self.status = label.map_or_else(
                    || "Rückgängig".to_owned(),
                    |label| format!("Rückgängig: {label}"),
                );
                self.error = None;
            }
            None => self.status = "Nichts rückgängig zu machen.".to_owned(),
        }
    }

    pub(crate) fn redo(&mut self) {
        let label = self.history.redo_label().map(str::to_owned);
        self.clear_partial_upload();
        let old_size = (self.doc.width(), self.doc.height());
        match self.history.redo(&self.doc) {
            Some(snapshot) => {
                self.doc.restore(snapshot);
                self.collapsed_groups.clear();
                self.dirty = true;
                self.gpu_dirty = true;
                self.fit_pending = old_size != (self.doc.width(), self.doc.height());
                self.status = label.map_or_else(
                    || "Wiederhergestellt".to_owned(),
                    |label| format!("Wiederhergestellt: {label}"),
                );
                self.error = None;
            }
            None => self.status = "Nichts wiederherzustellen.".to_owned(),
        }
    }

    /// Führt `steps` Undo-Schritte aus (Klick auf einen Verlauf-Eintrag).
    ///
    /// Setzt genau einen Status „Verlauf: <Label>“ (Label des zuletzt
    /// rückgängig gemachten Schritts); bei leerem Verlauf ein No-op.
    pub(crate) fn jump_history_undo(&mut self, steps: usize) {
        if steps == 0 || !self.history.can_undo() {
            return;
        }
        let mut last_label = None;
        let mut performed = 0;
        for _ in 0..steps {
            let Some(label) = self.history.undo_label().map(str::to_owned) else {
                break;
            };
            self.undo();
            last_label = Some(label);
            performed += 1;
        }
        if performed == 0 {
            return;
        }
        self.status = last_label.map_or_else(
            || "Verlauf: rückgängig".to_owned(),
            |label| format!("Verlauf: {label}"),
        );
    }

    /// Führt `steps` Redo-Schritte aus (Klick auf einen Verlauf-Eintrag).
    ///
    /// Setzt genau einen Status „Verlauf: <Label>“ (Label des zuletzt
    /// wiederholten Schritts); bei leerem Verlauf ein No-op.
    pub(crate) fn jump_history_redo(&mut self, steps: usize) {
        if steps == 0 || !self.history.can_redo() {
            return;
        }
        let mut last_label = None;
        let mut performed = 0;
        for _ in 0..steps {
            let Some(label) = self.history.redo_label().map(str::to_owned) else {
                break;
            };
            self.redo();
            last_label = Some(label);
            performed += 1;
        }
        if performed == 0 {
            return;
        }
        self.status = last_label.map_or_else(
            || "Verlauf: wiederholt".to_owned(),
            |label| format!("Verlauf: {label}"),
        );
    }

    // -------------------------------------------------------- Pinsel/Tools

    pub(crate) fn begin_paint(&mut self, p: Point, kind: BrushKind, color: Rgba8) {
        if self.active_bitmap_layer_mut("Malen").is_none() {
            return;
        }
        self.record_before_labeled(crate::app::brush_history_label(kind));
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
        if self.doc.active_layer().is_group() {
            return;
        }
        let Some(stroke) = self.stroke.as_ref() else {
            return;
        };
        let kind = stroke.kind;
        let color = stroke.color;
        let settings = self.brush.clone();
        let selection = self.doc.selection().cloned();
        let dirty_rect = paint_line_dirty(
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
        self.accumulate_partial_upload(dirty_rect);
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
        if self.active_bitmap_layer_mut("Füllen").is_none() {
            return;
        }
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
        self.record_before_labeled("Füllen");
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
            self.record_before_labeled("Auswahl: Form");
            self.doc.set_selection(None);
            self.status = format!("Auswahl: {mode_label} ({shape}) — aufgehoben");
            return;
        };
        if current.as_ref() == Some(&combined) {
            self.status = format!("Auswahl: {mode_label} ({shape}) — unverändert");
            return;
        }
        self.record_before_labeled("Auswahl: Form");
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
        self.record_before_labeled("Auswahl weichzeichnen");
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
        if self.active_bitmap_layer_mut("Form zeichnen").is_none() {
            self.drag = None;
            return;
        }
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
                self.record_before_labeled("Form: Rechteck");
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
                self.record_before_labeled("Form: Ellipse");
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
                self.record_before_labeled("Form: Linie");
                let surface = &mut self.doc.active_layer_mut().surface;
                paint_line_shape(surface, selection.as_ref(), from, to, color, width);
                self.status = format!("Linie gezeichnet (Breite {width:.1})");
            }
            Tool::CurveShape => {
                let width = clamp_stroke_width(self.shape_stroke_width);
                let bend = crate::app::sanitize_curve_bend(self.curve_bend);
                self.record_before_labeled("Form: Kurve");
                let surface = &mut self.doc.active_layer_mut().surface;
                paint_curve_shape(
                    surface,
                    selection.as_ref(),
                    start,
                    current,
                    bend,
                    color,
                    width,
                );
                self.status = format!("Kurve gezeichnet (Krümmung {bend:.2}, Breite {width:.1})");
            }
            _ => {
                self.status = "Form: kein passendes Werkzeug aktiv.".to_owned();
            }
        }
    }

    // --------------------------------------- Auswahl transformieren

    pub(crate) fn open_selection_transform_dialog(&mut self) {
        if self.doc.selection().is_none() {
            self.status = "Auswahl transformieren: keine Auswahl vorhanden.".to_owned();
            return;
        }
        self.selection_transform_state = crate::app::SelectionTransformDialogState::default();
        self.show_selection_transform_dialog = true;
    }

    /// Skaliert/rotiert die aktive Auswahlmaske (ein History-Schritt).
    pub(crate) fn apply_selection_transform(&mut self) {
        let Some(selection) = self.doc.selection().cloned() else {
            self.status = "Auswahl transformieren: keine Auswahl vorhanden.".to_owned();
            return;
        };
        let state = self.selection_transform_state.sanitized();
        let scale_x = state.scale_x_percent / 100.0;
        let scale_y = state.scale_y_percent / 100.0;
        let transformed = selection.transformed(scale_x, scale_y, state.angle_degrees);
        if transformed == selection {
            self.status = "Auswahl transformieren: keine Änderung.".to_owned();
            return;
        }
        self.record_before_labeled("Auswahl transformieren");
        self.doc.set_selection(Some(transformed));
        self.gpu_dirty = true;
        self.status = format!(
            "Auswahl transformiert ({} %, {} %, {:.0}°)",
            state.scale_x_percent, state.scale_y_percent, state.angle_degrees
        );
    }

    // -------------------------------------------------- Bleistift / Freiform

    /// Beginnt einen 1-px-Bleistiftstrich (Primärfarbe, keine Brush-Einstellungen).
    pub(crate) fn begin_pencil(&mut self, point: Point) {
        if self.active_bitmap_layer_mut("Bleistift").is_none() {
            return;
        }
        let color = self.color;
        if color.a == 0 {
            self.status = "Bleistift: Primärfarbe ist transparent.".to_owned();
            return;
        }
        let selection = self.doc.selection().cloned();
        self.record_before_labeled("Bleistift");
        let rect = {
            let surface = &mut self.doc.active_layer_mut().surface;
            paint_pencil_line(surface, selection.as_ref(), color, point, point)
        };
        self.pencil_last = Some(point);
        if rect.is_some() {
            self.dirty = true;
            self.gpu_dirty = true;
        }
        self.status = "Bleistift: 1-px-Linie".to_owned();
    }

    /// Setzt den Bleistiftstrich bis `point` fort (Bresenham).
    pub(crate) fn continue_pencil(&mut self, point: Point) {
        let Some(last) = self.pencil_last else {
            return;
        };
        if last == point {
            return;
        }
        let color = self.color;
        let selection = self.doc.selection().cloned();
        let rect = {
            let surface = &mut self.doc.active_layer_mut().surface;
            paint_pencil_line(surface, selection.as_ref(), color, last, point)
        };
        self.pencil_last = Some(point);
        if rect.is_some() {
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    pub(crate) fn end_pencil(&mut self) {
        if self.pencil_last.take().is_some() {
            self.status = "Bleistift: Strich beendet.".to_owned();
        }
    }

    /// Fügt dem Freiform-Polygon einen Klickpunkt hinzu (ohne Doppelte).
    pub(crate) fn add_freeform_point(&mut self, point: Point) {
        if self.active_bitmap_layer_mut("Freiform").is_none() {
            return;
        }
        if self
            .freeform_points
            .last()
            .is_none_or(|last| *last != point)
        {
            self.freeform_points.push(point);
        }
        self.status = format!(
            "Freiform: {} Punkt(e) — Doppelklick/Enter schließt, Esc verwirft.",
            self.freeform_points.len()
        );
    }

    /// Schließt das Freiform-Polygon und malt es (Füllung/Outline wie Shapes).
    pub(crate) fn close_freeform_shape(&mut self) {
        if self.active_bitmap_layer_mut("Freiform").is_none() {
            self.freeform_points.clear();
            return;
        }
        if self.freeform_points.len() < 3 {
            self.status = "Freiform: mindestens 3 Punkte nötig.".to_owned();
            return;
        }
        let points = std::mem::take(&mut self.freeform_points);
        let color = self.color;
        let selection = self.doc.selection().cloned();
        let fill = crate::app::freeform_fill_enabled(self.shape_style);
        let stroke_width = crate::app::freeform_stroke_width(self.shape_stroke_width);
        let before = self.doc.snapshot();
        let rect = {
            let surface = &mut self.doc.active_layer_mut().surface;
            paint_polygon_shape(
                surface,
                selection.as_ref(),
                &points,
                color,
                fill,
                stroke_width,
            )
        };
        match rect {
            Some(_) => {
                self.history.record_labeled(before, "Form: Freiform");
                self.dirty = true;
                self.gpu_dirty = true;
                self.status = format!(
                    "Freiform gezeichnet ({} Punkte, {})",
                    points.len(),
                    crate::app::shape_style_label(self.shape_style)
                );
            }
            None => {
                self.status = "Freiform: keine Änderung.".to_owned();
            }
        }
    }

    /// Verwirft das offene Freiform-Polygon (Esc).
    pub(crate) fn discard_freeform_shape(&mut self) {
        if self.freeform_points.is_empty() {
            return;
        }
        self.freeform_points.clear();
        self.status = "Freiform verworfen.".to_owned();
    }

    /// Stempelt den Text aus dem Text-Dialog in die aktive Ebene.
    pub(crate) fn stamp_text(&mut self) {
        if self.active_bitmap_layer_mut("Text").is_none() {
            return;
        }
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
        self.clear_partial_upload();
        let painted = {
            let surface = &mut self.doc.active_layer_mut().surface;
            crate::text::render_text_with_family(
                surface,
                selection.as_ref(),
                &params.text,
                position,
                params.size,
                params.color,
                crate::text::TextStyle {
                    bold: params.bold,
                    italic: params.italic,
                },
                params.align,
                &params.family,
            )
        };
        if painted {
            self.history.record_labeled(snapshot, "Text");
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

    // -------------------------------------------------------------- Gradient

    /// Malt einen linearen/radialen Farbverlauf auf die aktive Bitmap-Ebene.
    pub(crate) fn paint_gradient_drag(&mut self, from: Point, to: Point) {
        if self.active_bitmap_layer_mut("Farbverlauf").is_none() {
            return;
        }
        let selection = self.doc.selection().cloned();
        let options = GradientOptions {
            kind: self.gradient_kind,
            start: self.color,
            end: self.color2,
        };
        let degenerate = crate::app::gradient_is_degenerate(from, to);
        self.record_before_labeled("Farbverlauf");
        let surface = &mut self.doc.active_layer_mut().surface;
        paint_gradient(surface, selection.as_ref(), from, to, options);
        self.dirty = true;
        self.gpu_dirty = true;
        let kind = crate::app::gradient_kind_label(options.kind);
        self.status = if degenerate {
            format!("Farbverlauf: Punkt-Füllung mit der Startfarbe ({kind})")
        } else {
            format!(
                "Farbverlauf gezeichnet ({kind}, ({}, {}) → ({}, {}))",
                from.x, from.y, to.x, to.y
            )
        };
    }

    /// Schließt einen Gradient-Drag ab und malt den Verlauf.
    pub(crate) fn commit_gradient(&mut self) {
        let Some(DragState::Gradient { start, current }) = self.drag.take() else {
            return;
        };
        self.paint_gradient_drag(start, current);
    }

    // ---------------------------------------------------------- Kopierstempel

    /// Alt+Klick: setzt den Source-Anker des Kopierstempels (nur Bitmap-Ebenen).
    pub(crate) fn set_clone_source(&mut self, position: Point) {
        if self.active_bitmap_layer_mut("Kopierstempel").is_none() {
            return;
        }
        if position.x < 0
            || position.y < 0
            || position.x >= self.doc.width() as i32
            || position.y >= self.doc.height() as i32
        {
            self.status = "Kopierstempel: die Quelle muss innerhalb des Canvas liegen.".to_owned();
            return;
        }
        self.clone_source_anchor = Some(position);
        self.clone_stroke = None;
        self.status = format!(
            "Kopierstempel-Quelle gesetzt: ({}, {}) — jetzt ziehen zum Malen.",
            position.x, position.y
        );
    }

    /// Startet einen Kopierstempel-Strich (Snapshot der aktiven Ebene zu Beginn).
    pub(crate) fn begin_clone_stroke(&mut self, destination: Point) {
        if self.active_bitmap_layer_mut("Kopierstempel").is_none() {
            return;
        }
        if !crate::app::clone_source_ready(self.clone_source_anchor) {
            self.status =
                "Kopierstempel: keine Quelle — Alt+Klick setzt zuerst den Anker.".to_owned();
            return;
        }
        let Some(anchor) = self.clone_source_anchor else {
            return;
        };
        let offset = crate::app::clone_stroke_offset(anchor, destination);
        let source = self.doc.active_layer().surface.clone();
        let selection = self.doc.selection().cloned();
        // Snapshot erst in die History legen, wenn der Stempel wirklich Pixel
        // ändert (OOB/Opazität 0 -> kein leerer Undo-Schritt).
        let before = self.doc.snapshot();
        let settings = self.brush.clone();
        let rect = {
            let surface = &mut self.doc.active_layer_mut().surface;
            clone_stamp(
                surface,
                selection.as_ref(),
                &source,
                offset,
                &settings,
                destination,
            )
        };
        let pending_before = if rect.is_some() {
            self.history.record_labeled(before, "Kopierstempel");
            self.dirty = true;
            self.gpu_dirty = true;
            None
        } else {
            Some(before)
        };
        self.clone_stroke = Some(crate::app::CloneStroke {
            source,
            offset,
            last: destination,
            before: pending_before,
        });
        self.accumulate_partial_upload(rect);
        let source_position = crate::app::clone_source_position(destination, offset);
        self.status = format!(
            "Kopierstempel: Quelle ({}, {}), Offset ({}, {})",
            source_position.x, source_position.y, offset.x, offset.y
        );
    }

    /// Setzt einen laufenden Kopierstempel-Strich fort (Offset bleibt konstant).
    pub(crate) fn continue_clone_stroke(&mut self, destination: Point) {
        let (offset, last) = match self.clone_stroke.as_ref() {
            Some(clone) => (clone.offset, clone.last),
            None => return,
        };
        if destination == last {
            return;
        }
        let settings = self.brush.clone();
        let selection = self.doc.selection().cloned();
        let rect = {
            let Some(clone) = self.clone_stroke.as_ref() else {
                return;
            };
            let surface = &mut self.doc.active_layer_mut().surface;
            clone_line(
                surface,
                selection.as_ref(),
                &clone.source,
                offset,
                &settings,
                last,
                destination,
            )
        };
        let changed = rect.is_some();
        if let Some(clone) = self.clone_stroke.as_mut() {
            clone.last = destination;
        }
        if changed {
            let pending = self
                .clone_stroke
                .as_mut()
                .and_then(|clone| clone.before.take());
            if let Some(before) = pending {
                self.history.record_labeled(before, "Kopierstempel");
            }
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    /// Beendet den Kopierstempel-Strich.
    pub(crate) fn end_clone_stroke(&mut self) {
        if let Some(clone) = self.clone_stroke.take() {
            let source = crate::app::clone_source_position(clone.last, clone.offset);
            self.status = format!(
                "Kopierstempel: Strich beendet (zuletzt Quelle ({}, {})).",
                source.x, source.y
            );
        }
    }

    // ----------------------------------------------------------- Recolor

    /// Klick: Ziel-Farbe aus der aktiven Bitmap-Ebene sampeln.
    pub(crate) fn sample_recolor_target(&mut self, point: Point) {
        if self.active_bitmap_layer_mut("Farbe ersetzen").is_none() {
            return;
        }
        match crate::app::recolor_target_at(&self.doc.active_layer().surface, point) {
            Some(color) => {
                self.recolor_target = Some(color);
                self.status = format!(
                    "Farbe ersetzen: Ziel RGBA({},{},{},{}) gesampelt — ziehen zum Ersetzen.",
                    color.r, color.g, color.b, color.a
                );
            }
            None => {
                self.status = "Farbe ersetzen: Punkt liegt außerhalb der aktiven Ebene.".to_owned();
            }
        }
    }

    /// Drag-Start: Ziel ggf. sampeln und ersten Dab setzen (lazy History).
    pub(crate) fn begin_recolor_stroke(&mut self, point: Point) {
        if self.active_bitmap_layer_mut("Farbe ersetzen").is_none() {
            return;
        }
        let target = match self.recolor_target {
            Some(target) => target,
            None => match crate::app::recolor_target_at(&self.doc.active_layer().surface, point) {
                Some(target) => {
                    self.recolor_target = Some(target);
                    target
                }
                None => {
                    self.status =
                        "Farbe ersetzen: Punkt liegt außerhalb der aktiven Ebene.".to_owned();
                    return;
                }
            },
        };
        let color = self.color;
        if color.a == 0 {
            self.status = "Farbe ersetzen: Deckfarbe ist transparent.".to_owned();
            return;
        }
        let settings = self.brush.clone();
        let selection = self.doc.selection().cloned();
        let before = self.doc.snapshot();
        let tolerance = self.recolor_tolerance;
        let rect = {
            let surface = &mut self.doc.active_layer_mut().surface;
            recolor_stamp(
                surface,
                selection.as_ref(),
                target,
                color,
                tolerance,
                &settings,
                point,
            )
        };
        let pending_before = if rect.is_some() {
            self.history.record_labeled(before, "Farbe ersetzen");
            self.dirty = true;
            self.gpu_dirty = true;
            None
        } else {
            Some(before)
        };
        self.recolor_stroke = Some(crate::app::RecolorStroke {
            last: point,
            before: pending_before,
        });
        self.status = format!(
            "Farbe ersetzen: Ziel RGBA({},{},{},{}), Toleranz {}",
            target.r, target.g, target.b, target.a, tolerance
        );
    }

    /// Setzt einen laufenden Recolor-Strich fort.
    pub(crate) fn continue_recolor_stroke(&mut self, point: Point) {
        let Some(target) = self.recolor_target else {
            return;
        };
        let Some(last) = self.recolor_stroke.as_ref().map(|stroke| stroke.last) else {
            return;
        };
        if last == point {
            return;
        }
        let color = self.color;
        let tolerance = self.recolor_tolerance;
        let settings = self.brush.clone();
        let selection = self.doc.selection().cloned();
        let rect = {
            let Some(stroke) = self.recolor_stroke.as_ref() else {
                return;
            };
            let surface = &mut self.doc.active_layer_mut().surface;
            recolor_line(
                surface,
                selection.as_ref(),
                target,
                color,
                tolerance,
                &settings,
                stroke.last,
                point,
            )
        };
        let changed = rect.is_some();
        if let Some(stroke) = self.recolor_stroke.as_mut() {
            stroke.last = point;
        }
        if changed {
            let pending = self
                .recolor_stroke
                .as_mut()
                .and_then(|stroke| stroke.before.take());
            if let Some(before) = pending {
                self.history.record_labeled(before, "Farbe ersetzen");
            }
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    pub(crate) fn end_recolor_stroke(&mut self) {
        if self.recolor_stroke.take().is_some() {
            self.status = "Farbe ersetzen: Strich beendet.".to_owned();
        }
    }

    pub(crate) fn deselect(&mut self) {
        if self.doc.selection().is_some() {
            self.record_before_labeled("Auswahl aufheben");
            self.doc.set_selection(None);
            self.status = "Auswahl aufgehoben".to_owned();
        }
    }

    /// Alles auswählen (Ctrl+A); History nur, wenn sich etwas ändert.
    pub(crate) fn select_all_selection(&mut self) {
        if selection_covers_document(self.doc.selection(), self.doc.width(), self.doc.height()) {
            self.status = "Alles ist bereits ausgewählt.".to_owned();
            return;
        }
        if apply_selection_change_with_history(
            &mut self.doc,
            &mut self.history,
            "Auswahl: Alles auswählen",
            |doc| {
                doc.select_all();
                true
            },
        ) {
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = "Alles ausgewählt".to_owned();
        }
    }

    /// Auswahl invertieren (Ctrl+I); ohne Auswahl wird alles ausgewählt.
    pub(crate) fn invert_selection(&mut self) {
        if apply_selection_change_with_history(
            &mut self.doc,
            &mut self.history,
            "Auswahl: Invertieren",
            |doc| doc.invert_selection(),
        ) {
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = "Auswahl invertiert".to_owned();
        } else {
            self.status = "Auswahl invertieren: keine Änderung.".to_owned();
        }
    }

    pub(crate) fn delete_selection(&mut self) {
        if self.active_bitmap_layer_mut("Löschen").is_none() {
            return;
        }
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
        self.record_before_labeled("Auswahl löschen");
        let changed =
            ops::clear_surface(&mut self.doc.active_layer_mut().surface, selection.as_ref());
        self.status = if changed {
            "Bereich gelöscht".to_owned()
        } else {
            "Löschen: nichts geändert.".to_owned()
        };
    }

    // -------------------------------------------------------------- Ebenen

    pub(crate) fn active_path(&self) -> Vec<usize> {
        self.doc.active_path().to_vec()
    }

    /// `true`, wenn die aktive Auswahl eine Gruppe ist (Bitmap-Aktionen gesperrt).
    pub(crate) fn active_is_group(&self) -> bool {
        self.doc.active_layer().is_group()
    }

    fn clear_collapsed_groups(&mut self) {
        self.collapsed_groups.clear();
    }

    /// Liefert die aktive Bitmap-Ebene zum Malen.
    ///
    /// Bei Gruppen-Auswahl gibt es eine Status-/Fehlermeldung und `None`, damit
    /// keine Bitmap-Aktion auf der transparenten Gruppen-Placeholder-Surface
    /// landet.
    fn active_bitmap_layer_mut(&mut self, action: &str) -> Option<&mut vpaint_core::Layer> {
        if self.doc.active_layer().is_group() {
            self.status =
                format!("{action}: aktive Auswahl ist eine Gruppe — Bitmap-Aktion nicht möglich.");
            return None;
        }
        Some(self.doc.active_layer_mut())
    }

    pub(crate) fn set_active_path(&mut self, path: &[usize]) {
        if !self.doc.set_active_path(path) {
            self.status = "Ungültige Ebenen-Auswahl.".to_owned();
        }
    }

    pub(crate) fn toggle_group_collapsed(&mut self, index: usize) {
        if !self.collapsed_groups.remove(&index) {
            self.collapsed_groups.insert(index);
        }
    }

    pub(crate) fn add_layer(&mut self) {
        self.record_before_labeled("Ebene: Neu");
        self.clear_collapsed_groups();
        let index = self.doc.add_layer("Ebene");
        self.doc.set_active_index(index);
        self.status = format!("Ebene {} hinzugefügt", index + 1);
    }

    pub(crate) fn add_group(&mut self) {
        self.record_before_labeled("Ebene: Gruppe");
        self.clear_collapsed_groups();
        let index = self.doc.add_group("Gruppe");
        self.status = format!("Gruppe {} angelegt", index + 1);
    }

    pub(crate) fn add_layer_to_group(&mut self) {
        let path = self.active_path();
        if !crate::app::can_add_child_to_path(self.doc.layers(), &path) {
            self.status =
                "Kind hinzufügen: bitte zuerst eine (Top-Level-)Gruppe auswählen.".to_owned();
            return;
        }
        let top = path[0];
        self.record_before_labeled("Ebene: Kind");
        self.clear_collapsed_groups();
        if self.doc.add_layer_to_group(top, "Ebene").is_some() {
            self.status = "Kind in Gruppe hinzugefügt".to_owned();
        }
    }

    pub(crate) fn group_active_layer(&mut self) {
        let path = self.active_path();
        if !crate::app::can_group_path(self.doc.layers(), &path) {
            self.status =
                "Gruppieren: nur eine Top-Level-Bitmap-Ebene kann in eine Gruppe gewrappt werden."
                    .to_owned();
            return;
        }
        let top = path[0];
        self.record_before_labeled("Ebene: Gruppieren");
        self.clear_collapsed_groups();
        if self.doc.group_layer(top, "Gruppe").is_some() {
            self.status = "Ebene in neue Gruppe gewrappt".to_owned();
        }
    }

    pub(crate) fn ungroup_active_group(&mut self) {
        let path = self.active_path();
        if !crate::app::can_ungroup_path(self.doc.layers(), &path) {
            self.status = "Gruppe auflösen: aktive Auswahl ist keine auflösbare Gruppe.".to_owned();
            return;
        }
        let top = path[0];
        self.record_before_labeled("Ebene: Gruppe auflösen");
        self.clear_collapsed_groups();
        if self.doc.ungroup(top) {
            self.status = "Gruppe aufgelöst".to_owned();
        } else {
            self.status = "Gruppe konnte nicht aufgelöst werden.".to_owned();
        }
    }

    /// Verschiebt die aktive Top-Level-Bitmap in eine vorhandene Gruppe.
    pub(crate) fn move_active_layer_into_group(&mut self, group_index: usize) {
        let path = self.active_path();
        if !crate::app::can_move_into_group_path(self.doc.layers(), &path) {
            self.status =
                "In Gruppe verschieben: aktive Auswahl muss eine Top-Level-Bitmap sein.".to_owned();
            return;
        }
        let top = path[0];
        if group_index >= self.doc.layers().len()
            || group_index == top
            || !self.doc.layers()[group_index].is_group()
        {
            self.status = "In Gruppe verschieben: ungültige Zielgruppe.".to_owned();
            return;
        }
        self.record_before_labeled("Ebene: In Gruppe verschieben");
        self.clear_collapsed_groups();
        if self.doc.move_layer_into_group(top, group_index) {
            self.status = "Ebene in Gruppe verschoben".to_owned();
        } else {
            self.status = "Ebene konnte nicht verschoben werden.".to_owned();
        }
    }

    /// Aktive Bitmap-Ebene um 90/180/270° drehen (Dokumentgröße bleibt).
    pub(crate) fn rotate_active_layer(&mut self, degrees: f32) {
        let path = self.active_path();
        if !crate::app::can_transform_layer(self.doc.layers(), &path) {
            self.status =
                "Ebene drehen: aktive Auswahl ist eine Gruppe — nur Bitmap-Ebenen.".to_owned();
            return;
        }
        let label = if (degrees - 90.0).abs() < 0.5 {
            "90° im Uhrzeigersinn".to_owned()
        } else if (degrees + 90.0).abs() < 0.5 {
            "90° gegen den Uhrzeigersinn".to_owned()
        } else if (degrees.abs() - 180.0).abs() < 0.5 {
            "180°".to_owned()
        } else {
            format!("{degrees:.0}°")
        };
        self.record_before_labeled("Ebene: Drehen");
        if self.doc.rotate_active_layer(degrees) {
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = format!("Ebene gedreht ({label})");
        } else {
            self.status = "Ebene drehen nicht möglich.".to_owned();
        }
    }

    /// Aktive Bitmap-Ebene horizontal/vertikal spiegeln.
    pub(crate) fn flip_active_layer(&mut self, horizontal: bool) {
        let path = self.active_path();
        if !crate::app::can_transform_layer(self.doc.layers(), &path) {
            self.status =
                "Ebene spiegeln: aktive Auswahl ist eine Gruppe — nur Bitmap-Ebenen.".to_owned();
            return;
        }
        self.record_before_labeled("Ebene: Spiegeln");
        let ok = if horizontal {
            self.doc.flip_active_layer_horizontal()
        } else {
            self.doc.flip_active_layer_vertical()
        };
        if ok {
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = if horizontal {
                "Ebene horizontal gespiegelt".to_owned()
            } else {
                "Ebene vertikal gespiegelt".to_owned()
            };
        } else {
            self.status = "Ebene spiegeln nicht möglich.".to_owned();
        }
    }

    /// Dreht und skaliert die aktive Bitmap-Ebene um ihr Zentrum (ein History-
    /// Schritt; Dokumentgröße bleibt).
    pub(crate) fn apply_layer_transform(&mut self, angle: f32, scale: f32) {
        let path = self.active_path();
        if !crate::app::can_transform_layer(self.doc.layers(), &path) {
            self.status =
                "Ebene drehen/skalieren: aktive Auswahl ist eine Gruppe — nur Bitmap-Ebenen."
                    .to_owned();
            return;
        }
        let angle = crate::app::sanitize_rotation_degrees(angle);
        let scale = crate::app::sanitize_layer_scale(scale);
        if crate::app::layer_transform_is_noop(angle, scale) {
            self.status = "Ebene drehen/skalieren: neutrale Werte, keine Änderung.".to_owned();
            return;
        }
        // Snapshot erst in die History, wenn der Core wirklich transformiert
        // (Identity -> false, z. B. Winkel 0 und Skalierung 1).
        let before = self.doc.snapshot();
        if self.doc.transform_active_layer(angle, scale) {
            self.history
                .record_labeled(before, "Ebene: Drehen/Skalieren");
            self.dirty = true;
            self.gpu_dirty = true;
            self.status =
                format!("Ebene transformiert (Winkel {angle:.1}°, Skalierung {scale:.2})");
        } else {
            self.status = "Ebene transformieren nicht möglich.".to_owned();
        }
    }

    pub(crate) fn delete_active_layer(&mut self) {
        let path = self.active_path();
        if !crate::app::can_delete_path(self.doc.layers(), &path) {
            self.status =
                "Löschen nicht möglich: letzte Top-Level-Ebene oder ungültige Auswahl.".to_owned();
            return;
        }
        self.record_before_labeled("Ebene: Löschen");
        self.clear_collapsed_groups();
        match path.as_slice() {
            [top] => {
                if self.doc.remove_layer(*top) {
                    self.status = "Ebene gelöscht".to_owned();
                }
            }
            [top, child] => {
                if let Some(group) = self.doc.layers_mut().get_mut(*top)
                    && *child < group.children_mut().len()
                {
                    group.children_mut().remove(*child);
                }
                self.doc.set_active_path(&[*top]);
                self.status = "Gruppen-Kind gelöscht".to_owned();
            }
            _ => {}
        }
    }

    pub(crate) fn duplicate_active_layer(&mut self) {
        let path = self.active_path();
        if !crate::app::can_duplicate_path(&path) {
            self.status = "Duplizieren von Gruppen-Kindern wird nicht unterstützt.".to_owned();
            return;
        }
        self.record_before_labeled("Ebene: Duplizieren");
        self.clear_collapsed_groups();
        if let Some(new_index) = self.doc.duplicate_layer(path[0]) {
            self.doc.set_active_index(new_index);
            self.status = "Ebene dupliziert".to_owned();
        }
    }

    pub(crate) fn move_active_layer(&mut self, delta: i32) {
        let path = self.active_path();
        match path.as_slice() {
            [top] => {
                let len = self.doc.layers().len() as i32;
                let to = *top as i32 + delta;
                if to < 0 || to >= len {
                    return;
                }
                self.record_before_labeled("Ebene: Verschieben");
                self.clear_collapsed_groups();
                if self.doc.move_layer(*top, to as usize) {
                    self.status = "Ebene verschoben".to_owned();
                }
            }
            [top, child] => {
                let to = *child as i32 + delta;
                let len = self.doc.layers()[*top].children().len() as i32;
                if to < 0 || to >= len {
                    return;
                }
                self.record_before_labeled("Ebene: Verschieben");
                self.clear_collapsed_groups();
                let group = &mut self.doc.layers_mut()[*top];
                let moved = group.children_mut().remove(*child);
                group.children_mut().insert(to as usize, moved);
                self.doc.set_active_path(&[*top, to as usize]);
                self.status = "Gruppen-Kind verschoben".to_owned();
            }
            _ => {}
        }
    }

    pub(crate) fn flatten_document(&mut self) {
        if self.doc.total_layer_count() <= 1 {
            self.status = "Nur eine Ebene vorhanden.".to_owned();
            return;
        }
        self.record_before_labeled("Bild: Auf Hintergrund reduzieren");
        self.clear_collapsed_groups();
        self.doc.flatten();
        self.status = "Ebenen zusammengeführt".to_owned();
    }

    /// Sichtbarkeit eines beliebigen Baumknotens setzen (History macht der Aufrufer).
    pub(crate) fn set_layer_visible_at(&mut self, path: &[usize], visible: bool) {
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, path) {
            layer.visible = visible;
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    /// Deckkraft des aktiven Knotens (Gruppe oder Bitmap) setzen.
    pub(crate) fn set_active_layer_opacity(&mut self, opacity: f32) {
        let path = self.active_path();
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, &path) {
            layer.set_opacity(opacity);
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    /// Blend-Modus des aktiven Knotens setzen.
    pub(crate) fn set_active_layer_blend(&mut self, mode: BlendMode) {
        let path = self.active_path();
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, &path) {
            layer.set_blend_mode(mode);
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    /// Wendet alle Eigenschaften (Name, Sichtbarkeit, Deckkraft, Blend-Modus)
    /// auf einen Baumknoten an – als ein History-Schritt, wenn sich etwas ändert.
    pub(crate) fn apply_layer_properties(
        &mut self,
        path: &[usize],
        name: &str,
        visible: bool,
        opacity: f32,
        blend: BlendMode,
    ) {
        let Some(name) = crate::app::sanitize_layer_name(name) else {
            self.status = "Eigenschaften: Der Name darf nicht leer sein.".to_owned();
            return;
        };
        let opacity = if opacity.is_nan() {
            1.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        let Some(layer) = crate::app::layer_at_path(&self.doc, path) else {
            self.status = "Eigenschaften: Ebene nicht gefunden.".to_owned();
            return;
        };
        let unchanged = layer.name == name
            && layer.visible == visible
            && (layer.opacity - opacity).abs() < 1e-6
            && layer.blend_mode == blend;
        if unchanged {
            self.status = "Eigenschaften: keine Änderung.".to_owned();
            return;
        }
        self.record_before_labeled("Ebene: Eigenschaften");
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, path) {
            layer.name = name.clone();
            layer.visible = visible;
            layer.set_opacity(opacity);
            layer.set_blend_mode(blend);
        }
        self.status = format!("Eigenschaften von „{name}“ übernommen");
    }

    // ------------------------------------------------------ Bildoperationen

    /// Aktive Ebene mit der darunterliegenden zusammenführen (Merge Down).
    pub(crate) fn merge_down_active(&mut self) {
        let path = self.active_path();
        if let Some(reason) = crate::app::can_merge_down_path(self.doc.layers(), &path) {
            // Kein `record_before`: bei gemischter Sichtbarkeit lehnt der Core
            // ab und die History soll sauber bleiben.
            self.status = format!("Zusammenführen nicht möglich: {reason}.");
            return;
        }
        let index = path[0];
        self.record_before_labeled("Ebene: Mit darunter zusammenführen");
        self.clear_collapsed_groups();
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
        self.record_before_labeled("Bild: Zuschneiden");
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
        self.record_before_labeled("Bild: Drehen");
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
        self.record_before_labeled("Bild: Spiegeln");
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
    /// Skaliert das Bild und setzt dabei die DPI-Werte (ein History-Schritt).
    pub(crate) fn resize_image_to_with_dpi(
        &mut self,
        width: u32,
        height: u32,
        filter: ResampleFilter,
        dpi_x: f32,
        dpi_y: f32,
    ) {
        let max = vpaint_io::MAX_IMAGE_DIMENSION;
        let width = width.clamp(1, max);
        let height = height.clamp(1, max);
        let dpi_x = crate::app::sanitize_dpi(dpi_x);
        let dpi_y = crate::app::sanitize_dpi(dpi_y);
        let size_same = (width, height) == (self.doc.width(), self.doc.height());
        let (current_x, current_y) = self.doc.dpi();
        let dpi_same = (current_x - dpi_x).abs() < 1e-6 && (current_y - dpi_y).abs() < 1e-6;
        if size_same && dpi_same {
            self.status = format!(
                "Bild skalieren: Größe {}×{} und DPI unverändert.",
                width, height
            );
            return;
        }
        let before = self.doc.snapshot();
        if !size_same && !self.doc.resize_image(width, height, filter) {
            self.status = "Bild skalieren nicht möglich.".to_owned();
            return;
        }
        self.doc.set_dpi(dpi_x, dpi_y);
        self.history.record_labeled(before, "Bild: Größe ändern");
        self.fit_pending = !size_same;
        self.dirty = true;
        self.gpu_dirty = true;
        self.clear_partial_upload();
        self.status = format!(
            "Bild skaliert: {}×{} ({}), {}",
            width,
            height,
            filter.label(),
            crate::app::format_dpi(dpi_x, dpi_y)
        );
    }

    /// Canvas-Größe ändern; vorhandene Pixel bleiben am gewählten Anker.
    pub(crate) fn resize_canvas_anchored(
        &mut self,
        width: u32,
        height: u32,
        anchor: CanvasAnchor,
        fill: Rgba8,
    ) {
        self.clear_partial_upload();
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
        if self
            .doc
            .resize_canvas_anchored_with_fill(width, height, anchor, fill)
        {
            self.history.record_labeled(before, "Bild: Canvas-Größe");
            self.dirty = true;
            self.gpu_dirty = true;
            self.fit_pending = true;
            self.status = format!(
                "Canvas-Größe: {}×{} (Anker: {}, neue Fläche: {})",
                width,
                height,
                crate::app::canvas_anchor_label(anchor),
                if fill.a == 0 {
                    "transparent".to_owned()
                } else {
                    format!("RGBA({},{},{},{})", fill.r, fill.g, fill.b, fill.a)
                }
            );
        } else {
            self.status = "Canvas-Größe ändern nicht möglich.".to_owned();
        }
    }

    /// Alle Ebenen um einen freien Winkel drehen (Canvas wächst, Ecken transparent).
    pub(crate) fn rotate_image_degrees(&mut self, degrees: f32) {
        self.clear_partial_upload();
        let degrees = crate::app::sanitize_rotation_degrees(degrees);
        if crate::app::rotation_is_noop(degrees) {
            self.status = "Drehen: 0° — keine Änderung.".to_owned();
            return;
        }
        let old_size = (self.doc.width(), self.doc.height());
        let before = self.doc.snapshot();
        if self.doc.rotate(degrees) {
            self.history.record_labeled(before, "Bild: Drehen");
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

    // -------------------------------------------------- Ebenen-Sichtbarkeit

    /// Schaltet die aktive Ebene sichtbar/unsichtbar (Ctrl+,).
    pub(crate) fn toggle_active_layer_visibility(&mut self) {
        let path = self.active_path();
        let Some(visible) = crate::app::layer_at_path(&self.doc, &path).map(|layer| !layer.visible)
        else {
            return;
        };
        self.record_before_labeled("Ebene: Sichtbarkeit");
        self.set_layer_visible_at(&path, visible);
        self.status = format!(
            "Ebene {}: {}",
            if path.is_empty() { 0 } else { path[0] + 1 },
            if visible { "sichtbar" } else { "unsichtbar" }
        );
    }

    // -------------------------------------------------- Auswahl füllen

    /// Füllt die aktive Auswahl mit der Primärfarbe (Backspace).
    pub(crate) fn fill_selection_with_primary(&mut self) {
        if self.active_bitmap_layer_mut("Auswahl füllen").is_none() {
            return;
        }
        let Some(selection) = self.doc.selection().cloned() else {
            self.status = "Auswahl füllen: keine Auswahl vorhanden.".to_owned();
            return;
        };
        let Some(bounds) = selection.bounds() else {
            self.status = "Auswahl füllen: leere Auswahl.".to_owned();
            return;
        };
        let color = self.color;
        let options = ShapeOptions {
            style: vpaint_core::ShapeStyle::Filled,
            stroke_width: 1.0,
        };
        self.record_before_labeled("Auswahl füllen");
        let surface = &mut self.doc.active_layer_mut().surface;
        paint_rect(surface, Some(&selection), bounds, color, options);
        self.dirty = true;
        self.gpu_dirty = true;
        self.status = format!(
            "Auswahl mit Primärfarbe gefüllt ({}×{})",
            bounds.width, bounds.height
        );
    }

    // -------------------------------------------------- Werkzeug/Ansicht

    /// Wechselt das Werkzeug inkl. Aufräumen (offenes Polygon/Bleistift).
    pub(crate) fn select_tool(&mut self, tool: Tool) {
        if tool == self.tool {
            return;
        }
        if self.pencil_last.is_some() {
            self.end_pencil();
        }
        if !self.freeform_points.is_empty() && tool != Tool::FreeformShape {
            self.discard_freeform_shape();
        }
        self.tool = tool;
        self.status = format!("Werkzeug: {}", tool.label());
    }

    /// Paint.NET-Werkzeugtaste: Gruppen-Cycle bei Wiederholung (<1 s), sonst
    /// erster Eintrag der Gruppe; Shift zyklisiert rückwärts.
    pub(crate) fn select_tool_shortcut(&mut self, key: char, backwards: bool) {
        let now = std::time::Instant::now();
        let repeat = self.last_tool_shortcut.is_some_and(|(last, when)| {
            last.eq_ignore_ascii_case(&key)
                && now.duration_since(when) < std::time::Duration::from_secs(1)
        });
        self.last_tool_shortcut = Some((key.to_ascii_lowercase(), now));
        let current_matches = self.tool.shortcut() == Some(key.to_ascii_lowercase());
        let next = if repeat && current_matches {
            self.tool
                .shortcut_cycle(backwards)
                .or_else(|| Tool::from_shortcut(key))
        } else {
            Tool::from_shortcut(key)
        };
        if let Some(next) = next {
            self.select_tool(next);
        }
    }

    /// Tauscht Primär- und Sekundärfarbe (Paint.NET: X).
    pub(crate) fn swap_colors(&mut self) {
        std::mem::swap(&mut self.color, &mut self.color2);
        self.color_hex_input = crate::color_ui::format_hex(self.color);
        self.color_hex_invalid = false;
        self.status = "Farben getauscht (Primär ↔ Sekundär)".to_owned();
    }

    /// Ändert den Pinselradius um `factor` (Paint.NET: [ und ]).
    pub(crate) fn adjust_brush_radius(&mut self, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let radius = (self.brush.radius * factor).clamp(1.0, 128.0);
        self.brush.radius = radius;
        self.status = format!("Pinselgröße: {radius:.1}");
    }

    /// Verschiebt die aktive Ebene an den Anfang (`top=false`) oder das Ende.
    pub(crate) fn move_active_layer_edge(&mut self, top: bool) {
        let path = self.active_path();
        match path.as_slice() {
            [index] => {
                let len = self.doc.layers().len();
                let to = if top { len - 1 } else { 0 };
                if *index == to {
                    return;
                }
                self.record_before_labeled("Ebene: Verschieben");
                self.clear_collapsed_groups();
                if self.doc.move_layer(*index, to) {
                    self.status = "Ebene verschoben".to_owned();
                }
            }
            [parent, child] => {
                let group = &mut self.doc.layers_mut()[*parent];
                let len = group.children().len();
                let to = if top { len - 1 } else { 0 };
                if *child == to {
                    return;
                }
                self.record_before_labeled("Ebene: Verschieben");
                self.clear_collapsed_groups();
                let group = &mut self.doc.layers_mut()[*parent];
                let moved = group.children_mut().remove(*child);
                group.children_mut().insert(to, moved);
                self.doc.set_active_path(&[*parent, to]);
                self.status = "Gruppen-Kind verschoben".to_owned();
            }
            _ => {}
        }
    }

    // -------------------------------------------------- Auswahl verschieben

    /// MoveSelection: merkt sich Ausgangsmaske und Snapshot für einen Schritt.
    pub(crate) fn begin_move_selection(&mut self, start: Point) {
        let Some(selection) = self.doc.selection().cloned() else {
            self.status = "Auswahl verschieben: keine Auswahl vorhanden.".to_owned();
            return;
        };
        self.drag = Some(crate::app::DragState::MoveSelection {
            start,
            current: start,
            base: selection,
            before: self.doc.snapshot(),
            moved: false,
        });
    }

    pub(crate) fn update_move_selection(&mut self, point: Point) {
        let Some(crate::app::DragState::MoveSelection {
            start,
            current,
            base,
            moved,
            ..
        }) = self.drag.as_mut()
        else {
            return;
        };
        *current = point;
        let dx = point.x - start.x;
        let dy = point.y - start.y;
        if dx == 0 && dy == 0 {
            return;
        }
        *moved = true;
        let translated = base.translate(dx, dy);
        self.doc.set_selection(Some(translated));
        self.status = format!("Auswahl verschoben um ({dx}, {dy})");
    }

    pub(crate) fn end_move_selection(&mut self) {
        let Some(crate::app::DragState::MoveSelection { before, moved, .. }) = self.drag.take()
        else {
            return;
        };
        if moved {
            self.history.record_labeled(before, "Auswahl verschieben");
            self.status = "Auswahl verschoben".to_owned();
        }
    }

    /// Wiederholt den zuletzt angewendeten Effekt (Ctrl+F).
    pub(crate) fn repeat_last_effect(&mut self) {
        let Some(spec) = self.last_effect else {
            self.status = "Kein letzter Effekt vorhanden.".to_owned();
            return;
        };
        if let Some(id) = crate::effect_menu::EffectMenuId::from_spec(&spec) {
            self.note_recent_effect(id);
        }
        self.apply_effect_to_active_layer(spec);
    }

    pub(crate) fn begin_move(&mut self, p: Point) {
        if self.doc.active_layer().is_group() {
            self.status =
                "Verschieben: aktive Auswahl ist eine Gruppe — Bitmap-Aktion nicht möglich."
                    .to_owned();
            return;
        }
        let path = self.active_path();
        let base: Surface = self.doc.active_layer().surface.clone();
        // Aktive, nicht-leere Auswahl -> nur die ausgewählten Pixel liften.
        let selection = self
            .doc
            .selection()
            .cloned()
            .filter(|sel| sel.bounds().is_some());
        let lifted = selection
            .as_ref()
            .and_then(|sel| ops::lift_selection(&base, sel));
        if selection.is_some() && lifted.is_none() {
            self.status =
                "Verschieben: Auswahl schneidet die aktive Ebene nicht — ganze Ebene wird verschoben."
                    .to_owned();
        } else if lifted.is_some() {
            self.status = "Auswahl verschieben: Pixel angehoben.".to_owned();
        }
        self.drag = Some(DragState::Move {
            start: p,
            path,
            base,
            recorded: false,
            lifted,
        });
    }

    pub(crate) fn update_move(&mut self, p: Point) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        let DragState::Move {
            start,
            path,
            base,
            recorded,
            lifted,
        } = &mut drag
        else {
            self.drag = Some(drag);
            return;
        };
        let (dx, dy) = (p.x - start.x, p.y - start.y);
        let moving = dx != 0 || dy != 0;
        self.clear_partial_upload();
        if moving && !*recorded {
            *recorded = true;
            let label = if lifted.is_some() {
                "Auswahl verschieben"
            } else {
                "Ebene: Verschieben"
            };
            self.history.record_labeled(self.doc.snapshot(), label);
            self.dirty = true;
        }
        let surface = match lifted.as_ref() {
            Some(lift) => ops::moved_selection_surface(base, lift, dx, dy),
            None => ops::translated_surface(base, dx, dy),
        };
        let path = path.clone();
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, &path) {
            layer.surface = surface;
        }
        if let Some(lift) = lifted.as_ref() {
            self.doc
                .set_selection(Some(ops::translated_selection(&lift.selection, dx, dy)));
        }
        self.gpu_dirty = true;
        if moving {
            self.status = if lifted.is_some() {
                format!("Auswahl verschoben um ({dx}, {dy})")
            } else {
                format!("Ebene verschoben um ({dx}, {dy})")
            };
        }
        self.drag = Some(drag);
    }

    pub(crate) fn end_move(&mut self) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if let DragState::Move {
            recorded, lifted, ..
        } = drag
        {
            if lifted.is_some() {
                self.status = if recorded {
                    "Auswahl verschoben (committet)".to_owned()
                } else {
                    "Auswahl verschieben: keine Bewegung.".to_owned()
                };
            } else {
                self.status = "Verschieben beendet".to_owned();
            }
        }
        self.gpu_dirty = true;
    }

    // -------------------------------------------------------- Zwischenablage

    pub(crate) fn copy_active_layer_to_clipboard(&mut self) {
        self.clipboard_copy_or_cut(false);
    }

    pub(crate) fn cut_active_layer_to_clipboard(&mut self) {
        self.clipboard_copy_or_cut(true);
    }

    /// Legt ein Bild in der System-Zwischenablage ab; liefert `true` bei Erfolg.
    fn set_clipboard_image(
        &mut self,
        image: &crate::clipboard::ClipboardImage,
        label: &str,
    ) -> bool {
        let Some(arboard_image) = image.to_arboard() else {
            self.status = "Zwischenablage: Bild konnte nicht konvertiert werden.".to_owned();
            return false;
        };
        match arboard::Clipboard::new() {
            Ok(mut clipboard) => match clipboard.set_image(arboard_image) {
                Ok(()) => {
                    self.status = format!("Kopiert ({label}: {}×{})", image.width, image.height);
                    true
                }
                Err(err) => {
                    self.status = format!("Zwischenablage: Kopieren fehlgeschlagen: {err}");
                    false
                }
            },
            Err(err) => {
                self.status = format!("Zwischenablage nicht verfügbar: {err}");
                false
            }
        }
    }

    fn clipboard_copy_or_cut(&mut self, cut: bool) {
        let action = if cut { "Ausschneiden" } else { "Kopieren" };
        if self.active_bitmap_layer_mut(action).is_none() {
            return;
        }
        let selection = self.doc.selection().cloned();
        let image = {
            let surface = &self.doc.active_layer().surface;
            crate::clipboard::copy_surface(surface, selection.as_ref())
        };
        let Some(image) = image else {
            self.status = "Zwischenablage: nichts zu kopieren (leere Auswahl?).".to_owned();
            return;
        };
        let copied = self.set_clipboard_image(&image, "Ebene");
        if copied && cut {
            self.delete_selection();
            self.status = format!(
                "Ausgeschnitten ({}×{}) — Auswahl geleert",
                image.width, image.height
            );
        }
    }

    /// Kopiert das zusammengeführte Dokument (Composite) in die Zwischenablage;
    /// eine aktive Selection begrenzt Bounds und Coverage.
    pub(crate) fn copy_merged_to_clipboard(&mut self) {
        let composite = self.doc.composite();
        let selection = self.doc.selection().cloned();
        let Some(image) = crate::clipboard::copy_surface(&composite, selection.as_ref()) else {
            self.status = "Zusammengeführt kopieren: nichts zu kopieren.".to_owned();
            return;
        };
        self.set_clipboard_image(&image, "zusammengeführt");
    }

    pub(crate) fn paste_layer_from_clipboard(&mut self) {
        let mut clipboard = match arboard::Clipboard::new() {
            Ok(clipboard) => clipboard,
            Err(err) => {
                self.status = format!("Zwischenablage nicht verfügbar: {err}");
                return;
            }
        };
        let image = match clipboard.get_image() {
            Ok(image) => image,
            Err(err) => {
                self.status = format!("Einfügen: kein Bild in der Zwischenablage ({err}).");
                return;
            }
        };
        let Some(image) = crate::clipboard::ClipboardImage::from_arboard(&image) else {
            self.status = "Einfügen: ungültige Bilddaten in der Zwischenablage.".to_owned();
            return;
        };
        let Some(surface) =
            crate::clipboard::paste_surface(&image, self.doc.width(), self.doc.height())
        else {
            self.status = "Einfügen: Bild passt nicht auf den Canvas.".to_owned();
            return;
        };
        self.record_before_labeled("Einfügen");
        self.clear_collapsed_groups();
        let index = self.doc.add_layer("Eingefügt");
        if let Some(layer) = self.doc.layers_mut().get_mut(index) {
            layer.surface = surface;
        }
        self.dirty = true;
        self.gpu_dirty = true;
        self.error = None;
        self.status = format!(
            "Eingefügt als neue Ebene ({}×{} → {}×{})",
            image.width,
            image.height,
            self.doc.width(),
            self.doc.height()
        );
    }

    // ----------------------------------------------------------- Datei-I/O

    /// Öffnet eine Datei als **neuen Tab** (Datei-Menü/MRU).
    pub(crate) fn load_path(&mut self, path: PathBuf) {
        match load_document(&path) {
            Ok(doc) => {
                let status = format!("Geöffnet: {}", path.display());
                self.open_document_in_tab(doc, Some(path.clone()), status);
                self.remember_recent(&path);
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

    /// Öffnet eine Datei im **aktiven Tab** (Drag&Drop/CLI).
    pub(crate) fn load_path_into_active_tab(&mut self, path: PathBuf) {
        match load_document(&path) {
            Ok(doc) => {
                self.discard_live_effect_preview();
                self.close_transient_dialogs();
                self.doc = doc;
                self.history = self.fresh_history();
                self.path = Some(path.clone());
                self.dirty = false;
                self.gpu_dirty = true;
                self.fit_pending = true;
                self.stroke = None;
                self.drag = None;
                self.clear_partial_upload();
                self.sync_active_session_metadata();
                self.error = None;
                self.status = format!("Geöffnet: {}", path.display());
                self.remember_recent(&path);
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

    /// Speichert alle Tabs mit Pfad und ungespeicherten Änderungen.
    ///
    /// Unbenannte Tabs werden übersprungen und gezählt; Fehler werden
    /// gesammelt, ohne den Vorgang abzubrechen. Keine History-Änderung.
    pub(crate) fn save_all(&mut self) {
        self.stash_active_session();
        let mut saved = 0usize;
        let mut skipped = 0usize;
        let mut failed = 0usize;
        let mut errors: Vec<String> = Vec::new();
        let mut recently_saved: Vec<PathBuf> = Vec::new();
        for index in 0..self.sessions.len() {
            if !self.sessions[index].dirty {
                continue;
            }
            let Some(path) = self.sessions[index].path.clone() else {
                skipped += 1;
                continue;
            };
            match write_document_to(&self.sessions[index].doc, &path) {
                Ok(()) => {
                    let session = &mut self.sessions[index];
                    session.dirty = false;
                    if let Some(stem) = path.file_stem() {
                        let name = stem.to_string_lossy().into_owned();
                        session.doc.name = name.clone();
                        session.name = name;
                    }
                    saved += 1;
                    recently_saved.push(path);
                }
                Err(err) => {
                    failed += 1;
                    errors.push(format!("{}: {err:#}", path.display()));
                }
            }
        }
        // Aktive Arbeitsfelder aus der (ggf. aktualisierten) Session laden.
        self.load_active_session();
        for path in &recently_saved {
            self.remember_recent(path);
        }
        self.status = format!(
            "Alle speichern: {saved} gespeichert, {skipped} unbenannt übersprungen, {failed} Fehler"
        );
        self.error = if errors.is_empty() {
            None
        } else {
            Some(format!("Alle speichern: {}", errors.join("; ")))
        };
    }

    pub(crate) fn save_to(&mut self, path: &Path) {
        let result = write_document_to(&self.doc, path);
        match result {
            Ok(()) => {
                self.path = Some(path.to_path_buf());
                self.dirty = false;
                self.error = None;
                if let Some(stem) = path.file_stem() {
                    self.doc.name = stem.to_string_lossy().into_owned();
                }
                self.sync_active_session_metadata();
                self.status = format!("Gespeichert: {}", path.display());
                self.remember_recent(path);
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

    /// Lädt ein Bild und fügt es als neue Top-Level-Ebene ein (zentriert,
    /// auf Dokumentgröße geclippt). Fehler landen als Status, nie als Panic.
    pub(crate) fn import_layer_from_path(&mut self, path: &Path) {
        match vpaint_io::load_image(path) {
            Ok(loaded) => {
                let source = loaded.composite();
                let (source_width, source_height) = (source.width(), source.height());
                let surface = centered_surface(&source, self.doc.width(), self.doc.height());
                let name = import_layer_name(path);
                self.record_before_labeled("Import");
                let index = insert_imported_layer(&mut self.doc, surface, name.clone());
                self.doc.set_active_index(index);
                self.dirty = true;
                self.gpu_dirty = true;
                self.error = None;
                self.status = format!(
                    "Als Ebene importiert: {name} ({source_width}×{source_height} → {}×{})",
                    self.doc.width(),
                    self.doc.height()
                );
            }
            Err(err) => {
                self.status = "Import als Ebene fehlgeschlagen.".to_owned();
                self.error = Some(format!(
                    "Import als Ebene fehlgeschlagen ({}): {err:#}",
                    path.display()
                ));
            }
        }
    }

    /// Speichert das Dokument als Paint.NET-Container (keine History-Änderung).
    pub(crate) fn save_pdn_to(&mut self, path: &Path) {
        match vpaint_io::save_pdn(&self.doc, path) {
            Ok(()) => {
                self.error = None;
                self.remember_recent(path);
                self.status = format!("Als Paint.NET gespeichert: {}", path.display());
            }
            Err(err) => {
                self.status = "Paint.NET-Speichern fehlgeschlagen.".to_owned();
                self.error = Some(format!(
                    "Paint.NET-Speichern fehlgeschlagen ({}): {err:#}",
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
            FileDialog::ImportLayer => self
                .path
                .as_ref()
                .and_then(|p| p.parent())
                .map(|dir| dir.join("").display().to_string())
                .unwrap_or_default(),
            FileDialog::ExportPdf => self.default_pdf_path(),
            FileDialog::SavePdn => default_pdn_path(self.path.as_deref(), &self.doc.name),
        };
        self.dialog = Some(kind);
        self.open_browser_for(kind);
    }

    /// Initialisiert den Datei-Browser für `kind` aus dem bisherigen Pfad.
    fn open_browser_for(&mut self, kind: FileDialog) {
        let default = PathBuf::from(self.path_input.trim());
        let current_dir = match self.path.as_ref().and_then(|path| path.parent()) {
            Some(parent) if parent.is_dir() => Some(parent.to_path_buf()),
            _ => None,
        };
        let browser_dir = default
            .parent()
            .filter(|parent| parent.is_dir() && !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .or(current_dir)
            .unwrap_or_else(crate::app::home_dir);
        self.browser_dir = browser_dir;
        self.browser_filename = crate::app::browser_file_name(&default);
        if self.browser_filename.is_empty() {
            self.browser_filename = match kind {
                FileDialog::Open | FileDialog::ImportLayer => String::new(),
                FileDialog::SaveAs => format!("{}.vpaint", sanitize_stem(&self.doc.name)),
                FileDialog::Export => format!("{}.png", sanitize_stem(&self.doc.name)),
                FileDialog::ExportPdf => format!("{}.pdf", sanitize_stem(&self.doc.name)),
                FileDialog::SavePdn => format!("{}.pdn", sanitize_stem(&self.doc.name)),
            };
        }
        self.browser_query.clear();
        self.browser_show_hidden = false;
        self.browser_focus_name = true;
        self.browser_view = if kind.shows_image_wizard() {
            crate::picker::BrowserView::Grid
        } else {
            crate::picker::BrowserView::List
        };
        self.refresh_browser(kind);
    }

    /// Lädt die Browser-Einträge für das aktuelle Verzeichnis neu.
    pub(crate) fn refresh_browser(&mut self, kind: FileDialog) {
        match crate::app::browser_entries_for_dir(&self.browser_dir, kind.extensions()) {
            Ok(entries) => {
                self.browser_entries = entries;
                self.browser_error = None;
            }
            Err(message) => {
                self.browser_entries.clear();
                self.browser_error = Some(message);
            }
        }
        self.picker.clear();
    }

    /// Wechselt im Browser in ein Verzeichnis (None = Wurzel erreicht).
    pub(crate) fn browser_navigate(&mut self, dir: PathBuf, kind: FileDialog) {
        self.browser_dir = dir;
        self.browser_filename.clear();
        self.browser_query.clear();
        self.refresh_browser(kind);
    }

    /// Übernimmt Dateiname + Browser-Verzeichnis in den Pfad und führt den
    /// Dialog aus (OK/Doppelklick auf eine Datei).
    pub(crate) fn browser_submit(&mut self, kind: FileDialog) {
        let filename = self.browser_filename.trim();
        if filename.is_empty() {
            self.browser_error = Some("Bitte einen Dateinamen angeben.".to_owned());
            return;
        }
        let target = crate::app::browser_target_path(&self.browser_dir, filename);
        if target.is_dir() {
            self.browser_navigate(target, kind);
            return;
        }
        self.path_input = target.display().to_string();
        self.picker.clear();
        self.perform_dialog(kind);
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

    fn default_pdf_path(&self) -> String {
        match &self.path {
            Some(path) => {
                let stem = path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| sanitize_stem(&self.doc.name));
                let dir = path.parent().unwrap_or_else(|| Path::new(""));
                dir.join(format!("{stem}_export.pdf")).display().to_string()
            }
            None => format!("{}.pdf", sanitize_stem(&self.doc.name)),
        }
    }

    /// Exportiert das Composite als Ein-Seiten-PDF (keine History-Änderung).
    pub(crate) fn export_pdf_to(&mut self, path: &Path, page: vpaint_io::PdfPageSize, margin: f32) {
        let options = crate::app::pdf_options(page, margin);
        match vpaint_io::save_pdf(&self.doc, path, options) {
            Ok(()) => {
                self.error = None;
                self.remember_recent(path);
                self.status = format!(
                    "PDF exportiert: {} ({}, Rand {:.0} pt)",
                    path.display(),
                    crate::app::pdf_page_label(page),
                    options.margin_pt
                );
            }
            Err(err) => {
                self.status = "PDF-Export fehlgeschlagen.".to_owned();
                self.error = Some(format!(
                    "PDF-Export fehlgeschlagen ({}): {err:#}",
                    path.display()
                ));
            }
        }
    }

    // ------------------------------------------------------------- Acquire

    /// Bildschirmfoto über ein externes Werkzeug aufnehmen und als Tab öffnen.
    /// Liest ein Bild aus der System-Zwischenablage (Fehler als Klartext).
    fn read_clipboard_image(&mut self) -> Result<crate::clipboard::ClipboardImage, String> {
        let mut clipboard = arboard::Clipboard::new()
            .map_err(|err| format!("Zwischenablage nicht verfügbar: {err}"))?;
        let image = clipboard
            .get_image()
            .map_err(|err| format!("kein Bild in der Zwischenablage ({err})"))?;
        crate::clipboard::ClipboardImage::from_arboard(&image)
            .ok_or_else(|| "ungültige Bilddaten in der Zwischenablage".to_owned())
    }

    /// Fügt ein Clipboard-Bild als neue Top-Level-Ebene „Eingefügt“ über der
    /// aktiven Ebene ein (ein History-Schritt, zentriert oder oben links).
    pub(crate) fn insert_clipboard_image_as_layer(
        &mut self,
        image: &crate::clipboard::ClipboardImage,
        centered: bool,
    ) {
        let surface = if centered {
            crate::clipboard::paste_surface_centered(image, self.doc.width(), self.doc.height())
        } else {
            crate::clipboard::paste_surface(image, self.doc.width(), self.doc.height())
        };
        let Some(surface) = surface else {
            self.status = "Einfügen: Bild passt nicht auf den Canvas.".to_owned();
            return;
        };
        self.record_before_labeled(if centered {
            "Einfügen (zentriert)"
        } else {
            "Einfügen"
        });
        self.clear_collapsed_groups();
        let index = self.doc.add_layer("Eingefügt");
        if let Some(layer) = self.doc.layers_mut().get_mut(index) {
            layer.surface = surface;
        }
        self.dirty = true;
        self.gpu_dirty = true;
        self.error = None;
        self.status = if centered {
            format!(
                "Eingefügt als neue Ebene „Eingefügt“ (zentriert, {}×{} → {}×{})",
                image.width,
                image.height,
                self.doc.width(),
                self.doc.height()
            )
        } else {
            format!(
                "Eingefügt als neue Ebene „Eingefügt“ ({}×{} → {}×{})",
                image.width,
                image.height,
                self.doc.width(),
                self.doc.height()
            )
        };
    }

    /// Ctrl+Shift+V: Clipboard-Bild zentriert als neue Ebene einfügen.
    pub(crate) fn paste_layer_from_clipboard_centered(&mut self) {
        match self.read_clipboard_image() {
            Ok(image) => self.insert_clipboard_image_as_layer(&image, true),
            Err(message) => {
                self.status = format!("Einfügen (zentriert): {message}.");
            }
        }
    }

    /// Ctrl+Alt+V: Clipboard-Bild als neues Bild (neuer Tab) öffnen.
    pub(crate) fn paste_clipboard_as_new_image(&mut self) {
        match self.read_clipboard_image() {
            Ok(image) => match crate::clipboard::document_from_image(&image) {
                Some(document) => self.open_document_in_tab(
                    document,
                    None,
                    "Bild aus Zwischenablage als neues Bild geöffnet".to_owned(),
                ),
                None => {
                    self.status = "Einfügen als neues Bild: ungültige Bilddaten.".to_owned();
                }
            },
            Err(message) => {
                self.status = format!("Einfügen als neues Bild: {message}.");
            }
        }
    }

    /// Öffnet den Scanner-Dialog (SANE/scanimage).
    pub(crate) fn open_scanner_dialog(&mut self) {
        if !crate::acquire::scanimage_available() {
            self.status = "Scanner: scanimage nicht gefunden.".to_owned();
            self.error = Some(
                "Scanner nicht verfügbar: Installiere „sane-utils“ (scanimage) und prüfe die Scanner-Verbindung."
                    .to_owned(),
            );
            return;
        }
        self.scan_dpi = crate::acquire::DEFAULT_SCAN_DPI;
        self.error = None;
        self.show_scanner_dialog = true;
    }

    /// Scannt mit der gewählten Auflösung und öffnet das Bild in einem neuen Tab.
    pub(crate) fn acquire_scan(&mut self) {
        let dpi = crate::acquire::sanitize_scan_dpi(self.scan_dpi);
        match crate::acquire::capture_scan(dpi) {
            Ok(document) => {
                self.show_scanner_dialog = false;
                self.error = None;
                self.open_document_in_tab(document, None, format!("Scan übernommen ({dpi} dpi)"));
            }
            Err(message) => {
                self.status = "Scan fehlgeschlagen.".to_owned();
                self.error = Some(message);
            }
        }
    }

    pub(crate) fn acquire_screenshot(&mut self) {
        match crate::acquire::capture_screenshot() {
            Ok(doc) => {
                self.open_document_in_tab(doc, None, "Bildschirmfoto übernommen".to_owned());
            }
            Err(message) => {
                self.status = "Bildschirmfoto fehlgeschlagen.".to_owned();
                self.error = Some(message);
            }
        }
    }

    /// Bild aus der System-Zwischenablage als neuen Tab öffnen.
    pub(crate) fn acquire_clipboard_image(&mut self) {
        match crate::acquire::capture_clipboard_image() {
            Ok(doc) => {
                self.open_document_in_tab(
                    doc,
                    None,
                    "Bild aus Zwischenablage übernommen".to_owned(),
                );
            }
            Err(message) => {
                self.status = "Zwischenablage-Bild nicht übernommen.".to_owned();
                self.error = Some(message);
            }
        }
    }

    // ------------------------------------------------------------- Drucken

    /// Öffnet den Druckdialog mit Defaults (A4, 18 pt, 1 Kopie).
    pub(crate) fn open_print_dialog(&mut self) {
        self.print_state = crate::app::PrintDialogState::default();
        self.show_print_dialog = true;
    }

    fn write_print_pdf(
        &self,
        path: &Path,
        page: vpaint_io::PdfPageSize,
        margin: f32,
    ) -> anyhow::Result<()> {
        let options = crate::app::pdf_options(page, crate::app::sanitize_print_margin(margin));
        vpaint_io::save_pdf(&self.doc, path, options)
    }

    /// Druckt das Dokument über `lp` (CUPS) mit einer temporären PDF-Datei.
    pub(crate) fn print_document(
        &mut self,
        page: vpaint_io::PdfPageSize,
        margin: f32,
        copies: u32,
    ) {
        let state = crate::app::PrintDialogState {
            page,
            margin,
            copies,
        }
        .sanitized();
        let pdf = crate::app::unique_temp_pdf_path();
        if let Err(err) = self.write_print_pdf(&pdf, state.page, state.margin) {
            self.status = "Drucken fehlgeschlagen: PDF konnte nicht erzeugt werden.".to_owned();
            self.error = Some(format!(
                "Drucken: temporäres PDF konnte nicht erzeugt werden ({err:#}). Bitte „Als PDF exportieren…“ nutzen."
            ));
            return;
        }
        let (program, args) = crate::app::print_command(state.copies, &pdf);
        match std::process::Command::new(&program).args(&args).status() {
            Ok(status) if status.success() => {
                self.error = None;
                self.status = format!(
                    "An den Drucker gesendet ({} Kopie(n), {}).",
                    state.copies,
                    crate::app::pdf_page_label(state.page)
                );
            }
            Ok(status) => {
                self.status = "Drucken fehlgeschlagen.".to_owned();
                self.error = Some(format!(
                    "lp beendete mit {status}. Alternativ „Als PDF exportieren…“ nutzen."
                ));
            }
            Err(err) => {
                self.status = "Drucken nicht möglich (lp fehlt).".to_owned();
                self.error = Some(format!(
                    "lp konnte nicht gestartet werden ({err}). Nutze „Als PDF exportieren…“ und drucke die Datei extern."
                ));
            }
        }
        // lp hat die Datei vor dem Beenden eingereiht; Temp-PDF aufräumen.
        let _ = std::fs::remove_file(&pdf);
    }

    /// Öffnet eine temporäre PDF-Vorschau über `xdg-open`.
    pub(crate) fn preview_print_pdf(&mut self, page: vpaint_io::PdfPageSize, margin: f32) {
        let margin = crate::app::sanitize_print_margin(margin);
        let pdf = crate::app::unique_temp_pdf_path();
        if let Err(err) = self.write_print_pdf(&pdf, page, margin) {
            self.status = "PDF-Vorschau fehlgeschlagen.".to_owned();
            self.error = Some(format!(
                "PDF-Vorschau: temporäres PDF konnte nicht erzeugt werden ({err:#})."
            ));
            return;
        }
        let (program, args) = crate::app::preview_command(&pdf);
        match std::process::Command::new(&program).args(&args).spawn() {
            Ok(_child) => {
                self.error = None;
                self.status = format!("PDF-Vorschau geöffnet: {}", pdf.display());
            }
            Err(err) => {
                self.status = "PDF-Vorschau nicht möglich.".to_owned();
                self.error = Some(format!(
                    "xdg-open konnte nicht gestartet werden ({err}). PDF liegt unter {}.",
                    pdf.display()
                ));
            }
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
            FileDialog::ImportLayer => {
                self.import_layer_from_path(&path);
            }
            FileDialog::SavePdn => {
                if path.extension().is_none() {
                    path.set_extension("pdn");
                }
                self.save_pdn_to(&path);
            }
            FileDialog::ExportPdf => {
                if path.extension().is_none() {
                    path.set_extension("pdf");
                }
                self.pdf_page = vpaint_io::PdfPageSize::A4;
                self.pdf_margin = crate::app::DEFAULT_PDF_MARGIN_PT;
                self.pdf_path = Some(path);
                self.show_pdf_dialog = true;
                self.status = "PDF-Export: Seitenformat und Rand wählen.".to_owned();
            }
        }
    }

    // ------------------------------------------------------ Neue Dokumente

    pub(crate) fn new_document_with_dpi(
        &mut self,
        width: u32,
        height: u32,
        dpi_x: f32,
        dpi_y: f32,
    ) {
        let width = width.clamp(1, 16384);
        let height = height.clamp(1, 16384);
        let mut doc = Document::new_with_dpi(
            width,
            height,
            crate::app::sanitize_dpi(dpi_x),
            crate::app::sanitize_dpi(dpi_y),
        );
        doc.name = "Unbenannt".to_owned();
        let status = format!("Neues Dokument {width}×{height}");
        self.open_document_in_tab(doc, None, status);
        self.error = None;
    }

    pub(crate) fn open_new_dialog(&mut self) {
        self.new_width = self.doc.width().max(1);
        self.new_height = self.doc.height().max(1);
        self.show_new_dialog = true;
    }

    // ------------------------------------------- Ungespeicherte Änderungen

    /// Datei → Neu: öffnet den Dokumentdialog; das Ergebnis wird ein neuer Tab
    /// (die aktive Session bleibt erhalten, daher keine Rückfrage nötig).
    pub(crate) fn request_new(&mut self) {
        self.open_new_dialog();
    }

    /// Datei → Öffnen/MRU: öffnet als neuen Tab (kein Verwerfen der aktiven Session).
    pub(crate) fn request_open(&mut self, path: PathBuf) {
        self.load_path(path);
    }

    pub(crate) fn request_open_in_active_tab(&mut self, path: PathBuf) {
        if self.dirty {
            self.pending = Some(PendingAction::OpenInActiveTab(path));
        } else {
            self.load_path_into_active_tab(path);
        }
    }

    pub(crate) fn request_quit(&mut self, ctx: &egui::Context) {
        if self.any_dirty_session() {
            self.pending = Some(PendingAction::Quit);
        } else {
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub(crate) fn perform_pending(&mut self, ctx: &egui::Context) {
        match self.pending.take() {
            Some(PendingAction::OpenInActiveTab(path)) => self.load_path_into_active_tab(path),
            Some(PendingAction::CloseTab(index)) => self.remove_session(index),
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
    fn temp_import_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("vpaint-import-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    #[test]
    fn import_layer_centers_and_keeps_pixels() {
        // Quellbild 4x2 mit eindeutigen Pixeln als PNG speichern.
        let mut source = Document::new(4, 2);
        source.layers_mut()[0].surface = Surface::transparent(4, 2);
        for y in 0..2 {
            for x in 0..4 {
                source.layers_mut()[0].surface.set(
                    Point::new(x, y),
                    Rgba8::opaque((x * 10) as u8, (y * 20) as u8, 7),
                );
            }
        }
        let dir = temp_import_dir("center");
        let path = dir.join("quelle.png");
        vpaint_io::save_image(&source, &path).expect("save png");
        let loaded = vpaint_io::load_image(&path).expect("load png");
        assert_eq!((loaded.width(), loaded.height()), (4, 2));

        let surface = centered_surface(&loaded.composite(), 8, 6);
        assert_eq!((surface.width(), surface.height()), (8, 6));
        // Offset (8-4)/2=2, (6-2)/2=2 -> Quelle beginnt bei (2,2).
        assert_eq!(surface.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));
        assert_eq!(surface.get(Point::new(2, 2)), Some(Rgba8::opaque(0, 0, 7)));
        assert_eq!(
            surface.get(Point::new(5, 3)),
            Some(Rgba8::opaque(30, 20, 7))
        );

        // Einfügen als Top-Level-Ebene über der aktiven, inklusive Undo.
        let mut target = Document::new(8, 6);
        let before = target.snapshot();
        let name = import_layer_name(&path);
        assert_eq!(name, "quelle");
        let index = insert_imported_layer(&mut target, surface, name.clone());
        assert_eq!(target.layers().len(), 2);
        assert_eq!(target.active_index(), index);
        assert_eq!(target.layers()[index].name, name);
        assert!(!target.layers()[index].is_group());
        let mut history = vpaint_core::History::new(16);
        history.record_labeled(before, "Import");
        let restored = history.undo(&target).expect("undo snapshot");
        target.restore(restored);
        assert_eq!(target.layers().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_layer_clips_oversized_images() {
        let mut source = Surface::transparent(10, 8);
        source.set(Point::new(0, 0), Rgba8::opaque(1, 2, 3));
        source.set(Point::new(9, 7), Rgba8::opaque(4, 5, 6));
        // Ziel 4x4: Offset (-3,-2) -> nur der mittlere Quellbereich ist sichtbar.
        let clipped = centered_surface(&source, 4, 4);
        assert_eq!((clipped.width(), clipped.height()), (4, 4));
        assert_eq!(clipped.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));
        assert_eq!(clipped.get(Point::new(3, 3)), Some(Rgba8::TRANSPARENT));
        // Zentraler Quellpixel (4,3) landet bei Ziel (1,1).
        source.set(Point::new(4, 3), Rgba8::opaque(9, 9, 9));
        let clipped = centered_surface(&source, 4, 4);
        assert_eq!(clipped.get(Point::new(1, 1)), Some(Rgba8::opaque(9, 9, 9)));
    }

    #[test]
    fn import_layer_inserts_above_active_top_level() {
        let mut doc = Document::new(4, 4);
        doc.add_layer("Unten");
        doc.add_layer("Oben");
        doc.set_active_index(0);
        let index = insert_imported_layer(&mut doc, Surface::transparent(4, 4), "Mitte".to_owned());
        assert_eq!(index, 1);
        let names: Vec<&str> = doc.layers().iter().map(|l| l.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["Background", "Mitte", "Unten", "Oben"],
            "neue Ebene muss direkt über der aktiven Top-Level-Ebene liegen"
        );

        // Kind einer Gruppe aktiv -> Einfügen als Top-Level über der Gruppe.
        let group_index = doc.add_group("Gruppe");
        assert!(doc.add_layer_to_group(group_index, "Kind").is_some());
        assert!(doc.set_active_path(&[group_index, 0]));
        let index =
            insert_imported_layer(&mut doc, Surface::transparent(4, 4), "Import".to_owned());
        assert_eq!(index, doc.layers().len() - 1);
        assert_eq!(doc.active_path(), &[index]);
    }

    #[test]
    fn import_layer_errors_and_names() {
        let missing =
            std::env::temp_dir().join(format!("vpaint-missing-{}.png", std::process::id()));
        assert!(vpaint_io::load_image(&missing).is_err());
        assert_eq!(
            import_layer_name(std::path::Path::new("/tmp/Urlaub.PNG")),
            "Urlaub"
        );
        assert_eq!(import_layer_name(std::path::Path::new("")), "Importiert");
    }
    #[test]
    fn selection_actions_record_history_only_on_change() {
        let mut doc = Document::new(4, 3);
        let mut history = vpaint_core::History::new(8);
        assert!(!selection_covers_document(doc.selection(), 4, 3));

        // Alles auswählen über den Lazy-History-Helfer.
        assert!(apply_selection_change_with_history(
            &mut doc,
            &mut history,
            "Auswahl: Alles auswählen",
            |doc| {
                doc.select_all();
                true
            }
        ));
        assert_eq!(history.undo_len(), 1);
        assert!(selection_covers_document(doc.selection(), 4, 3));

        // Keine Änderung -> kein zusätzlicher History-Eintrag.
        assert!(!apply_selection_change_with_history(
            &mut doc,
            &mut history,
            "Auswahl: Test",
            |_| false
        ));
        assert_eq!(history.undo_len(), 1);

        // Invertieren mit Auswahl -> Satz ändert sich -> History-Eintrag.
        assert!(apply_selection_change_with_history(
            &mut doc,
            &mut history,
            "Auswahl: Invertieren",
            |doc| doc.invert_selection()
        ));
        assert_eq!(history.undo_len(), 2);
        assert!(!selection_covers_document(doc.selection(), 4, 3));

        // Undo stellt die Vollauswahl wieder her.
        let before = history.undo(&doc).expect("snapshot");
        doc.restore(before);
        assert!(selection_covers_document(doc.selection(), 4, 3));
    }

    #[test]
    fn invert_without_selection_selects_all() {
        let mut doc = Document::new(3, 2);
        assert!(doc.selection().is_none());
        assert!(doc.invert_selection());
        assert!(selection_covers_document(doc.selection(), 3, 2));
    }

    #[test]
    fn copy_merged_uses_composite_and_selection_bounds() {
        let mut doc = Document::new(6, 4);
        doc.layers_mut()[0].surface = Surface::new(6, 4, Rgba8::opaque(10, 20, 30));
        let index = doc.add_layer("Oben");
        doc.layers_mut()[index].surface = Surface::new(6, 4, Rgba8::opaque(200, 100, 50));
        let composite = doc.composite();
        assert_eq!(
            composite.get(Point::new(0, 0)),
            Some(Rgba8::opaque(200, 100, 50)),
            "zusammengeführtes Bild muss die obere Ebene zeigen"
        );

        // Mit Selection zählt nur die Bounds.
        let selection = vpaint_core::selection::Selection::rectangle(6, 4, Rect::new(1, 1, 2, 2));
        let image = crate::clipboard::copy_surface(&composite, Some(&selection)).expect("image");
        assert_eq!((image.width, image.height), (2, 2));

        // Ohne Selection die ganze Composite-Größe.
        let full = crate::clipboard::copy_surface(&composite, None).expect("full");
        assert_eq!((full.width, full.height), (6, 4));
    }
    #[test]
    fn labeled_history_navigation_and_jump_semantics() {
        let mut doc = Document::new(3, 3);
        let mut history = vpaint_core::History::new(16);
        for (index, color) in [
            Rgba8::opaque(10, 0, 0),
            Rgba8::opaque(20, 0, 0),
            Rgba8::opaque(30, 0, 0),
        ]
        .into_iter()
        .enumerate()
        {
            let before = doc.snapshot();
            doc.active_layer_mut().surface.fill(color);
            history.record_labeled(before, format!("Schritt {}", index + 1));
        }

        // Undo-Liste: neueste zuerst.
        let undo_labels: Vec<&str> = history.undo_labels().collect();
        assert_eq!(undo_labels, vec!["Schritt 3", "Schritt 2", "Schritt 1"]);
        assert_eq!(history.undo_label(), Some("Schritt 3"));

        // Klick auf den zweitneuesten Eintrag = zwei Undo-Schritte.
        let steps = crate::app::undo_steps_for_entry(1);
        for _ in 0..steps {
            let before = history.undo(&doc).expect("undo");
            doc.restore(before);
        }
        assert_eq!(history.undo_len(), 1);
        assert_eq!(history.redo_len(), 2);
        let redo_labels: Vec<&str> = history.redo_labels().collect();
        assert_eq!(redo_labels, vec!["Schritt 2", "Schritt 3"]);

        // Zwei Redo-Schritte stellen den letzten Zustand wieder her.
        let redo_steps = crate::app::redo_steps_for_entry(1);
        for _ in 0..redo_steps {
            let snapshot = history.redo(&doc).expect("redo");
            doc.restore(snapshot);
        }
        assert_eq!(history.undo_len(), 3);
        assert_eq!(history.redo_len(), 0);
        assert_eq!(
            doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(30, 0, 0))
        );
    }
    #[test]
    fn move_tool_groups_block_and_bitmap_children_lift() {
        let mut doc = Document::new(8, 8);
        let group = doc.add_group("Gruppe");
        let child = doc.add_layer_to_group(group, "Kind").expect("child");
        doc.layers_mut()[group].children_mut()[child]
            .surface
            .set(Point::new(2, 2), Rgba8::opaque(1, 2, 3));
        assert!(doc.set_active_path(&[group]));
        let mut app = crate::app::EditorApp::test_new(doc);

        // Gruppen-Auswahl blockt das Verschieben (kein Drag, kein History).
        app.begin_move(Point::new(1, 1));
        assert!(app.drag.is_none(), "Gruppe darf keinen Drag starten");
        assert!(app.status.contains("Gruppe"), "Status: {}", app.status);
        assert_eq!(app.doc.active_layer().name, "Gruppe");
        assert_eq!(app.history.undo_len(), 0);

        // Gegenprobe: Bitmap-Kind einer Gruppe wird geliftet.
        assert!(app.doc.set_active_path(&[group, 0]));
        app.doc
            .set_selection(Some(vpaint_core::selection::Selection::rectangle(
                8,
                8,
                Rect::new(0, 0, 4, 4),
            )));
        app.begin_move(Point::new(1, 1));
        assert!(
            matches!(
                app.drag,
                Some(crate::app::DragState::Move {
                    lifted: Some(_),
                    ..
                })
            ),
            "Bitmap-Kind muss geliftet werden"
        );
    }

    #[test]
    fn move_without_motion_records_no_history_and_keeps_original() {
        let mut doc = Document::new(8, 8);
        doc.active_layer_mut()
            .surface
            .set(Point::new(2, 2), Rgba8::opaque(5, 5, 5));
        let mut app = crate::app::EditorApp::test_new(doc);

        // Ebenen-Move ohne Bewegung: kein History-Eintrag, Bild unverändert.
        app.begin_move(Point::new(1, 1));
        app.update_move(Point::new(1, 1));
        app.end_move();
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(2, 2)),
            Some(Rgba8::opaque(5, 5, 5))
        );

        // Auswahl-Move ohne Bewegung: ebenfalls kein History-Eintrag.
        app.doc
            .set_selection(Some(vpaint_core::selection::Selection::rectangle(
                8,
                8,
                Rect::new(2, 2, 1, 1),
            )));
        app.begin_move(Point::new(1, 1));
        app.update_move(Point::new(1, 1));
        app.end_move();
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(app.status, "Auswahl verschieben: keine Bewegung.");
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(2, 2)),
            Some(Rgba8::opaque(5, 5, 5))
        );
    }
    #[test]
    fn new_document_with_dpi_sets_resolution_and_resets_history() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.new_document_with_dpi(4, 3, 300.0, 150.0);
        assert_eq!((app.doc.width(), app.doc.height()), (4, 3));
        assert_eq!(app.doc.dpi(), (300.0, 150.0));
        assert!(app.path.is_none());
        assert_eq!(app.history.undo_len(), 0);
        // Clamping/NaN über den UI-Pfad.
        app.new_document_with_dpi(2, 2, 0.0, f32::NAN);
        assert_eq!(app.doc.dpi(), (1.0, 96.0));
    }

    #[test]
    fn resize_with_dpi_is_one_history_step_and_restores_both() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.resize_image_to_with_dpi(4, 4, ResampleFilter::Bilinear, 300.0, 150.0);
        assert_eq!((app.doc.width(), app.doc.height()), (4, 4));
        assert_eq!(app.doc.dpi(), (300.0, 150.0));
        assert_eq!(app.history.undo_len(), 1, "genau ein History-Schritt");

        app.undo();
        assert_eq!((app.doc.width(), app.doc.height()), (8, 8));
        assert_eq!(app.doc.dpi(), (96.0, 96.0), "Undo stellt DPI wieder her");
    }

    #[test]
    fn resize_with_unchanged_size_and_dpi_is_noop() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.resize_image_to_with_dpi(8, 8, ResampleFilter::Nearest, 96.0, 96.0);
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(app.doc.dpi(), (96.0, 96.0));
    }
    #[test]
    fn layer_properties_apply_in_one_history_step_and_undo() {
        let doc = Document::new(8, 8);
        let top = doc.layers().len() - 1;
        let mut app = crate::app::EditorApp::test_new(doc);
        app.apply_layer_properties(&[top], "  Neuer Name  ", false, 0.5, BlendMode::Multiply);
        let layer = &app.doc.layers()[top];
        assert_eq!(layer.name, "Neuer Name");
        assert!(!layer.visible);
        assert!((layer.opacity - 0.5).abs() < 1e-6);
        assert_eq!(layer.blend_mode, BlendMode::Multiply);
        assert_eq!(app.history.undo_len(), 1);

        app.undo();
        let layer = &app.doc.layers()[top];
        assert!(layer.visible);
        assert_eq!(layer.blend_mode, BlendMode::Normal);

        // Unveränderte Werte -> kein weiterer History-Eintrag.
        app.apply_layer_properties(&[top], "Background", true, 1.0, BlendMode::Normal);
        assert_eq!(app.history.undo_len(), 0);

        // Leerer Name ändert nichts.
        app.apply_layer_properties(&[top], "   ", true, 1.0, BlendMode::Normal);
        assert_eq!(app.history.undo_len(), 0);
        assert!(app.layer_properties.path.is_empty());
    }
    #[test]
    fn auto_level_without_change_skips_history() {
        // Ebene enthält pro Kanal bereits 0 und 255 -> Auto-Level ändert nichts.
        let mut doc = Document::new(2, 1);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::BLACK);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 0), Rgba8::WHITE);
        let before = doc.active_layer().surface.clone();
        let mut app = crate::app::EditorApp::test_new(doc);
        app.apply_effect_to_active_layer(vpaint_core::EffectSpec::AutoLevel);
        assert_eq!(app.history.undo_len(), 0, "kein leerer History-Schritt");
        assert_eq!(
            app.doc.active_layer().surface,
            before,
            "Fläche bleibt unverändert"
        );
        assert!(
            app.status.contains("keine Änderung"),
            "Status: {}",
            app.status
        );
    }

    #[test]
    fn auto_level_change_is_one_history_step_and_undoable() {
        let mut doc = Document::new(2, 1);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::opaque(50, 50, 50));
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 0), Rgba8::opaque(150, 150, 150));
        let mut app = crate::app::EditorApp::test_new(doc);
        let before = app.doc.active_layer().surface.clone();
        app.apply_effect_to_active_layer(vpaint_core::EffectSpec::AutoLevel);
        assert_eq!(app.history.undo_len(), 1);
        assert_ne!(app.doc.active_layer().surface, before);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::BLACK)
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(1, 0)),
            Some(Rgba8::WHITE)
        );
        app.undo();
        assert_eq!(
            app.doc.active_layer().surface,
            before,
            "Undo stellt das Original wieder her"
        );
    }
    #[test]
    fn pdn_routing_and_default_path() {
        assert!(is_pdn_path(Path::new("/tmp/bild.pdn")));
        assert!(is_pdn_path(Path::new("C:/x/BILD.PDN")));
        assert!(!is_pdn_path(Path::new("/tmp/bild.png")));
        assert!(!is_pdn_path(Path::new("/tmp/bild.vpaint")));
        assert!(!is_pdn_path(Path::new("/tmp/pdn")));
        // .vpaint bleibt Projekt, .pdn wird eigens geroutet.
        assert!(is_project_path(Path::new("/tmp/bild.vpaint")));
        assert!(!is_project_path(Path::new("/tmp/bild.pdn")));

        assert_eq!(
            default_pdn_path(Some(Path::new("/tmp/urlaub.png")), "egal"),
            "/tmp/urlaub.pdn"
        );
        assert_eq!(
            default_pdn_path(Some(Path::new("/tmp/projekt.vpaint")), "egal"),
            "/tmp/projekt.pdn"
        );
        assert_eq!(default_pdn_path(None, "Mein Bild"), "Mein Bild.pdn");
        assert_eq!(default_pdn_path(None, ""), "unbenannt.pdn");
    }
    #[test]
    fn save_pdn_routes_and_reopens_all_layers() {
        let mut doc = Document::new(4, 3);
        doc.active_layer_mut().name = "Hintergrund".to_owned();
        let top = doc.add_layer("Oben");
        doc.layers_mut()[top].set_opacity(0.5);
        let mut app = crate::app::EditorApp::test_new(doc);

        let dir = std::env::temp_dir().join(format!("vpaint-pdn-ui-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("test.pdn");

        app.save_pdn_to(&path);
        assert!(app.error.is_none(), "Fehler: {:?}", app.error);
        assert!(path.is_file(), "PDN muss geschrieben werden");
        assert!(app.status.contains("Paint.NET gespeichert"));
        assert_eq!(
            app.recent_files.first().map(std::path::PathBuf::as_path),
            Some(path.as_path()),
            "MRU muss den PDN-Pfad enthalten"
        );

        // Wieder öffnen: Routing erkennt .pdn und lädt alle Layer.
        let loaded = load_document(&path).expect("pdn laden");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_eq!(loaded.layers().len(), 2);
        assert_eq!(loaded.layers()[0].name, "Hintergrund");
        assert_eq!(loaded.layers()[1].name, "Oben");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn recolor_stroke_replaces_target_only_and_is_one_history_step() {
        let mut doc = Document::new(3, 1);
        doc.active_layer_mut()
            .surface
            .set(Point::new(0, 0), Rgba8::opaque(200, 0, 0));
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 0), Rgba8::opaque(205, 5, 0));
        doc.active_layer_mut()
            .surface
            .set(Point::new(2, 0), Rgba8::opaque(0, 0, 255));
        let mut app = crate::app::EditorApp::test_new(doc);
        app.recolor_tolerance = 32;
        app.color = Rgba8::opaque(0, 255, 0);
        app.sample_recolor_target(Point::new(0, 0));
        assert_eq!(app.recolor_target, Some(Rgba8::opaque(200, 0, 0)));

        let blue_before = app.doc.active_layer().surface.get(Point::new(2, 0));
        app.begin_recolor_stroke(Point::new(0, 0));
        app.continue_recolor_stroke(Point::new(1, 0));
        app.end_recolor_stroke();
        assert_eq!(app.history.undo_len(), 1, "genau ein History-Schritt");

        let surface = &app.doc.active_layer().surface;
        assert_ne!(
            surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(200, 0, 0)),
            "Zielfarbe muss ersetzt werden"
        );
        assert_eq!(
            surface.get(Point::new(2, 0)),
            blue_before,
            "nicht passende Farbe bleibt erhalten"
        );
        assert_eq!(surface.get(Point::new(0, 0)).map(|c| c.a), Some(255));

        app.undo();
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(200, 0, 0)),
            "Undo stellt das Original wieder her"
        );
    }
    #[test]
    fn jump_history_undo_redo_multi_step_no_new_entry_and_noop() {
        let mut app = crate::app::EditorApp::test_new(Document::new(2, 2));
        for (step, value) in [10u8, 20, 30].into_iter().enumerate() {
            app.record_before_labeled(format!("Schritt {step}"));
            app.doc
                .active_layer_mut()
                .surface
                .set(Point::new(0, 0), Rgba8::opaque(value, 0, 0));
        }
        assert_eq!(app.history.undo_len(), 3);

        // Zwei Schritte zurück: Zustand nach Schritt 0, genau 2 Redo-Einträge.
        app.gpu_dirty = false;
        app.jump_history_undo(2);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(10, 0, 0))
        );
        assert_eq!(app.history.undo_len(), 1);
        assert_eq!(app.history.redo_len(), 2);
        assert_eq!(app.history.undo_len() + app.history.redo_len(), 3);
        assert!(app.gpu_dirty, "GPU muss als dirty markiert sein");
        assert_eq!(app.status, "Verlauf: Schritt 1");

        // Beide Schritte wiederholen: Zustand nach Schritt 2.
        app.gpu_dirty = false;
        app.jump_history_redo(2);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(30, 0, 0))
        );
        assert_eq!(app.history.undo_len(), 3);
        assert_eq!(app.history.redo_len(), 0);
        assert!(app.gpu_dirty);
        assert_eq!(app.status, "Verlauf: Schritt 2");

        // Mehr Schritte als verfügbar: nur vorhandene, kein History-Eintrag.
        app.jump_history_redo(10);
        assert_eq!(app.history.undo_len(), 3);
        assert_eq!(app.history.redo_len(), 0);
        app.jump_history_undo(10);
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(app.history.redo_len(), 3);
        assert_eq!(app.status, "Verlauf: Schritt 0");

        // Leerer Verlauf: No-op ohne Statusänderung/neuen Eintrag.
        app.jump_history_undo(5);
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(app.history.redo_len(), 3);
        assert_eq!(app.status, "Verlauf: Schritt 0");
        app.jump_history_undo(0);
        assert_eq!(app.history.undo_len(), 0);

        let mut fresh = crate::app::EditorApp::test_new(Document::new(2, 2));
        let status_before = fresh.status.clone();
        fresh.jump_history_undo(3);
        fresh.jump_history_redo(3);
        assert_eq!(fresh.history.undo_len(), 0);
        assert_eq!(fresh.history.redo_len(), 0);
        assert_eq!(fresh.status, status_before);
    }
    #[test]
    fn pencil_draws_one_pixel_line_with_history_and_selection() {
        let mut app = crate::app::EditorApp::test_new(Document::new(6, 3));
        app.color = Rgba8::opaque(255, 0, 0);
        app.begin_pencil(Point::new(0, 1));
        app.continue_pencil(Point::new(3, 1));
        app.end_pencil();
        let surface = &app.doc.active_layer().surface;
        for x in 0..=3 {
            assert_eq!(
                surface.get(Point::new(x, 1)),
                Some(Rgba8::opaque(255, 0, 0)),
                "Bleistift pixel ({x},1)"
            );
        }
        // Nur 1 px hoch: Nachbarzeilen bleiben unverändert (weißer Hintergrund).
        assert_eq!(surface.get(Point::new(0, 0)), Some(Rgba8::WHITE));
        assert_eq!(surface.get(Point::new(0, 2)), Some(Rgba8::WHITE));
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.gpu_dirty);
        assert!(app.status.contains("Bleistift"));

        // Selection multipliziert die Coverage: außerhalb unverändert.
        let mut app = crate::app::EditorApp::test_new(Document::new(6, 3));
        app.color = Rgba8::opaque(0, 255, 0);
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                6,
                3,
                Rect::new(2, 1, 1, 1),
            )));
        app.begin_pencil(Point::new(0, 1));
        app.continue_pencil(Point::new(4, 1));
        app.end_pencil();
        let surface = &app.doc.active_layer().surface;
        assert_eq!(
            surface.get(Point::new(2, 1)),
            Some(Rgba8::opaque(0, 255, 0))
        );
        assert_eq!(surface.get(Point::new(0, 1)), Some(Rgba8::WHITE));
        assert_eq!(surface.get(Point::new(4, 1)), Some(Rgba8::WHITE));
    }

    #[test]
    fn freeform_closes_polygon_and_discards_on_escape() {
        // Geschlossenes, gefülltes Polygon malt Innenfläche und ist ein Schritt.
        let mut app = crate::app::EditorApp::test_new(Document::new(10, 10));
        app.color = Rgba8::opaque(0, 0, 255);
        app.shape_style = vpaint_core::ShapeStyle::Filled;
        app.add_freeform_point(Point::new(1, 1));
        app.add_freeform_point(Point::new(8, 1));
        app.add_freeform_point(Point::new(1, 8));
        // Doppelten Punkt ignorieren.
        app.add_freeform_point(Point::new(1, 8));
        assert_eq!(app.freeform_points.len(), 3);
        app.close_freeform_shape();
        assert!(app.freeform_points.is_empty());
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.gpu_dirty);
        assert!(app.status.contains("Freiform"));
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(2, 2)),
            Some(Rgba8::opaque(0, 0, 255)),
            "Füllung muss die Innenfläche bemalen"
        );

        // Esc/Verwerfen: keine History, Punkte geleert.
        app.add_freeform_point(Point::new(2, 2));
        app.add_freeform_point(Point::new(4, 2));
        app.discard_freeform_shape();
        assert!(app.freeform_points.is_empty());
        assert_eq!(app.history.undo_len(), 1);

        // Weniger als 3 Punkte: kein Zeichnen/History.
        let mut app = crate::app::EditorApp::test_new(Document::new(10, 10));
        app.add_freeform_point(Point::new(1, 1));
        app.add_freeform_point(Point::new(4, 1));
        app.close_freeform_shape();
        assert_eq!(app.history.undo_len(), 0);
        assert!(app.status.contains("mindestens 3"));
        assert_eq!(app.freeform_points.len(), 2);
    }

    #[test]
    fn pencil_and_freeform_block_on_groups() {
        let mut doc = Document::new(4, 4);
        doc.add_layer("Top");
        let group = doc.add_group("Gruppe");
        doc.add_layer_to_group(group, "Kind A");
        assert!(doc.set_active_path(&[group]));
        let mut app = crate::app::EditorApp::test_new(doc);
        app.color = Rgba8::opaque(255, 0, 0);
        app.begin_pencil(Point::new(0, 0));
        assert!(app.pencil_last.is_none());
        assert_eq!(
            app.status,
            "Bleistift: aktive Auswahl ist eine Gruppe — Bitmap-Aktion nicht möglich."
        );
        app.add_freeform_point(Point::new(0, 0));
        assert!(app.freeform_points.is_empty());
        assert!(app.status.contains("aktive Auswahl ist eine Gruppe"));
        assert_eq!(app.history.undo_len(), 0);
    }
    #[test]
    fn move_selection_translates_mask_with_one_history_step() {
        let mut app = crate::app::EditorApp::test_new(Document::new(16, 16));
        let original = vpaint_core::Selection::rectangle(16, 16, Rect::new(2, 2, 4, 3));
        app.doc.set_selection(Some(original.clone()));
        assert_eq!(app.history.undo_len(), 0);

        app.begin_move_selection(Point::new(5, 5));
        app.update_move_selection(Point::new(8, 7));
        app.end_move_selection();
        let moved = app
            .doc
            .selection()
            .and_then(|selection| selection.bounds())
            .expect("selection");
        assert_eq!((moved.x, moved.y, moved.width, moved.height), (5, 4, 4, 3));
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.status.contains("verschoben"));

        // Undo stellt die Ausgangsmaske wieder her.
        app.undo();
        let restored = app
            .doc
            .selection()
            .and_then(|selection| selection.bounds())
            .expect("selection");
        assert_eq!((restored.x, restored.y), (2, 2));

        // Klick ohne Bewegung: kein History-Schritt.
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                8,
                8,
                Rect::new(1, 1, 2, 2),
            )));
        app.begin_move_selection(Point::new(3, 3));
        app.end_move_selection();
        assert_eq!(app.history.undo_len(), 0);

        // Ohne Auswahl: Status, kein Drag-State.
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.begin_move_selection(Point::new(0, 0));
        assert!(app.status.contains("keine Auswahl"));
        assert!(app.drag.is_none());
    }

    #[test]
    fn repeat_last_effect_uses_stored_spec() {
        let mut app = crate::app::EditorApp::test_new(Document::new(6, 6));
        app.doc.active_layer_mut().surface = Surface::new(6, 6, Rgba8::opaque(120, 120, 120));
        // Ohne letzten Effekt: Status, keine History.
        app.repeat_last_effect();
        assert!(app.status.contains("Kein letzter Effekt"));
        assert_eq!(app.history.undo_len(), 0);

        let spec = vpaint_core::EffectSpec::BrightnessContrast {
            brightness: 0.2,
            contrast: 1.0,
        };
        app.apply_effect_to_active_layer(spec);
        assert!(app.last_effect.is_some());
        let steps = app.history.undo_len();
        assert!(steps >= 1);

        app.repeat_last_effect();
        assert!(
            app.history.undo_len() > steps,
            "Repeat muss einen Schritt anlegen"
        );
        assert!(app.status.contains("Effekt"));
    }
    #[test]
    fn backspace_fill_uses_primary_color_and_selection() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.color = Rgba8::opaque(30, 180, 90);
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                8,
                8,
                Rect::new(2, 2, 3, 2),
            )));
        app.fill_selection_with_primary();
        let surface = app.doc.active_layer().surface.clone();
        for y in 2..4 {
            for x in 2..5 {
                assert_eq!(
                    surface.get(Point::new(x, y)),
                    Some(Rgba8::opaque(30, 180, 90)),
                    "Füllung bei ({x},{y})"
                );
            }
        }
        assert_eq!(surface.get(Point::new(0, 0)), Some(Rgba8::WHITE));
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.gpu_dirty);
        assert!(app.status.contains("Primärfarbe"));

        // Ohne Auswahl: Status, keine History.
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.fill_selection_with_primary();
        assert!(app.status.contains("keine Auswahl"));
        assert_eq!(app.history.undo_len(), 0);
    }
    #[test]
    fn toggle_layer_visibility_and_direct_invert_sepia() {
        let doc = Document::new(4, 4);
        let mut app = crate::app::EditorApp::test_new(doc);
        assert!(app.doc.active_layer().visible);
        app.toggle_active_layer_visibility();
        assert!(!app.doc.active_layer().visible);
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.gpu_dirty);
        app.toggle_active_layer_visibility();
        assert!(app.doc.active_layer().visible);
        assert_eq!(app.history.undo_len(), 2);

        // Invertieren direkt (Ctrl+Shift+I).
        let mut doc = Document::new(2, 1);
        doc.active_layer_mut().surface = Surface::new(2, 1, Rgba8::opaque(10, 20, 30));
        let mut app = crate::app::EditorApp::test_new(doc);
        app.apply_effect_to_active_layer(vpaint_core::EffectSpec::Invert);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(245, 235, 225))
        );
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.dirty);

        // Sepia direkt (Ctrl+Shift+E) erzeugt einen Schritt.
        let steps = app.history.undo_len();
        app.apply_effect_to_active_layer(vpaint_core::EffectSpec::Sepia);
        assert_eq!(app.history.undo_len(), steps + 1);
    }
    #[test]
    fn curve_shape_commit_history_and_zero_bend_equals_line() {
        let make_app = |tool: Tool, bend: f32| {
            let mut app = crate::app::EditorApp::test_new(Document::new(20, 20));
            app.tool = tool;
            app.curve_bend = bend;
            app.color = Rgba8::opaque(200, 30, 30);
            app.shape_stroke_width = 3.0;
            app.drag = Some(crate::app::DragState::Shape {
                start: Point::new(3, 4),
                current: Point::new(15, 10),
            });
            app
        };

        let mut curve = make_app(Tool::CurveShape, 0.0);
        curve.commit_shape();
        assert_eq!(curve.history.undo_len(), 1);
        assert!(curve.gpu_dirty);
        assert!(curve.status.contains("Kurve"));

        let mut line = make_app(Tool::LineShape, 0.0);
        line.commit_shape();
        assert_eq!(
            curve.doc.active_layer().surface,
            line.doc.active_layer().surface,
            "bend 0 muss byte-exakt der Linie entsprechen"
        );

        let mut bent = make_app(Tool::CurveShape, 1.0);
        bent.commit_shape();
        assert_ne!(
            bent.doc.active_layer().surface,
            curve.doc.active_layer().surface,
            "gekrümmte Kurve muss anders malen"
        );
        assert_eq!(bent.history.undo_len(), 1);
        bent.undo();
        assert_eq!(
            bent.doc.active_layer().surface,
            crate::app::EditorApp::test_new(Document::new(20, 20))
                .doc
                .active_layer()
                .surface
        );
    }
    #[test]
    fn selection_transform_identity_noop_scaling_history_and_undo() {
        // Identity: kein History-Schritt, Status.
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                8,
                8,
                Rect::new(2, 2, 4, 4),
            )));
        app.selection_transform_state = crate::app::SelectionTransformDialogState::default();
        app.apply_selection_transform();
        assert_eq!(app.history.undo_len(), 0);
        assert!(app.status.contains("keine Änderung"));

        // Skalierung 200 %: neuer Bereich, genau ein History-Schritt.
        app.selection_transform_state = crate::app::SelectionTransformDialogState {
            scale_x_percent: 200.0,
            scale_y_percent: 200.0,
            angle_degrees: 0.0,
        };
        app.apply_selection_transform();
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.gpu_dirty);
        assert!(app.status.contains("Auswahl transformiert"));
        let bounds = app
            .doc
            .selection()
            .and_then(|selection| selection.bounds())
            .expect("selection");
        assert_eq!((bounds.width, bounds.height), (7, 7));
        app.undo();
        let restored = app
            .doc
            .selection()
            .and_then(|selection| selection.bounds())
            .expect("selection");
        assert_eq!(
            (restored.x, restored.y, restored.width, restored.height),
            (2, 2, 4, 4)
        );

        // Leere/keine Auswahl: kein Panik, kein History-Schritt.
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.apply_selection_transform();
        assert_eq!(app.history.undo_len(), 0);
        assert!(app.status.contains("keine Auswahl"));
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                4,
                4,
                Rect::new(0, 0, 0, 0),
            )));
        app.apply_selection_transform();
        assert_eq!(app.history.undo_len(), 0);
    }
    fn colored_clipboard_image(width: usize, height: usize) -> crate::clipboard::ClipboardImage {
        let mut bytes = Vec::new();
        for y in 0..height {
            for x in 0..width {
                bytes.extend_from_slice(&[x as u8, y as u8, 9, 255]);
            }
        }
        crate::clipboard::ClipboardImage::new(width, height, bytes).expect("image")
    }

    #[test]
    fn clipboard_paste_new_layer_is_centered_toplevel_and_one_history_step() {
        let mut app = crate::app::EditorApp::test_new(Document::new(10, 6));
        let image = colored_clipboard_image(4, 2);
        app.insert_clipboard_image_as_layer(&image, true);
        assert_eq!(app.doc.layers().len(), 2);
        assert_eq!(app.doc.layers().last().expect("layer").name, "Eingefügt");
        assert_eq!(
            app.doc.active_path(),
            &[app.doc.layers().len() - 1],
            "neue Ebene ist Top-Level und aktiv"
        );
        let added = app.doc.layers().last().expect("layer");
        assert_eq!(
            added
                .surface
                .get(vpaint_core::geom::Point::new(3, 2))
                .map(|p| (p.r, p.g)),
            Some((0, 0)),
            "zentriert: Offset (3,2)"
        );
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.gpu_dirty);
        assert!(app.dirty);
        assert!(app.status.contains("zentriert"));
        app.undo();
        assert_eq!(app.doc.layers().len(), 1);

        // Nicht zentriert: oben links (bestehendes Verhalten).
        let mut app = crate::app::EditorApp::test_new(Document::new(6, 4));
        app.insert_clipboard_image_as_layer(&image, false);
        let added = app.doc.layers().last().expect("layer");
        assert_eq!(
            added
                .surface
                .get(vpaint_core::geom::Point::new(0, 0))
                .map(|p| (p.r, p.g)),
            Some((0, 0))
        );
    }

    #[test]
    fn clipboard_new_image_opens_tab_and_error_without_image() {
        let image = colored_clipboard_image(5, 3);
        let document = crate::clipboard::document_from_image(&image).expect("document");
        let mut app = crate::app::EditorApp::test_new(Document::new(2, 2));
        app.record_before_labeled("Ausgangsbild");
        app.open_document_in_tab(
            document,
            None,
            "Bild aus Zwischenablage als neues Bild geöffnet".to_owned(),
        );
        assert_eq!(app.sessions.len(), 2);
        assert_eq!((app.doc.width(), app.doc.height()), (5, 3));
        assert_eq!(app.doc.name, "Eingefügt");

        // Ohne Clipboard-Bild: Status statt Panik (headless).
        let mut app = crate::app::EditorApp::test_new(Document::new(2, 2));
        app.paste_clipboard_as_new_image();
        assert!(
            app.status.contains("Einfügen als neues Bild"),
            "{}",
            app.status
        );
        app.paste_layer_from_clipboard_centered();
        assert!(app.status.contains("Einfügen (zentriert)"));
    }
}
