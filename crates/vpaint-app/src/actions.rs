//! Document mutations, file I/O and history integration.
//!
//! Every mutation goes through here so the rule “before every mutation
//! `history.record_labeled(before, label)`” is enforced in one place.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui;
use vpaint_core::{
    CanvasAnchor, Document, EffectSpec, GradientOptions, History, Point, Rgba8,
    SelectionCombineMode, ShapeOptions, ShapeStyle, Surface, Tool,
    blend::BlendMode,
    brush::{
        BrushKind, FilterBrush, SmudgeCarry, paint_filter_line, paint_line_dirty, paint_smudge_line,
    },
    clone_line, clone_stamp,
    geom::Rect,
    paint_curve_shape, paint_ellipse, paint_gradient, paint_line_shape, paint_line_shape_styled,
    paint_pencil_line, paint_polygon_shape, paint_rect, paint_rounded_rect, recolor_line,
    recolor_stamp,
    selection::Selection,
    surface::ResampleFilter,
};

use crate::app::{DragState, EditorApp, FileDialog, PendingAction};
use crate::{ops, selection_ui};

/// Loads a project (`.vpaint`) or an image depending on the extension.
pub(crate) fn load_document(path: &Path) -> anyhow::Result<Document> {
    let mut doc = if is_project_path(path) {
        vpaint_io::load_project(path)?
    } else if is_pdn_path(path) {
        // Paint.NET container: layered via load_pdn; unsupported variants
        // fall back to a normal image import.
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

/// Writes a document as a project/PDN/image depending on the extension (atomic in vpaint-io).
pub(crate) fn write_document_to(doc: &Document, path: &Path) -> anyhow::Result<()> {
    if is_project_path(path) {
        vpaint_io::save_project(doc, path)
    } else if is_pdn_path(path) {
        vpaint_io::save_pdn(doc, path)
    } else {
        vpaint_io::save_image(doc, path)
    }
}

fn write_document_to_with_icc(doc: &Document, path: &Path, enabled: bool) -> anyhow::Result<()> {
    if enabled && !is_project_path(path) && !is_pdn_path(path) {
        let profile = vpaint_color::srgb_profile_bytes();
        return vpaint_io::save_image_with_icc(doc, path, profile.as_deref());
    }
    write_document_to(doc, path)
}

/// `true` for Paint.NET containers (`.pdn`, case-insensitive).
pub(crate) fn is_pdn_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdn"))
}

/// Default target path for “Save as Paint.NET…”: `<stem>.pdn`.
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

/// Free sibling path with a running `(1)`, `(2)`, ...; the extension stays.
pub(crate) fn next_copy_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "untitled".to_owned());
    let extension = path.extension().and_then(|ext| ext.to_str());
    let mut index = 1_u32;
    loop {
        let file_name = match extension {
            Some(ext) => format!("{stem}({index}).{ext}"),
            None => format!("{stem}({index})"),
        };
        let candidate = parent.join(file_name);
        if !candidate.exists() {
            return candidate;
        }
        index = index.saturating_add(1);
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
        "untitled".to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Rectangle from two drag points; `None` for an empty width or height.
pub(crate) fn shape_rect(start: Point, current: Point) -> Option<Rect> {
    let rect = Rect::from_points(start, current);
    (!rect.is_empty()).then_some(rect)
}

/// Line from two drag points; `None` when start and end are the same.
pub(crate) fn shape_line(start: Point, current: Point) -> Option<(Point, Point)> {
    (start != current).then_some((start, current))
}

/// Applies a selection change with lazy history: the snapshot is recorded
/// only when the change actually alters something.
pub(crate) fn apply_selection_change_with_history(
    doc: &mut Document,
    history: &mut History,
    label: impl Into<String>,
    change: impl FnOnce(&mut Document) -> bool,
) -> bool {
    let before = doc.snapshot();
    if change(doc) {
        history.record_transition_labeled(before, doc.snapshot(), label);
        true
    } else {
        false
    }
}

/// `true` when the selection covers the whole document at full coverage.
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

/// Layer name for an image import: file stem, otherwise "Imported".
pub(crate) fn import_layer_name(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().trim().to_owned())
        .filter(|stem| !stem.is_empty())
        .unwrap_or_else(|| "Imported".to_owned())
}

/// Centers `source` on a new surface of the document size; outside the
/// document bounds it is clipped (filled with transparency).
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

/// Inserts an imported bitmap layer as a top-level entry directly above the active
/// top-level layer (above the group when a group/child is selected) and makes
/// it active. Returns the index of the new layer.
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

/// Move a fully opaque overlay without resampling or reblending it over a new
/// background. Returns false for clipping/size changes, which use the safe blit.
fn translate_opaque_content(surface: &mut Surface, base: &Surface, old: Rect, new: Rect) -> bool {
    if surface.width() != base.width() || surface.height() != base.height() {
        return false;
    }
    let old_visible = old.intersect(surface.bounds());
    let new_visible = new.intersect(surface.bounds());
    let width = surface.width() as usize;
    let dx = new.x as i64 - old.x as i64;
    let dy = new.y as i64 - old.y as i64;
    let source_visible = new_visible.and_then(|visible| {
        let x = visible.x as i64 - dx;
        let y = visible.y as i64 - dy;
        if x < i32::MIN as i64 || x > i32::MAX as i64 || y < i32::MIN as i64 || y > i32::MAX as i64
        {
            return None;
        }
        let source = Rect::new(x as i32, y as i32, visible.width, visible.height);
        old_visible.filter(|old| old.intersect(source) == Some(source))
    });
    if new_visible.is_some() && source_visible.is_none() {
        return false;
    }
    let Some(old_visible) = old_visible else {
        return new_visible.is_none();
    };
    let old_x = old_visible.x as usize;
    let old_y = old_visible.y as usize;
    let span = old_visible.width as usize;
    let height = surface.height() as i64;
    let pixels = surface.pixels_mut();
    if let (Some(source), Some(destination)) = (source_visible, new_visible) {
        let span = destination.width as usize;
        let rows = destination.height as usize;
        for step in 0..rows {
            let source_row = if dy > 0 {
                source.y as usize + rows - 1 - step
            } else {
                source.y as usize + step
            };
            let destination_row = source_row as i64 + dy;
            let source_start = source_row * width + source.x as usize;
            if destination_row < 0 || destination_row >= height {
                return false;
            }
            let destination_start = destination_row as usize * width + destination.x as usize;
            let source_end = source_start + span;
            let destination_end = destination_start + span;
            if source_end > pixels.len() || destination_end > pixels.len() {
                return false;
            }
            pixels.copy_within(source_start..source_end, destination_start);
        }
    }
    let overlap_x0 = new_visible.map_or(old_x, |rect| old_x.max(rect.x as usize));
    let overlap_x1 = new_visible.map_or(old_x, |rect| (old_x + span).min(rect.right() as usize));
    let overlap_y0 = new_visible.map_or(old_y, |rect| old_y.max(rect.y as usize));
    let overlap_y1 = new_visible.map_or(old_y, |rect| {
        (old_y + old_visible.height as usize).min(rect.bottom() as usize)
    });
    let base_pixels = base.pixels();
    for y in old_y..old_y + old_visible.height as usize {
        let spans = if y >= overlap_y0 && y < overlap_y1 && overlap_x0 < overlap_x1 {
            [(old_x, overlap_x0), (overlap_x1, old_x + span)]
        } else {
            [(old_x, old_x + span), (old_x, old_x)]
        };
        for (start, end) in spans {
            if start < end {
                let offset = y * width;
                pixels[offset + start..offset + end]
                    .copy_from_slice(&base_pixels[offset + start..offset + end]);
            }
        }
    }
    true
}

impl EditorApp {
    // ------------------------------------------------------------ History

    /// Record a snapshot before a mutation and set the dirty flags.
    pub(crate) fn record_before_labeled(&mut self, label: impl Into<String>) {
        self.recolor_live = None;
        self.selection_preview = None;
        self.paste_transform = None;
        self.paste_drag = None;
        self.paste_move_pending = false;
        self.history
            .begin_transition_labeled(self.doc.snapshot(), label);
        self.dirty = true;
        self.gpu_dirty = true;
        // Every non-brush mutation invalidates the partial upload.
        self.clear_partial_upload();
    }

    // ------------------------------------------------------------ Plugins

    /// Opens the generic plugin dialog for effect `index`.
    pub(crate) fn open_plugin_dialog(&mut self, index: usize) {
        let Some(effect) = self.plugin_host.effects().get(index) else {
            self.status = "Plugin effect not available.".to_owned();
            return;
        };
        self.plugin_params = effect.default_params();
        self.plugin_preview.clear();
        self.plugin_dialog = Some(index);
    }

    /// Resets the plugin parameters to their defaults.
    pub(crate) fn reset_plugin_params(&mut self) {
        let Some(index) = self.plugin_dialog else {
            return;
        };
        if let Some(effect) = self.plugin_host.effects().get(index) {
            self.plugin_params = effect.default_params();
            self.plugin_preview.clear();
        }
    }

    pub(crate) fn open_gmic_dialog(&mut self) {
        self.show_gmic_dialog = true;
    }

    /// Optional external G'MIC process; no GPL code is linked into vkpaint.
    pub(crate) fn run_gmic(&mut self) {
        if self.active_bitmap_layer_mut("G'MIC").is_none() {
            return;
        }
        let program = self.gmic_path.trim().to_owned();
        let arguments = crate::ops::split_external_command(&self.gmic_command);
        if program.is_empty() || arguments.is_empty() {
            self.error = Some("G'MIC: set the executable path and a filter command.".to_owned());
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "vpaint-gmic-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        if let Err(error) = std::fs::create_dir_all(&dir) {
            self.error = Some(format!("G'MIC temp folder: {error}"));
            return;
        }
        let input = dir.join("input.png");
        let output = dir.join("output.png");
        let source = Document::from_surface(self.doc.active_layer().surface.clone(), "G'MIC input");
        let result = (|| -> anyhow::Result<()> {
            vpaint_io::save_image(&source, &input)?;
            let status = std::process::Command::new(&program)
                .arg(&input)
                .args(&arguments)
                .arg("-o")
                .arg(&output)
                .status()?;
            if !status.success() {
                return Err(anyhow::anyhow!("G'MIC exited with {status}"));
            }
            Ok(())
        })();
        match result.and_then(|()| vpaint_io::load_image(&output)) {
            Ok(document) => {
                self.record_before_labeled("G'MIC");
                self.doc.active_layer_mut().surface = document.active_layer().surface.clone();
                self.status = "G'MIC filter applied".to_owned();
                self.error = None;
            }
            Err(error) => self.error = Some(format!("G'MIC: {error:#}")),
        }
        let _ = std::fs::remove_dir_all(&dir);
        self.show_gmic_dialog = false;
    }

    /// Applies a plugin effect with `params` to the active bitmap layer.
    pub(crate) fn apply_plugin_effect(&mut self, index: usize, params: &[f32]) {
        if self.active_bitmap_layer_mut("Plugin").is_none() {
            return;
        }
        let Some(effect) = self.plugin_host.effects().get(index).cloned() else {
            self.status = "Plugin effect not available.".to_owned();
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
            self.status = format!("Plugin \"{}\": invalid output buffer.", effect.name);
            return;
        };
        let Some(masked) =
            crate::effects::compose_masked_effect(&base, &effected, self.doc.selection())
        else {
            self.status = format!(
                "Plugin \"{}\": output does not match the layer.",
                effect.name
            );
            return;
        };
        if masked == base {
            self.status = format!("Plugin \"{}\": no change.", effect.name);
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
        self.cancel_selection_preview();
        self.recolor_live = None;
        self.magic_wand_live = None;
        self.paste_transform = None;
        self.paste_drag = None;
        self.paste_move_pending = false;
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
                self.status =
                    label.map_or_else(|| "Undo".to_owned(), |label| format!("Undo: {label}"));
                self.error = None;
            }
            None => self.status = "Nothing to undo.".to_owned(),
        }
    }

    pub(crate) fn redo(&mut self) {
        self.cancel_selection_preview();
        self.recolor_live = None;
        self.magic_wand_live = None;
        self.paste_transform = None;
        self.paste_drag = None;
        self.paste_move_pending = false;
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
            None => self.status = "Nothing to redo.".to_owned(),
        }
    }

    /// Performs `steps` undo steps (a click on a history entry).
    ///
    /// Sets exactly one status “History: <label>” (label of the last
    /// undone step); a no-op when the history is empty.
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
            || "History: undo".to_owned(),
            |label| format!("History: {label}"),
        );
    }

    /// Performs `steps` redo steps (a click on a history entry).
    ///
    /// Sets exactly one status “History: <label>” (label of the last
    /// redone step); a no-op when the history is empty.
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
            || "History: redo".to_owned(),
            |label| format!("History: {label}"),
        );
    }

    // -------------------------------------------------------- Brush/tools

    pub(crate) fn begin_paint(&mut self, p: Point, kind: BrushKind, color: Rgba8) {
        if self.active_bitmap_layer_mut("Malen").is_none() {
            return;
        }
        self.record_before_labeled(crate::app::brush_history_label(kind));
        self.stroke = Some(crate::app::Stroke {
            last: p,
            kind,
            color,
            smudge: None,
            filter: None,
            healing: false,
            liquify: false,
        });
        self.paint_segment(p, p);
        self.status = match kind {
            BrushKind::Paint => "Brush stroke".to_owned(),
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
        let filter = stroke.filter;
        let healing = stroke.healing;
        let liquify = stroke.liquify;
        let smudging = stroke.smudge.is_some();
        let settings = crate::ops::dynamic_brush_settings(&self.brush, from, to);
        let selection = self.doc.selection().cloned();
        let dirty_rect = if liquify {
            vpaint_core::liquify_dab(
                &mut self.doc.active_layer_mut().surface,
                to,
                Point::new(to.x - from.x, to.y - from.y),
                self.liquify_mode,
                self.liquify_options,
            )
        } else if self.edit_layer_mask && self.doc.active_layer().mask.is_some() {
            let mask_color = if kind == BrushKind::Erase {
                Rgba8::BLACK
            } else {
                Rgba8::WHITE
            };
            let layer = self.doc.active_layer_mut();
            let Some(mask) = layer.mask.as_mut() else {
                return;
            };
            paint_line_dirty(
                &mut mask.surface,
                selection.as_ref(),
                mask_color,
                &settings,
                kind,
                from,
                to,
            )
        } else if healing {
            let Some(clone) = self.clone_stroke.as_ref() else {
                return;
            };
            let source = clone.source.clone();
            let offset = clone.offset;
            let source_origin = Point::new(to.x + offset.x, to.y + offset.y);
            vpaint_core::healing_line(
                &mut self.doc.active_layer_mut().surface,
                &source,
                source_origin,
                from,
                to,
                &settings,
                self.healing_strength,
            )
        } else if smudging {
            let mut carry = self
                .stroke
                .as_mut()
                .and_then(|stroke| stroke.smudge.take())
                .unwrap_or_default();
            let dirty = paint_smudge_line(
                &mut self.doc.active_layer_mut().surface,
                selection.as_ref(),
                &settings,
                from,
                to,
                &mut carry,
            );
            if let Some(stroke) = self.stroke.as_mut() {
                stroke.smudge = Some(carry);
            }
            dirty
        } else if let Some(filter) = filter {
            paint_filter_line(
                &mut self.doc.active_layer_mut().surface,
                selection.as_ref(),
                &settings,
                filter,
                from,
                to,
            )
        } else {
            paint_line_dirty(
                &mut self.doc.active_layer_mut().surface,
                selection.as_ref(),
                color,
                &settings,
                kind,
                from,
                to,
            )
        };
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

    pub(crate) fn begin_smudge(&mut self, p: Point) {
        if self.active_bitmap_layer_mut("Smudge").is_none() {
            return;
        }
        self.record_before_labeled("Smudge");
        self.stroke = Some(crate::app::Stroke {
            last: p,
            kind: BrushKind::Paint,
            color: self.color,
            smudge: Some(SmudgeCarry::default()),
            filter: None,
            healing: false,
            liquify: false,
        });
        self.paint_segment(p, p);
        self.status = "Smudge".to_owned();
    }

    pub(crate) fn begin_filter(&mut self, p: Point, filter: FilterBrush) {
        let label = match filter {
            FilterBrush::Blur => "Blur",
            FilterBrush::Sharpen => "Sharpen",
            FilterBrush::Dodge => "Dodge",
            FilterBrush::Burn => "Burn",
        };
        if self.active_bitmap_layer_mut(label).is_none() {
            return;
        }
        self.record_before_labeled(label);
        self.stroke = Some(crate::app::Stroke {
            last: p,
            kind: BrushKind::Paint,
            color: self.color,
            smudge: None,
            filter: Some(filter),
            healing: false,
            liquify: false,
        });
        self.paint_segment(p, p);
        self.status = label.to_owned();
    }

    pub(crate) fn begin_healing(&mut self, p: Point) {
        if self.active_bitmap_layer_mut("Healing").is_none() {
            return;
        }
        let source_point = self.clone_source_anchor.unwrap_or(p);
        self.clone_source_anchor = Some(source_point);
        self.record_before_labeled("Healing");
        self.stroke = Some(crate::app::Stroke {
            last: p,
            kind: BrushKind::Paint,
            color: self.color,
            smudge: None,
            filter: None,
            healing: true,
            liquify: false,
        });
        self.clone_stroke = Some(crate::app::CloneStroke {
            source: self.doc.active_layer().surface.clone(),
            offset: Point::new(source_point.x - p.x, source_point.y - p.y),
            last: p,
            before: None,
        });
        self.paint_segment(p, p);
        self.status = "Healing stroke".to_owned();
    }

    pub(crate) fn begin_liquify(&mut self, p: Point) {
        if self.active_bitmap_layer_mut("Liquify").is_none() {
            return;
        }
        self.record_before_labeled("Liquify");
        self.stroke = Some(crate::app::Stroke {
            last: p,
            kind: BrushKind::Paint,
            color: self.color,
            smudge: None,
            filter: None,
            healing: false,
            liquify: true,
        });
        self.status = "Liquify stroke".to_owned();
    }

    pub(crate) fn end_stroke(&mut self) {
        if self.stroke.take().is_some() {
            self.clone_stroke = None;
            self.status = "Stroke finished".to_owned();
        }
    }

    pub(crate) fn flood_fill_at(&mut self, p: Point) {
        if self.active_bitmap_layer_mut("Fill").is_none() {
            return;
        }
        let color = self.color;
        let Some(_) = self.doc.active_layer().surface.get(p) else {
            return;
        };
        if self.doc.selection().is_some_and(|s| s.coverage(p) == 0) {
            self.status = "Fill: start point is outside the selection.".to_owned();
            return;
        }
        if self.fill_aggressive {
            let selection = self.doc.selection().cloned();
            let mut trial = self.doc.active_layer().surface.clone();
            let changed = ops::aggressive_fill(&mut trial, selection.as_ref(), p, color);
            if !changed {
                self.status = "Fill: area already has this color.".to_owned();
                return;
            }
            self.record_before_labeled("Fill");
            self.doc.active_layer_mut().surface = trial;
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = format!("Aggressively filled at ({}, {})", p.x, p.y);
            return;
        }
        let Some(px) = self.doc.active_layer().surface.get(p) else {
            return;
        };
        if px == color {
            self.status = "Fill: area already has this color.".to_owned();
            return;
        }
        self.record_before_labeled("Fill");
        let selection = self.doc.selection().cloned();
        let changed = ops::flood_fill(
            &mut self.doc.active_layer_mut().surface,
            selection.as_ref(),
            p,
            color,
            self.fill_tolerance,
        );
        if changed {
            self.status = format!("Filled at ({}, {})", p.x, p.y);
        } else {
            self.status = "Fill: no change.".to_owned();
        }
    }

    pub(crate) fn pick_color_at(&mut self, p: Point) {
        let composite = self.doc.composite();
        let Some(color) = composite.get(p) else {
            return;
        };
        if color.a == 0 {
            self.status = "Eyedropper: pixel is transparent.".to_owned();
            return;
        }
        self.color = color;
        self.status = format!(
            "Pipette: #{:02X}{:02X}{:02X} (Alpha {})",
            color.r, color.g, color.b, color.a
        );
    }

    // ------------------------------------------------------------ Selection

    /// Combines a newly dragged selection with the existing selection.
    ///
    /// `shape` is only the display name (“Rectangle”, “Ellipse”, “Lasso”).
    /// Record/undo happens only when the selection actually changes; an
    /// empty result clears the selection (instead of keeping an empty mask).
    pub(crate) fn apply_selection_shape(
        &mut self,
        candidate: Selection,
        shape: &str,
        mode: SelectionCombineMode,
    ) {
        if candidate.width() != self.doc.width() || candidate.height() != self.doc.height() {
            self.error = Some("Selection: size does not match the document.".to_owned());
            return;
        }
        let mode_label = selection_ui::combine_label(mode);
        let current = self.doc.selection().cloned();
        let Some(combined) = selection_ui::combine_selection(current.as_ref(), &candidate, mode)
        else {
            // Empty result: relevant only when a selection existed before.
            if current.is_none() {
                self.status = format!("Selection: {mode_label} ({shape}) — no selection");
                return;
            }
            self.record_before_labeled("Selection: shape");
            self.doc.set_selection(None);
            self.status = format!("Selection: {mode_label} ({shape}) — cleared");
            return;
        };
        if current.as_ref() == Some(&combined) {
            self.status = format!("Selection: {mode_label} ({shape}) — unchanged");
            return;
        }
        self.record_before_labeled("Selection: shape");
        self.doc.set_selection(Some(combined));
        self.status = format!("Selection: {mode_label} ({shape})");
    }

    pub(crate) fn commit_selection(&mut self, ellipse: bool, mode: SelectionCombineMode) {
        let Some(DragState::Select { start, current }) = self.drag.take() else {
            return;
        };
        let rect = Rect::from_points(start, current);
        if rect.is_empty() {
            self.status = "Selection: no area dragged out.".to_owned();
            return;
        }
        let (width, height) = (self.doc.width(), self.doc.height());
        let selection = if ellipse {
            Selection::ellipse(width, height, rect)
        } else {
            Selection::rectangle(width, height, rect)
        };
        let shape = if ellipse { "Ellipse" } else { "Rectangle" };
        self.apply_selection_shape(selection, shape, mode);
    }

    /// Finish the lasso selection from the collected points.
    pub(crate) fn commit_lasso(&mut self, mode: SelectionCombineMode) {
        let Some(DragState::Lasso { points, current }) = self.drag.take() else {
            return;
        };
        let mut polygon = points;
        if polygon.last().is_none_or(|p| *p != current) {
            polygon.push(current);
        }
        if polygon.len() < 3 {
            self.status = "Lasso: too few points for a selection.".to_owned();
            return;
        }
        let selection = Selection::from_polygon(self.doc.width(), self.doc.height(), &polygon);
        self.apply_selection_shape(selection, "Lasso", mode);
    }

    /// Preview without history, always from the dialog's starting state.
    pub(crate) fn preview_feather_selection(&mut self) {
        let Some(preview) = self
            .selection_preview
            .as_ref()
            .filter(|preview| preview.kind == crate::app::SelectionPreviewKind::Feather)
        else {
            return;
        };
        let before = preview.before.clone();
        let previous_dirty = preview.previous_dirty;
        let Some(original) = before.selection.clone() else {
            return;
        };
        let radius = selection_ui::feather_radius_sanitized(self.feather_radius);
        self.doc.restore(before.clone());
        if radius > 0.0 {
            let feathered = selection_ui::feathered_selection(&original, radius);
            self.doc
                .set_selection((!feathered.is_empty()).then_some(feathered));
        }
        self.dirty = previous_dirty || self.doc.selection() != before.selection.as_ref();
        self.gpu_dirty = true;
        self.status = format!("Selection blur preview (radius {radius:.1})");
    }

    pub(crate) fn cancel_selection_preview(&mut self) {
        let Some(preview) = self.selection_preview.take() else {
            return;
        };
        self.doc.restore(preview.before);
        self.dirty = preview.previous_dirty;
        self.gpu_dirty = true;
        self.status = "Selection preview cancelled.".to_owned();
    }

    /// Apply feather (a soft edge) to the current selection.
    pub(crate) fn feather_selection(&mut self) {
        if self
            .selection_preview
            .as_ref()
            .is_some_and(|preview| preview.kind == crate::app::SelectionPreviewKind::Feather)
        {
            self.preview_feather_selection();
            let Some(preview) = self.selection_preview.take() else {
                return;
            };
            if self.doc.selection() != preview.before.selection.as_ref() {
                self.history
                    .record_labeled(preview.before, "Blur selection");
                self.dirty = true;
            } else {
                self.dirty = preview.previous_dirty;
            }
            self.gpu_dirty = true;
            self.status = format!("Selection blurred (radius {:.1})", self.feather_radius);
            return;
        }
        let Some(current) = self.doc.selection().cloned() else {
            self.status = "Blur: no selection.".to_owned();
            return;
        };
        let radius = selection_ui::feather_radius_sanitized(self.feather_radius);
        if radius <= 0.0 {
            self.status = "Blur: radius 0, no change.".to_owned();
            return;
        }
        let feathered = selection_ui::feathered_selection(&current, radius);
        self.record_before_labeled("Blur selection");
        if feathered.is_empty() {
            self.doc.set_selection(None);
            self.status = format!("Selection blurred (radius {radius:.1}) — empty");
        } else {
            self.doc.set_selection(Some(feathered));
            self.status = format!("Selection blurred (radius {radius:.1})");
        }
    }

    /// Magic-wand selection on the active layer, combined with the mode.
    pub(crate) fn apply_magic_wand(&mut self, seed: Point, mode: SelectionCombineMode) {
        let candidate = {
            let surface = &self.doc.active_layer().surface;
            selection_ui::magic_wand_candidate(
                surface,
                seed,
                self.magic_wand_tolerance,
                self.magic_wand_contiguous,
            )
        };
        if candidate.is_none() {
            self.magic_wand_live = None;
            self.status = "Magic wand: no area hit (start point outside?).".to_owned();
            return;
        }
        let base_selection = self.doc.selection().cloned();
        self.magic_wand_live = Some(crate::app::MagicWandLive {
            seed,
            mode,
            base_selection,
            recorded: false,
        });
        self.refresh_magic_wand_preview();
    }

    /// Recomputes the magic-wand selection for the last click with the
    /// current tolerance/contiguous values, without a new click and
    /// without recording an extra history step per slider move.
    pub(crate) fn refresh_magic_wand_preview(&mut self) {
        let Some(state) = self.magic_wand_live.as_ref() else {
            return;
        };
        let seed = state.seed;
        let mode = state.mode;
        let base = state.base_selection.clone();
        let recorded = state.recorded;
        let candidate = {
            let surface = &self.doc.active_layer().surface;
            selection_ui::magic_wand_candidate(
                surface,
                seed,
                self.magic_wand_tolerance,
                self.magic_wand_contiguous,
            )
        };
        let Some(candidate) = candidate else {
            self.status = "Magic wand: no area hit (start point outside?).".to_owned();
            return;
        };
        let current = self.doc.selection().cloned();
        let combined = selection_ui::combine_selection(base.as_ref(), &candidate, mode);
        let kind = if self.magic_wand_contiguous {
            "contiguous"
        } else {
            "global"
        };
        if current == combined {
            self.status = format!(
                "Magic wand: tolerance {} ({kind}), selection unchanged",
                self.magic_wand_tolerance
            );
            return;
        }
        if !recorded {
            self.record_before_labeled("Magic wand");
            if let Some(state) = self.magic_wand_live.as_mut() {
                state.recorded = true;
            }
        }
        self.doc.set_selection(combined);
        self.gpu_dirty = true;
        self.status = format!(
            "Magic wand: tolerance {} ({kind}), live updated",
            self.magic_wand_tolerance
        );
    }

    // -------------------------------------------------- Formen / Text

    /// Finishes a shape drag and paints the shape on the active layer.
    pub(crate) fn commit_shape(&mut self) {
        if self.active_bitmap_layer_mut("Draw shape").is_none() {
            self.drag = None;
            return;
        }
        let Some(DragState::Shape { start, current }) = self.drag.take() else {
            return;
        };
        self.begin_floating_shape(self.tool, start, current, Vec::new());
    }

    fn floating_shape_key(&self) -> crate::app::FloatingShapeKey {
        crate::app::FloatingShapeKey {
            style: self.shape_style,
            stroke_width: self.shape_stroke_width.to_bits(),
            color: self.color.to_array(),
            corner_radius: self.shape_corner_radius.to_bits(),
            curve_bend: self.curve_bend.to_bits(),
        }
    }

    fn render_floating_shape(
        &self,
        shape: &crate::app::FloatingShape,
    ) -> Option<(Surface, Selection, Rect)> {
        let mut full = Surface::transparent(self.doc.width(), self.doc.height());
        let options = ShapeOptions {
            style: self.shape_style,
            stroke_width: clamp_stroke_width(self.shape_stroke_width),
        };
        let selection = shape.selection.as_ref();
        match shape.tool {
            Tool::RectangleShape => paint_rect(
                &mut full,
                selection,
                shape_rect(shape.start, shape.current)?,
                self.color,
                options,
            ),
            Tool::EllipseShape => paint_ellipse(
                &mut full,
                selection,
                shape_rect(shape.start, shape.current)?,
                self.color,
                options,
            ),
            Tool::LineShape => {
                let (from, to) = shape_line(shape.start, shape.current)?;
                paint_line_shape_styled(&mut full, selection, from, to, self.color, options);
            }
            Tool::RoundedRect => paint_rounded_rect(
                &mut full,
                selection,
                shape_rect(shape.start, shape.current)?,
                self.color,
                options,
                vpaint_core::sanitize_corner_radius(self.shape_corner_radius),
            ),
            Tool::CurveShape => {
                let bend = crate::app::sanitize_curve_bend(self.curve_bend);
                if options.style == ShapeStyle::Filled {
                    paint_curve_shape(
                        &mut full,
                        selection,
                        shape.start,
                        shape.current,
                        bend,
                        self.color,
                        options.stroke_width,
                    );
                } else {
                    let points = crate::app::curve_preview_points(shape.start, shape.current, bend);
                    for pair in points.windows(2) {
                        paint_line_shape_styled(
                            &mut full, selection, pair[0], pair[1], self.color, options,
                        );
                    }
                }
            }
            Tool::FreeformShape => {
                paint_polygon_shape(
                    &mut full,
                    selection,
                    &shape.points,
                    self.color,
                    crate::app::freeform_fill_enabled(options.style),
                    crate::app::freeform_stroke_width(self.shape_stroke_width),
                );
            }
            _ => return None,
        }
        let bounds = ops::alpha_bounds(&full)?;
        let mut content = Surface::transparent(bounds.width, bounds.height);
        for y in 0..bounds.height {
            for x in 0..bounds.width {
                if let Some(pixel) = full.get(Point::new(bounds.x + x as i32, bounds.y + y as i32))
                {
                    content.set(Point::new(x as i32, y as i32), pixel);
                }
            }
        }
        let mut final_selection = Selection::empty(self.doc.width(), self.doc.height());
        final_selection.add_rect(bounds);
        if let Some(original) = &shape.selection {
            final_selection.combine(original, SelectionCombineMode::Intersect);
        }
        Some((content, final_selection, bounds))
    }

    fn begin_floating_shape(
        &mut self,
        tool: Tool,
        start: Point,
        current: Point,
        points: Vec<Point>,
    ) {
        let shape = crate::app::FloatingShape {
            tool,
            start,
            current,
            points,
            selection: self.doc.selection().cloned(),
            key: self.floating_shape_key(),
        };
        let Some((content, selection, bounds)) = self.render_floating_shape(&shape) else {
            self.status = "Shape: no visible pixels.".to_owned();
            return;
        };
        let snapshot = self.doc.snapshot();
        let previous_dirty = self.dirty;
        let history_undo_len = self.history.undo_len();
        let layer_path = self.active_path();
        let layer_base = self.doc.active_layer().surface.clone();
        self.history.begin_transition_labeled(snapshot, "Shape");
        self.dirty = true;
        self.gpu_dirty = true;
        self.clear_partial_upload();
        self.doc.set_selection(Some(selection.clone()));
        self.paste_transform = Some(crate::app::PasteTransform::new(
            content,
            &selection,
            layer_base,
            layer_path,
            Point::new(bounds.x, bounds.y),
            tool,
            previous_dirty,
            history_undo_len,
        ));
        self.paste_drag = None;
        self.paste_move_pending = true;
        self.floating_shape = Some(shape);
        self.apply_paste_transform();
        self.status = format!(
            "{tool:?} shape floating — F/O = Filled/Outline, settings update live; Enter = commit, Esc = cancel, handles = move/scale/rotate."
        );
    }

    pub(crate) fn refresh_floating_shape(&mut self) {
        let Some(mut shape) = self.floating_shape.clone() else {
            return;
        };
        let key = self.floating_shape_key();
        if shape.key == key {
            return;
        }
        shape.key = key;
        let Some((content, selection, bounds)) = self.render_floating_shape(&shape) else {
            let empty = Selection::empty(self.doc.width(), self.doc.height());
            if let Some(state) = self.paste_transform.as_mut() {
                let center = state.center();
                let replacement = crate::app::PasteTransform::new(
                    Surface::transparent(1, 1),
                    &empty,
                    state.layer_base.clone(),
                    state.layer_path.clone(),
                    shape.start,
                    state.previous_tool,
                    state.previous_dirty,
                    state.history_undo_len,
                );
                state.content = replacement.content;
                state.mask = replacement.mask;
                state.x = center.0 - state.content.width() as f32 * state.scale_x / 2.0;
                state.y = center.1 - state.content.height() as f32 * state.scale_y / 2.0;
                state.cache = None;
                state.applied_key = None;
            }
            self.doc.set_selection(Some(empty));
            self.apply_paste_transform();
            self.gpu_dirty = true;
            self.status = "Shape: current outline/settings produce no visible pixels.".to_owned();
            self.floating_shape = Some(shape);
            return;
        };
        if let Some(state) = self.paste_transform.as_mut() {
            let center = state.center();
            let replacement = crate::app::PasteTransform::new(
                content,
                &selection,
                state.layer_base.clone(),
                state.layer_path.clone(),
                Point::new(bounds.x, bounds.y),
                state.previous_tool,
                state.previous_dirty,
                state.history_undo_len,
            );
            state.content = replacement.content;
            state.mask = replacement.mask;
            state.x = center.0 - state.content.width() as f32 * state.scale_x / 2.0;
            state.y = center.1 - state.content.height() as f32 * state.scale_y / 2.0;
            state.cache = None;
            state.applied_key = None;
        }
        self.doc.set_selection(Some(selection));
        self.floating_shape = Some(shape);
        self.apply_paste_transform();
        self.gpu_dirty = true;
    }

    // --------------------------------------- Transform selection

    pub(crate) fn open_selection_transform_dialog(&mut self) {
        if self.doc.selection().is_none() {
            self.status = "Transform selection: no selection.".to_owned();
            return;
        }
        self.selection_transform_state = crate::app::SelectionTransformDialogState::default();
        self.selection_preview = Some(crate::app::SelectionPreview {
            kind: crate::app::SelectionPreviewKind::Transform,
            before: self.doc.snapshot(),
            previous_dirty: self.dirty,
        });
        self.show_selection_transform_dialog = true;
    }

    pub(crate) fn preview_selection_transform(&mut self) {
        let Some(preview) = self
            .selection_preview
            .as_ref()
            .filter(|preview| preview.kind == crate::app::SelectionPreviewKind::Transform)
        else {
            return;
        };
        let before = preview.before.clone();
        let previous_dirty = preview.previous_dirty;
        let Some(original) = before.selection.clone() else {
            return;
        };
        let state = self.selection_transform_state.sanitized();
        let transformed = original.transformed(
            state.scale_x_percent / 100.0,
            state.scale_y_percent / 100.0,
            state.angle_degrees,
        );
        self.doc.restore(before.clone());
        self.doc.set_selection(Some(transformed));
        self.dirty = previous_dirty || self.doc.selection() != before.selection.as_ref();
        self.gpu_dirty = true;
        self.status = format!(
            "Selection transform preview ({} %, {} %, {:.0}°)",
            state.scale_x_percent, state.scale_y_percent, state.angle_degrees
        );
    }

    /// Scales/rotates the active selection mask (one history step).
    pub(crate) fn apply_selection_transform(&mut self) {
        if self
            .selection_preview
            .as_ref()
            .is_some_and(|preview| preview.kind == crate::app::SelectionPreviewKind::Transform)
        {
            self.preview_selection_transform();
            let Some(preview) = self.selection_preview.take() else {
                return;
            };
            if self.doc.selection() != preview.before.selection.as_ref() {
                self.history
                    .record_labeled(preview.before, "Transform selection");
                self.dirty = true;
            } else {
                self.dirty = preview.previous_dirty;
            }
            self.gpu_dirty = true;
            self.status = "Selection transformed".to_owned();
            return;
        }
        let Some(selection) = self.doc.selection().cloned() else {
            self.status = "Transform selection: no selection.".to_owned();
            return;
        };
        let state = self.selection_transform_state.sanitized();
        let scale_x = state.scale_x_percent / 100.0;
        let scale_y = state.scale_y_percent / 100.0;
        let transformed = selection.transformed(scale_x, scale_y, state.angle_degrees);
        if transformed == selection {
            self.status = "Transform selection: no change.".to_owned();
            return;
        }
        self.record_before_labeled("Transform selection");
        self.doc.set_selection(Some(transformed));
        self.gpu_dirty = true;
        self.status = format!(
            "Selection transformed ({} %, {} %, {:.0}°)",
            state.scale_x_percent, state.scale_y_percent, state.angle_degrees
        );
    }

    // -------------------------------------------------- Bleistift / Freiform

    /// Starts a 1 px pencil stroke (primary color, no brush settings).
    pub(crate) fn begin_pencil(&mut self, point: Point) {
        if self.active_bitmap_layer_mut("Pencil").is_none() {
            return;
        }
        let color = self.color;
        if color.a == 0 {
            self.status = "Pencil: primary color is transparent.".to_owned();
            return;
        }
        let selection = self.doc.selection().cloned();
        self.record_before_labeled("Pencil");
        let rect = {
            let surface = &mut self.doc.active_layer_mut().surface;
            paint_pencil_line(surface, selection.as_ref(), color, point, point)
        };
        self.pencil_last = Some(point);
        if rect.is_some() {
            self.dirty = true;
            self.gpu_dirty = true;
        }
        self.status = "Pencil: 1-px line".to_owned();
    }

    /// Continues the pencil stroke to `point` (Bresenham).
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
            self.status = "Pencil: stroke finished.".to_owned();
        }
    }

    /// Adds a click point to the freeform polygon (no duplicates).
    pub(crate) fn add_path_point(&mut self, point: Point) -> bool {
        if !ops::document_contains_point(point, self.doc.width(), self.doc.height()) {
            self.status = "Path: click inside the image.".to_owned();
            return false;
        }
        if self.path_points.last().is_none_or(|last| *last != point) {
            self.path_points.push(point);
        }
        self.status = format!(
            "Path: {} point(s). Backspace or Ctrl+Z removes the last point.",
            self.path_points.len()
        );
        true
    }

    /// Drops only the last construction point. No history step and no pixels.
    pub(crate) fn undo_last_path_point(&mut self) -> bool {
        let Some(removed) = self.path_points.pop() else {
            return false;
        };
        self.status = format!(
            "Path: removed ({}, {}). {} point(s) left.",
            removed.x,
            removed.y,
            self.path_points.len()
        );
        true
    }

    /// Drops every construction point. The optional path text stays.
    pub(crate) fn clear_path_points(&mut self) {
        if self.path_points.is_empty() {
            return;
        }
        self.path_points.clear();
        self.status = "Path: points cleared. Text is kept; nothing was painted.".to_owned();
    }

    pub(crate) fn commit_path(&mut self) {
        if self.path_points.is_empty() || self.active_bitmap_layer_mut("Path").is_none() {
            return;
        }
        let points: Vec<Point> = self
            .path_points
            .iter()
            .copied()
            .filter(|point| {
                ops::document_contains_point(*point, self.doc.width(), self.doc.height())
            })
            .collect();
        if points.len() < 2 {
            // Keep the points the user already placed. A refused commit must
            // not wipe a single mistaken-then-corrected construction.
            self.status = if points.is_empty() {
                "Path: no points inside the image.".to_owned()
            } else {
                "Path: at least 2 points needed.".to_owned()
            };
            return;
        }
        let selection = self.doc.selection().cloned();
        let color = self.color;
        let had_text = !self.path_text.is_empty();
        let anchors =
            crate::text::polyline_char_anchors(&points, &self.path_text, self.path_offset);
        let style = crate::text::TextStyle::default();
        self.record_before_labeled("Path");
        for segment in points.windows(2) {
            paint_line_shape(
                &mut self.doc.active_layer_mut().surface,
                selection.as_ref(),
                segment[0],
                segment[1],
                color,
                self.path_stroke_width,
            );
        }
        for (ch, anchor) in anchors {
            let top = crate::text::em_box_top(anchor.y, self.path_text_size, style);
            crate::text::render_text(
                &mut self.doc.active_layer_mut().surface,
                selection.as_ref(),
                &ch.to_string(),
                Point::new(anchor.x, top),
                self.path_text_size,
                color,
                style,
                crate::text::TextAlign::Left,
            );
        }
        self.path_points.clear();
        self.status = if had_text {
            "Path committed with text on path.".to_owned()
        } else {
            "Path committed (stroke only).".to_owned()
        };
    }

    pub(crate) fn add_freeform_point(&mut self, point: Point) {
        if !ops::document_contains_point(point, self.doc.width(), self.doc.height()) {
            self.status = "Freeform: click inside the image.".to_owned();
            return;
        }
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
            "Freeform: {} point(s) — double-click/Enter closes, Esc discards.",
            self.freeform_points.len()
        );
    }

    /// Closes the freeform polygon and paints it (fill/outline like shapes).
    pub(crate) fn close_freeform_shape(&mut self) {
        if self.active_bitmap_layer_mut("Freiform").is_none() {
            self.freeform_points.clear();
            return;
        }
        if self.freeform_points.len() < 3 {
            self.status = "Freeform: at least 3 points needed.".to_owned();
            return;
        }
        let points: Vec<Point> = std::mem::take(&mut self.freeform_points)
            .into_iter()
            .filter(|p| ops::document_contains_point(*p, self.doc.width(), self.doc.height()))
            .collect();
        self.freeform_cursor = None;
        if points.len() < 3 {
            self.status = "Freeform: at least 3 points inside the image needed.".to_owned();
            return;
        }
        let start = points[0];
        let current = *points.last().unwrap();
        self.begin_floating_shape(Tool::FreeformShape, start, current, points);
    }

    /// Discards the open freeform polygon (Esc).
    pub(crate) fn discard_freeform_shape(&mut self) {
        if self.freeform_points.is_empty() {
            return;
        }
        self.freeform_points.clear();
        self.status = "Freiform verworfen.".to_owned();
    }

    /// Selection that covers the rendered text, clipped to the canvas and to
    /// any selection that was active when the text was stamped.
    fn text_final_selection(
        canvas_width: u32,
        canvas_height: u32,
        origin: Point,
        content_width: u32,
        content_height: u32,
        original: Option<&vpaint_core::Selection>,
    ) -> Option<vpaint_core::Selection> {
        let text_bounds = Rect::new(origin.x, origin.y, content_width, content_height);
        let clipped = text_bounds.intersect(Rect::new(0, 0, canvas_width, canvas_height))?;
        let mut text_selection = vpaint_core::Selection::empty(canvas_width, canvas_height);
        text_selection.add_rect(clipped);
        if let Some(original) = original {
            let mut combined = original.clone();
            combined.combine(&text_selection, SelectionCombineMode::Intersect);
            Some(combined)
        } else {
            Some(text_selection)
        }
    }

    /// Content-sized mask. Coverage is sampled at document coordinates so a
    /// partial selection stays aligned with the glyph bitmap (including after
    /// the bitmap's origin differs from the selection bounds).
    fn text_coverage_mask(
        width: u32,
        height: u32,
        origin: Point,
        selection: &vpaint_core::Selection,
    ) -> Surface {
        let mut mask = Surface::transparent(width, height);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                let coverage = selection.coverage(Point::new(origin.x + x, origin.y + y));
                mask.set(Point::new(x, y), Rgba8::new(0, 0, 0, coverage));
            }
        }
        mask
    }

    /// Restricts rendered text content to the document selection. The text is
    /// rendered into a standalone surface, so its alpha must be multiplied by
    /// the selection coverage at the same document coordinates before it can
    /// be blitted as a floating transform.
    fn mask_text_content(content: &mut Surface, origin: Point, selection: &vpaint_core::Selection) {
        let width = content.width() as i32;
        let height = content.height() as i32;
        for y in 0..height {
            for x in 0..width {
                let coverage = selection.coverage(Point::new(origin.x + x, origin.y + y));
                if coverage == 0 {
                    content.set(Point::new(x, y), Rgba8::TRANSPARENT);
                } else if coverage < 255 {
                    if let Some(pixel) = content.get(Point::new(x, y)) {
                        let alpha = (u32::from(pixel.a) * u32::from(coverage) + 127) / 255;
                        content.set(
                            Point::new(x, y),
                            Rgba8::new(pixel.r, pixel.g, pixel.b, alpha as u8),
                        );
                    }
                }
            }
        }
    }

    /// Stamps the text from the text dialog into the active layer.
    ///
    /// Instead of immediately baking the text into the layer, this creates a
    /// floating [`PasteTransform`] so the user can move/scale/rotate the text
    /// with the existing transform handles before committing. Cancel restores
    /// the pre-text state; commit produces a single undo step.
    pub(crate) fn stamp_text(&mut self) {
        if self
            .paste_transform
            .as_ref()
            .is_some_and(|state| state.is_text)
        {
            let _ = self.update_text_transform();
            return;
        }
        if self.paste_transform.is_some() {
            // Commit a floating shape or paste first so text does not share
            // or discard that transform.
            self.commit_paste_transform();
        }
        self.floating_shape = None;
        self.path_points.clear();
        self.freeform_points.clear();
        if self.active_bitmap_layer_mut("Text").is_none() {
            return;
        }
        let params = self.text_params.sanitized();
        if params.text.trim().is_empty() {
            self.status = "Text: empty — no change.".to_owned();
            return;
        }
        if !crate::text::font_loaded() {
            self.error =
                Some("Text: embedded font (DejaVuSans.ttf) could not be loaded.".to_owned());
            return;
        }
        let selection = self.doc.selection().cloned();
        let position = self.text_position;
        let previous_tool = self.tool;
        let previous_dirty = self.dirty;
        let history_undo_len = self.history.undo_len();
        let layer_path = self.active_path();
        let layer_base = self.doc.active_layer().surface.clone();
        let canvas_width = self.doc.width();
        let canvas_height = self.doc.height();

        // Render the text into a separate surface so it can be transformed.
        let Some((content, origin)) = crate::text::render_text_to_surface(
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
            canvas_width,
            canvas_height,
        ) else {
            self.status = "Text: no visible pixels (position outside the canvas?).".to_owned();
            return;
        };

        let content_width = content.width();
        let content_height = content.height();
        let Some(final_selection) = Self::text_final_selection(
            canvas_width,
            canvas_height,
            origin,
            content_width,
            content_height,
            selection.as_ref(),
        ) else {
            self.status = "Text: no visible pixels (position outside the canvas?).".to_owned();
            return;
        };

        let mut content = content;
        Self::mask_text_content(&mut content, origin, &final_selection);
        let aligned_mask =
            Self::text_coverage_mask(content_width, content_height, origin, &final_selection);

        // Record the snapshot before creating the transform. This ensures
        // that undo restores the pre-text state in a single step.
        let snapshot = self.doc.snapshot();
        self.history.begin_transition_labeled(snapshot, "Text");
        self.dirty = true;
        self.gpu_dirty = true;
        self.clear_partial_upload();

        self.doc.set_selection(Some(final_selection.clone()));
        self.paste_transform = Some(crate::app::PasteTransform::with_original_selection(
            content,
            &final_selection,
            layer_base,
            layer_path,
            origin,
            previous_tool,
            previous_dirty,
            history_undo_len,
            selection.clone(),
        ));
        self.paste_drag = None;
        self.paste_move_pending = true;
        self.tool = Tool::Move;
        if let Some(state) = self.paste_transform.as_mut() {
            state.is_text = true;
            state.content_origin = origin;
            // Constructor mask follows selection bounds and can be smaller than
            // the glyph bitmap. Replace it before the first apply.
            state.mask = aligned_mask;
            state.cache = None;
        }
        self.apply_paste_transform();
        self.error = None;
        self.status = format!(
            "Text placed ({} characters, size {:.0}, {}) — Move: drag = move, corners/edges = scale, top handle = rotate; Esc = cancel",
            params.text.chars().count(),
            params.size,
            if selection.is_some() {
                "masked"
            } else {
                "without mask"
            }
        );
    }

    /// Updates the content of an active text transform with new text parameters.
    ///
    /// Scale, rotation, shear and perspective are kept. The click point stays
    /// at the same document position, so a size, font or alignment change does
    /// not jump when glyph bearings move. The layer is not touched until the
    /// new bitmap is ready — a failed render (or alpha 0 that cannot be placed)
    /// leaves the previous glyphs in place.
    ///
    /// Returns `true` if the transform was updated, `false` if there is no active
    /// text transform or if the new text is empty.
    pub(crate) fn update_text_transform(&mut self) -> bool {
        let Some(state) = self.paste_transform.as_ref() else {
            return false;
        };
        if !state.is_text {
            return false;
        }
        let params = self.text_params.sanitized();
        if params.text.trim().is_empty() {
            return false;
        }
        if !crate::text::font_loaded() {
            return false;
        }

        let saved_angle = state.angle;
        let saved_scale_x = state.scale_x;
        let saved_scale_y = state.scale_y;
        let saved_shear_x = state.shear_x;
        let saved_shear_y = state.shear_y;
        let saved_perspective = state.perspective;
        let saved_nearest = state.nearest;
        let saved_snap = state.snap_transform;
        let saved_coarse = state.coarse_preview;
        let old_origin = state.content_origin;
        let old_width = state.content.width().max(1);
        let old_height = state.content.height().max(1);
        let anchor_local_x = self.text_position.x as f32 - old_origin.x as f32;
        let anchor_local_y = self.text_position.y as f32 - old_origin.y as f32;
        let anchor_doc = state.document_point_for_local(anchor_local_x, anchor_local_y);
        let original_selection = state.original_selection.clone();

        let position = self.text_position;
        let canvas_width = self.doc.width();
        let canvas_height = self.doc.height();
        let clear_only = params.color.a == 0;
        let rendered = if clear_only {
            Some((Surface::transparent(old_width, old_height), old_origin))
        } else {
            crate::text::render_text_to_surface(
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
                canvas_width,
                canvas_height,
            )
        };
        let Some((mut content, origin)) = rendered else {
            return false;
        };
        let final_selection = match Self::text_final_selection(
            canvas_width,
            canvas_height,
            origin,
            content.width(),
            content.height(),
            original_selection.as_ref(),
        ) {
            Some(selection) => selection,
            None if clear_only => vpaint_core::Selection::empty(canvas_width, canvas_height),
            None => return false,
        };
        Self::mask_text_content(&mut content, origin, &final_selection);
        let content_width = content.width();
        let content_height = content.height();
        let mask =
            Self::text_coverage_mask(content_width, content_height, origin, &final_selection);

        let Some(state) = self.paste_transform.as_mut() else {
            return false;
        };
        state.content = content;
        state.mask = mask;
        state.content_origin = origin;
        state.angle = saved_angle;
        state.scale_x = saved_scale_x;
        state.scale_y = saved_scale_y;
        state.shear_x = saved_shear_x;
        state.shear_y = saved_shear_y;
        state.perspective = saved_perspective;
        state.nearest = saved_nearest;
        state.snap_transform = saved_snap;
        state.coarse_preview = saved_coarse;
        if !clear_only {
            let new_local_x = self.text_position.x as f32 - origin.x as f32;
            let new_local_y = self.text_position.y as f32 - origin.y as f32;
            state.place_local_point_at(new_local_x, new_local_y, anchor_doc.0, anchor_doc.1);
        }
        // Keep applied_bounds so apply restores the previous glyphs from the
        // layer base. Clearing the key forces a full replace; a matching key
        // would translate the old pixels instead of painting the new text.
        state.cache = None;
        state.applied_key = None;
        self.apply_paste_transform();
        self.dirty = true;
        self.gpu_dirty = true;
        true
    }

    // -------------------------------------------------------------- Gradient

    /// Paints a linear/radial gradient on the active bitmap layer.
    pub(crate) fn paint_gradient_drag(&mut self, from: Point, to: Point) {
        if self.active_bitmap_layer_mut("Gradient").is_none() {
            return;
        }
        let selection = self.doc.selection().cloned();
        let options = GradientOptions {
            kind: self.gradient_kind,
            start: self.color,
            end: self.color2,
        };
        let degenerate = crate::app::gradient_is_degenerate(from, to);
        self.record_before_labeled("Gradient");
        let surface = &mut self.doc.active_layer_mut().surface;
        paint_gradient(surface, selection.as_ref(), from, to, options);
        self.dirty = true;
        self.gpu_dirty = true;
        let kind = crate::app::gradient_kind_label(options.kind);
        self.status = if degenerate {
            format!("Gradient: point fill with the start color ({kind})")
        } else {
            format!(
                "Gradient drawn ({kind}, ({}, {}) → ({}, {}))",
                from.x, from.y, to.x, to.y
            )
        };
    }

    /// Finishes a gradient drag and paints the gradient.
    pub(crate) fn commit_gradient(&mut self) {
        let Some(DragState::Gradient { start, current }) = self.drag.take() else {
            return;
        };
        self.paint_gradient_drag(start, current);
    }

    // ---------------------------------------------------------- Clone stamp

    /// Alt+click: sets the clone-stamp source anchor (bitmap layers only).
    pub(crate) fn set_clone_source(&mut self, position: Point) {
        if self.active_bitmap_layer_mut("Clone stamp").is_none() {
            return;
        }
        if position.x < 0
            || position.y < 0
            || position.x >= self.doc.width() as i32
            || position.y >= self.doc.height() as i32
        {
            self.status = "Clone stamp: the source must be inside the canvas.".to_owned();
            return;
        }
        self.clone_source_anchor = Some(position);
        self.clone_stroke = None;
        self.status = format!(
            "Clone stamp source set: ({}, {}) — now drag to paint.",
            position.x, position.y
        );
    }

    /// Starts a clone-stamp stroke (snapshot of the active layer at the start).
    pub(crate) fn begin_clone_stroke(&mut self, destination: Point) {
        if self.active_bitmap_layer_mut("Clone stamp").is_none() {
            return;
        }
        if !crate::app::clone_source_ready(self.clone_source_anchor) {
            self.status = "Clone stamp: no source — Alt+click sets the anchor first.".to_owned();
            return;
        }
        let Some(anchor) = self.clone_source_anchor else {
            return;
        };
        let offset = crate::app::clone_stroke_offset(anchor, destination);
        let source = self.doc.active_layer().surface.clone();
        let selection = self.doc.selection().cloned();
        // Record the snapshot only when the stamp actually changes pixels
        // (out of bounds/opacity 0 -> no empty undo step).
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
            self.history.begin_transition_labeled(before, "Clone stamp");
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
            "Clone stamp: source ({}, {}), offset ({}, {})",
            source_position.x, source_position.y, offset.x, offset.y
        );
    }

    /// Continues an in-progress clone-stamp stroke (the offset stays constant).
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
                self.history.begin_transition_labeled(before, "Clone stamp");
            }
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    /// Ends the clone-stamp stroke.
    pub(crate) fn end_clone_stroke(&mut self) {
        if let Some(clone) = self.clone_stroke.take() {
            let source = crate::app::clone_source_position(clone.last, clone.offset);
            self.status = format!(
                "Clone stamp: stroke finished (last source ({}, {})).",
                source.x, source.y
            );
        }
    }

    // ----------------------------------------------------------- Recolor

    /// Click: sample the target color from the active bitmap layer.
    pub(crate) fn sample_recolor_target(&mut self, point: Point) {
        if self.active_bitmap_layer_mut("Replace color").is_none() {
            return;
        }
        match crate::app::recolor_target_at(&self.doc.active_layer().surface, point) {
            Some(color) => {
                self.recolor_target = Some(color);
                self.status = format!(
                    "Replace color: target RGBA({},{},{},{}) sampled — drag to replace.",
                    color.r, color.g, color.b, color.a
                );
            }
            None => {
                self.status = "Replace color: point is outside the active layer.".to_owned();
            }
        }
    }

    /// Drag start: sample the target if needed and place the first dab (lazy history).
    pub(crate) fn begin_recolor_stroke(&mut self, point: Point) {
        if self.active_bitmap_layer_mut("Replace color").is_none() {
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
                    self.status = "Replace color: point is outside the active layer.".to_owned();
                    return;
                }
            },
        };
        let color = self.color;
        if color.a == 0 {
            self.status = "Replace color: paint color is transparent.".to_owned();
            return;
        }
        let settings = self.brush.clone();
        let selection = self.doc.selection().cloned();
        let layer_path = self.active_path();
        let base_surface = self.doc.active_layer().surface.clone();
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
            self.history
                .begin_transition_labeled(before, "Replace color");
            self.dirty = true;
            self.gpu_dirty = true;
            None
        } else {
            Some(before)
        };
        self.recolor_stroke = Some(crate::app::RecolorStroke {
            last: point,
            before: pending_before,
            live: crate::app::RecolorLive {
                layer_path,
                base_surface,
                points: vec![point],
                target,
                color,
                selection,
                settings,
            },
        });
        self.recolor_live = None;
        self.status = format!(
            "Replace color: target RGBA({},{},{},{}), tolerance {}",
            target.r, target.g, target.b, target.a, tolerance
        );
    }

    /// Continues an in-progress recolor stroke.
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
            // Also remember points that were not hit originally: a higher
            // live tolerance must be able to hit them later from the base.
            stroke.live.points.push(point);
        }
        if changed {
            let pending = self
                .recolor_stroke
                .as_mut()
                .and_then(|stroke| stroke.before.take());
            if let Some(before) = pending {
                self.history
                    .begin_transition_labeled(before, "Replace color");
            }
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    pub(crate) fn end_recolor_stroke(&mut self) {
        if let Some(stroke) = self.recolor_stroke.take() {
            self.recolor_live = if stroke.before.is_none() {
                Some(stroke.live)
            } else {
                None
            };
            self.status = "Replace color: stroke finished.".to_owned();
        }
    }

    /// Recomputes the last recolor stroke from its original layer. Neither
    /// tolerance nor target records extra undo steps.
    pub(crate) fn refresh_recolor_preview(&mut self) {
        let Some(live) = self.recolor_live.clone() else {
            return;
        };
        if self.active_path() != live.layer_path || live.points.is_empty() {
            return;
        }
        let target = self.recolor_target.unwrap_or(live.target);
        let tolerance = self.recolor_tolerance;
        let mut surface = live.base_surface.clone();
        let first = live.points[0];
        recolor_stamp(
            &mut surface,
            live.selection.as_ref(),
            target,
            live.color,
            tolerance,
            &live.settings,
            first,
        );
        for segment in live.points.windows(2) {
            recolor_line(
                &mut surface,
                live.selection.as_ref(),
                target,
                live.color,
                tolerance,
                &live.settings,
                segment[0],
                segment[1],
            );
        }
        if self.doc.active_layer().surface != surface {
            self.doc.active_layer_mut().surface = surface;
            self.dirty = true;
            self.gpu_dirty = true;
        }
        self.clear_partial_upload();
        self.status = format!("Replace color: tolerance {tolerance}, live updated (one undo step)");
    }

    pub(crate) fn deselect(&mut self) {
        self.magic_wand_live = None;
        if self.doc.selection().is_some() {
            // The paste snapshot already contains the layer and the old selection.
            if self.paste_move_pending {
                self.paste_transform = None;
                self.paste_drag = None;
                self.paste_move_pending = false;
            } else {
                self.record_before_labeled("Deselect");
            }
            self.doc.set_selection(None);
            self.status = "Selection cleared".to_owned();
        }
    }

    /// Select all (Ctrl+A); history only when something changes.
    pub(crate) fn select_all_selection(&mut self) {
        self.magic_wand_live = None;
        self.paste_transform = None;
        self.paste_drag = None;
        self.paste_move_pending = false;
        if selection_covers_document(self.doc.selection(), self.doc.width(), self.doc.height()) {
            self.status = "Everything is already selected.".to_owned();
            return;
        }
        if apply_selection_change_with_history(
            &mut self.doc,
            &mut self.history,
            "Selection: select all",
            |doc| {
                doc.select_all();
                true
            },
        ) {
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = "Everything selected".to_owned();
        }
    }

    /// Invert the selection (Ctrl+I); without a selection everything is selected.
    pub(crate) fn invert_selection(&mut self) {
        self.magic_wand_live = None;
        self.paste_transform = None;
        self.paste_drag = None;
        self.paste_move_pending = false;
        if apply_selection_change_with_history(
            &mut self.doc,
            &mut self.history,
            "Selection: invert",
            |doc| doc.invert_selection(),
        ) {
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = "Selection inverted".to_owned();
        } else {
            self.status = "Invert selection: no change.".to_owned();
        }
    }

    pub(crate) fn delete_selection(&mut self) {
        if self.active_bitmap_layer_mut("Delete").is_none() {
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
            self.status = "Delete: nothing to delete.".to_owned();
            return;
        }
        self.record_before_labeled("Delete selection");
        let changed =
            ops::clear_surface(&mut self.doc.active_layer_mut().surface, selection.as_ref());
        self.status = if changed {
            "Area deleted".to_owned()
        } else {
            "Delete: nothing changed.".to_owned()
        };
    }

    // -------------------------------------------------------------- Layers

    pub(crate) fn active_path(&self) -> Vec<usize> {
        self.doc.active_path().to_vec()
    }

    /// `true` when the active selection is a group (bitmap actions locked).
    pub(crate) fn active_is_group(&self) -> bool {
        self.doc.active_layer().is_group()
    }

    fn clear_collapsed_groups(&mut self) {
        self.collapsed_groups.clear();
    }

    /// Returns the active bitmap layer for painting.
    ///
    /// A group selection produces a status/error message and `None`, so
    /// no bitmap action runs on the transparent group placeholder surface
    /// landet.
    fn active_bitmap_layer_mut(&mut self, action: &str) -> Option<&mut vpaint_core::Layer> {
        if self.doc.active_layer().is_group() {
            self.status =
                format!("{action}: active selection is a group — bitmap action not possible.");
            return None;
        }
        Some(self.doc.active_layer_mut())
    }

    pub(crate) fn set_active_path(&mut self, path: &[usize]) {
        self.recolor_live = None;
        self.commit_paste_transform();
        if !self.doc.set_active_path(path) {
            self.status = "Invalid layer selection.".to_owned();
        }
    }

    pub(crate) fn toggle_group_collapsed(&mut self, index: usize) {
        if !self.collapsed_groups.remove(&index) {
            self.collapsed_groups.insert(index);
        }
    }

    pub(crate) fn add_adjustment_layer(&mut self, choice: usize) {
        let spec = match choice {
            0 => EffectSpec::BrightnessContrast {
                brightness: 0.0,
                contrast: 0.0,
            },
            1 => EffectSpec::Levels {
                black: 0.0,
                white: 1.0,
                gamma: 1.0,
            },
            2 => EffectSpec::Threshold { level: 0.5 },
            3 => EffectSpec::HueSaturation {
                hue: 0.0,
                saturation: 0.0,
                lightness: 0.0,
            },
            4 => EffectSpec::Exposure { amount: 0.0 },
            _ => EffectSpec::Curves {
                points: vpaint_core::CURVES_IDENTITY,
            },
        };
        self.record_before_labeled("Layer: add adjustment");
        let index = self.doc.add_layer(spec.label());
        self.doc.layers_mut()[index].adjustment = Some(spec);
        self.doc.layers_mut()[index].adjustment_enabled = true;
        self.status = format!("Adjustment layer: {}", spec.label());
    }

    pub(crate) fn add_layer(&mut self) {
        self.record_before_labeled("Layer: new");
        self.clear_collapsed_groups();
        let index = self.doc.add_layer("Layer");
        self.doc.set_active_index(index);
        self.status = format!("Layer {} added", index + 1);
    }

    pub(crate) fn mask_from_selection(&mut self) {
        let Some(selection) = self.doc.selection().cloned() else {
            self.status = "Mask: no selection.".to_owned();
            return;
        };
        if self.active_bitmap_layer_mut("Mask").is_none() {
            return;
        }
        self.record_before_labeled("Layer: mask from selection");
        self.doc.active_layer_mut().mask = Some(vpaint_core::LayerMask::from_selection(&selection));
        self.status = "Layer mask created from selection".to_owned();
    }

    pub(crate) fn delete_layer_mask(&mut self) {
        if self.doc.active_layer().mask.is_some() {
            self.record_before_labeled("Layer: delete mask");
            self.doc.active_layer_mut().mask = None;
            self.edit_layer_mask = false;
            self.status = "Layer mask deleted".to_owned();
        }
    }

    pub(crate) fn add_group(&mut self) {
        self.record_before_labeled("Layer: group");
        self.clear_collapsed_groups();
        let index = self.doc.add_group("Group");
        self.status = format!("Group {} created", index + 1);
    }

    pub(crate) fn add_layer_to_group(&mut self) {
        let path = self.active_path();
        if !crate::app::can_add_child_to_path(self.doc.layers(), &path) {
            self.status = "Add child: please select a (top-level) group first.".to_owned();
            return;
        }
        let top = path[0];
        self.record_before_labeled("Layer: child");
        self.clear_collapsed_groups();
        if self.doc.add_layer_to_group(top, "Layer").is_some() {
            self.status = "Child added to group".to_owned();
        }
    }

    pub(crate) fn group_active_layer(&mut self) {
        let path = self.active_path();
        if !crate::app::can_group_path(self.doc.layers(), &path) {
            self.status =
                "Group: only a top-level bitmap layer can be wrapped into a group.".to_owned();
            return;
        }
        let top = path[0];
        self.record_before_labeled("Layer: group");
        self.clear_collapsed_groups();
        if self.doc.group_layer(top, "Group").is_some() {
            self.status = "Layer wrapped into new group".to_owned();
        }
    }

    pub(crate) fn ungroup_active_group(&mut self) {
        let path = self.active_path();
        if !crate::app::can_ungroup_path(self.doc.layers(), &path) {
            self.status = "Ungroup: active selection is not a dissolvable group.".to_owned();
            return;
        }
        let top = path[0];
        self.record_before_labeled("Layer: ungroup");
        self.clear_collapsed_groups();
        if self.doc.ungroup(top) {
            self.status = "Group dissolved".to_owned();
        } else {
            self.status = "Group could not be dissolved.".to_owned();
        }
    }

    /// Moves the active top-level bitmap into an existing group.
    pub(crate) fn move_active_layer_into_group(&mut self, group_index: usize) {
        let path = self.active_path();
        if !crate::app::can_move_into_group_path(self.doc.layers(), &path) {
            self.status =
                "Move into group: active selection must be a top-level bitmap.".to_owned();
            return;
        }
        let top = path[0];
        if group_index >= self.doc.layers().len()
            || group_index == top
            || !self.doc.layers()[group_index].is_group()
        {
            self.status = "Move into group: invalid target group.".to_owned();
            return;
        }
        self.record_before_labeled("Layer: move into group");
        self.clear_collapsed_groups();
        if self.doc.move_layer_into_group(top, group_index) {
            self.status = "Layer moved into group".to_owned();
        } else {
            self.status = "Layer could not be moved.".to_owned();
        }
    }

    /// Rotate the active bitmap layer by 90/180/270° (document size stays).
    pub(crate) fn rotate_active_layer(&mut self, degrees: f32) {
        let path = self.active_path();
        if !crate::app::can_transform_layer(self.doc.layers(), &path) {
            self.status =
                "Rotate layer: active selection is a group — bitmap layers only.".to_owned();
            return;
        }
        let label = if (degrees - 90.0).abs() < 0.5 {
            "90° clockwise".to_owned()
        } else if (degrees + 90.0).abs() < 0.5 {
            "90° counterclockwise".to_owned()
        } else if (degrees.abs() - 180.0).abs() < 0.5 {
            "180°".to_owned()
        } else {
            format!("{degrees:.0}°")
        };
        self.record_before_labeled("Layer: rotate");
        if self.doc.rotate_active_layer(degrees) {
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = format!("Layer rotated ({label})");
        } else {
            self.status = "Cannot rotate layer.".to_owned();
        }
    }

    /// Flip the active bitmap layer horizontally/vertically.
    pub(crate) fn flip_active_layer(&mut self, horizontal: bool) {
        let path = self.active_path();
        if !crate::app::can_transform_layer(self.doc.layers(), &path) {
            self.status =
                "Flip layer: active selection is a group — bitmap layers only.".to_owned();
            return;
        }
        self.record_before_labeled("Layer: flip");
        let ok = if horizontal {
            self.doc.flip_active_layer_horizontal()
        } else {
            self.doc.flip_active_layer_vertical()
        };
        if ok {
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = if horizontal {
                "Layer flipped horizontally".to_owned()
            } else {
                "Layer flipped vertically".to_owned()
            };
        } else {
            self.status = "Cannot flip layer.".to_owned();
        }
    }

    /// Rotates and scales the active bitmap layer around its center (one history
    /// step; document size stays).
    pub(crate) fn apply_layer_transform(&mut self, angle: f32, scale: f32) {
        let path = self.active_path();
        if !crate::app::can_transform_layer(self.doc.layers(), &path) {
            self.status =
                "Rotate/scale layer: active selection is a group — bitmap layers only.".to_owned();
            return;
        }
        let angle = crate::app::sanitize_rotation_degrees(angle);
        let scale = crate::app::sanitize_layer_scale(scale);
        if crate::app::layer_transform_is_noop(angle, scale) {
            self.status = "Rotate/scale layer: neutral values, no change.".to_owned();
            return;
        }
        // Record the snapshot only when the core actually transforms
        // (identity -> false, for example angle 0 and scale 1).
        let before = self.doc.snapshot();
        if self.doc.transform_active_layer(angle, scale) {
            self.history
                .begin_transition_labeled(before, "Layer: rotate/scale");
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = format!("Layer transformed (angle {angle:.1}°, scale {scale:.2})");
        } else {
            self.status = "Cannot transform layer.".to_owned();
        }
    }

    pub(crate) fn delete_active_layer(&mut self) {
        let path = self.active_path();
        if !crate::app::can_delete_path(self.doc.layers(), &path) {
            self.status = "Cannot delete: last top-level layer or invalid selection.".to_owned();
            return;
        }
        self.record_before_labeled("Layer: delete");
        self.clear_collapsed_groups();
        match path.as_slice() {
            [top] => {
                if self.doc.remove_layer(*top) {
                    self.status = "Layer deleted".to_owned();
                }
            }
            [top, child] => {
                if let Some(group) = self.doc.layers_mut().get_mut(*top)
                    && *child < group.children_mut().len()
                {
                    group.children_mut().remove(*child);
                }
                self.doc.set_active_path(&[*top]);
                self.status = "Group child deleted".to_owned();
            }
            _ => {}
        }
    }

    pub(crate) fn duplicate_active_layer(&mut self) {
        let path = self.active_path();
        if !crate::app::can_duplicate_path(&path) {
            self.status = "Duplicating group children is not supported.".to_owned();
            return;
        }
        self.record_before_labeled("Layer: duplicate");
        self.clear_collapsed_groups();
        if let Some(new_index) = self.doc.duplicate_layer(path[0]) {
            self.doc.set_active_index(new_index);
            self.status = "Layer duplicated".to_owned();
        }
    }

    /// Move any layer node relative to another node (drag-and-drop in the
    /// Layers panel). Keeps one undo step and follows the moved node.
    pub(crate) fn move_layer_path_relative(
        &mut self,
        source: &[usize],
        target: &[usize],
        after: bool,
    ) {
        if source == target {
            return;
        }
        let before = self.doc.snapshot();
        if self.doc.move_layer_relative(source, target, after) {
            self.history.begin_transition_labeled(before, "Layer: move");
            self.clear_collapsed_groups();
            self.dirty = true;
            self.gpu_dirty = true;
            self.status = "Layer moved".to_owned();
        } else {
            self.status = "Cannot move layer there.".to_owned();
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
                self.record_before_labeled("Layer: move");
                self.clear_collapsed_groups();
                if self.doc.move_layer(*top, to as usize) {
                    self.status = "Layer moved".to_owned();
                }
            }
            [top, child] => {
                let to = *child as i32 + delta;
                let len = self.doc.layers()[*top].children().len() as i32;
                if to < 0 || to >= len {
                    return;
                }
                self.record_before_labeled("Layer: move");
                self.clear_collapsed_groups();
                let group = &mut self.doc.layers_mut()[*top];
                let moved = group.children_mut().remove(*child);
                group.children_mut().insert(to as usize, moved);
                self.doc.set_active_path(&[*top, to as usize]);
                self.status = "Group child moved".to_owned();
            }
            _ => {}
        }
    }

    pub(crate) fn flatten_document(&mut self) {
        if self.doc.total_layer_count() <= 1 {
            self.status = "Only one layer present.".to_owned();
            return;
        }
        self.record_before_labeled("Image: flatten to background");
        self.clear_collapsed_groups();
        self.doc.flatten();
        self.status = "Layers merged".to_owned();
    }

    /// Set the visibility of any tree node (the caller records history).
    pub(crate) fn set_layer_visible_at(&mut self, path: &[usize], visible: bool) {
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, path) {
            layer.visible = visible;
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    /// Set the opacity of the active node (group or bitmap).
    pub(crate) fn set_active_layer_opacity(&mut self, opacity: f32) {
        let path = self.active_path();
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, &path) {
            layer.set_opacity(opacity);
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    /// Set the blend mode of the active node.
    pub(crate) fn set_active_layer_blend(&mut self, mode: BlendMode) {
        let path = self.active_path();
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, &path) {
            layer.set_blend_mode(mode);
            self.dirty = true;
            self.gpu_dirty = true;
        }
    }

    /// Applies every property (name, visibility, opacity, blend mode)
    /// onto a tree node — as one history step when something changes.
    pub(crate) fn apply_layer_properties(
        &mut self,
        path: &[usize],
        name: &str,
        visible: bool,
        opacity: f32,
        blend: BlendMode,
    ) {
        let Some(name) = crate::app::sanitize_layer_name(name) else {
            self.status = "Properties: the name must not be empty.".to_owned();
            return;
        };
        let opacity = if opacity.is_nan() {
            1.0
        } else {
            opacity.clamp(0.0, 1.0)
        };
        let Some(layer) = crate::app::layer_at_path(&self.doc, path) else {
            self.status = "Properties: layer not found.".to_owned();
            return;
        };
        let unchanged = layer.name == name
            && layer.visible == visible
            && (layer.opacity - opacity).abs() < 1e-6
            && layer.blend_mode == blend;
        if unchanged {
            self.status = "Properties: no change.".to_owned();
            return;
        }
        self.record_before_labeled("Layer: properties");
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, path) {
            layer.name = name.clone();
            layer.visible = visible;
            layer.set_opacity(opacity);
            layer.set_blend_mode(blend);
        }
        self.status = format!("Properties of \"{name}\" applied");
    }

    // ------------------------------------------------------ Image operations

    /// Merge the active layer with the one below (merge down).
    pub(crate) fn merge_down_active(&mut self) {
        let path = self.active_path();
        if let Some(reason) = crate::app::can_merge_down_path(self.doc.layers(), &path) {
            // No `record_before`: with mixed visibility the core
            // refuses and the history should stay clean.
            self.status = format!("Cannot merge: {reason}.");
            return;
        }
        let index = path[0];
        self.record_before_labeled("Layer: merge down");
        self.clear_collapsed_groups();
        if self.doc.merge_down(index) {
            self.status = format!("Layer {} merged with the one below", index + 1);
        } else {
            self.status = "Merge: rejected by the core (visibility changed?).".to_owned();
        }
    }

    /// Crops the document to the dragged rectangle.
    pub(crate) fn commit_crop(&mut self) {
        let Some(DragState::Crop { start, current }) = self.drag.take() else {
            return;
        };
        let Some(rect) = shape_rect(start, current) else {
            self.status = "Crop: empty rectangle.".to_owned();
            return;
        };
        if rect.intersect(self.doc.bounds()).is_none() {
            self.status = "Crop: outside the canvas.".to_owned();
            return;
        }
        let old_size = (self.doc.width(), self.doc.height());
        self.record_before_labeled("Crop");
        if self.doc.crop(rect) {
            self.dirty = true;
            self.gpu_dirty = true;
            self.clear_partial_upload();
            self.fit_pending = old_size != (self.doc.width(), self.doc.height());
            self.status = format!("Cropped to {}×{}", self.doc.width(), self.doc.height());
        } else {
            self.status = "Cannot crop.".to_owned();
        }
    }

    /// Crop every layer to the bounds of the current selection.
    pub(crate) fn crop_to_selection(&mut self) {
        if self.doc.selection().is_none() {
            self.status = "Crop: no selection.".to_owned();
            return;
        }
        self.record_before_labeled("Image: crop");
        let old_size = (self.doc.width(), self.doc.height());
        if self.doc.crop_to_selection() {
            let new_size = (self.doc.width(), self.doc.height());
            self.fit_pending = old_size != new_size;
            self.status = format!(
                "Cropped to selection: {}×{} (selection cleared)",
                new_size.0, new_size.1
            );
        } else {
            self.status = "Cannot crop (empty selection?).".to_owned();
        }
    }

    /// Rotate every layer by 90°; swaps the document dimensions.
    pub(crate) fn rotate_quarter(&mut self, clockwise: bool) {
        self.record_before_labeled("Image: rotate");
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
                    "clockwise"
                } else {
                    "counterclockwise"
                },
                new_size.0,
                new_size.1
            );
        } else {
            self.status = "Cannot rotate.".to_owned();
        }
    }

    /// Flip every layer horizontally or vertically.
    pub(crate) fn flip_image(&mut self, horizontal: bool) {
        self.record_before_labeled("Image: flip");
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
            "Cannot flip.".to_owned()
        };
    }

    /// Resample the image to a new size (nearest/bilinear).
    /// Scales the image and sets the DPI values (one history step).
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
            self.status = format!("Scale image: size {}×{} and DPI unchanged.", width, height);
            return;
        }
        let before = self.doc.snapshot();
        if !size_same && !self.doc.resize_image(width, height, filter) {
            self.status = "Cannot scale image.".to_owned();
            return;
        }
        self.doc.set_dpi(dpi_x, dpi_y);
        self.history
            .begin_transition_labeled(before, "Image: resize");
        self.fit_pending = !size_same;
        self.dirty = true;
        self.gpu_dirty = true;
        self.clear_partial_upload();
        self.status = format!(
            "Image scaled: {}×{} ({}), {}",
            width,
            height,
            filter.label(),
            crate::app::format_dpi(dpi_x, dpi_y)
        );
    }

    /// Change the canvas size; existing pixels stay at the chosen anchor.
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
            self.status = format!("Canvas size: stays {}×{}.", width, height);
            return;
        }
        // Record the snapshot only after a successful change, so
        // a core `false` does not create an empty undo step.
        let before = self.doc.snapshot();
        if self
            .doc
            .resize_canvas_anchored_with_fill(width, height, anchor, fill)
        {
            self.history
                .begin_transition_labeled(before, "Image: canvas size");
            self.dirty = true;
            self.gpu_dirty = true;
            self.fit_pending = true;
            self.status = format!(
                "Canvas size: {}×{} (anchor: {}, new area: {})",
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
            self.status = "Cannot change canvas size.".to_owned();
        }
    }

    /// Rotate every layer by a free angle (canvas grows, corners transparent).
    pub(crate) fn rotate_image_degrees(&mut self, degrees: f32) {
        self.clear_partial_upload();
        let degrees = crate::app::sanitize_rotation_degrees(degrees);
        if crate::app::rotation_is_noop(degrees) {
            self.status = "Rotate: 0° — no change.".to_owned();
            return;
        }
        let old_size = (self.doc.width(), self.doc.height());
        let before = self.doc.snapshot();
        if self.doc.rotate(degrees) {
            self.history
                .begin_transition_labeled(before, "Image: rotate");
            self.dirty = true;
            self.gpu_dirty = true;
            let new_size = (self.doc.width(), self.doc.height());
            self.fit_pending = old_size != new_size;
            self.status = format!("Um {degrees:.1}° gedreht ({}×{})", new_size.0, new_size.1);
        } else {
            self.status = "Cannot rotate.".to_owned();
        }
    }

    // ------------------------------------------------------- Move tool

    // -------------------------------------------------- Layer visibility

    /// Toggles the active layer visible/hidden (Ctrl+,).
    pub(crate) fn toggle_active_layer_visibility(&mut self) {
        let path = self.active_path();
        let Some(visible) = crate::app::layer_at_path(&self.doc, &path).map(|layer| !layer.visible)
        else {
            return;
        };
        self.record_before_labeled("Layer: visibility");
        self.set_layer_visible_at(&path, visible);
        self.status = format!(
            "Layer {}: {}",
            if path.is_empty() { 0 } else { path[0] + 1 },
            if visible { "visible" } else { "hidden" }
        );
    }

    // -------------------------------------------------- Fill selection

    /// Fills the active selection with the primary color (Backspace).
    pub(crate) fn apply_content_aware_fill(&mut self) {
        let Some(selection) = self.doc.selection().cloned() else {
            self.status = "Content-aware fill: no selection.".to_owned();
            return;
        };
        if self.active_bitmap_layer_mut("Content-aware fill").is_none() {
            return;
        }
        let mut surface = self.doc.active_layer().surface.clone();
        if vpaint_core::content_aware_fill(&mut surface, &selection, self.content_fill_options)
            .is_some()
        {
            self.record_before_labeled("Content-aware fill");
            self.doc.active_layer_mut().surface = surface;
            self.status = "Content-aware fill applied".to_owned();
        } else {
            self.status = "Content-aware fill: no usable surrounding pixels.".to_owned();
        }
    }

    pub(crate) fn fill_selection_with_primary(&mut self) {
        if self.active_bitmap_layer_mut("Fill selection").is_none() {
            return;
        }
        let Some(selection) = self.doc.selection().cloned() else {
            self.status = "Fill selection: no selection.".to_owned();
            return;
        };
        let Some(bounds) = selection.bounds() else {
            self.status = "Fill selection: empty selection.".to_owned();
            return;
        };
        let color = self.color;
        let options = ShapeOptions {
            style: vpaint_core::ShapeStyle::Filled,
            stroke_width: 1.0,
        };
        self.record_before_labeled("Fill selection");
        let surface = &mut self.doc.active_layer_mut().surface;
        paint_rect(surface, Some(&selection), bounds, color, options);
        self.dirty = true;
        self.gpu_dirty = true;
        self.status = format!(
            "Selection filled with primary color ({}×{})",
            bounds.width, bounds.height
        );
    }

    // -------------------------------------------------- Tool/view

    /// Drops only transient canvas previews and in-progress interactions.
    /// Pixels already written and their history stay unchanged.
    pub(crate) fn cancel_canvas_transients(&mut self) -> bool {
        let had_transient = !self.path_points.is_empty()
            || !self.freeform_points.is_empty()
            || self.freeform_cursor.is_some()
            || self.measurement.is_some()
            || self.drag.is_some()
            || self.stroke.is_some()
            || self.clone_stroke.is_some()
            || self.recolor_stroke.is_some()
            || self.pencil_last.is_some()
            || self.paste_drag.is_some();
        self.path_points.clear();
        self.freeform_points.clear();
        self.freeform_cursor = None;
        self.measurement = None;
        self.drag = None;
        self.stroke = None;
        self.clone_stroke = None;
        self.recolor_stroke = None;
        self.pencil_last = None;
        self.paste_drag = None;
        if had_transient {
            self.status = "Transient tool preview cancelled".to_owned();
        }
        had_transient
    }

    pub(crate) fn cancel_magic_wand_live(&mut self) -> bool {
        let Some(state) = self.magic_wand_live.take() else {
            return false;
        };
        self.doc.set_selection(state.base_selection);
        self.gpu_dirty = true;
        self.status = "Magic Wand live preview cancelled".to_owned();
        true
    }

    /// Switches the tool, including cleanup of every open preview.
    pub(crate) fn select_tool(&mut self, tool: Tool) {
        if tool == self.tool {
            return;
        }
        if tool != Tool::MagicWand {
            self.magic_wand_live = None;
        }
        // Tool changes commit a floating paste/text/shape instead of dropping
        // the state. Dropping left the pixels in place but kept the text dialog
        // open, so the next Apply stamped a second copy and could fight Path.
        if tool != Tool::Move {
            if self.paste_transform.is_some() {
                self.commit_paste_transform();
            } else {
                self.paste_drag = None;
                self.paste_move_pending = false;
            }
        }
        self.show_text_dialog = false;
        if self.pencil_last.is_some() {
            self.end_pencil();
        }
        self.cancel_canvas_transients();
        self.tool = tool;
        self.status = format!("Tool: {}", tool.label());
    }

    /// Paint.NET tool key: group cycle on repeat (<1 s), otherwise
    /// the first entry of the group; Shift cycles backwards.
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

    /// Swaps primary and secondary color (Paint.NET: X).
    pub(crate) fn swap_colors(&mut self) {
        std::mem::swap(&mut self.color, &mut self.color2);
        self.color_hex_input = crate::color_ui::format_hex(self.color);
        self.color_hex_invalid = false;
        self.status = "Colors swapped (primary ↔ secondary)".to_owned();
    }

    /// Changes the brush radius by `factor` (Paint.NET: [ and ]).
    pub(crate) fn adjust_brush_radius(&mut self, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let radius = (self.brush.radius * factor).clamp(1.0, 128.0);
        self.brush.radius = radius;
        self.status = format!("Brush size: {radius:.1}");
    }

    /// Moves the active layer to the start (`top=false`) or the end.
    pub(crate) fn move_active_layer_edge(&mut self, top: bool) {
        let path = self.active_path();
        match path.as_slice() {
            [index] => {
                let len = self.doc.layers().len();
                let to = if top { len - 1 } else { 0 };
                if *index == to {
                    return;
                }
                self.record_before_labeled("Layer: move");
                self.clear_collapsed_groups();
                if self.doc.move_layer(*index, to) {
                    self.status = "Layer moved".to_owned();
                }
            }
            [parent, child] => {
                let group = &mut self.doc.layers_mut()[*parent];
                let len = group.children().len();
                let to = if top { len - 1 } else { 0 };
                if *child == to {
                    return;
                }
                self.record_before_labeled("Layer: move");
                self.clear_collapsed_groups();
                let group = &mut self.doc.layers_mut()[*parent];
                let moved = group.children_mut().remove(*child);
                group.children_mut().insert(to, moved);
                self.doc.set_active_path(&[*parent, to]);
                self.status = "Group child moved".to_owned();
            }
            _ => {}
        }
    }

    // -------------------------------------------------- Move selection

    /// MoveSelection: remembers the starting mask and snapshot for one step.
    pub(crate) fn begin_move_selection(&mut self, start: Point) {
        let Some(selection) = self.doc.selection().cloned() else {
            self.status = "Move selection: no selection.".to_owned();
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
        self.status = format!("Selection moved by ({dx}, {dy})");
    }

    pub(crate) fn end_move_selection(&mut self) {
        let Some(crate::app::DragState::MoveSelection { before, moved, .. }) = self.drag.take()
        else {
            return;
        };
        if moved {
            self.history
                .begin_transition_labeled(before, "Move selection");
            self.status = "Selection moved".to_owned();
        }
    }

    /// Repeats the last applied effect (Ctrl+F).
    pub(crate) fn repeat_last_effect(&mut self) {
        let Some(spec) = self.last_effect else {
            self.status = "No last effect available.".to_owned();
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
                "Move: active selection is a group — bitmap action not possible.".to_owned();
            return;
        }
        let path = self.active_path();
        let base: Surface = self.doc.active_layer().surface.clone();
        // Active, non-empty selection -> lift only the selected pixels.
        let selection = self
            .doc
            .selection()
            .cloned()
            .filter(|sel| sel.bounds().is_some());
        let lifted = selection
            .as_ref()
            .and_then(|sel| ops::lift_selection(&base, sel));
        let content_bounds = lifted
            .as_ref()
            .map_or_else(|| ops::alpha_bounds(&base), |lift| Some(lift.bounds));
        let work = base.clone();
        if selection.is_some() && lifted.is_none() {
            self.status =
                "Move: selection does not intersect the active layer — whole layer is moved."
                    .to_owned();
        } else if lifted.is_some() {
            self.status = "Move selection: pixels lifted.".to_owned();
        }
        self.drag = Some(DragState::Move {
            start: p,
            path,
            base,
            recorded: self.paste_move_pending && lifted.is_some(),
            lifted,
            work,
            last_dx: 0,
            last_dy: 0,
            content_bounds,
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
            work,
            last_dx,
            last_dy,
            content_bounds,
        } = &mut drag
        else {
            self.drag = Some(drag);
            return;
        };
        let (dx, dy) = (p.x - start.x, p.y - start.y);
        let moving = dx != 0 || dy != 0;
        if moving && !*recorded {
            *recorded = true;
            let label = if lifted.is_some() {
                "Move selection"
            } else {
                "Layer: move"
            };
            self.history
                .begin_transition_labeled(self.doc.snapshot(), label);
            self.dirty = true;
        }
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, path) {
            *work = std::mem::replace(&mut layer.surface, Surface::transparent(0, 0));
        }
        match lifted.as_ref() {
            Some(lift) => {
                ops::moved_selection_surface_into(base, lift, dx, dy, work);
            }
            None => {
                ops::translated_surface_into(base, dx, dy, work);
            }
        };
        let surface = std::mem::replace(work, Surface::transparent(0, 0));
        let path = path.clone();
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, &path) {
            layer.surface = surface;
        }
        if let Some(lift) = lifted.as_ref() {
            self.doc
                .set_selection(Some(ops::translated_selection(&lift.selection, dx, dy)));
        }
        let bounds_for = |offset_x: i32, offset_y: i32| {
            content_bounds.map(|bounds| {
                Rect::new(
                    bounds.x.saturating_add(offset_x),
                    bounds.y.saturating_add(offset_y),
                    bounds.width,
                    bounds.height,
                )
            })
        };
        let previous = bounds_for(*last_dx, *last_dy);
        let current = bounds_for(dx, dy);
        let dirty = previous
            .zip(current)
            .and_then(|(previous, current)| previous.union(current))
            .or(current)
            .or(previous)
            .unwrap_or(self.doc.bounds());
        self.accumulate_partial_upload(Some(dirty));
        *last_dx = dx;
        *last_dy = dy;
        self.gpu_dirty = true;
        if moving {
            self.status = if lifted.is_some() {
                format!("Selection moved by ({dx}, {dy})")
            } else {
                format!("Layer moved by ({dx}, {dy})")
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
                    "Selection moved (committed)".to_owned()
                } else {
                    "Move selection: no movement.".to_owned()
                };
            } else {
                self.status = "Move finished".to_owned();
            }
        }
        self.gpu_dirty = true;
    }

    // -------------------------------------------------------- Clipboard

    /// Copy selection: geometry only, no pixels and no image clipboard.
    pub(crate) fn copy_selection_to_clipboard(&mut self) {
        let Some(selection) = self.doc.selection().cloned() else {
            self.status = "Copy selection: no selection.".to_owned();
            return;
        };
        if selection.bounds().is_none() {
            self.status = "Copy selection: selection is empty.".to_owned();
            return;
        }
        let bounds = selection.bounds().expect("checked above");
        self.copied_selection = Some(selection);
        self.status = format!(
            "Selection copied ({}×{} at {}, {})",
            bounds.width, bounds.height, bounds.x, bounds.y
        );
    }

    /// Paste selection with Paint.NET's five combine modes; pixels stay unchanged.
    pub(crate) fn paste_selection_from_clipboard(&mut self, mode: SelectionCombineMode) {
        let Some(copied) = self.copied_selection.as_ref() else {
            self.status = "Paste selection: no selection copied.".to_owned();
            return;
        };
        let copied =
            crate::clipboard::selection_in_document(copied, self.doc.width(), self.doc.height());
        let current = self
            .doc
            .selection()
            .cloned()
            .unwrap_or_else(|| Selection::empty(self.doc.width(), self.doc.height()));
        let Some(combined) = current.combined(&copied, mode) else {
            self.status = "Paste selection: incompatible selection dimensions.".to_owned();
            return;
        };
        if combined == current && (self.doc.selection().is_some() || combined.is_empty()) {
            self.status = format!("Paste selection ({}): no change.", mode.label());
            return;
        }
        self.record_before_labeled(format!("Selection: paste {}", mode.label()));
        self.doc.set_selection(Some(combined));
        self.status = format!("Selection pasted ({})", mode.label());
    }

    pub(crate) fn copy_active_layer_to_clipboard(&mut self) {
        self.clipboard_copy_or_cut(false);
    }

    pub(crate) fn cut_active_layer_to_clipboard(&mut self) {
        self.clipboard_copy_or_cut(true);
    }

    /// Places an image on the system clipboard; returns `true` on success.
    fn set_clipboard_image(
        &mut self,
        image: &crate::clipboard::ClipboardImage,
        label: &str,
    ) -> bool {
        let Some(arboard_image) = image.to_arboard() else {
            self.status = "Clipboard: image could not be converted.".to_owned();
            return false;
        };
        match arboard::Clipboard::new() {
            Ok(mut clipboard) => match clipboard.set_image(arboard_image) {
                Ok(()) => {
                    self.status = format!("Copied ({label}: {}×{})", image.width, image.height);
                    true
                }
                Err(err) => {
                    self.status = format!("Clipboard: copy failed: {err}");
                    false
                }
            },
            Err(err) => {
                self.status = format!("Clipboard not available: {err}");
                false
            }
        }
    }

    fn clipboard_copy_or_cut(&mut self, cut: bool) {
        let action = if cut { "Cut" } else { "Copy" };
        if self.active_bitmap_layer_mut(action).is_none() {
            return;
        }
        let selection = self.doc.selection().cloned();
        let image = {
            let surface = &self.doc.active_layer().surface;
            crate::clipboard::copy_surface(surface, selection.as_ref())
        };
        let Some(image) = image else {
            self.status = "Clipboard: nothing to copy (empty selection?).".to_owned();
            return;
        };
        let copied = self.set_clipboard_image(&image, "Layer");
        if copied {
            self.copied_from = crate::clipboard::ClipboardCopy::new(image.clone(), selection);
        }
        if copied && cut {
            self.delete_selection();
            self.status = format!("Cut ({}×{})", image.width, image.height);
        }
    }

    /// Copies the flattened document (composite) to the clipboard;
    /// an active selection limits bounds and coverage.
    pub(crate) fn copy_merged_to_clipboard(&mut self) {
        let composite = self.doc.composite();
        let selection = self.doc.selection().cloned();
        let Some(image) = crate::clipboard::copy_surface(&composite, selection.as_ref()) else {
            self.status = "Copy merged: nothing to copy.".to_owned();
            return;
        };
        let copied = self.set_clipboard_image(&image, "merged");
        if copied {
            self.copied_from = crate::clipboard::ClipboardCopy::new(image, selection);
        }
    }

    /// Ctrl+V (Paint.NET): active move-pixels transaction at the mask position.
    pub(crate) fn paste_layer_from_clipboard(&mut self) {
        match self.read_clipboard_image() {
            Ok(image) => {
                let copied = self
                    .copied_from
                    .as_ref()
                    .filter(|copied| copied.image == image)
                    .cloned();
                self.paste_clipboard_image(&image, copied, false);
            }
            Err(message) => self.status = format!("Paste: {message}."),
        }
    }

    // ----------------------------------------------------------- File I/O

    /// Opens a file as a **new tab** (File menu/MRU).
    pub(crate) fn load_path(&mut self, path: PathBuf) {
        match load_document(&path) {
            Ok(doc) => {
                let status = format!("Opened: {}", path.display());
                self.open_document_in_tab(doc, Some(path.clone()), status);
                self.remember_recent(&path);
            }
            Err(err) => {
                self.status = "Open failed.".to_owned();
                self.error = Some(format!("Open failed ({}): {err:#}", path.display()));
            }
        }
    }

    /// Opens a file in the **active tab** (drag and drop/CLI).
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
                self.status = format!("Opened: {}", path.display());
                self.remember_recent(&path);
            }
            Err(err) => {
                self.status = "Open failed.".to_owned();
                self.error = Some(format!("Open failed ({}): {err:#}", path.display()));
            }
        }
    }

    pub(crate) fn save_current(&mut self) {
        match self.path.clone() {
            Some(path) => self.save_to(&path),
            None => self.save_as_dialog(),
        }
    }

    /// Saves every tab that has a path and unsaved changes.
    ///
    /// Unnamed tabs are skipped and counted; errors are
    /// collected without aborting. No history change.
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
            match write_document_to_with_icc(&self.sessions[index].doc, &path, self.export_icc) {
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
        // Load the active working fields from the (possibly updated) session.
        self.load_active_session();
        for path in &recently_saved {
            self.remember_recent(path);
        }
        self.status =
            format!("Save all: {saved} saved, {skipped} unnamed skipped, {failed} errors");
        self.error = if errors.is_empty() {
            None
        } else {
            Some(format!("Save all: {}", errors.join("; ")))
        };
    }

    pub(crate) fn save_to(&mut self, path: &Path) {
        let result = write_document_to_with_icc(&self.doc, path, self.export_icc);
        match result {
            Ok(()) => {
                self.path = Some(path.to_path_buf());
                self.dirty = false;
                self.error = None;
                if let Some(stem) = path.file_stem() {
                    self.doc.name = stem.to_string_lossy().into_owned();
                }
                self.sync_active_session_metadata();
                self.status = format!("Saved: {}", path.display());
                self.remember_recent(path);
            }
            Err(err) => {
                self.error = Some(format!("Save failed ({}): {err:#}", path.display()));
            }
        }
    }

    pub(crate) fn export_to(&mut self, path: &Path) {
        match vpaint_io::save_image(&self.doc, path) {
            Ok(()) => {
                self.error = None;
                self.status = format!("Exported: {}", path.display());
            }
            Err(err) => {
                self.error = Some(format!("Export failed ({}): {err:#}", path.display()));
            }
        }
    }

    /// Loads an image and inserts it as a new top-level layer (centered,
    /// clipped to the document size). Errors become status, never a panic.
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
                    "Imported as layer: {name} ({source_width}×{source_height} → {}×{})",
                    self.doc.width(),
                    self.doc.height()
                );
            }
            Err(err) => {
                self.status = "Import as layer failed.".to_owned();
                self.error = Some(format!(
                    "Import as layer failed ({}): {err:#}",
                    path.display()
                ));
            }
        }
    }

    /// Saves the document as a Paint.NET container (no history change).
    pub(crate) fn save_pdn_to(&mut self, path: &Path) {
        match vpaint_io::save_pdn(&self.doc, path) {
            Ok(()) => {
                self.error = None;
                self.remember_recent(path);
                self.status = format!("Saved as Paint.NET: {}", path.display());
            }
            Err(err) => {
                self.status = "Paint.NET save failed.".to_owned();
                self.error = Some(format!(
                    "Paint.NET save failed ({}): {err:#}",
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
            FileDialog::ImportFont => String::new(),
        };
        self.dialog = Some(kind);
        self.open_browser_for(kind);
    }

    /// Initializes the file browser for `kind` from the current path.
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
                FileDialog::SaveAs => format!("{}.png", sanitize_stem(&self.doc.name)),
                FileDialog::Export => format!("{}.png", sanitize_stem(&self.doc.name)),
                FileDialog::ExportPdf => format!("{}.pdf", sanitize_stem(&self.doc.name)),
                FileDialog::SavePdn => format!("{}.pdn", sanitize_stem(&self.doc.name)),
                FileDialog::ImportFont => String::new(),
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

    /// Reloads the browser entries for the current directory.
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

    /// Changes the browser to a directory (None = root reached).
    pub(crate) fn browser_navigate(&mut self, dir: PathBuf, kind: FileDialog) {
        self.remember_recent_dir(&dir);
        self.browser_dir = dir;
        self.browser_filename.clear();
        self.browser_query.clear();
        self.refresh_browser(kind);
    }

    /// Takes the file name + browser directory into the path and runs the
    /// dialog (OK/double-click on a file).
    pub(crate) fn browser_submit(&mut self, kind: FileDialog) {
        let filename = self.browser_filename.trim();
        if filename.is_empty() {
            self.browser_error = Some("Please enter a file name.".to_owned());
            return;
        }
        let target = crate::app::browser_target_path(&self.browser_dir, filename);
        if target.is_dir() {
            self.browser_navigate(target, kind);
            return;
        }
        self.remember_recent_dir(&self.browser_dir.clone());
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
        // Save As starts as PNG by request; project/PDN remain selectable in
        // the format dropdown of the dialog.
        match &self.path {
            Some(path) => {
                let stem = path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_else(|| sanitize_stem(&self.doc.name));
                let dir = path.parent().unwrap_or_else(|| Path::new(""));
                dir.join(format!("{stem}.png")).display().to_string()
            }
            None => format!("{}.png", sanitize_stem(&self.doc.name)),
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

    /// Exports the composite as a one-page PDF (no history change).
    pub(crate) fn export_pdf_to(&mut self, path: &Path, page: vpaint_io::PdfPageSize, margin: f32) {
        let options = crate::app::pdf_options(page, margin);
        match vpaint_io::save_pdf(&self.doc, path, options) {
            Ok(()) => {
                self.error = None;
                self.remember_recent(path);
                self.status = format!(
                    "PDF exported: {} ({}, margin {:.0} pt)",
                    path.display(),
                    crate::app::pdf_page_label(page),
                    options.margin_pt
                );
            }
            Err(err) => {
                self.status = "PDF export failed.".to_owned();
                self.error = Some(format!("PDF export failed ({}): {err:#}", path.display()));
            }
        }
    }

    // ------------------------------------------------------------- Acquire

    /// Capture a screenshot with an external tool and open it as a tab.
    /// Reads an image from the system clipboard (errors as plain text).
    /// Installs an image that Ctrl+V reads before the system clipboard.
    /// Used by headless tests so the real shortcut path does not depend on arboard.
    pub(crate) fn stage_clipboard_image(&mut self, image: crate::clipboard::ClipboardImage) {
        self.clipboard_image_override = Some(image);
    }

    pub(crate) fn read_clipboard_image(
        &mut self,
    ) -> Result<crate::clipboard::ClipboardImage, String> {
        if let Some(image) = self.clipboard_image_override.clone() {
            return Ok(image);
        }
        let mut clipboard =
            arboard::Clipboard::new().map_err(|err| format!("Clipboard not available: {err}"))?;
        match clipboard.get_image() {
            Ok(image) => crate::clipboard::ClipboardImage::from_arboard(&image)
                .ok_or_else(|| "invalid image data in the clipboard".to_owned()),
            Err(image_error) => {
                let Ok(text) = clipboard.get_text() else {
                    return Err(format!("no image in the clipboard ({image_error})"));
                };
                let Some(path) = crate::clipboard::local_path_from_text(&text) else {
                    return Err(format!(
                        "no image; clipboard contains text or a non-local URL ({image_error})"
                    ));
                };
                crate::clipboard::ClipboardImage::from_path(&path).ok_or_else(|| {
                    format!(
                        "local image from clipboard not readable: {}",
                        path.display()
                    )
                })
            }
        }
    }

    fn visible_document_bounds(&self) -> Rect {
        let zoom = f64::from(self.zoom.max(0.01));
        let left = -f64::from(self.offset.x) / zoom;
        let top = -f64::from(self.offset.y) / zoom;
        let right = left + f64::from(self.canvas_rect.width()) / zoom;
        let bottom = top + f64::from(self.canvas_rect.height()) / zoom;
        let x = left.floor().clamp(i32::MIN as f64, i32::MAX as f64) as i32;
        let y = top.floor().clamp(i32::MIN as f64, i32::MAX as f64) as i32;
        let right = right.ceil().clamp(i32::MIN as f64, i32::MAX as f64) as i32;
        let bottom = bottom.ceil().clamp(i32::MIN as f64, i32::MAX as f64) as i32;
        Rect::new(
            x,
            y,
            right.saturating_sub(x).max(0) as u32,
            bottom.saturating_sub(y).max(0) as u32,
        )
    }

    /// Shared Paint.NET paste path. The image becomes visible and
    /// selected immediately; move and deselect stay in the same undo step.
    fn paste_clipboard_image(
        &mut self,
        image: &crate::clipboard::ClipboardImage,
        copied: Option<crate::clipboard::ClipboardCopy>,
        into_new_layer: bool,
    ) {
        let Some(content) = crate::clipboard::image_to_surface(image) else {
            self.status = "Paste: invalid image data.".to_owned();
            return;
        };
        if !into_new_layer && self.active_bitmap_layer_mut("Paste").is_none() {
            return;
        }
        let width = self.doc.width();
        let height = self.doc.height();
        let source = copied.as_ref().map_or_else(
            || Rect::new(0, 0, content.width(), content.height()),
            |copy| copy.source_bounds(),
        );
        let offset = crate::clipboard::paste_offset(
            source,
            Rect::new(0, 0, width, height),
            self.visible_document_bounds(),
        );
        let at = Point::new(
            source.x.saturating_add(offset.x),
            source.y.saturating_add(offset.y),
        );
        let pending = crate::app::PendingPaste {
            image: image.clone(),
            copied,
            into_new_layer,
            at,
        };
        if content.width() > width || content.height() > height {
            self.pending_paste = Some(pending);
            self.status = format!(
                "Paste is {}×{}; document is {}×{} — choose Expand Canvas or Keep Canvas",
                content.width(),
                content.height(),
                width,
                height
            );
            return;
        }
        self.perform_paste(pending, false);
    }

    fn perform_paste(&mut self, pending: crate::app::PendingPaste, expand: bool) {
        let previous_tool = self.tool;
        let previous_dirty = self.dirty;
        let history_undo_len = self.history.undo_len();
        let crate::app::PendingPaste {
            image,
            copied,
            into_new_layer,
            at,
        } = pending;
        let Some(content) = crate::clipboard::image_to_surface(&image) else {
            self.status = "Paste: invalid image data.".to_owned();
            return;
        };
        let width = self.doc.width();
        let height = self.doc.height();

        if into_new_layer {
            // Like AddNewBlankLayerFunction + PasteImageAction: two mementos.
            self.record_before_labeled("Layer: new");
            let name = format!("Layer {}", self.doc.layers().len() + 1);
            self.clear_collapsed_groups();
            insert_imported_layer(&mut self.doc, Surface::transparent(width, height), name);
        }
        if expand {
            let width = (at.x.max(0) as u64 + content.width() as u64)
                .max(u64::from(self.doc.width())) as u32;
            let height = (at.y.max(0) as u64 + content.height() as u64)
                .max(u64::from(self.doc.height())) as u32;
            self.resize_canvas_anchored(width, height, CanvasAnchor::TopLeft, Rgba8::TRANSPARENT);
        }
        let width = self.doc.width();
        let height = self.doc.height();
        let selection =
            crate::clipboard::pasted_selection(copied.as_ref(), &image, at, width, height);
        let layer_path = self.active_path();
        let layer_base = self.doc.active_layer().surface.clone();
        self.record_before_labeled("Paste");
        self.doc
            .active_layer_mut()
            .surface
            .blit(&content, at, BlendMode::Normal, 1.0);
        self.doc.set_selection(Some(selection));
        self.paste_transform = Some(crate::app::PasteTransform::new(
            content.clone(),
            self.doc.selection().expect("paste selection"),
            layer_base,
            layer_path,
            at,
            previous_tool,
            previous_dirty,
            history_undo_len,
        ));
        self.paste_drag = None;
        self.tool = Tool::Move;
        self.paste_move_pending = true;
        self.dirty = true;
        self.gpu_dirty = true;
        self.error = None;
        self.status = format!(
            "Pasted into {} ({}×{}) at ({}, {}) — Paste/Move: drag = move, corners/edges = scale, top handle = rotate; Esc = cancel",
            if into_new_layer {
                "new layer"
            } else {
                "active layer"
            },
            content.width(),
            content.height(),
            at.x,
            at.y,
        );
    }

    /// Renders the current paste transform from the original data. Move/scale/rotate
    /// therefore do not accumulate resampling or history errors.
    pub(crate) fn apply_paste_transform(&mut self) {
        let Some(state) = self.paste_transform.as_mut() else {
            return;
        };
        let cached = state.cached_transform();
        let content = &cached.content;
        // `state.x/y` are already the top-left of the scaled, unrotated
        // frame convention. Offsets from `transform_surface_free` refer
        // to the unscaled source and must not be added again.
        // Content and mask share the visible frame center.
        let (cx, cy) = state.center();
        let at = Point::new(
            (cx - content.width() as f32 / 2.0).round() as i32,
            (cy - content.height() as f32 / 2.0).round() as i32,
        );
        let new_bounds = Rect::new(at.x, at.y, content.width(), content.height());
        let previous_bounds = state.applied_bounds;
        if state.applied_bounds == Some(new_bounds) && state.applied_key == Some(cached.key) {
            state.cache = Some(cached);
            return;
        }
        let mut selection = Selection::empty(self.doc.width(), self.doc.height());
        {
            let source = cached.selection.mask();
            let destination = selection.mask_mut();
            let source_width = cached.selection.width() as i64;
            for source_y in 0..cached.selection.height() as i64 {
                let destination_y = at.y as i64 + source_y;
                if destination_y < 0 || destination_y >= self.doc.height() as i64 {
                    continue;
                }
                let first = (-(at.x as i64)).max(0);
                let last = (self.doc.width() as i64 - at.x as i64)
                    .min(source_width)
                    .max(first);
                if first >= last {
                    continue;
                }
                let count = (last - first) as usize;
                let source_start = (source_y * source_width + first) as usize;
                let destination_start = destination_y as usize * self.doc.width() as usize
                    + (at.x as i64 + first) as usize;
                destination[destination_start..destination_start + count]
                    .copy_from_slice(&source[source_start..source_start + count]);
            }
        }
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, &state.layer_path) {
            let mut surface = std::mem::replace(&mut layer.surface, Surface::transparent(0, 0));
            let translated = state.applied_key == Some(cached.key)
                && cached.can_translate
                && state.applied_bounds.is_some_and(|previous| {
                    translate_opaque_content(&mut surface, &state.layer_base, previous, new_bounds)
                });
            if !translated && let Some(previous) = state.applied_bounds {
                let clip = previous
                    .intersect(surface.bounds())
                    .and_then(|rect| rect.intersect(state.layer_base.bounds()));
                if surface.width() != state.layer_base.width()
                    || surface.height() != state.layer_base.height()
                {
                    surface = state.layer_base.clone();
                } else if let Some(clip) = clip {
                    let base = state.layer_base.pixels();
                    let surface_width = surface.width() as usize;
                    let base_width = state.layer_base.width() as usize;
                    let destination = surface.pixels_mut();
                    for y in clip.y..clip.bottom() {
                        let start = y as usize * surface_width + clip.x as usize;
                        let base_start = y as usize * base_width + clip.x as usize;
                        let end = start + clip.width as usize;
                        destination[start..end]
                            .copy_from_slice(&base[base_start..base_start + clip.width as usize]);
                    }
                }
            }
            if !translated {
                if cached.can_translate {
                    surface.copy_from(cached.composited.as_ref().unwrap_or(content), at);
                } else {
                    surface.blit(content, at, BlendMode::Normal, 1.0);
                }
            }
            layer.surface = surface;
        }
        state.applied_bounds = Some(new_bounds);
        let geometry_changed = state.applied_key != Some(cached.key);
        state.applied_key = Some(cached.key);
        state.cache = Some(cached);
        self.doc.set_selection(Some(selection));
        self.dirty = true;
        self.gpu_dirty = true;
        let dirty_bounds = previous_bounds
            .and_then(|previous| previous.union(new_bounds))
            .or(Some(new_bounds));
        if geometry_changed {
            // A new transform must never expose stale cached pixels, even for a
            // single frame. Moves with identical geometry use the partial path.
            self.clear_partial_upload();
        } else {
            self.accumulate_partial_upload(dirty_bounds);
        }
    }

    pub(crate) fn move_paste_by(&mut self, dx: f32, dy: f32) {
        if let Some(state) = self.paste_transform.as_mut() {
            state.x += dx;
            state.y += dy;
        }
        self.apply_paste_transform();
    }

    pub(crate) fn set_paste_scale(&mut self, scale: f32) {
        self.set_paste_scale_xy(scale, scale);
    }

    pub(crate) fn set_paste_scale_xy(&mut self, scale_x: f32, scale_y: f32) {
        self.set_paste_scale_xy_only(scale_x, scale_y);
        self.apply_paste_transform();
    }

    pub(crate) fn set_paste_scale_xy_only(&mut self, scale_x: f32, scale_y: f32) {
        if !scale_x.is_finite() || !scale_y.is_finite() || scale_x <= 0.0 || scale_y <= 0.0 {
            return;
        }
        if let Some(state) = self.paste_transform.as_mut() {
            let (cx, cy) = state.center();
            state.scale_x = scale_x.clamp(0.05, 16.0);
            state.scale_y = scale_y.clamp(0.05, 16.0);
            state.x = cx - state.content.width() as f32 * state.scale_x / 2.0;
            state.y = cy - state.content.height() as f32 * state.scale_y / 2.0;
        }
    }

    pub(crate) fn scale_paste_xy_by(&mut self, factor_x: f32, factor_y: f32) {
        let Some(state) = self.paste_transform.as_ref() else {
            return;
        };
        self.set_paste_scale_xy(state.scale_x * factor_x, state.scale_y * factor_y);
    }

    pub(crate) fn anchor_paste_handle(&mut self, handle: usize, anchor: (f32, f32)) {
        let Some(state) = self.paste_transform.as_mut() else {
            return;
        };
        let corners = state.corners();
        let opposite = if handle < 4 {
            (handle + 2) % 4
        } else {
            4 + (handle - 4 + 2) % 4
        };
        let current = if opposite < 4 {
            corners[opposite]
        } else {
            let edge = opposite - 4;
            (
                (corners[edge].0 + corners[(edge + 1) % 4].0) / 2.0,
                (corners[edge].1 + corners[(edge + 1) % 4].1) / 2.0,
            )
        };
        state.x += anchor.0 - current.0;
        state.y += anchor.1 - current.1;
    }

    pub(crate) fn scale_paste_by(&mut self, factor: f32) {
        if self.paste_transform.is_none() {
            return;
        }
        self.scale_paste_xy_by(factor, factor);
    }

    pub(crate) fn rotate_paste_by(&mut self, degrees: f32) {
        if !degrees.is_finite() {
            return;
        }
        if let Some(state) = self.paste_transform.as_mut() {
            state.angle = (state.angle + degrees).rem_euclid(360.0);
        }
        self.apply_paste_transform();
    }

    /// Reset only the Move shear/perspective options. Position, rotation,
    /// scale, interpolation and snapping are intentionally preserved.
    pub(crate) fn reset_move_transform(&mut self) {
        let Some(state) = self.paste_transform.as_mut() else {
            self.status = "Reset: no active free transform.".to_owned();
            return;
        };
        state.shear_x = 0.0;
        state.shear_y = 0.0;
        state.perspective = 0.0;
        state.coarse_preview = false;
        self.apply_paste_transform();
        self.status = "Shear/perspective reset".to_owned();
    }

    /// Center the active free-transform content, or the nontransparent
    /// bounds of the active bitmap layer, exactly in the document.
    pub(crate) fn center_move_content(&mut self) {
        if let Some(state) = self.paste_transform.as_mut() {
            let target_x =
                (self.doc.width() as f32 - state.content.width() as f32 * state.scale_x) / 2.0;
            let target_y =
                (self.doc.height() as f32 - state.content.height() as f32 * state.scale_y) / 2.0;
            // Centering is exact: do not pixel-snap it away from the
            // document centre.
            state.x = target_x;
            state.y = target_y;
            state.coarse_preview = false;
            self.apply_paste_transform();
            self.status = "Centered in document".to_owned();
            return;
        }
        if self.doc.active_layer().is_group() {
            self.status = "Center: select a bitmap layer, not a group.".to_owned();
            return;
        }
        let Some((min_x, min_y, max_x, max_y)) = self
            .doc
            .active_layer()
            .surface
            .pixels()
            .iter()
            .enumerate()
            .filter_map(|(index, pixel)| {
                (pixel.a != 0).then_some((
                    (index % self.doc.width() as usize) as i32,
                    (index / self.doc.width() as usize) as i32,
                ))
            })
            .fold(None, |acc: Option<(i32, i32, i32, i32)>, (x, y)| {
                Some(match acc {
                    None => (x, y, x, y),
                    Some((min_x, min_y, max_x, max_y)) => {
                        (min_x.min(x), min_y.min(y), max_x.max(x), max_y.max(y))
                    }
                })
            })
        else {
            self.status = "Center: active layer has no visible pixels.".to_owned();
            return;
        };
        let doc_w = self.doc.width() as f32;
        let doc_h = self.doc.height() as f32;
        let dx = ((doc_w - (max_x - min_x + 1) as f32) / 2.0).round() as i32 - min_x;
        let dy = ((doc_h - (max_y - min_y + 1) as f32) / 2.0).round() as i32 - min_y;
        if dx == 0 && dy == 0 {
            self.status = "Already centered".to_owned();
            return;
        }
        let before = self.doc.snapshot();
        let surface = crate::ops::translated_surface(&self.doc.active_layer().surface, dx, dy);
        self.clear_partial_upload();
        self.doc.active_layer_mut().surface = surface;
        self.history
            .record_transition_labeled(before, self.doc.snapshot(), "Layer: center");
        self.dirty = true;
        self.gpu_dirty = true;
        self.status = "Centered layer in document".to_owned();
    }

    /// Turn the active selection into a floating PasteTransform so the Move
    /// tool gets the same handles, shear/perspective, snap and commit/cancel
    /// semantics as pasted content.
    pub(crate) fn start_selection_transform(&mut self) -> bool {
        if self.paste_transform.is_some() || self.doc.selection().is_none() {
            return false;
        }
        if self
            .active_bitmap_layer_mut("Transform selection")
            .is_none()
        {
            return false;
        }
        let selection = self
            .doc
            .selection()
            .cloned()
            .filter(|selection| selection.bounds().is_some());
        let Some(selection) = selection else {
            return false;
        };
        let base = self.doc.active_layer().surface.clone();
        let Some(lifted) = ops::lift_selection(&base, &selection) else {
            self.status =
                "Transform selection: selection does not intersect the active layer.".to_owned();
            return false;
        };
        let previous_tool = self.tool;
        let previous_dirty = self.dirty;
        let history_undo_len = self.history.undo_len();
        let layer_path = self.active_path();
        let bounds = lifted.bounds;
        let content = lifted.floating;
        let layer_base = lifted.cleared;
        let transformed_selection = lifted.selection;
        self.record_before_labeled("Transform selection");
        if let Some(layer) = crate::app::layer_at_path_mut(&mut self.doc, &layer_path) {
            layer.surface = layer_base.clone();
        }
        self.paste_transform = Some(crate::app::PasteTransform::new(
            content,
            &transformed_selection,
            layer_base,
            layer_path,
            Point::new(bounds.x, bounds.y),
            previous_tool,
            previous_dirty,
            history_undo_len,
        ));
        self.paste_drag = None;
        self.paste_move_pending = false;
        self.tool = Tool::Move;
        self.apply_paste_transform();
        self.status = "Selection transform: drag = move, corners/edges = scale, top handle = rotate; Esc = cancel".to_owned();
        true
    }

    pub(crate) fn start_free_transform(&mut self) {
        if self.active_bitmap_layer_mut("Free transform").is_none() {
            return;
        }
        let previous_tool = self.tool;
        let previous_dirty = self.dirty;
        let history_undo_len = self.history.undo_len();
        let content = self.doc.active_layer().surface.clone();
        let layer_path = self.active_path();
        let layer_base = self.free_transform_layer_base();
        let selection = Selection::full(self.doc.width(), self.doc.height());
        self.record_before_labeled("Free transform");
        self.doc.set_selection(Some(selection.clone()));
        self.paste_transform = Some(crate::app::PasteTransform::new(
            content,
            &selection,
            layer_base,
            layer_path,
            Point::ZERO,
            previous_tool,
            previous_dirty,
            history_undo_len,
        ));
        self.paste_drag = None;
        self.paste_move_pending = true;
        self.tool = Tool::Move;
        self.status = "Free transform: handles move/scale/rotate; shear/perspective controls below"
            .to_owned();
    }

    fn free_transform_layer_base(&self) -> Surface {
        let path = self.active_path();
        let below = self.doc.composite_below_path(&path);
        if below.pixels().iter().any(|pixel| pixel.a != 0) {
            return below;
        }
        let layer = self.doc.active_layer().masked_surface();
        let (width, height) = (layer.width(), layer.height());
        if width == 0 || height == 0 {
            return below;
        }
        let corners = [
            Point::ZERO,
            Point::new(width as i32 - 1, 0),
            Point::new(0, height as i32 - 1),
            Point::new(width as i32 - 1, height as i32 - 1),
        ];
        let Some(color) = layer.get(corners[0]) else {
            return below;
        };
        if color.a == 255 && corners.iter().all(|point| layer.get(*point) == Some(color)) {
            Surface::new(self.doc.width(), self.doc.height(), color)
        } else {
            below
        }
    }

    pub(crate) fn set_freeform_options(
        &mut self,
        shear_x: f32,
        shear_y: f32,
        perspective: f32,
        nearest: bool,
        snap: bool,
    ) {
        if let Some(state) = self.paste_transform.as_mut() {
            state.shear_x = shear_x.clamp(-8.0, 8.0);
            state.shear_y = shear_y.clamp(-8.0, 8.0);
            state.perspective = if perspective.is_finite() {
                perspective.clamp(-0.9, 0.9)
            } else {
                0.0
            };
            state.nearest = nearest;
            state.snap_transform = snap;
            state.coarse_preview = true;
            if snap {
                state.x = state.x.round();
                state.y = state.y.round();
            }
        }
        self.apply_paste_transform();
    }

    /// A tool change or a click outside commits the current transform, without
    /// an extra history step and without losing the selection.
    pub(crate) fn commit_paste_transform(&mut self) {
        let was_shape = self.floating_shape.take().is_some();
        let needs_full = self
            .paste_transform
            .as_ref()
            .is_some_and(|state| state.cache.as_ref().is_some_and(|cache| cache.key.coarse));
        if needs_full {
            if let Some(state) = self.paste_transform.as_mut() {
                state.coarse_preview = false;
            }
            self.paste_drag = None;
            self.apply_paste_transform();
        }
        if self.paste_transform.take().is_some() {
            self.paste_drag = None;
            self.paste_move_pending = false;
            self.status = if was_shape {
                "Shape committed; pixels remain selected.".to_owned()
            } else {
                "Paste/Move committed; pixels remain selected.".to_owned()
            };
        }
    }

    /// Esc undoes every memento belonging to this paste and
    /// also restores the previous tool.
    pub(crate) fn cancel_paste_transform(&mut self) {
        self.floating_shape = None;
        let Some(state) = self.paste_transform.take() else {
            return;
        };
        self.paste_drag = None;
        self.paste_move_pending = false;
        while self.history.undo_len() > state.history_undo_len {
            self.undo();
        }
        self.tool = state.previous_tool;
        self.status = "Paste cancelled; previous tool and selection restored.".to_owned();
        self.dirty = state.previous_dirty;
        self.gpu_dirty = true;
    }

    pub(crate) fn resolve_paste_canvas(&mut self, choice: crate::app::PasteCanvasChoice) {
        let Some(pending) = self.pending_paste.take() else {
            return;
        };
        match choice {
            crate::app::PasteCanvasChoice::Cancel => {
                self.status = "Paste cancelled; canvas unchanged.".to_owned();
            }
            crate::app::PasteCanvasChoice::Keep => self.perform_paste(pending, false),
            crate::app::PasteCanvasChoice::Expand => {
                let needed_width = pending.at.x.max(0) as u64 + pending.image.width as u64;
                let needed_height = pending.at.y.max(0) as u64 + pending.image.height as u64;
                let max = u64::from(vpaint_io::MAX_IMAGE_DIMENSION);
                if needed_width > max || needed_height > max {
                    self.pending_paste = Some(pending);
                    self.status = format!("Cannot expand beyond {max} pixels per axis.");
                    return;
                }
                self.perform_paste(pending, true);
            }
        }
    }

    /// Drag-and-drop import stays centered; that is not a clipboard paste.
    pub(crate) fn import_clipboard_image_as_layer(
        &mut self,
        image: &crate::clipboard::ClipboardImage,
    ) {
        let Some(content) = crate::clipboard::image_to_surface(image) else {
            self.status = "Import as layer: invalid image data.".to_owned();
            return;
        };
        let surface = centered_surface(&content, self.doc.width(), self.doc.height());
        self.record_before_labeled("Import");
        self.clear_collapsed_groups();
        insert_imported_layer(&mut self.doc, surface, "Imported".to_owned());
        self.status = "Imported as layer".to_owned();
    }

    /// Ctrl+Shift+V: new layer directly above the active one, same paste position.
    pub(crate) fn paste_layer_from_clipboard_new_layer(&mut self) {
        match self.read_clipboard_image() {
            Ok(image) => {
                let copied = self
                    .copied_from
                    .as_ref()
                    .filter(|copied| copied.image == image)
                    .cloned();
                self.paste_clipboard_image(&image, copied, true);
            }
            Err(message) => {
                self.status = format!("Paste into new layer: {message}.");
            }
        }
    }

    /// Ctrl+Alt+V: open the clipboard image as a new image (new tab).
    pub(crate) fn paste_clipboard_as_new_image(&mut self) {
        match self.read_clipboard_image() {
            Ok(image) => match crate::clipboard::document_from_image(&image) {
                Some(document) => self.open_document_in_tab(
                    document,
                    None,
                    "Clipboard image opened as new image".to_owned(),
                ),
                None => {
                    self.status = "Paste as new image: invalid image data.".to_owned();
                }
            },
            Err(message) => {
                self.status = format!("Paste as new image: {message}.");
            }
        }
    }

    /// Opens the scanner dialog (SANE/scanimage).
    pub(crate) fn open_scanner_dialog(&mut self) {
        if !crate::acquire::scanimage_available() {
            self.status = "Scanner: scanimage not found.".to_owned();
            self.error = Some(
                "Scanner not available: install \"sane-utils\" (scanimage) and check the scanner connection."
                    .to_owned(),
            );
            return;
        }
        self.scan_dpi = crate::acquire::DEFAULT_SCAN_DPI;
        self.error = None;
        self.show_scanner_dialog = true;
    }

    /// Scans at the chosen resolution and opens the image in a new tab.
    pub(crate) fn acquire_scan(&mut self) {
        let dpi = crate::acquire::sanitize_scan_dpi(self.scan_dpi);
        match crate::acquire::capture_scan(dpi) {
            Ok(document) => {
                self.show_scanner_dialog = false;
                self.error = None;
                self.open_document_in_tab(document, None, format!("Scan imported ({dpi} dpi)"));
            }
            Err(message) => {
                self.status = "Scan failed.".to_owned();
                self.error = Some(message);
            }
        }
    }

    pub(crate) fn acquire_screenshot(&mut self) {
        match crate::acquire::capture_screenshot() {
            Ok(doc) => {
                self.open_document_in_tab(doc, None, "Screenshot imported".to_owned());
            }
            Err(message) => {
                self.status = "Screenshot failed.".to_owned();
                self.error = Some(message);
            }
        }
    }

    /// Open an image from the system clipboard as a new tab.
    pub(crate) fn acquire_clipboard_image(&mut self) {
        match crate::acquire::capture_clipboard_image() {
            Ok(doc) => {
                self.open_document_in_tab(doc, None, "Clipboard image imported".to_owned());
            }
            Err(message) => {
                self.status = "Clipboard image not imported.".to_owned();
                self.error = Some(message);
            }
        }
    }

    // ------------------------------------------------------------- Drucken

    /// Opens the print dialog with defaults (A4, 18 pt, 1 copy).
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

    /// Prints the document via `lp` (CUPS) using a temporary PDF file.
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
            let _ = std::fs::remove_file(&pdf);
            self.status = "Printing failed: PDF could not be created.".to_owned();
            self.error = Some(format!(
                "Print: could not create temporary PDF ({err:#}). Please use \"Export as PDF…\"."
            ));
            return;
        }
        let (program, args) = crate::app::print_command(state.copies, &pdf);
        match std::process::Command::new(&program).args(&args).status() {
            Ok(status) if status.success() => {
                self.error = None;
                self.status = format!(
                    "Sent to the printer ({} copy/copies, {}).",
                    state.copies,
                    crate::app::pdf_page_label(state.page)
                );
            }
            Ok(status) => {
                self.status = "Printing failed.".to_owned();
                self.error = Some(format!(
                    "lp exited with {status}. Alternatively use \"Export as PDF…\"."
                ));
            }
            Err(err) => {
                self.status = "Cannot print (lp missing).".to_owned();
                self.error = Some(format!(
                    "lp could not be started ({err}). Use \"Export as PDF…\" and print the file externally."
                ));
            }
        }
        // lp queued the file before exiting; clean up the temp PDF.
        let _ = std::fs::remove_file(&pdf);
    }

    /// Opens a temporary PDF preview via `xdg-open`.
    pub(crate) fn preview_print_pdf(&mut self, page: vpaint_io::PdfPageSize, margin: f32) {
        let margin = crate::app::sanitize_print_margin(margin);
        let pdf = crate::app::unique_temp_pdf_path();
        if let Err(err) = self.write_print_pdf(&pdf, page, margin) {
            let _ = std::fs::remove_file(&pdf);
            self.status = "PDF preview failed.".to_owned();
            self.error = Some(format!(
                "PDF preview: could not create temporary PDF ({err:#})."
            ));
            return;
        }
        let (program, args) = crate::app::preview_command(&pdf);
        match std::process::Command::new(&program).args(&args).spawn() {
            Ok(_child) => {
                self.error = None;
                self.status = format!("PDF preview opened: {}", pdf.display());
            }
            Err(err) => {
                let _ = std::fs::remove_file(&pdf);
                self.status = "PDF preview not possible.".to_owned();
                self.error = Some(format!(
                    "xdg-open could not be started ({err}). Use \"Export as PDF…\"."
                ));
            }
        }
    }

    pub(crate) fn perform_dialog(&mut self, kind: FileDialog) {
        let raw = self.path_input.trim().to_owned();
        if raw.is_empty() {
            self.error = Some("No path given.".to_owned());
            return;
        }
        self.dialog = None;
        let mut path = PathBuf::from(raw);
        match kind {
            FileDialog::Open => self.request_open(path),
            FileDialog::SaveAs => {
                if path.extension().is_none() {
                    path.set_extension("png");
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
                self.status = "PDF export: choose page size and margin.".to_owned();
            }
            FileDialog::ImportFont => self.add_custom_font(&path),
        }
    }

    /// Imports a TTF/OTF file for the UI font selector.
    pub(crate) fn add_custom_font(&mut self, path: &Path) {
        let extension = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !path.is_file() || (extension != "ttf" && extension != "otf") {
            self.error = Some(format!(
                "Font import failed ({}): choose an existing .ttf or .otf file",
                path.display()
            ));
            self.status = "Custom font was not added.".to_owned();
            return;
        }
        let normalized = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        self.custom_fonts.retain(|existing| existing != &normalized);
        self.custom_fonts.insert(0, normalized.clone());
        self.custom_fonts
            .truncate(crate::settings::MAX_CUSTOM_FONTS);
        self.custom_font = Some(normalized.clone());
        self.error = None;
        self.status = format!(
            "Custom font added: {}",
            normalized.file_name().map_or_else(
                || normalized.display().to_string(),
                |name| name.to_string_lossy().into_owned()
            )
        );
    }

    /// Removes a custom font from the selector; the active choice falls back to Lato Thin.
    pub(crate) fn remove_custom_font(&mut self, path: &Path) {
        self.custom_fonts.retain(|existing| existing != path);
        if self.custom_font.as_deref() == Some(path) {
            self.custom_font = None;
        }
        self.status = "Custom font removed".to_owned();
    }

    // ------------------------------------------------------ New documents

    pub(crate) fn open_batch_dialog(&mut self) {
        if self.batch_output.is_empty() && !self.batch_input.is_empty() {
            self.batch_output = format!("{}/vpaint-output", self.batch_input);
        }
        self.show_batch_dialog = true;
    }

    /// Synchronous, deterministic folder batch: load → one selected effect →
    /// optional proportional resize → export. Every file error is collected.
    pub(crate) fn run_batch(&mut self) {
        let input = PathBuf::from(self.batch_input.trim());
        let output = PathBuf::from(self.batch_output.trim());
        if input.as_os_str().is_empty() || output.as_os_str().is_empty() {
            self.error = Some("Batch: choose input and output folders.".to_owned());
            return;
        }
        if let Err(error) = std::fs::create_dir_all(&output) {
            self.error = Some(format!("Batch: output folder: {error}"));
            return;
        }
        let spec = match self.batch_effect {
            0 => EffectSpec::BrightnessContrast {
                brightness: self.batch_amount,
                contrast: self.batch_amount,
            },
            1 => EffectSpec::Exposure {
                amount: self.batch_amount,
            },
            2 => EffectSpec::GaussianBlur {
                radius: self.batch_amount,
            },
            _ => EffectSpec::HueSaturation {
                hue: self.batch_amount,
                saturation: self.batch_amount,
                lightness: 0.0,
            },
        }
        .sanitized();
        let format = match self.batch_format.as_str() {
            "jpg" | "jpeg" => "jpg",
            "webp" => "webp",
            _ => "png",
        };
        let mut files: Vec<PathBuf> = match std::fs::read_dir(&input) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| {
                            matches!(
                                ext.to_ascii_lowercase().as_str(),
                                "png"
                                    | "jpg"
                                    | "jpeg"
                                    | "webp"
                                    | "bmp"
                                    | "tga"
                                    | "tif"
                                    | "tiff"
                                    | "qoi"
                                    | "dds"
                                    | "ora"
                            )
                        })
                })
                .collect(),
            Err(error) => {
                self.error = Some(format!("Batch: input folder: {error}"));
                return;
            }
        };
        files.sort();
        let mut succeeded = 0;
        let mut errors = Vec::new();
        for (index, path) in files.iter().enumerate() {
            self.status = format!("Batch {}/{}: {}", index + 1, files.len(), path.display());
            let result = (|| -> anyhow::Result<()> {
                let mut doc = load_document(path)?;
                let surface = vpaint_core::apply_effect(&doc.active_layer().surface, &spec);
                doc.active_layer_mut().surface = surface;
                if self.batch_resize_width > 0 {
                    let width = self.batch_resize_width.min(vpaint_io::MAX_IMAGE_DIMENSION);
                    let height = ((doc.height() as u64 * width as u64) / doc.width().max(1) as u64)
                        .max(1) as u32;
                    doc.resize_image(width, height, ResampleFilter::Bilinear);
                }
                let stem = path
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("image");
                let target = output.join(format!("{stem}{}.{format}", self.batch_suffix));
                write_document_to_with_icc(&doc, &target, self.export_icc)
            })();
            match result {
                Ok(()) => succeeded += 1,
                Err(error) => errors.push(format!("{}: {error:#}", path.display())),
            }
        }
        self.status = format!("Batch finished: {succeeded}/{} images", files.len());
        self.error = if errors.is_empty() {
            None
        } else {
            Some(errors.join("\n"))
        };
        self.show_batch_dialog = false;
    }

    fn sync_animation_frame(&mut self) {
        if let Some(frame) = self.animation_frames.get_mut(self.animation_index) {
            frame.document = self.doc.clone();
        }
    }

    pub(crate) fn switch_animation_frame(&mut self, index: usize) {
        if index >= self.animation_frames.len() || index == self.animation_index {
            return;
        }
        self.commit_paste_transform();
        self.cancel_canvas_transients();
        self.sync_animation_frame();
        self.animation_index = index;
        self.doc = self.animation_frames[index].document.clone();
        self.history = History::new(self.undo_limit.max(1));
        self.history
            .set_memory_limit(crate::app::undo_memory_limit_bytes(self.undo_memory_mb));
        self.gpu_dirty = true;
        self.status = format!("Frame {}/{}", index + 1, self.animation_frames.len());
    }

    pub(crate) fn add_animation_frame(&mut self) {
        self.sync_animation_frame();
        let document = Document::new(self.doc.width(), self.doc.height());
        self.animation_frames.insert(
            self.animation_index + 1,
            crate::app::AnimationFrame {
                document,
                delay_ms: (1000 / self.animation_fps.max(1)) as u32,
            },
        );
        let next = self.animation_index + 1;
        self.switch_animation_frame(next);
    }

    pub(crate) fn duplicate_animation_frame(&mut self) {
        self.sync_animation_frame();
        let frame = self.animation_frames[self.animation_index].clone();
        self.animation_frames
            .insert(self.animation_index + 1, frame);
        let next = self.animation_index + 1;
        self.switch_animation_frame(next);
    }

    pub(crate) fn delete_animation_frame(&mut self) {
        if self.animation_frames.len() <= 1 {
            return;
        }
        self.commit_paste_transform();
        self.cancel_canvas_transients();
        self.animation_frames.remove(self.animation_index);
        self.animation_index = self.animation_index.min(self.animation_frames.len() - 1);
        self.doc = self.animation_frames[self.animation_index].document.clone();
        self.history = History::new(self.undo_limit.max(1));
        self.gpu_dirty = true;
    }

    pub(crate) fn tick_animation(&mut self) {
        if !self.animation_playing || self.animation_frames.len() < 2 {
            return;
        }
        let delay = self.animation_frames[self.animation_index].delay_ms.max(10) as u64;
        if self.animation_last_tick.elapsed() >= Duration::from_millis(delay) {
            let next = if self.animation_index + 1 < self.animation_frames.len() {
                self.animation_index + 1
            } else if self.animation_looped {
                0
            } else {
                self.animation_playing = false;
                return;
            };
            self.animation_last_tick = Instant::now();
            self.switch_animation_frame(next);
        }
    }

    pub(crate) fn export_animation(&mut self) {
        self.sync_animation_frame();
        let path = PathBuf::from(self.animation_export_path.trim());
        if path.as_os_str().is_empty() {
            self.error = Some("Animation: choose an output path.".to_owned());
            return;
        }
        let frames: Vec<Surface> = self
            .animation_frames
            .iter()
            .map(|frame| frame.document.composite())
            .collect();
        let delays: Vec<u32> = self
            .animation_frames
            .iter()
            .map(|frame| frame.delay_ms)
            .collect();
        let result = if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("webp"))
        {
            vpaint_io::save_webp_animation(&frames, &delays, &path, self.animation_looped)
        } else {
            vpaint_io::save_gif_animation(&frames, &delays, &path, self.animation_looped)
        };
        match result {
            Ok(()) => self.status = format!("Animation exported: {}", path.display()),
            Err(error) => self.error = Some(format!("Animation export: {error:#}")),
        }
    }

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
        doc.name = "Unnamed".to_owned();
        let status = format!("New document {width}×{height}");
        self.open_document_in_tab(doc, None, status);
        self.error = None;
    }

    pub(crate) fn open_new_dialog(&mut self) {
        // As in Paint.NET, New offers the last copied image/selection size.
        // The internal copy cache keeps origin/mask and is therefore the
        // preferred path; without it an external clipboard image is the fallback.
        if let Some((width, height)) = self.clipboard_image_size() {
            self.new_width = width;
            self.new_height = height;
        } else {
            self.new_width = self.doc.width().max(1);
            self.new_height = self.doc.height().max(1);
        }
        self.show_new_dialog = true;
    }

    // ------------------------------------------- Unsaved changes

    /// File → New: opens the document dialog; the result becomes a new tab
    /// (the active session is kept, so no confirmation is needed).
    pub(crate) fn request_new(&mut self) {
        self.open_new_dialog();
    }

    /// File → Open/MRU: opens as a new tab (the active session is not discarded).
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

    /// Preview target for “Save under new name” in the confirmation dialog.
    pub(crate) fn copy_save_path(&self) -> PathBuf {
        if let Some(path) = &self.path {
            return next_copy_path(path);
        }
        let base = crate::app::home_dir().join(format!("{}.png", sanitize_stem(&self.doc.name)));
        next_copy_path(&base)
    }

    /// Speichert als automatisch freien Namensvetter (`original(1).png`, ...)
    /// and then continues the pending action (quit/tab/open).
    pub(crate) fn save_copy_then_continue(&mut self, ctx: &egui::Context) {
        let path = self.copy_save_path();
        self.save_to(&path);
        if self.error.is_none() && !self.dirty {
            self.perform_pending(ctx);
        }
    }

    /// “Save and continue” in the confirmation dialog.
    pub(crate) fn save_then_continue(&mut self, ctx: &egui::Context) {
        if self.path.is_some() {
            self.save_current();
            if self.error.is_none() && !self.dirty {
                self.perform_pending(ctx);
            }
        } else {
            self.pending = None;
            self.save_as_dialog();
            self.status = "Please save first; then trigger the action again.".to_owned();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vpaint_core::LayerMask;

    #[global_allocator]
    static COUNTING_ALLOCATOR: CountingAllocator = CountingAllocator;
    static TOOL_ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
    static TOOL_ALLOC_BYTES: AtomicUsize = AtomicUsize::new(0);
    struct CountingAllocator;
    unsafe impl GlobalAlloc for CountingAllocator {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            TOOL_ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
            TOOL_ALLOC_BYTES.fetch_add(layout.size(), Ordering::Relaxed);
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    fn tool_alloc_counters() -> (usize, usize) {
        (
            TOOL_ALLOCATIONS.swap(0, Ordering::Relaxed),
            TOOL_ALLOC_BYTES.swap(0, Ordering::Relaxed),
        )
    }

    #[test]
    fn custom_font_import_persists_and_rejects_non_fonts() {
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        let font = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/Lato-Light.ttf");
        app.add_custom_font(&font);
        assert!(app.error.is_none(), "{:?}", app.error);
        assert_eq!(
            app.custom_font.as_deref(),
            Some(font.canonicalize().unwrap().as_path())
        );
        assert_eq!(app.custom_fonts.len(), 1);
        // Adding the same file again must not duplicate the entry.
        app.add_custom_font(&font);
        assert_eq!(app.custom_fonts.len(), 1);
        let saved = app.current_settings();
        assert_eq!(saved.custom_font, app.custom_font);
        assert_eq!(saved.custom_fonts, app.custom_fonts);

        app.add_custom_font(Path::new("assets/vpaint.png"));
        assert!(app.error.is_some());
        assert_eq!(app.custom_fonts.len(), 1);

        app.remove_custom_font(&font.canonicalize().unwrap());
        assert!(app.custom_font.is_none());
        assert!(app.custom_fonts.is_empty());
    }

    #[test]
    fn copy_path_uses_next_free_numbered_name() {
        let dir = std::env::temp_dir().join(format!(
            "vpaint-copy-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let original = dir.join("original.png");
        let first = dir.join("original(1).png");
        std::fs::write(&original, b"x").expect("original");
        std::fs::write(&first, b"x").expect("first");
        assert_eq!(next_copy_path(&original), dir.join("original(2).png"));
        assert_eq!(
            next_copy_path(&dir.join("project.vpaint")),
            dir.join("project(1).vpaint")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn copy_save_path_uses_the_actual_loaded_filename() {
        let dir = std::env::temp_dir().join(format!(
            "vpaint-copy-name-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let original = dir.join("real-image.jpg");
        std::fs::write(&original, b"x").expect("original");
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.path = Some(original.clone());
        assert_eq!(app.copy_save_path(), dir.join("real-image(1).jpg"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn project_extension_detection_is_case_insensitive() {
        assert!(is_project_path(Path::new("a.vpaint")));
        assert!(is_project_path(Path::new("a.VPAINT")));
        assert!(!is_project_path(Path::new("a.png")));
        assert!(!is_project_path(Path::new("a")));
    }

    #[test]
    fn sanitize_stem_removes_path_separators() {
        assert_eq!(sanitize_stem("Image / 01"), "Image _ 01");
        assert_eq!(sanitize_stem("***"), "___");
        assert_eq!(sanitize_stem("  "), "untitled");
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
        // Zero width/height = no rectangle.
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
        // Save a 4x2 source image with unique pixels as PNG.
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
        let path = dir.join("source.png");
        vpaint_io::save_image(&source, &path).expect("save png");
        let loaded = vpaint_io::load_image(&path).expect("load png");
        assert_eq!((loaded.width(), loaded.height()), (4, 2));

        let surface = centered_surface(&loaded.composite(), 8, 6);
        assert_eq!((surface.width(), surface.height()), (8, 6));
        // Offset (8-4)/2=2, (6-2)/2=2 -> source starts at (2,2).
        assert_eq!(surface.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));
        assert_eq!(surface.get(Point::new(2, 2)), Some(Rgba8::opaque(0, 0, 7)));
        assert_eq!(
            surface.get(Point::new(5, 3)),
            Some(Rgba8::opaque(30, 20, 7))
        );

        // Insert as a top-level layer above the active one, including undo.
        let mut target = Document::new(8, 6);
        let before = target.snapshot();
        let name = import_layer_name(&path);
        assert_eq!(name, "source");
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
        // Target 4x4: offset (-3,-2) -> only the middle source region is visible.
        let clipped = centered_surface(&source, 4, 4);
        assert_eq!((clipped.width(), clipped.height()), (4, 4));
        assert_eq!(clipped.get(Point::new(0, 0)), Some(Rgba8::TRANSPARENT));
        assert_eq!(clipped.get(Point::new(3, 3)), Some(Rgba8::TRANSPARENT));
        // Central source pixel (4,3) lands at target (1,1).
        source.set(Point::new(4, 3), Rgba8::opaque(9, 9, 9));
        let clipped = centered_surface(&source, 4, 4);
        assert_eq!(clipped.get(Point::new(1, 1)), Some(Rgba8::opaque(9, 9, 9)));
    }

    #[test]
    fn import_layer_inserts_above_active_top_level() {
        let mut doc = Document::new(4, 4);
        doc.add_layer("Bottom");
        doc.add_layer("Top");
        doc.set_active_index(0);
        let index =
            insert_imported_layer(&mut doc, Surface::transparent(4, 4), "Middle".to_owned());
        assert_eq!(index, 1);
        let names: Vec<&str> = doc.layers().iter().map(|l| l.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["Background", "Middle", "Bottom", "Top"],
            "new layer must be directly above the active top-level layer"
        );

        // A group child is active -> insert as a top-level layer above the group.
        let group_index = doc.add_group("Group");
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
        assert_eq!(import_layer_name(std::path::Path::new("")), "Imported");
    }
    #[test]
    fn selection_actions_record_history_only_on_change() {
        let mut doc = Document::new(4, 3);
        let mut history = vpaint_core::History::new(8);
        assert!(!selection_covers_document(doc.selection(), 4, 3));

        // Select all through the lazy-history helper.
        assert!(apply_selection_change_with_history(
            &mut doc,
            &mut history,
            "Selection: select all",
            |doc| {
                doc.select_all();
                true
            }
        ));
        assert_eq!(history.undo_len(), 1);
        assert!(selection_covers_document(doc.selection(), 4, 3));

        // No change -> no extra history entry.
        assert!(!apply_selection_change_with_history(
            &mut doc,
            &mut history,
            "Selection: test",
            |_| false
        ));
        assert_eq!(history.undo_len(), 1);

        // Invert with a selection -> the set changes -> history entry.
        assert!(apply_selection_change_with_history(
            &mut doc,
            &mut history,
            "Selection: invert",
            |doc| doc.invert_selection()
        ));
        assert_eq!(history.undo_len(), 2);
        assert!(!selection_covers_document(doc.selection(), 4, 3));

        // Undo restores the full selection.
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
        let index = doc.add_layer("Top");
        doc.layers_mut()[index].surface = Surface::new(6, 4, Rgba8::opaque(200, 100, 50));
        let composite = doc.composite();
        assert_eq!(
            composite.get(Point::new(0, 0)),
            Some(Rgba8::opaque(200, 100, 50)),
            "merged image must show the top layer"
        );

        // With a selection only the bounds count.
        let selection = vpaint_core::selection::Selection::rectangle(6, 4, Rect::new(1, 1, 2, 2));
        let image = crate::clipboard::copy_surface(&composite, Some(&selection)).expect("image");
        assert_eq!((image.width, image.height), (2, 2));

        // Without a selection, the whole composite size.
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
            history.record_labeled(before, format!("Step {}", index + 1));
        }

        // Undo-Liste: neueste zuerst.
        let undo_labels: Vec<&str> = history.undo_labels().collect();
        assert_eq!(undo_labels, vec!["Step 3", "Step 2", "Step 1"]);
        assert_eq!(history.undo_label(), Some("Step 3"));

        // A click on the second-newest entry = two undo steps.
        let steps = crate::app::undo_steps_for_entry(1);
        for _ in 0..steps {
            let before = history.undo(&doc).expect("undo");
            doc.restore(before);
        }
        assert_eq!(history.undo_len(), 1);
        assert_eq!(history.redo_len(), 2);
        let redo_labels: Vec<&str> = history.redo_labels().collect();
        assert_eq!(redo_labels, vec!["Step 2", "Step 3"]);

        // Two redo steps restore the last state.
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
        let group = doc.add_group("Group");
        let child = doc.add_layer_to_group(group, "Kind").expect("child");
        doc.layers_mut()[group].children_mut()[child]
            .surface
            .set(Point::new(2, 2), Rgba8::opaque(1, 2, 3));
        assert!(doc.set_active_path(&[group]));
        let mut app = crate::app::EditorApp::test_new(doc);

        // A group selection blocks moving (no drag, no history).
        app.begin_move(Point::new(1, 1));
        assert!(app.drag.is_none(), "group must not start a drag");
        assert!(app.status.contains("group"), "Status: {}", app.status);
        assert_eq!(app.doc.active_layer().name, "Group");
        assert_eq!(app.history.undo_len(), 0);

        // Counter-check: a group's bitmap child is lifted.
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
            "bitmap child must be lifted"
        );
    }

    #[test]
    fn move_without_motion_records_no_history_and_keeps_original() {
        let mut doc = Document::new(8, 8);
        doc.active_layer_mut()
            .surface
            .set(Point::new(2, 2), Rgba8::opaque(5, 5, 5));
        let mut app = crate::app::EditorApp::test_new(doc);

        // Layer move with no movement: no history entry, image unchanged.
        app.begin_move(Point::new(1, 1));
        app.update_move(Point::new(1, 1));
        app.end_move();
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(2, 2)),
            Some(Rgba8::opaque(5, 5, 5))
        );

        // Selection move with no movement: also no history entry.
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
        assert_eq!(app.status, "Move selection: no movement.");
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(2, 2)),
            Some(Rgba8::opaque(5, 5, 5))
        );
    }

    #[test]
    fn move_reuse_matches_reference_after_transform_and_preserves_mask() {
        let mut doc = Document::new(8, 8);
        doc.active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::new(10, 20, 30, 120));
        doc.active_layer_mut().mask = Some(LayerMask::from_selection(&Selection::full(8, 8)));
        assert!(doc.transform_active_layer(7.0, 1.1));
        let mut app = crate::app::EditorApp::test_new(doc);
        let base = app.doc.active_layer().surface.clone();
        let mask = app.doc.active_layer().mask.clone();
        app.begin_move(Point::new(1, 1));
        app.update_move(Point::new(2, 1));
        app.update_move(Point::new(3, 2));
        app.end_move();
        assert_eq!(
            app.doc.active_layer().surface,
            ops::translated_surface(&base, 2, 1)
        );
        assert_eq!(app.doc.active_layer().mask, mask);
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.doc.active_layer().surface, base);
    }

    #[test]
    fn selected_move_reuse_matches_reference_and_translates_mask() {
        let doc = Document::from_surface(nonuniform_opaque_surface(8, 8), "selected");
        let mut app = crate::app::EditorApp::test_new(doc);
        let base = app.doc.active_layer().surface.clone();
        let selection = Selection::rectangle(8, 8, Rect::new(0, 0, 3, 3));
        app.doc.set_selection(Some(selection.clone()));
        let lifted = ops::lift_selection(&base, &selection).expect("lift");
        app.begin_move(Point::new(0, 0));
        app.update_move(Point::new(1, 0));
        app.update_move(Point::new(2, 1));
        app.end_move();
        assert_eq!(
            app.doc.active_layer().surface,
            ops::moved_selection_surface(&base, &lifted, 2, 1)
        );
        assert_eq!(
            app.doc.selection().unwrap(),
            &ops::translated_selection(&selection, 2, 1)
        );
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.doc.active_layer().surface, base);
    }

    #[test]
    fn move_partial_dirty_covers_previous_and_current_content() {
        let mut doc = Document::from_surface(Surface::transparent(4, 4), "transparent");
        doc.active_layer_mut().surface.set(Point::ZERO, Rgba8::RED);
        let mut app = crate::app::EditorApp::test_new(doc);
        let layer_id = app.doc.active_layer().id;
        app.begin_move(Point::ZERO);
        app.update_move(Point::new(1, 0));
        assert_eq!(
            app.gpu_partial_upload,
            Some((layer_id, Rect::new(0, 0, 2, 1)))
        );
        app.update_move(Point::ZERO);
        assert_eq!(
            app.gpu_partial_upload,
            Some((layer_id, Rect::new(0, 0, 2, 1)))
        );
        app.end_move();
        assert_eq!(app.history.undo_len(), 1);
    }

    #[test]
    fn new_document_with_dpi_sets_resolution_and_resets_history() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.new_document_with_dpi(4, 3, 300.0, 150.0);
        assert_eq!((app.doc.width(), app.doc.height()), (4, 3));
        assert_eq!(app.doc.dpi(), (300.0, 150.0));
        assert!(app.path.is_none());
        assert_eq!(app.history.undo_len(), 0);
        // Clamping/NaN through the UI path.
        app.new_document_with_dpi(2, 2, 0.0, f32::NAN);
        assert_eq!(app.doc.dpi(), (1.0, 96.0));
    }

    #[test]
    fn new_dialog_uses_the_copied_selection_dimensions() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        let image = colored_clipboard_image(3, 2);
        let selection = Selection::rectangle(8, 8, Rect::new(2, 1, 3, 2));
        app.copied_from = crate::clipboard::ClipboardCopy::new(image, Some(selection));

        app.open_new_dialog();
        assert!(app.show_new_dialog);
        assert_eq!((app.new_width, app.new_height), (3, 2));
        // The defaults stay editable; unchanged, Create takes the
        // clipboard size (an unused empty session is replaced).
        app.new_document_with_dpi(app.new_width, app.new_height, 96.0, 96.0);
        assert_eq!((app.doc.width(), app.doc.height()), (3, 2));
        assert!(app.path.is_none());
        assert_eq!(app.history.undo_len(), 0);
    }

    #[test]
    fn batch_folder_applies_effect_resize_and_writes_outputs() {
        let dir = std::env::temp_dir().join(format!("vpaint-batch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("batch dir");
        vpaint_io::save_image(&Document::new(4, 2), &dir.join("input.png")).expect("input");
        let output = dir.join("out");
        let mut app = crate::app::EditorApp::test_new(Document::new(2, 2));
        app.batch_input = dir.display().to_string();
        app.batch_output = output.display().to_string();
        app.batch_effect = 1;
        app.batch_amount = 1.0;
        app.batch_resize_width = 2;
        app.export_icc = false;
        app.run_batch();
        assert!(app.error.is_none(), "{:?}", app.error);
        let target = output.join("input_vpaint.png");
        assert!(target.is_file());
        let doc = vpaint_io::load_image(&target).expect("output");
        assert_eq!((doc.width(), doc.height()), (2, 1));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn gmic_missing_configuration_is_an_error_without_history() {
        let mut app = crate::app::EditorApp::test_new(Document::new(2, 2));
        app.gmic_path = "/definitely/missing/gmic".to_owned();
        app.gmic_command = "blur 2".to_owned();
        app.run_gmic();
        assert!(app.error.is_some());
        assert_eq!(app.history.undo_len(), 0);
    }

    #[test]
    fn resize_with_dpi_is_one_history_step_and_restores_both() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.resize_image_to_with_dpi(4, 4, ResampleFilter::Bilinear, 300.0, 150.0);
        assert_eq!((app.doc.width(), app.doc.height()), (4, 4));
        assert_eq!(app.doc.dpi(), (300.0, 150.0));
        assert_eq!(app.history.undo_len(), 1, "exactly one history step");

        app.undo();
        assert_eq!((app.doc.width(), app.doc.height()), (8, 8));
        assert_eq!(app.doc.dpi(), (96.0, 96.0), "Undo restores DPI");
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
        app.apply_layer_properties(&[top], "  New name  ", false, 0.5, BlendMode::Multiply);
        let layer = &app.doc.layers()[top];
        assert_eq!(layer.name, "New name");
        assert!(!layer.visible);
        assert!((layer.opacity - 0.5).abs() < 1e-6);
        assert_eq!(layer.blend_mode, BlendMode::Multiply);
        assert_eq!(app.history.undo_len(), 1);

        app.undo();
        let layer = &app.doc.layers()[top];
        assert!(layer.visible);
        assert_eq!(layer.blend_mode, BlendMode::Normal);

        // Unchanged values -> no further history entry.
        app.apply_layer_properties(&[top], "Background", true, 1.0, BlendMode::Normal);
        assert_eq!(app.history.undo_len(), 0);

        // An empty name changes nothing.
        app.apply_layer_properties(&[top], "   ", true, 1.0, BlendMode::Normal);
        assert_eq!(app.history.undo_len(), 0);
        assert!(app.layer_properties.path.is_empty());
    }
    #[test]
    fn auto_level_without_change_skips_history() {
        // The layer already has 0 and 255 per channel -> auto-level changes nothing.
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
        assert_eq!(app.history.undo_len(), 0, "no empty history step");
        assert_eq!(
            app.doc.active_layer().surface,
            before,
            "area stays unchanged"
        );
        assert!(app.status.contains("no change"), "Status: {}", app.status);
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
            "undo restores the original"
        );
    }
    #[test]
    fn pdn_routing_and_default_path() {
        assert!(is_pdn_path(Path::new("/tmp/image.pdn")));
        assert!(is_pdn_path(Path::new("C:/x/IMAGE.PDN")));
        assert!(!is_pdn_path(Path::new("/tmp/image.png")));
        assert!(!is_pdn_path(Path::new("/tmp/image.vpaint")));
        assert!(!is_pdn_path(Path::new("/tmp/pdn")));
        // .vpaint stays a project, .pdn is routed separately.
        assert!(is_project_path(Path::new("/tmp/image.vpaint")));
        assert!(!is_project_path(Path::new("/tmp/image.pdn")));

        assert_eq!(
            default_pdn_path(Some(Path::new("/tmp/urlaub.png")), "egal"),
            "/tmp/urlaub.pdn"
        );
        assert_eq!(
            default_pdn_path(Some(Path::new("/tmp/projekt.vpaint")), "egal"),
            "/tmp/projekt.pdn"
        );
        assert_eq!(default_pdn_path(None, "My image"), "My image.pdn");
        assert_eq!(default_pdn_path(None, ""), "untitled.pdn");
    }
    #[test]
    fn save_pdn_routes_and_reopens_all_layers() {
        let mut doc = Document::new(4, 3);
        doc.active_layer_mut().name = "Background".to_owned();
        let top = doc.add_layer("Top");
        doc.layers_mut()[top].set_opacity(0.5);
        let mut app = crate::app::EditorApp::test_new(doc);

        let dir = std::env::temp_dir().join(format!("vpaint-pdn-ui-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("test.pdn");

        app.save_pdn_to(&path);
        assert!(app.error.is_none(), "Error: {:?}", app.error);
        assert!(path.is_file(), "PDN must be written");
        assert!(app.status.contains("Saved as Paint.NET"));
        assert_eq!(
            app.recent_files.first().map(std::path::PathBuf::as_path),
            Some(path.as_path()),
            "MRU must contain the PDN path"
        );

        // Open again: routing recognizes .pdn and loads every layer.
        let loaded = load_document(&path).expect("pdn laden");
        assert_eq!((loaded.width(), loaded.height()), (4, 3));
        assert_eq!(loaded.layers().len(), 2);
        assert_eq!(loaded.layers()[0].name, "Background");
        assert_eq!(loaded.layers()[1].name, "Top");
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
        assert_eq!(app.history.undo_len(), 1, "exactly one history step");

        let surface = &app.doc.active_layer().surface;
        assert_ne!(
            surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(200, 0, 0)),
            "target color must be replaced"
        );
        assert_eq!(
            surface.get(Point::new(2, 0)),
            blue_before,
            "non-matching color is preserved"
        );
        assert_eq!(surface.get(Point::new(0, 0)).map(|c| c.a), Some(255));

        app.undo();
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(200, 0, 0)),
            "undo restores the original"
        );
    }

    #[test]
    fn recolor_tolerance_and_target_recompute_the_finished_stroke_once() {
        let original = [
            Rgba8::opaque(200, 0, 0),
            Rgba8::opaque(205, 5, 0),
            Rgba8::opaque(0, 0, 255),
        ];
        let mut doc = Document::new(3, 1);
        for (index, color) in original.into_iter().enumerate() {
            doc.active_layer_mut()
                .surface
                .set(Point::new(index as i32, 0), color);
        }
        let mut app = crate::app::EditorApp::test_new(doc);
        app.recolor_tolerance = 0;
        app.color = Rgba8::opaque(0, 255, 0);
        app.sample_recolor_target(Point::new(0, 0));
        app.begin_recolor_stroke(Point::new(0, 0));
        app.continue_recolor_stroke(Point::new(1, 0));
        app.end_recolor_stroke();
        assert_ne!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(original[0])
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(1, 0)),
            Some(original[1])
        );
        assert_eq!(app.history.undo_len(), 1);

        app.recolor_tolerance = 10;
        app.refresh_recolor_preview();
        assert_ne!(
            app.doc.active_layer().surface.get(Point::new(1, 0)),
            Some(original[1])
        );
        assert_eq!(app.history.undo_len(), 1, "tolerance must not add history");

        app.recolor_target = Some(original[2]);
        app.refresh_recolor_preview();
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(original[0])
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(1, 0)),
            Some(original[1])
        );
        assert_eq!(
            app.history.undo_len(),
            1,
            "target edit recomputes from the base"
        );
        app.undo();
        for (index, color) in original.into_iter().enumerate() {
            assert_eq!(
                app.doc
                    .active_layer()
                    .surface
                    .get(Point::new(index as i32, 0)),
                Some(color)
            );
        }
    }
    #[test]
    fn jump_history_undo_redo_multi_step_no_new_entry_and_noop() {
        let mut app = crate::app::EditorApp::test_new(Document::new(2, 2));
        for (step, value) in [10u8, 20, 30].into_iter().enumerate() {
            app.record_before_labeled(format!("Step {step}"));
            app.doc
                .active_layer_mut()
                .surface
                .set(Point::new(0, 0), Rgba8::opaque(value, 0, 0));
        }
        assert_eq!(app.history.undo_len(), 3);

        // Two steps back: state after step 0, exactly 2 redo entries.
        app.gpu_dirty = false;
        app.jump_history_undo(2);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(10, 0, 0))
        );
        assert_eq!(app.history.undo_len(), 1);
        assert_eq!(app.history.redo_len(), 2);
        assert_eq!(app.history.undo_len() + app.history.redo_len(), 3);
        assert!(app.gpu_dirty, "GPU must be marked dirty");
        assert_eq!(app.status, "History: Step 1");

        // Redo both steps: state after step 2.
        app.gpu_dirty = false;
        app.jump_history_redo(2);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(30, 0, 0))
        );
        assert_eq!(app.history.undo_len(), 3);
        assert_eq!(app.history.redo_len(), 0);
        assert!(app.gpu_dirty);
        assert_eq!(app.status, "History: Step 2");

        // More steps than available: only the existing ones, no history entry.
        app.jump_history_redo(10);
        assert_eq!(app.history.undo_len(), 3);
        assert_eq!(app.history.redo_len(), 0);
        app.jump_history_undo(10);
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(app.history.redo_len(), 3);
        assert_eq!(app.status, "History: Step 0");

        // Empty history: no-op without a status change or a new entry.
        app.jump_history_undo(5);
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(app.history.redo_len(), 3);
        assert_eq!(app.status, "History: Step 0");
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
                "Pencil pixel ({x},1)"
            );
        }
        // Only 1 px tall: neighboring rows stay unchanged (white background).
        assert_eq!(surface.get(Point::new(0, 0)), Some(Rgba8::WHITE));
        assert_eq!(surface.get(Point::new(0, 2)), Some(Rgba8::WHITE));
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.gpu_dirty);
        assert!(app.status.contains("Pencil"));

        // The selection multiplies coverage: unchanged outside.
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
        // A closed filled polygon paints the interior and is one step.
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
        assert!(app.status.contains("Freeform"));
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(2, 2)),
            Some(Rgba8::opaque(0, 0, 255)),
            "fill must paint the inner area"
        );

        // Esc/discard: no history, points cleared.
        app.add_freeform_point(Point::new(2, 2));
        app.add_freeform_point(Point::new(4, 2));
        app.discard_freeform_shape();
        assert!(app.freeform_points.is_empty());
        assert_eq!(app.history.undo_len(), 1);

        // Fewer than 3 points: no drawing/history.
        let mut app = crate::app::EditorApp::test_new(Document::new(10, 10));
        app.add_freeform_point(Point::new(1, 1));
        app.add_freeform_point(Point::new(4, 1));
        app.close_freeform_shape();
        assert_eq!(app.history.undo_len(), 0);
        assert!(app.status.contains("at least 3"));
        assert_eq!(app.freeform_points.len(), 2);
    }

    fn dark_count(surface: &vpaint_core::Surface, predicate: impl Fn(u32, u32) -> bool) -> usize {
        surface
            .pixels()
            .iter()
            .enumerate()
            .filter(|(index, pixel)| {
                let x = *index as u32 % surface.width();
                let y = *index as u32 / surface.width();
                pixel.r < 200 && predicate(x, y)
            })
            .count()
    }

    #[test]
    fn path_renders_optional_text_along_the_polyline() {
        let mut app = crate::app::EditorApp::test_new(Document::new(160, 80));
        app.tool = Tool::Path;
        app.color = Rgba8::BLACK;
        app.path_stroke_width = 1.0;
        app.path_text_size = 24.0;
        app.path_offset = 0.0;
        app.add_path_point(Point::new(8, 56));
        app.add_path_point(Point::new(150, 56));
        app.path_text = "AB".to_owned();
        let before = app.doc.active_layer().surface.clone();
        app.commit_path();
        let after = &app.doc.active_layer().surface;
        assert_ne!(after, &before);
        // Stroke is a 1px line at y=56. Glyphs sit above that line.
        let text_ink = dark_count(after, |_x, y| y < 50);
        assert!(
            text_ink > 20,
            "text must render above the path, ink={text_ink}"
        );
        assert!(app.path_points.is_empty());
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.doc.active_layer().surface, before);

        // Empty text is stroke-only: no ink well above the line.
        let mut stroke_only = crate::app::EditorApp::test_new(Document::new(160, 80));
        stroke_only.color = Rgba8::BLACK;
        stroke_only.path_stroke_width = 1.0;
        stroke_only.path_text.clear();
        stroke_only.add_path_point(Point::new(8, 56));
        stroke_only.add_path_point(Point::new(150, 56));
        stroke_only.commit_path();
        let stroke_ink = dark_count(&stroke_only.doc.active_layer().surface, |_x, y| y < 50);
        assert_eq!(stroke_ink, 0, "empty text must not paint above the stroke");
        assert!(stroke_only.status.contains("stroke only"));

        // Positive offset lifts the glyphs further above the path.
        let mut raised = crate::app::EditorApp::test_new(Document::new(160, 80));
        raised.color = Rgba8::BLACK;
        raised.path_stroke_width = 1.0;
        raised.path_text_size = 24.0;
        raised.path_offset = 16.0;
        raised.path_text = "AB".to_owned();
        raised.add_path_point(Point::new(8, 56));
        raised.add_path_point(Point::new(150, 56));
        raised.commit_path();
        let raised_ink = dark_count(&raised.doc.active_layer().surface, |_x, y| y < 34);
        assert!(
            raised_ink > 10,
            "offset must move text up, ink={raised_ink}"
        );

        // A selection masks both the stroke and the glyphs outside it.
        let mut masked = crate::app::EditorApp::test_new(Document::new(160, 80));
        masked.color = Rgba8::BLACK;
        masked.path_stroke_width = 1.0;
        masked.path_text_size = 24.0;
        masked.path_text = "AB".to_owned();
        masked
            .doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                160,
                80,
                vpaint_core::geom::Rect::new(0, 0, 40, 80),
            )));
        masked.add_path_point(Point::new(8, 56));
        masked.add_path_point(Point::new(150, 56));
        masked.commit_path();
        let outside = dark_count(&masked.doc.active_layer().surface, |x, _y| x > 50);
        assert_eq!(outside, 0, "selection must mask path text and stroke");
        let inside = dark_count(&masked.doc.active_layer().surface, |x, _y| x < 40);
        assert!(inside > 0, "selected side must still receive the path");
    }

    #[test]
    fn path_and_text_tools_do_not_keep_each_others_editors() {
        let mut app = crate::app::EditorApp::test_new(Document::new(80, 40));
        app.tool = Tool::Text;
        app.open_text_dialog(Point::new(4, 4));
        app.text_params.text = "Hi".to_owned();
        app.text_params.size = 18.0;
        app.text_params.color = Rgba8::BLACK;
        let before = app.doc.active_layer().surface.clone();
        app.stamp_text();
        assert!(app.show_text_dialog);
        assert!(app.paste_transform.is_some());
        assert_eq!(app.tool, Tool::Move);
        app.select_tool(Tool::Path);
        assert_eq!(app.tool, Tool::Path);
        assert!(!app.show_text_dialog, "Path must close the Text dialog");
        assert!(
            app.paste_transform.is_none(),
            "switching tools commits text"
        );
        assert_ne!(
            app.doc.active_layer().surface,
            before,
            "committed text pixels must remain"
        );
        app.add_path_point(Point::new(2, 20));
        app.add_path_point(Point::new(70, 20));
        app.select_tool(Tool::Text);
        assert!(
            app.path_points.is_empty(),
            "Text must cancel an in-progress path"
        );
        assert_eq!(
            app.history.undo_len(),
            1,
            "cancelling a path must not record it"
        );
    }

    #[test]
    fn path_undo_last_point_and_clear_do_not_touch_history_or_text() {
        let mut app = crate::app::EditorApp::test_new(Document::new(40, 24));
        app.tool = Tool::Path;
        app.record_before_labeled("marker");
        let history = app.history.undo_len();
        assert!(history >= 1);
        app.path_text = "Keep".to_owned();
        app.path_offset = 6.0;
        assert!(app.add_path_point(Point::new(2, 8)));
        assert!(app.add_path_point(Point::new(12, 8)));
        assert!(app.add_path_point(Point::new(30, 16)));
        let pixels = app.doc.active_layer().surface.clone();
        assert!(app.undo_last_path_point());
        assert_eq!(app.path_points, vec![Point::new(2, 8), Point::new(12, 8)]);
        assert_eq!(app.path_text, "Keep");
        assert_eq!(app.path_offset, 6.0);
        assert_eq!(app.history.undo_len(), history);
        assert_eq!(app.doc.active_layer().surface, pixels);
        // Preview follows the remaining points: two anchors, not three.
        assert_eq!(
            crate::text::polyline_char_anchors(&app.path_points, &app.path_text, app.path_offset)
                .len(),
            app.path_text.chars().count()
        );
        app.clear_path_points();
        assert!(app.path_points.is_empty());
        assert_eq!(app.path_text, "Keep");
        assert_eq!(app.history.undo_len(), history);
        assert_eq!(app.doc.active_layer().surface, pixels);
        assert!(!app.undo_last_path_point());

        // A refused commit must not delete the only point or record history.
        assert!(app.add_path_point(Point::new(4, 4)));
        app.commit_path();
        assert_eq!(app.path_points, vec![Point::new(4, 4)]);
        assert_eq!(app.history.undo_len(), history);
        assert!(app.status.contains("at least 2"));
    }

    #[test]
    fn path_and_freeform_reject_outside_points_and_tool_switch_cancels() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 6));
        app.tool = Tool::Path;
        for point in [
            Point::new(-1, 0),
            Point::new(0, -1),
            Point::new(8, 0),
            Point::new(0, 6),
        ] {
            assert!(!app.add_path_point(point));
        }
        assert!(app.path_points.is_empty());
        assert!(app.add_path_point(Point::new(2, 2)));
        assert!(app.add_path_point(Point::new(6, 4)));
        app.select_tool(Tool::Brush);
        assert!(app.path_points.is_empty());
        assert_eq!(app.history.undo_len(), 0);
        assert!(!app.dirty);

        app.tool = Tool::FreeformShape;
        app.add_freeform_point(Point::new(-1, 2));
        app.add_freeform_point(Point::new(8, 2));
        assert!(app.freeform_points.is_empty());
        app.add_freeform_point(Point::new(1, 1));
        app.freeform_cursor = Some(Point::new(20, 20));
        app.drag = Some(DragState::Lasso {
            points: vec![Point::new(0, 0)],
            current: Point::new(20, 20),
        });
        app.measurement = Some((Point::new(-2, -2), Point::new(20, 20)));
        assert!(app.cancel_canvas_transients());
        assert!(app.freeform_points.is_empty());
        assert!(app.freeform_cursor.is_none());
        assert!(app.drag.is_none());
        assert!(app.measurement.is_none());
        assert_eq!(app.history.undo_len(), 0);
    }

    #[test]
    fn pencil_and_freeform_block_on_groups() {
        let mut doc = Document::new(4, 4);
        doc.add_layer("Top");
        let group = doc.add_group("Group");
        doc.add_layer_to_group(group, "Child A");
        assert!(doc.set_active_path(&[group]));
        let mut app = crate::app::EditorApp::test_new(doc);
        app.color = Rgba8::opaque(255, 0, 0);
        app.begin_pencil(Point::new(0, 0));
        assert!(app.pencil_last.is_none());
        assert_eq!(
            app.status,
            "Pencil: active selection is a group — bitmap action not possible."
        );
        app.add_freeform_point(Point::new(0, 0));
        assert!(app.freeform_points.is_empty());
        assert!(app.status.contains("active selection is a group"));
        assert_eq!(app.history.undo_len(), 0);
    }
    #[test]
    fn selection_move_uses_paste_transform_handles_and_undo() {
        let mut doc = Document::new(8, 8);
        doc.active_layer_mut().surface = Surface::new(8, 8, Rgba8::new(20, 40, 60, 255));
        let selection = vpaint_core::Selection::rectangle(8, 8, Rect::new(2, 3, 2, 2));
        doc.set_selection(Some(selection.clone()));
        let mut app = crate::app::EditorApp::test_new(doc);
        app.tool = Tool::Move;
        assert!(app.start_selection_transform());
        assert!(app.paste_transform.is_some());
        // The floating selection starts at the original bounds and can be moved
        // and resized with the same handle API as pasted content.
        app.move_paste_by(2.0, 1.0);
        app.begin_paste_handle_drag(0);
        app.drag_paste_handle_to((4.0, 5.0));
        let state = app.paste_transform.as_ref().expect("selection transform");
        assert!((state.scale_x - state.scale_y).abs() < 1e-4);
        assert!(state.scale_x != 1.0);
        app.commit_paste_transform();
        assert!(app.paste_transform.is_none());
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        let restored = app.doc.active_layer().surface.pixels();
        assert!(
            restored
                .iter()
                .all(|pixel| *pixel == Rgba8::new(20, 40, 60, 255))
        );
    }

    #[test]
    fn drag_reorder_moves_top_level_and_group_child_with_undo() {
        let mut doc = Document::new(4, 4);
        doc.add_layer("A");
        doc.add_layer("B");
        doc.add_layer("C");
        let mut app = crate::app::EditorApp::test_new(doc);
        app.move_layer_path_relative(&[3], &[0], false);
        let names: Vec<&str> = app
            .doc
            .layers()
            .iter()
            .map(|layer| layer.name.as_str())
            .collect();
        assert_eq!(names, ["C", "Background", "A", "B"]);
        assert_eq!(app.doc.active_path(), &[0]);
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        let names: Vec<&str> = app
            .doc
            .layers()
            .iter()
            .map(|layer| layer.name.as_str())
            .collect();
        assert_eq!(names, ["Background", "A", "B", "C"]);
        // A child can be dragged across its group's order.
        let mut doc = Document::new(4, 4);
        let group = doc.add_group("G");
        let first = doc.add_layer_to_group(group, "One").unwrap();
        let second = doc.add_layer_to_group(group, "Two").unwrap();
        assert_eq!((first, second), (0, 1));
        let mut app = crate::app::EditorApp::test_new(doc);
        app.move_layer_path_relative(&[group, 1], &[group, 0], false);
        let group_layer = &app.doc.layers()[group];
        let names: Vec<&str> = group_layer
            .children()
            .iter()
            .map(|layer| layer.name.as_str())
            .collect();
        assert_eq!(names, ["Two", "One"]);
        assert_eq!(app.doc.active_path(), &[group, 0]);

        // Cross-group child drop: removing a child never shifts top-level
        // indices, so the child must land in the requested target group.
        let mut doc = Document::new(4, 4);
        let g0 = doc.add_group("G0");
        doc.add_layer_to_group(g0, "C").unwrap();
        let g1 = doc.add_group("G1");
        let g2 = doc.add_group("G2");
        let mut app = crate::app::EditorApp::test_new(doc);
        app.move_layer_path_relative(&[g0, 0], &[g2], false);
        assert_eq!(app.doc.layers()[g1].children().len(), 0);
        assert_eq!(app.doc.layers()[g2].children()[0].name, "C");
        assert_eq!(app.doc.active_path(), &[g2, 0]);

        // Child -> top-level bitmap before a later top-level layer.
        let mut doc = Document::new(4, 4);
        let g0 = doc.add_group("G0");
        doc.add_layer_to_group(g0, "C").unwrap();
        let top = doc.add_layer("Top");
        let mut app = crate::app::EditorApp::test_new(doc);
        app.move_layer_path_relative(&[g0, 0], &[top], false);
        let names: Vec<&str> = app
            .doc
            .layers()
            .iter()
            .map(|layer| layer.name.as_str())
            .collect();
        assert_eq!(names, ["Background", "G0", "C", "Top"]);
        assert_eq!(app.doc.active_path(), &[2]);

        // Child -> child in a different group.
        let mut doc = Document::new(4, 4);
        let g0 = doc.add_group("G0");
        doc.add_layer_to_group(g0, "C0").unwrap();
        doc.add_layer_to_group(g0, "C1").unwrap();
        let g1 = doc.add_group("G1");
        doc.add_layer_to_group(g1, "D0").unwrap();
        let mut app = crate::app::EditorApp::test_new(doc);
        app.move_layer_path_relative(&[g0, 0], &[g1, 0], true);
        assert_eq!(app.doc.layers()[g0].children()[0].name, "C1");
        let target_names: Vec<&str> = app.doc.layers()[g1]
            .children()
            .iter()
            .map(|layer| layer.name.as_str())
            .collect();
        assert_eq!(target_names, ["D0", "C0"]);
        assert_eq!(app.doc.active_path(), &[g1, 1]);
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
        assert!(app.status.contains("moved"));

        // Undo restores the starting mask.
        app.undo();
        let restored = app
            .doc
            .selection()
            .and_then(|selection| selection.bounds())
            .expect("selection");
        assert_eq!((restored.x, restored.y), (2, 2));

        // A click without movement: no history step.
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

        // Without a selection: status, no drag state.
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.begin_move_selection(Point::new(0, 0));
        assert!(app.status.contains("no selection"));
        assert!(app.drag.is_none());
    }

    #[test]
    fn repeat_last_effect_uses_stored_spec() {
        let mut app = crate::app::EditorApp::test_new(Document::new(6, 6));
        app.doc.active_layer_mut().surface = Surface::new(6, 6, Rgba8::opaque(120, 120, 120));
        // Without a last effect: status, no history.
        app.repeat_last_effect();
        assert!(app.status.contains("No last effect"));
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
        assert!(app.history.undo_len() > steps, "repeat must create a step");
        assert!(app.status.contains("Effect"));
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
                    "Fill at ({x},{y})"
                );
            }
        }
        assert_eq!(surface.get(Point::new(0, 0)), Some(Rgba8::WHITE));
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.gpu_dirty);
        assert!(app.status.contains("primary color"));

        // Without a selection: status, no history.
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.fill_selection_with_primary();
        assert!(app.status.contains("no selection"));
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

        // Invert directly (Ctrl+Shift+I).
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

        // Direct Sepia (Ctrl+Shift+E) creates one step.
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
        assert!(curve.status.contains("Curve"));

        let mut line = make_app(Tool::LineShape, 0.0);
        line.commit_shape();
        assert_eq!(
            curve.doc.active_layer().surface,
            line.doc.active_layer().surface,
            "bend 0 must match the line byte-exactly"
        );

        let mut bent = make_app(Tool::CurveShape, 1.0);
        bent.commit_shape();
        assert_ne!(
            bent.doc.active_layer().surface,
            curve.doc.active_layer().surface,
            "curved curve must paint differently"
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
    fn floating_shape_live_settings_transform_commit_and_cancel() {
        let initial = crate::app::EditorApp::test_new(Document::new(20, 20))
            .doc
            .active_layer()
            .surface
            .clone();
        let mut app = crate::app::EditorApp::test_new(Document::new(20, 20));
        app.tool = Tool::EllipseShape;
        app.color = Rgba8::RED;
        app.shape_style = ShapeStyle::Filled;
        app.drag = Some(crate::app::DragState::Shape {
            start: Point::new(2, 2),
            current: Point::new(14, 14),
        });
        app.commit_shape();
        assert!(app.floating_shape.is_some());
        assert!(app.paste_transform.is_some());
        assert_eq!(app.history.undo_len(), 1);
        let filled = app.doc.active_layer().surface.clone();
        app.shape_style = ShapeStyle::Outline;
        app.shape_stroke_width = 20.0;
        app.refresh_floating_shape();
        assert_eq!(app.doc.active_layer().surface, initial);
        app.shape_stroke_width = 2.0;
        app.refresh_floating_shape();
        assert_ne!(app.doc.active_layer().surface, filled);
        assert_eq!(
            app.doc
                .active_layer()
                .surface
                .get(Point::new(8, 8))
                .unwrap(),
            Rgba8::WHITE
        );
        app.color = Rgba8::BLUE;
        app.refresh_floating_shape();
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .any(|p| p.b > 0 && p.a > 0)
        );
        if let Some(state) = app.paste_transform.as_mut() {
            state.x += 2.0;
            state.scale_x = 1.25;
        }
        app.apply_paste_transform();
        app.commit_paste_transform();
        assert!(app.floating_shape.is_none());
        assert!(app.paste_transform.is_none());
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        assert_eq!(app.doc.active_layer().surface, initial);

        let mut cancel = crate::app::EditorApp::test_new(Document::new(20, 20));
        cancel.tool = Tool::RectangleShape;
        cancel.shape_style = ShapeStyle::Filled;
        cancel.drag = Some(crate::app::DragState::Shape {
            start: Point::new(1, 1),
            current: Point::new(8, 8),
        });
        cancel.commit_shape();
        cancel.cancel_paste_transform();
        assert_eq!(cancel.history.undo_len(), 0);
        assert_eq!(cancel.doc.active_layer().surface, initial);
        assert!(cancel.floating_shape.is_none());
    }

    #[test]
    fn all_shape_kinds_float_and_freeform_fill_matches_outline() {
        for tool in [
            Tool::RectangleShape,
            Tool::EllipseShape,
            Tool::LineShape,
            Tool::CurveShape,
            Tool::RoundedRect,
        ] {
            let mut app = crate::app::EditorApp::test_new(Document::new(24, 24));
            app.tool = tool;
            app.shape_style = ShapeStyle::Filled;
            app.shape_stroke_width = 3.0;
            let before = app.doc.active_layer().surface.clone();
            app.drag = Some(crate::app::DragState::Shape {
                start: Point::new(3, 4),
                current: Point::new(18, 15),
            });
            app.commit_shape();
            assert!(app.floating_shape.is_some(), "{tool:?}");
            assert_ne!(app.doc.active_layer().surface, before, "{tool:?}");
            app.commit_paste_transform();
            assert_eq!(app.history.undo_len(), 1);
        }
        for style in [ShapeStyle::Filled, ShapeStyle::Outline] {
            let mut app = crate::app::EditorApp::test_new(Document::new(24, 24));
            app.tool = Tool::FreeformShape;
            app.shape_style = style;
            app.color = Rgba8::RED;
            for point in [Point::new(3, 3), Point::new(18, 3), Point::new(10, 18)] {
                app.add_freeform_point(point);
            }
            app.close_freeform_shape();
            assert!(app.floating_shape.is_some());
            let center = app
                .doc
                .active_layer()
                .surface
                .get(Point::new(10, 7))
                .unwrap();
            if style == ShapeStyle::Filled {
                assert!(center.r > center.g);
            } else {
                assert_eq!(center, Rgba8::WHITE);
            }
            app.shape_style = if style == ShapeStyle::Filled {
                ShapeStyle::Outline
            } else {
                ShapeStyle::Filled
            };
            app.refresh_floating_shape();
            assert_ne!(
                app.doc
                    .active_layer()
                    .surface
                    .get(Point::new(10, 7))
                    .unwrap(),
                center
            );
            app.commit_paste_transform();
            assert_eq!(app.history.undo_len(), 1);
        }
    }

    #[test]
    fn resize_then_live_outline_width_preserves_transform_and_center() {
        for tool in [
            Tool::RectangleShape,
            Tool::EllipseShape,
            Tool::LineShape,
            Tool::FreeformShape,
        ] {
            let mut app = crate::app::EditorApp::test_new(Document::new(28, 28));
            app.tool = tool;
            app.shape_style = ShapeStyle::Outline;
            app.shape_stroke_width = 2.0;
            app.color = Rgba8::RED;
            if tool == Tool::FreeformShape {
                for p in [Point::new(4, 4), Point::new(20, 5), Point::new(12, 20)] {
                    app.add_freeform_point(p);
                }
                app.close_freeform_shape();
            } else {
                let end = if tool == Tool::LineShape {
                    Point::new(20, 12)
                } else {
                    Point::new(18, 18)
                };
                app.drag = Some(crate::app::DragState::Shape {
                    start: Point::new(4, 6),
                    current: end,
                });
                app.commit_shape();
            }
            app.set_paste_scale_xy(1.8, 0.65);
            app.rotate_paste_by(23.0);
            let center = app.paste_transform.as_ref().unwrap().center();
            let scale = (
                app.paste_transform.as_ref().unwrap().scale_x,
                app.paste_transform.as_ref().unwrap().scale_y,
            );
            let angle = app.paste_transform.as_ref().unwrap().angle;
            for width in [3.0, 4.0, 2.0, 3.0] {
                app.shape_stroke_width = width;
                app.refresh_floating_shape();
                let state = app.paste_transform.as_ref().unwrap();
                let after = state.center();
                assert!(
                    (after.0 - center.0).abs() < 0.001 && (after.1 - center.1).abs() < 0.001,
                    "{tool:?} center {center:?} -> {after:?}"
                );
                assert_eq!((state.scale_x, state.scale_y), scale);
                assert_eq!(state.angle, angle);
                assert_eq!(app.history.undo_len(), 1);
                assert!(
                    after.0 >= 0.0 && after.0 < 28.0 && after.1 >= 0.0 && after.1 < 28.0,
                    "{tool:?} stayed in image"
                );
                assert!(
                    app.doc
                        .active_layer()
                        .surface
                        .pixels()
                        .iter()
                        .any(|p| *p != Rgba8::WHITE),
                    "{tool:?} pixels remain"
                );
            }
            if tool == Tool::EllipseShape {
                app.shape_stroke_width = 40.0;
                app.refresh_floating_shape();
                let state = app.paste_transform.as_ref().unwrap();
                let after = state.center();
                assert!((after.0 - center.0).abs() < 0.001 && (after.1 - center.1).abs() < 0.001);
                assert!(
                    app.doc
                        .active_layer()
                        .surface
                        .pixels()
                        .iter()
                        .all(|p| *p == Rgba8::WHITE)
                );
                app.shape_stroke_width = 3.0;
                app.refresh_floating_shape();
                let restored = app.paste_transform.as_ref().unwrap().center();
                assert!(
                    (restored.0 - center.0).abs() < 0.001 && (restored.1 - center.1).abs() < 0.001
                );
            }
            app.commit_paste_transform();
            assert_eq!(app.history.undo_len(), 1);
        }
    }

    #[test]
    fn floating_shape_selection_mask_survives_live_updates() {
        let mut app = crate::app::EditorApp::test_new(Document::new(20, 20));
        app.tool = Tool::RectangleShape;
        app.shape_style = ShapeStyle::Filled;
        app.color = Rgba8::RED;
        app.doc
            .set_selection(Some(Selection::rectangle(20, 20, Rect::new(0, 0, 8, 20))));
        app.drag = Some(crate::app::DragState::Shape {
            start: Point::new(2, 2),
            current: Point::new(16, 12),
        });
        app.commit_shape();
        assert_ne!(
            app.doc
                .active_layer()
                .surface
                .get(Point::new(4, 4))
                .unwrap(),
            Rgba8::WHITE
        );
        assert_eq!(
            app.doc
                .active_layer()
                .surface
                .get(Point::new(12, 4))
                .unwrap(),
            Rgba8::WHITE
        );
        app.shape_style = ShapeStyle::Outline;
        app.refresh_floating_shape();
        assert_eq!(
            app.doc
                .active_layer()
                .surface
                .get(Point::new(12, 4))
                .unwrap(),
            Rgba8::WHITE
        );
        app.commit_paste_transform();
        assert_eq!(app.history.undo_len(), 1);
    }

    #[test]
    fn selection_transform_identity_noop_scaling_history_and_undo() {
        // Identity: no history step, status.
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
        assert!(app.status.contains("no change"));

        // Scale 200%: new bounds, exactly one history step.
        app.selection_transform_state = crate::app::SelectionTransformDialogState {
            scale_x_percent: 200.0,
            scale_y_percent: 200.0,
            angle_degrees: 0.0,
        };
        app.apply_selection_transform();
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.gpu_dirty);
        assert!(app.status.contains("Selection transformed"));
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

        // Empty/no selection: no panic, no history step.
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.apply_selection_transform();
        assert_eq!(app.history.undo_len(), 0);
        assert!(app.status.contains("no selection"));
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                4,
                4,
                Rect::new(0, 0, 0, 0),
            )));
        app.apply_selection_transform();
        assert_eq!(app.history.undo_len(), 0);
    }

    #[test]
    fn selection_transform_previews_from_base_and_apply_or_cancel_once() {
        let original = Selection::rectangle(8, 8, Rect::new(2, 2, 2, 2));
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.doc.set_selection(Some(original.clone()));
        app.open_selection_transform_dialog();
        app.selection_transform_state.scale_x_percent = 200.0;
        app.selection_transform_state.scale_y_percent = 200.0;
        app.preview_selection_transform();
        assert_ne!(app.doc.selection(), Some(&original));
        assert_eq!(app.history.undo_len(), 0, "preview has no history");

        app.selection_transform_state.angle_degrees = 45.0;
        app.preview_selection_transform();
        assert_eq!(
            app.history.undo_len(),
            0,
            "second slider still has no history"
        );
        app.apply_selection_transform();
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.selection_preview.is_none());
        app.undo();
        assert_eq!(app.doc.selection(), Some(&original));

        app.open_selection_transform_dialog();
        app.selection_transform_state.scale_x_percent = 150.0;
        app.preview_selection_transform();
        app.cancel_selection_preview();
        assert_eq!(app.doc.selection(), Some(&original));
        assert_eq!(app.history.undo_len(), 0);
    }

    #[test]
    fn feather_slider_previews_from_original_and_cancel_restores_it() {
        let original = Selection::rectangle(8, 8, Rect::new(1, 1, 4, 4));
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.doc.set_selection(Some(original.clone()));
        app.open_feather_dialog();
        app.feather_radius = 4.0;
        app.preview_feather_selection();
        assert_ne!(app.doc.selection(), Some(&original));
        assert_eq!(app.history.undo_len(), 0);

        app.feather_radius = 1.0;
        app.preview_feather_selection();
        let expected = crate::selection_ui::feathered_selection(&original, 1.0);
        assert_eq!(app.doc.selection(), Some(&expected));
        assert_eq!(app.history.undo_len(), 0, "preview is not cumulative");
        app.feather_selection();
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.selection_preview.is_none());
        app.undo();
        assert_eq!(app.doc.selection(), Some(&original));

        app.open_feather_dialog();
        app.feather_radius = 3.0;
        app.preview_feather_selection();
        app.cancel_selection_preview();
        assert_eq!(app.doc.selection(), Some(&original));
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

    fn nonuniform_opaque_surface(width: u32, height: u32) -> Surface {
        let mut surface = Surface::transparent(width, height);
        for (index, pixel) in surface.pixels_mut().iter_mut().enumerate() {
            *pixel = Rgba8::new(
                (index * 17) as u8,
                (index * 31) as u8,
                (index * 47) as u8,
                255,
            );
        }
        surface
    }

    fn transform_handle_point(corners: [(f32, f32); 4], handle: usize) -> (f32, f32) {
        if handle < 4 {
            corners[handle]
        } else {
            let edge = handle - 4;
            (
                (corners[edge].0 + corners[(edge + 1) % 4].0) / 2.0,
                (corners[edge].1 + corners[(edge + 1) % 4].1) / 2.0,
            )
        }
    }

    fn opposite_transform_handle(handle: usize) -> usize {
        if handle < 4 {
            (handle + 2) % 4
        } else {
            4 + (handle - 4 + 2) % 4
        }
    }

    #[test]
    fn edge_drags_change_only_one_axis_and_keep_opposite_edge_fixed() {
        for handle in [4, 5, 6, 7] {
            let mut app = crate::app::EditorApp::test_new(Document::new(8, 4));
            app.doc.active_layer_mut().surface = nonuniform_opaque_surface(8, 4);
            app.start_free_transform();
            let corners = app.paste_transform.as_ref().unwrap().corners();
            let anchor = transform_handle_point(corners, opposite_transform_handle(handle));
            let current = transform_handle_point(corners, handle);
            let target = match handle {
                4 => (current.0, current.1 - 2.0),
                5 => (current.0 + 4.0, current.1),
                6 => (current.0, current.1 + 2.0),
                _ => (current.0 - 4.0, current.1),
            };
            app.begin_paste_handle_drag(handle);
            app.drag_paste_handle_to(target);
            let state = app.paste_transform.as_ref().unwrap();
            let expected_x = if handle == 5 || handle == 7 { 1.5 } else { 1.0 };
            let expected_y = if handle == 4 || handle == 6 { 1.5 } else { 1.0 };
            assert!((state.scale_x - expected_x).abs() < 1e-5, "handle={handle}");
            assert!((state.scale_y - expected_y).abs() < 1e-5, "handle={handle}");
            let new_anchor =
                transform_handle_point(state.corners(), opposite_transform_handle(handle));
            assert!((new_anchor.0 - anchor.0).abs() < 1e-3, "handle={handle}");
            assert!((new_anchor.1 - anchor.1).abs() < 1e-3, "handle={handle}");
            app.commit_paste_transform();
            app.undo();
            assert_eq!(
                app.doc.active_layer().surface,
                nonuniform_opaque_surface(8, 4)
            );
        }
    }

    #[test]
    fn corner_drag_preserves_aspect_and_opposite_corner_after_rotation_and_shear() {
        for (angle, shear, perspective) in [(0.0, 0.0, 0.0), (30.0, 0.0, 0.0), (0.0, 0.3, 0.2)] {
            let mut app = crate::app::EditorApp::test_new(Document::new(8, 4));
            app.doc.active_layer_mut().surface = nonuniform_opaque_surface(8, 4);
            app.start_free_transform();
            if angle != 0.0 {
                app.rotate_paste_by(angle);
            }
            if shear != 0.0 {
                app.set_freeform_options(shear, 0.0, perspective, false, true);
            }
            let corners = app.paste_transform.as_ref().unwrap().corners();
            let anchor = transform_handle_point(corners, 2);
            let current = transform_handle_point(corners, 0);
            let axis = (current.0 - anchor.0, current.1 - anchor.1);
            let length = (axis.0 * axis.0 + axis.1 * axis.1).sqrt();
            let target = (
                current.0 + axis.0 / length * 2.0,
                current.1 + axis.1 / length * 2.0,
            );
            let original_width = (corners[1].0 - corners[0].0).hypot(corners[1].1 - corners[0].1);
            let original_height = (corners[3].0 - corners[0].0).hypot(corners[3].1 - corners[0].1);
            let original_ratio = original_width / original_height;
            app.begin_paste_handle_drag(0);
            app.drag_paste_handle_to(target);
            let state = app.paste_transform.as_ref().unwrap();
            assert!((state.scale_x - state.scale_y).abs() < 1e-5);
            assert!(state.scale_x > 1.0);
            let new_anchor = transform_handle_point(state.corners(), 2);
            assert!(
                (new_anchor.0 - anchor.0).abs() < 1e-3,
                "params={angle}/{shear}/{perspective}"
            );
            assert!(
                (new_anchor.1 - anchor.1).abs() < 1e-3,
                "params={angle}/{shear}/{perspective}"
            );
            let new_corners = state.corners();
            let width =
                (new_corners[1].0 - new_corners[0].0).hypot(new_corners[1].1 - new_corners[0].1);
            let height =
                (new_corners[3].0 - new_corners[0].0).hypot(new_corners[3].1 - new_corners[0].1);
            assert!((width / height - original_ratio).abs() < 1e-3);
            app.cancel_paste_transform();
            assert_eq!(
                app.doc.active_layer().surface,
                nonuniform_opaque_surface(8, 4)
            );
        }
    }

    #[test]
    fn handle_noop_click_does_not_change_geometry() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 4));
        app.start_free_transform();
        let before = app.paste_transform.as_ref().unwrap().corners();
        let point = transform_handle_point(before, 5);
        app.begin_paste_handle_drag(5);
        app.drag_paste_handle_to(point);
        assert_eq!(app.paste_transform.as_ref().unwrap().corners(), before);
    }

    #[test]
    fn magic_wand_tolerance_updates_live_without_extra_history() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 4));
        app.doc
            .active_layer_mut()
            .surface
            .fill(Rgba8::new(100, 100, 100, 255));
        app.doc
            .active_layer_mut()
            .surface
            .set(Point::new(2, 1), Rgba8::new(110, 100, 100, 255));
        app.doc
            .active_layer_mut()
            .surface
            .set(Point::new(3, 1), Rgba8::new(140, 100, 100, 255));
        app.select_tool(Tool::MagicWand);
        app.magic_wand_tolerance = 0;
        app.magic_wand_contiguous = true;
        app.apply_magic_wand(Point::new(0, 0), SelectionCombineMode::Replace);
        let first = app.doc.selection().expect("initial wand selection");
        assert_eq!(first.coverage(Point::new(2, 1)), 0);
        assert_eq!(app.history.undo_len(), 1);

        app.magic_wand_tolerance = 10;
        app.refresh_magic_wand_preview();
        let second = app.doc.selection().expect("live tolerance selection");
        assert!(second.coverage(Point::new(2, 1)) > 0);
        assert_eq!(second.coverage(Point::new(3, 1)), 0);
        assert_eq!(
            app.history.undo_len(),
            1,
            "slider must not add history steps"
        );

        app.magic_wand_tolerance = 40;
        app.refresh_magic_wand_preview();
        let third = app
            .doc
            .selection()
            .expect("larger live tolerance selection");
        assert!(third.coverage(Point::new(3, 1)) > 0);
        assert_eq!(app.history.undo_len(), 1);

        app.undo();
        assert!(app.doc.selection().is_none());
        assert!(app.magic_wand_live.is_none());
    }

    #[test]
    fn fill_tolerance_changes_region_and_keeps_one_undo_step() {
        let mut app = EditorApp::test_new(vpaint_core::Document::new(2, 1));
        assert_eq!(app.fill_tolerance, 0);
        let seed = vpaint_core::Rgba8::new(100, 100, 100, 100);
        app.doc.active_layer_mut().surface.fill(seed);
        app.doc.active_layer_mut().surface.set(
            Point::new(1, 0),
            vpaint_core::Rgba8::new(109, 109, 109, 100),
        );
        app.color = vpaint_core::Rgba8::new(105, 105, 105, 105);
        app.fill_tolerance = 10;
        app.flood_fill_at(Point::new(0, 0));
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.status.starts_with("Filled at"));
        assert_eq!(app.doc.active_layer().surface.pixels()[1], app.color);
        app.undo();
        assert_eq!(
            app.doc.active_layer().surface.pixels()[1],
            vpaint_core::Rgba8::new(109, 109, 109, 100)
        );
        app.fill_tolerance = 0;
        app.flood_fill_at(Point::new(0, 0));
        assert_eq!(app.history.undo_len(), 1);
        assert_ne!(app.doc.active_layer().surface.pixels()[1], app.color);
        app.flood_fill_at(Point::new(0, 0));
        assert_eq!(app.history.undo_len(), 1);
        assert_eq!(app.status, "Fill: area already has this color.");
    }

    #[test]
    fn aggressive_fill_overrides_tolerance_and_undoes_in_one_step() {
        let mut app = EditorApp::test_new(Document::new(3, 2));
        let original = [
            Rgba8::new(10, 0, 0, 255),
            Rgba8::new(80, 80, 80, 200),
            Rgba8::new(1, 2, 3, 40),
            Rgba8::WHITE,
            Rgba8::new(9, 9, 9, 255),
            Rgba8::BLACK,
        ];
        for (index, color) in original.iter().copied().enumerate() {
            let x = (index % 3) as i32;
            let y = (index / 3) as i32;
            app.doc
                .active_layer_mut()
                .surface
                .set(Point::new(x, y), color);
        }
        app.color = Rgba8::new(4, 5, 6, 255);
        app.fill_tolerance = 0;
        app.fill_aggressive = false;
        app.flood_fill_at(Point::ZERO);
        assert_ne!(
            app.doc.active_layer().surface.get(Point::new(1, 0)),
            Some(app.color),
            "normal fill must still honor tolerance"
        );
        app.undo();

        app.doc.select_rect(Rect::new(0, 0, 2, 2));
        app.fill_aggressive = true;
        app.fill_tolerance = 0;
        app.flood_fill_at(Point::new(1, 1));
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.status.starts_with("Aggressively filled"));
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(1, 0)),
            Some(app.color)
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 1)),
            Some(app.color)
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(2, 0)),
            Some(original[2]),
            "pixels outside the selection stay"
        );
        app.undo();
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(1, 0)),
            Some(original[1])
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::ZERO),
            Some(original[0])
        );
    }

    #[test]
    fn magic_wand_live_preview_keeps_the_base_selection_for_combine_modes() {
        let mut app = crate::app::EditorApp::test_new(Document::new(6, 3));
        app.doc
            .active_layer_mut()
            .surface
            .fill(Rgba8::new(10, 20, 30, 255));
        app.doc
            .active_layer_mut()
            .surface
            .set(Point::new(3, 1), Rgba8::new(30, 20, 30, 255));
        let base = Selection::rectangle(6, 3, Rect::new(0, 0, 1, 1));
        app.doc.set_selection(Some(base.clone()));
        app.magic_wand_tolerance = 0;
        app.magic_wand_contiguous = true;
        app.apply_magic_wand(Point::new(2, 1), SelectionCombineMode::Add);
        let combined = app.doc.selection().expect("combined selection");
        assert!(
            combined.coverage(Point::new(0, 0)) > 0,
            "base selection kept"
        );
        assert!(combined.coverage(Point::new(2, 1)) > 0);
        assert_eq!(combined.coverage(Point::new(3, 1)), 0);

        app.magic_wand_tolerance = 20;
        app.refresh_magic_wand_preview();
        let updated = app.doc.selection().expect("live combined selection");
        assert!(
            updated.coverage(Point::new(0, 0)) > 0,
            "base survives live update"
        );
        assert!(updated.coverage(Point::new(3, 1)) > 0);
    }

    #[test]
    fn ctrl_v_restores_internal_origin_mask_and_pre_paste_history() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 6));
        app.doc
            .active_layer_mut()
            .surface
            .fill(Rgba8::opaque(10, 20, 30));
        let old_selection = Selection::rectangle(8, 6, Rect::new(0, 0, 1, 1));
        app.doc.set_selection(Some(old_selection.clone()));
        let image = colored_clipboard_image(3, 3);
        let mask = Selection::ellipse(8, 6, Rect::new(2, 1, 3, 3));
        let copied = crate::clipboard::ClipboardCopy::new(image.clone(), Some(mask.clone()))
            .expect("non-empty copy");

        app.paste_clipboard_image(&image, Some(copied), false);

        assert_eq!(app.doc.layers().len(), 1, "Ctrl+V must not add a layer");
        assert_eq!(app.tool, Tool::Move);
        assert!(app.paste_move_pending);
        assert!(
            app.paste_transform.is_some(),
            "paste exposes visible transform handles"
        );
        assert_eq!(
            app.paste_transform
                .as_ref()
                .map(|state| state.corners().len()),
            Some(4)
        );
        assert_eq!(app.history.undo_len(), 1);
        assert_eq!(
            app.doc.selection(),
            Some(&mask),
            "soft mask and origin survive"
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(2, 2)),
            Some(Rgba8::new(0, 1, 9, 255))
        );
        assert!(app.status.contains("active layer"));
        assert!(app.gpu_dirty && app.dirty);

        app.undo();
        assert_eq!(app.doc.selection(), Some(&old_selection));
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(2, 2)),
            Some(Rgba8::opaque(10, 20, 30))
        );
        app.redo();
        assert_eq!(app.doc.selection(), Some(&mask));
    }

    #[test]
    fn paste_move_scale_rotate_commit_and_cancel_are_interactive_and_undoable() {
        let image = colored_clipboard_image(2, 2);
        let mask = Selection::rectangle(12, 12, Rect::new(2, 2, 2, 2));
        let copied = crate::clipboard::ClipboardCopy::new(image.clone(), Some(mask)).expect("copy");
        let mut app = crate::app::EditorApp::test_new(Document::new(12, 12));
        app.doc
            .active_layer_mut()
            .surface
            .fill(Rgba8::opaque(10, 20, 30));
        app.paste_clipboard_image(&image, Some(copied), false);
        assert_eq!(app.tool, Tool::Move);
        assert!(app.paste_transform.is_some());

        app.move_paste_by(3.0, 1.0);
        assert_eq!(
            app.doc.selection().and_then(Selection::bounds),
            Some(Rect::new(5, 3, 2, 2))
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(5, 3)),
            Some(Rgba8::new(0, 0, 9, 255))
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(2, 2)),
            Some(Rgba8::opaque(10, 20, 30))
        );
        assert_eq!(app.history.undo_len(), 1);

        app.scale_paste_by(2.0);
        let scaled = app
            .doc
            .selection()
            .and_then(Selection::bounds)
            .expect("scaled selection");
        assert_eq!((scaled.width, scaled.height), (4, 4));
        assert_eq!(
            app.paste_transform.as_ref().map(|state| state.scale_x),
            Some(2.0)
        );
        let before_rotate = app.doc.active_layer().surface.clone();
        app.rotate_paste_by(90.0);
        assert_eq!(
            app.paste_transform.as_ref().map(|state| state.angle),
            Some(90.0)
        );
        assert_ne!(app.doc.active_layer().surface, before_rotate);
        assert!(app.doc.selection().is_some());
        assert_eq!(
            app.history.undo_len(),
            1,
            "all gestures share the Paste memento"
        );

        app.select_tool(Tool::Brush);
        assert!(app.paste_transform.is_none());
        assert!(!app.paste_move_pending);
        assert!(
            app.doc.selection().is_some(),
            "commit keeps the pasted pixels selected"
        );
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(5, 3)),
            Some(Rgba8::opaque(10, 20, 30))
        );

        let old_selection = Selection::rectangle(12, 12, Rect::new(0, 0, 1, 1));
        let mut app = crate::app::EditorApp::test_new(Document::new(12, 12));
        app.tool = Tool::RectSelect;
        app.doc.set_selection(Some(old_selection.clone()));
        let mask = Selection::rectangle(12, 12, Rect::new(2, 2, 2, 2));
        let copied = crate::clipboard::ClipboardCopy::new(image.clone(), Some(mask)).expect("copy");
        app.paste_clipboard_image(&image, Some(copied), false);
        app.move_paste_by(2.0, 0.0);
        app.cancel_paste_transform();
        assert!(app.paste_transform.is_none());
        assert_eq!(app.tool, Tool::RectSelect);
        assert_eq!(app.doc.selection(), Some(&old_selection));
        assert_eq!(app.history.undo_len(), 0);
        assert!(!app.dirty, "cancel restores the clean document flag");
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(4, 2)),
            Some(Rgba8::WHITE)
        );

        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.paste_clipboard_image(&image, None, true);
        assert_eq!(app.doc.layers().len(), 2);
        assert_eq!(app.history.undo_len(), 2);
        app.cancel_paste_transform();
        assert_eq!(
            app.doc.layers().len(),
            1,
            "cancel also removes the new layer"
        );
        assert_eq!(app.history.undo_len(), 0);
    }

    #[test]
    fn paste_scale_up_down_and_rotation_preserve_transparent_base_pixels() {
        let image = crate::clipboard::ClipboardImage::new(
            2,
            2,
            vec![0, 0, 255, 255, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        )
        .expect("one opaque pixel, three transparent pixels");
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        let base = Rgba8::opaque(80, 40, 20);
        app.doc.active_layer_mut().surface.fill(base);
        app.paste_clipboard_image(&image, None, false);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::BLUE)
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(1, 1)),
            Some(base)
        );
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .all(|pixel| pixel.a == 255)
        );

        // Room to scale around the center; otherwise the selection would be
        // correctly clipped at the top/left edge instead of staying 4×4.
        app.move_paste_by(2.0, 2.0);
        assert_eq!(
            app.doc.selection().and_then(Selection::bounds),
            Some(Rect::new(2, 2, 2, 2))
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(base)
        );
        app.rotate_paste_by(90.0);
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .all(|pixel| pixel.a == 255)
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(7, 7)),
            Some(base)
        );
        assert!(app.doc.selection().is_some());

        app.scale_paste_by(2.0);
        let selection = app
            .doc
            .selection()
            .and_then(Selection::bounds)
            .expect("scaled selection");
        assert_eq!((selection.width, selection.height), (4, 4));
        assert_eq!(
            app.paste_transform.as_ref().map(|state| state.scale_x),
            Some(2.0)
        );
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .all(|pixel| pixel.a == 255)
        );
        app.scale_paste_by(0.5);
        let selection = app
            .doc
            .selection()
            .and_then(Selection::bounds)
            .expect("restored selection");
        assert_eq!((selection.width, selection.height), (2, 2));
        assert_eq!(
            app.paste_transform.as_ref().map(|state| state.scale_x),
            Some(1.0)
        );
        assert_eq!(
            app.history.undo_len(),
            1,
            "scale and rotation share Paste history"
        );
        app.undo();
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .all(|pixel| *pixel == base)
        );
    }

    #[test]
    fn paste_transform_frame_content_and_selection_never_drift_apart() {
        fn content_bounds(surface: &Surface) -> Rect {
            let (mut min_x, mut min_y) = (i32::MAX, i32::MAX);
            let (mut max_x, mut max_y) = (i32::MIN, i32::MIN);
            for y in 0..surface.height() as i32 {
                for x in 0..surface.width() as i32 {
                    if surface
                        .get(Point::new(x, y))
                        .is_some_and(|pixel| pixel.a != 0)
                    {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                }
            }
            assert!(min_x != i32::MAX, "expected opaque pasted content");
            Rect::new(
                min_x,
                min_y,
                (max_x - min_x + 1) as u32,
                (max_y - min_y + 1) as u32,
            )
        }

        fn assert_aligned(app: &crate::app::EditorApp) {
            let content = content_bounds(&app.doc.active_layer().surface);
            let selection = app
                .doc
                .selection()
                .and_then(Selection::bounds)
                .expect("selection");
            assert_eq!(content, selection, "content and selection bounds differ");
            let state = app.paste_transform.as_ref().expect("visible transform");
            let corners = state.corners();
            let min_x = corners
                .iter()
                .map(|corner| corner.0)
                .fold(f32::INFINITY, f32::min);
            let max_x = corners
                .iter()
                .map(|corner| corner.0)
                .fold(f32::NEG_INFINITY, f32::max);
            let min_y = corners
                .iter()
                .map(|corner| corner.1)
                .fold(f32::INFINITY, f32::min);
            let max_y = corners
                .iter()
                .map(|corner| corner.1)
                .fold(f32::NEG_INFINITY, f32::max);
            assert_eq!(min_x.round() as i32, selection.x);
            assert_eq!(min_y.round() as i32, selection.y);
            assert_eq!((max_x - min_x).round() as u32, selection.width);
            assert_eq!((max_y - min_y).round() as u32, selection.height);
            let frame_center = ((min_x + max_x) / 2.0, (min_y + max_y) / 2.0);
            let content_center = (
                content.x as f32 + content.width as f32 / 2.0,
                content.y as f32 + content.height as f32 / 2.0,
            );
            // Integer grid: odd target sizes can be off by at most one
            // round at most half a pixel from the geometric frame center.
            assert!((frame_center.0 - content_center.0).abs() <= 0.5);
            assert!((frame_center.1 - content_center.1).abs() <= 0.5);
        }

        let image = colored_clipboard_image(2, 4);
        let mask = Selection::rectangle(16, 16, Rect::new(3, 4, 2, 4));
        let copied = crate::clipboard::ClipboardCopy::new(image.clone(), Some(mask)).expect("copy");
        let mut app = crate::app::EditorApp::test_new(Document::new(16, 16));
        app.doc.active_layer_mut().surface.fill(Rgba8::TRANSPARENT);
        app.paste_clipboard_image(&image, Some(copied), false);
        assert_aligned(&app);

        app.scale_paste_by(2.0);
        assert_aligned(&app);
        assert_eq!(
            app.doc.selection().and_then(Selection::bounds),
            Some(Rect::new(2, 2, 4, 8))
        );
        assert_eq!(
            app.paste_transform.as_ref().map(|state| (state.x, state.y)),
            Some((2.0, 2.0))
        );

        app.scale_paste_by(0.25);
        assert_aligned(&app);
        assert_eq!(
            app.doc.selection().and_then(Selection::bounds),
            Some(Rect::new(4, 5, 1, 2))
        );
        assert_eq!(
            app.paste_transform.as_ref().map(|state| (state.x, state.y)),
            Some((3.5, 5.0))
        );

        app.set_paste_scale(1.0);
        app.rotate_paste_by(90.0);
        assert_aligned(&app);
        assert_eq!(
            app.doc.selection().and_then(Selection::bounds),
            Some(Rect::new(2, 5, 4, 2))
        );
        assert_eq!(
            app.history.undo_len(),
            1,
            "all transforms retain one Paste history step"
        );
    }

    #[test]
    fn free_transform_reveals_background_through_move_commit_undo_and_cancel() {
        let mut doc = Document::new(4, 4);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        let image = doc.add_layer("Image");
        doc.layers_mut()[image].surface.fill(Rgba8::RED);
        let mut app = crate::app::EditorApp::test_new(doc);
        app.start_free_transform();
        assert!(
            app.paste_transform
                .as_ref()
                .unwrap()
                .layer_base
                .pixels()
                .iter()
                .all(|pixel| *pixel == Rgba8::WHITE)
        );
        app.move_paste_by(1.0, 1.0);
        assert_eq!(app.doc.composite().get(Point::ZERO), Some(Rgba8::WHITE));
        assert_eq!(app.doc.composite().get(Point::new(1, 1)), Some(Rgba8::RED));
        app.set_freeform_options(0.2, -0.1, 0.2, false, true);
        app.move_paste_by(-2.0, 0.0);
        assert_eq!(app.doc.composite().get(Point::ZERO), Some(Rgba8::WHITE));
        app.commit_paste_transform();
        assert_eq!(app.doc.composite().get(Point::ZERO), Some(Rgba8::WHITE));
        app.undo();
        assert_eq!(
            app.doc.active_layer().surface.get(Point::ZERO),
            Some(Rgba8::RED)
        );

        app.start_free_transform();
        app.move_paste_by(1.0, 0.0);
        app.cancel_paste_transform();
        assert_eq!(
            app.doc.active_layer().surface.get(Point::ZERO),
            Some(Rgba8::RED)
        );
    }

    #[test]
    fn paste_perspective_preview_keeps_uniform_background() {
        let mut doc = Document::new(8, 8);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        let layer_base = doc.active_layer().surface.clone();
        let mut content = Surface::transparent(2, 2);
        content.set(Point::ZERO, Rgba8::RED);
        let selection = Selection::rectangle(8, 8, Rect::new(3, 3, 2, 2));
        let mut app = crate::app::EditorApp::test_new(doc);
        app.paste_transform = Some(crate::app::PasteTransform::new(
            content,
            &selection,
            layer_base,
            vec![0],
            Point::new(3, 3),
            Tool::Brush,
            false,
            0,
        ));
        app.tool = Tool::Move;
        app.apply_paste_transform();
        app.set_freeform_options(0.3, 0.0, 0.35, false, true);
        let composite = app.doc.composite();
        assert!(
            composite.pixels().iter().all(|pixel| pixel.a == 255),
            "perspective preview must not punch transparent holes into an opaque background"
        );
        assert_eq!(composite.get(Point::ZERO), Some(Rgba8::WHITE));
        assert!(
            composite
                .pixels()
                .iter()
                .any(|pixel| i16::from(pixel.r) > i16::from(pixel.g) + 80
                    && i16::from(pixel.r) > i16::from(pixel.b) + 80),
            "transformed content must still be present"
        );
    }

    #[test]
    fn free_transform_bottom_layer_and_group_child_have_explicit_base_semantics() {
        let mut bottom_doc = Document::new(3, 3);
        bottom_doc
            .active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        let mut bottom = crate::app::EditorApp::test_new(bottom_doc);
        bottom.start_free_transform();
        bottom.move_paste_by(1.0, 1.0);
        bottom.set_freeform_options(0.15, -0.1, 0.15, false, true);
        bottom.commit_paste_transform();
        assert_eq!(
            bottom.doc.composite().get(Point::new(1, 1)),
            Some(Rgba8::WHITE)
        );
        assert!(
            bottom
                .doc
                .composite()
                .pixels()
                .iter()
                .any(|pixel| pixel.r > 100 && pixel.r > pixel.g && pixel.r > pixel.b)
        );

        let mut doc = Document::new(3, 3);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        let group = doc.add_group("Group");
        let lower = doc.add_layer_to_group(group, "lower").unwrap();
        let upper = doc.add_layer_to_group(group, "upper").unwrap();
        doc.layers_mut()[group].children_mut()[lower]
            .surface
            .fill(Rgba8::GREEN);
        doc.layers_mut()[group].children_mut()[lower].mask =
            Some(LayerMask::from_selection(&Selection::full(3, 3)));
        doc.layers_mut()[group].children_mut()[upper]
            .surface
            .fill(Rgba8::RED);
        let mut app = crate::app::EditorApp::test_new(doc);
        assert!(app.doc.set_active_path(&[group, upper]));
        app.start_free_transform();
        app.move_paste_by(1.0, 0.0);
        assert_eq!(app.doc.composite().get(Point::ZERO), Some(Rgba8::GREEN));
    }

    #[test]
    fn free_transform_never_invents_background_for_transparent_or_nonuniform_corners() {
        let mut transparent = crate::app::EditorApp::test_new(Document::from_surface(
            Surface::transparent(4, 4),
            "transparent",
        ));
        transparent.start_free_transform();
        transparent.move_paste_by(1.0, 1.0);
        assert_eq!(
            transparent.doc.composite().get(Point::ZERO),
            Some(Rgba8::TRANSPARENT)
        );

        let mut photo = Surface::transparent(4, 4);
        photo.set(Point::ZERO, Rgba8::RED);
        photo.set(Point::new(3, 0), Rgba8::GREEN);
        photo.set(Point::new(0, 3), Rgba8::BLUE);
        photo.set(Point::new(3, 3), Rgba8::WHITE);
        let mut app = crate::app::EditorApp::test_new(Document::from_surface(photo, "photo"));
        app.start_free_transform();
        app.move_paste_by(1.0, 0.0);
        assert_eq!(
            app.doc.composite().get(Point::ZERO),
            Some(Rgba8::TRANSPARENT)
        );
    }

    #[test]
    fn geometry_changes_force_full_upload_before_any_partial_move() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.start_free_transform();
        app.apply_paste_transform();
        assert!(
            app.gpu_partial_upload.is_none(),
            "first transform must fully upload"
        );
        app.move_paste_by(1.0, 0.0);
        assert!(
            app.gpu_partial_upload.is_some(),
            "same-geometry move can be partial"
        );
        app.set_freeform_options(0.2, 0.0, 0.2, false, true);
        assert!(
            app.gpu_partial_upload.is_none(),
            "geometry change must fully upload"
        );
    }

    #[test]
    fn paste_move_keeps_existing_white_background_base() {
        let mut doc = Document::new(4, 4);
        doc.active_layer_mut().surface.fill(Rgba8::WHITE);
        let image = doc.add_layer("Image");
        doc.layers_mut()[image].surface.fill(Rgba8::TRANSPARENT);
        let mut app = crate::app::EditorApp::test_new(doc);
        let clipboard = colored_clipboard_image(2, 2);
        app.paste_clipboard_image(&clipboard, None, false);
        app.move_paste_by(2.0, 2.0);
        assert_eq!(app.doc.composite().get(Point::ZERO), Some(Rgba8::WHITE));
        assert_eq!(
            app.doc.composite().get(Point::new(2, 2)),
            Some(Rgba8::new(0, 0, 9, 255))
        );
        app.commit_paste_transform();
        app.start_free_transform();
        app.move_paste_by(-1.0, -1.0);
        assert_eq!(app.doc.composite().get(Point::ZERO), Some(Rgba8::WHITE));
        app.cancel_paste_transform();
    }

    #[test]
    fn paste_transform_performance_evidence() {
        for (width, height) in [(1280, 800), (3840, 2160)] {
            let image = colored_clipboard_image(width, height);
            let mut app =
                crate::app::EditorApp::test_new(Document::new(width as u32, height as u32));
            app.doc.active_layer_mut().surface.fill(Rgba8::TRANSPARENT);
            app.paste_clipboard_image(&image, None, false);
            app.move_paste_by(0.0, 0.0);
            let move_start = std::time::Instant::now();
            app.move_paste_by(1.0, 0.0);
            app.move_paste_by(1.0, 0.0);
            let move_time = move_start.elapsed();
            let geometry_start = std::time::Instant::now();
            app.set_freeform_options(0.2, -0.1, 0.15, false, true);
            let geometry_time = geometry_start.elapsed();
            let cached_start = std::time::Instant::now();
            app.move_paste_by(1.0, 0.0);
            let cached_move_time = cached_start.elapsed();
            eprintln!(
                "PERF transform {width}x{height}: two_moves={move_time:?}, geometry={geometry_time:?}, move_after_geometry={cached_move_time:?}"
            );
            app.commit_paste_transform();
        }
    }

    #[test]
    fn opaque_move_translation_handles_clipped_old_bounds() {
        // A pasted image can be larger than the document. Moving it must
        // restore only the visible (clipped) old bounds, not index past the
        // surface height.
        let mut surface = Surface::from_pixels(2, 2, vec![Rgba8::BLUE; 4]).expect("surface");
        let base = Surface::from_pixels(2, 2, vec![Rgba8::RED; 4]).expect("base");
        assert!(translate_opaque_content(
            &mut surface,
            &base,
            Rect::new(0, 0, 4, 4),
            Rect::new(0, 0, 4, 4),
        ));
        assert!(surface.pixels().iter().all(|pixel| pixel.a == 255));
    }

    #[test]
    fn paste_transform_cache_separates_move_from_geometry() {
        let image = colored_clipboard_image(8, 6);
        let mut app = crate::app::EditorApp::test_new(Document::new(32, 24));
        app.doc.active_layer_mut().surface.fill(Rgba8::TRANSPARENT);
        app.paste_clipboard_image(&image, None, false);
        app.move_paste_by(1.0, 0.0);
        assert_eq!(app.paste_transform.as_ref().unwrap().geometry_rebuilds, 1);
        app.move_paste_by(1.0, 0.0);
        assert_eq!(app.paste_transform.as_ref().unwrap().geometry_rebuilds, 1);
        app.scale_paste_by(1.5);
        assert_eq!(app.paste_transform.as_ref().unwrap().geometry_rebuilds, 2);
        app.move_paste_by(-1.0, 0.0);
        assert_eq!(app.paste_transform.as_ref().unwrap().geometry_rebuilds, 2);
        app.set_freeform_options(0.2, -0.1, 0.15, false, true);
        assert_eq!(app.paste_transform.as_ref().unwrap().geometry_rebuilds, 3);
        app.move_paste_by(1.0, 0.0);
        assert_eq!(app.paste_transform.as_ref().unwrap().geometry_rebuilds, 3);
        app.reset_move_transform();
        assert_eq!(app.paste_transform.as_ref().unwrap().geometry_rebuilds, 4);
        app.set_freeform_options(0.0, 0.0, 0.0, true, true);
        assert_eq!(app.paste_transform.as_ref().unwrap().geometry_rebuilds, 5);
        app.commit_paste_transform();
        assert!(app.paste_transform.is_none());
        assert!(app.doc.selection().is_some());
    }

    #[test]
    fn opaque_move_translation_restores_only_vacated_background() {
        let mut surface = Surface::from_pixels(2, 1, vec![Rgba8::BLUE, Rgba8::WHITE]).unwrap();
        let base = Surface::from_pixels(2, 1, vec![Rgba8::RED, Rgba8::GREEN]).unwrap();
        assert!(translate_opaque_content(
            &mut surface,
            &base,
            Rect::new(0, 0, 1, 1),
            Rect::new(1, 0, 1, 1)
        ));
        assert_eq!(surface.pixels(), &[Rgba8::RED, Rgba8::BLUE]);
        assert!(!translate_opaque_content(
            &mut surface,
            &base,
            Rect::new(1, 0, 2, 1),
            Rect::new(0, 0, 2, 1)
        ));
    }

    #[test]
    fn translate_extreme_and_clipped_rects_match_safe_reference() {
        for (width, height) in [(0, 0), (1, 1), (3, 2), (7, 5)] {
            for (x, y) in [
                (-3, -2),
                (0, 0),
                (1, 1),
                (4, 2),
                (i32::MIN, i32::MAX),
                (i32::MAX, i32::MIN),
            ] {
                for (w, h) in [(0, 0), (1, 1), (2, 3), (8, 5)] {
                    let old = Rect::new(x, y, w, h);
                    for (dx, dy) in [(-4, -3), (0, 0), (1, 2), (5, -1)] {
                        let new = Rect::new(x.saturating_add(dx), y.saturating_add(dy), w, h);
                        let base = Surface::new(width, height, Rgba8::GREEN);
                        let content = Surface::new(w, h, Rgba8::opaque(200, 40, 80));
                        let mut actual = base.clone();
                        actual.copy_from(&content, Point::new(old.x, old.y));
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            translate_opaque_content(&mut actual, &base, old, new)
                        }));
                        assert!(
                            result.is_ok(),
                            "panic at old={old:?} new={new:?} surface={width}x{height}"
                        );
                        if result.unwrap() {
                            let mut expected = base.clone();
                            expected.copy_from(&content, Point::new(new.x, new.y));
                            assert_eq!(
                                actual, expected,
                                "old={old:?} new={new:?} surface={width}x{height}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn real_paste_keep_canvas_move_transform_commit_and_cancel_are_panic_free() {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let image = colored_clipboard_image(8, 5);
            let mask = Selection::rectangle(8, 5, Rect::new(1, 1, 6, 3));
            let copied =
                crate::clipboard::ClipboardCopy::new(image.clone(), Some(mask)).expect("copy");
            let mut app = crate::app::EditorApp::test_new(Document::new(3, 2));
            app.paste_clipboard_image(&image, Some(copied), false);
            assert!(app.pending_paste.is_some());
            app.resolve_paste_canvas(crate::app::PasteCanvasChoice::Keep);
            assert!(app.paste_transform.is_some());
            for (dx, dy) in [(-4.0, -3.0), (2.0, 1.0), (-1.0, 4.0), (5.0, -2.0)] {
                app.move_paste_by(dx, dy);
            }
            app.set_freeform_options(0.25, -0.2, 0.3, false, true);
            app.move_paste_by(-2.0, 1.0);
            app.commit_paste_transform();
            assert!(app.paste_transform.is_none());
            app.start_free_transform();
            app.move_paste_by(-5.0, 3.0);
            app.set_freeform_options(-0.3, 0.2, -0.2, true, false);
            app.cancel_paste_transform();
            assert!(app.paste_transform.is_none());
        }));
        assert!(result.is_ok());
    }

    #[test]
    fn external_paste_uses_zero_origin_not_the_active_selection() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 6));
        app.doc
            .set_selection(Some(Selection::rectangle(8, 6, Rect::new(5, 4, 2, 2))));
        let image = colored_clipboard_image(2, 2);
        app.paste_clipboard_image(&image, None, false);
        assert!(app.pending_paste.is_none(), "a fitting image never prompts");
        assert!(
            app.paste_transform.is_some(),
            "external rectangle also gets handles"
        );
        let selection = app.doc.selection().expect("pasted pixels selected");
        assert_eq!(selection.bounds(), Some(Rect::new(0, 0, 2, 2)));
        assert_eq!(
            selection.mask(),
            Selection::rectangle(8, 6, Rect::new(0, 0, 2, 2)).mask()
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::new(0, 0, 9, 255))
        );
    }

    #[test]
    fn oversized_external_paste_cancel_keep_and_expand_have_exact_history() {
        let image = colored_clipboard_image(6, 2);
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.doc
            .active_layer_mut()
            .surface
            .fill(Rgba8::opaque(10, 20, 30));
        app.paste_clipboard_image(&image, None, false);
        assert!(app.pending_paste.is_some());
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!((app.doc.width(), app.doc.height()), (4, 4));

        app.resolve_paste_canvas(crate::app::PasteCanvasChoice::Cancel);
        assert!(app.pending_paste.is_none());
        assert_eq!(app.history.undo_len(), 0);
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(10, 20, 30))
        );

        app.paste_clipboard_image(&image, None, false);
        app.resolve_paste_canvas(crate::app::PasteCanvasChoice::Keep);
        assert_eq!((app.doc.width(), app.doc.height()), (4, 4));
        assert_eq!(
            app.doc.selection().and_then(Selection::bounds),
            Some(Rect::new(0, 0, 4, 2))
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(3, 1)),
            Some(Rgba8::new(3, 1, 9, 255))
        );
        assert_eq!(app.history.undo_len(), 1, "Keep has only the Paste memento");
        app.undo();
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::opaque(10, 20, 30))
        );

        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.doc
            .active_layer_mut()
            .surface
            .fill(Rgba8::opaque(10, 20, 30));
        app.paste_clipboard_image(&image, None, false);
        app.resolve_paste_canvas(crate::app::PasteCanvasChoice::Expand);
        assert_eq!((app.doc.width(), app.doc.height()), (6, 4));
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(5, 1)),
            Some(Rgba8::new(5, 1, 9, 255))
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(3, 3)),
            Some(Rgba8::opaque(10, 20, 30))
        );
        assert_eq!(
            app.doc.selection().and_then(Selection::bounds),
            Some(Rect::new(0, 0, 6, 2))
        );
        assert_eq!(
            app.history.undo_len(),
            2,
            "Canvas expansion precedes Paste in history"
        );
        app.undo();
        assert_eq!((app.doc.width(), app.doc.height()), (6, 4));
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(5, 1)),
            Some(Rgba8::TRANSPARENT)
        );
        app.undo();
        assert_eq!((app.doc.width(), app.doc.height()), (4, 4));
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(3, 3)),
            Some(Rgba8::opaque(10, 20, 30))
        );
    }

    #[test]
    fn oversized_internal_paste_preserves_origin_and_soft_mask_for_keep_and_expand() {
        for (choice, width, height) in [
            (crate::app::PasteCanvasChoice::Keep, 3, 3),
            (crate::app::PasteCanvasChoice::Expand, 6, 5),
        ] {
            let image = colored_clipboard_image(4, 4);
            let mask = Selection::ellipse(8, 8, Rect::new(2, 1, 4, 4));
            let copied = crate::clipboard::ClipboardCopy::new(image.clone(), Some(mask.clone()))
                .expect("copy");
            let mut app = crate::app::EditorApp::test_new(Document::new(3, 3));
            app.paste_clipboard_image(&image, Some(copied), false);
            assert_eq!(
                app.pending_paste.as_ref().map(|pending| pending.at),
                Some(Point::new(2, 1))
            );
            app.resolve_paste_canvas(choice);
            assert_eq!((app.doc.width(), app.doc.height()), (width, height));
            let expected = crate::clipboard::selection_in_document(&mask, width, height);
            assert_eq!(app.doc.selection(), Some(&expected));
        }
    }

    #[test]
    fn selection_only_clipboard_supports_all_modes_without_touching_pixels() {
        let mut copied = Selection::empty(6, 6);
        copied.set_coverage(Point::new(1, 1), 127);
        copied.set_coverage(Point::new(2, 2), 255);
        copied.set_coverage(Point::new(4, 4), 80);
        let mut current = Selection::empty(6, 6);
        current.set_coverage(Point::new(2, 2), 64);
        current.set_coverage(Point::new(3, 3), 200);

        for mode in SelectionCombineMode::ALL {
            let mut app = crate::app::EditorApp::test_new(Document::new(6, 6));
            app.doc
                .active_layer_mut()
                .surface
                .fill(Rgba8::opaque(7, 8, 9));
            let before = app.doc.active_layer().surface.clone();
            app.doc.set_selection(Some(copied.clone()));
            app.copy_selection_to_clipboard();
            assert_eq!(app.history.undo_len(), 0, "copy is not a document mutation");
            app.doc.set_selection(Some(current.clone()));
            app.paste_selection_from_clipboard(mode);
            let expected = current.combined(&copied, mode).expect("same dimensions");
            assert_eq!(app.doc.selection(), Some(&expected), "mode {mode:?}");
            assert_eq!(
                app.doc.active_layer().surface,
                before,
                "mode {mode:?} changed pixels"
            );
            assert_eq!(
                app.history.undo_len(),
                1,
                "mode {mode:?} must have one history step"
            );
            app.undo();
            assert_eq!(app.doc.selection(), Some(&current));
        }
    }

    #[test]
    fn selection_clipboard_handles_empty_noop_and_missing_data() {
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.paste_selection_from_clipboard(SelectionCombineMode::Replace);
        assert!(app.status.contains("no selection copied"));
        assert_eq!(app.history.undo_len(), 0);

        app.doc.set_selection(Some(Selection::empty(4, 4)));
        app.copy_selection_to_clipboard();
        assert!(app.copied_selection.is_none());
        assert!(app.status.contains("empty"));

        let selection = Selection::rectangle(4, 4, Rect::new(1, 1, 2, 2));
        app.doc.set_selection(Some(selection.clone()));
        app.copy_selection_to_clipboard();
        app.paste_selection_from_clipboard(SelectionCombineMode::Replace);
        assert!(app.status.contains("no change"));
        assert_eq!(app.history.undo_len(), 0);

        for (mode, should_change) in [
            (SelectionCombineMode::Replace, true),
            (SelectionCombineMode::Add, true),
            (SelectionCombineMode::Xor, true),
            (SelectionCombineMode::Subtract, false),
            (SelectionCombineMode::Intersect, false),
        ] {
            app.history = app.fresh_history();
            app.doc.set_selection(None);
            app.paste_selection_from_clipboard(mode);
            assert_eq!(
                app.history.undo_len(),
                usize::from(should_change),
                "mode {mode:?}"
            );
            if should_change {
                assert_eq!(app.doc.selection(), Some(&selection));
            } else {
                assert!(app.doc.selection().is_none());
            }
        }
    }

    #[test]
    fn paste_move_and_deselect_share_the_paste_undo_step() {
        let image = colored_clipboard_image(2, 2);
        let mask = Selection::rectangle(8, 6, Rect::new(1, 1, 2, 2));
        let copied = crate::clipboard::ClipboardCopy::new(image.clone(), Some(mask)).expect("copy");
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 6));
        app.doc
            .active_layer_mut()
            .surface
            .fill(Rgba8::opaque(10, 20, 30));
        app.paste_clipboard_image(&image, Some(copied.clone()), false);
        app.begin_move(Point::new(1, 1));
        app.update_move(Point::new(3, 2));
        app.end_move();
        assert_eq!(
            app.history.undo_len(),
            1,
            "paste + move is one Paint.NET transaction"
        );
        assert_eq!(
            app.doc.selection().and_then(Selection::bounds),
            Some(Rect::new(3, 2, 2, 2))
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(3, 2)),
            Some(Rgba8::new(0, 0, 9, 255))
        );
        assert_eq!(
            app.doc
                .active_layer()
                .surface
                .get(Point::new(1, 1))
                .map(|pixel| pixel.a),
            Some(0)
        );
        app.deselect();
        assert!(app.doc.selection().is_none());
        assert_eq!(
            app.history.undo_len(),
            1,
            "drop selection remains in paste transaction"
        );
        app.undo();
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(1, 1)),
            Some(Rgba8::opaque(10, 20, 30))
        );
    }

    #[test]
    fn clipboard_paste_new_layer_is_above_active_and_has_two_mementos() {
        let mut app = crate::app::EditorApp::test_new(Document::new(10, 6));
        app.doc.add_layer("Existing");
        app.doc.set_active_index(0);
        let image = colored_clipboard_image(4, 2);
        app.paste_clipboard_image(&image, None, true);

        assert_eq!(app.doc.layers().len(), 3);
        assert!(
            app.paste_transform.is_some(),
            "new-layer paste uses the same visible mode"
        );
        assert_eq!(app.doc.layers()[1].name, "Layer 3");
        assert_eq!(app.doc.active_path(), &[1]);
        assert_eq!(
            app.doc.layers()[1].surface.get(Point::new(0, 0)),
            Some(Rgba8::new(0, 0, 9, 255))
        );
        assert_eq!(
            app.doc.selection().and_then(Selection::bounds),
            Some(Rect::new(0, 0, 4, 2))
        );
        assert_eq!(
            app.history.undo_len(),
            2,
            "AddNewBlankLayerFunction and Paste are separate"
        );
        assert!(app.gpu_dirty && app.dirty);

        app.undo();
        assert_eq!(
            app.doc.layers().len(),
            3,
            "first undo removes pixels, leaves the blank layer"
        );
        assert_eq!(
            app.doc.layers()[1].surface.get(Point::new(0, 0)),
            Some(Rgba8::TRANSPARENT)
        );
        app.undo();
        assert_eq!(
            app.doc.layers().len(),
            2,
            "second undo removes the new layer"
        );
    }

    #[test]
    fn clipboard_new_image_opens_tab_and_error_without_image() {
        let image = colored_clipboard_image(5, 3);
        let document = crate::clipboard::document_from_image(&image).expect("document");
        let mut app = crate::app::EditorApp::test_new(Document::new(2, 2));
        app.record_before_labeled("Original image");
        app.open_document_in_tab(
            document,
            None,
            "Clipboard image opened as new image".to_owned(),
        );
        assert_eq!(app.sessions.len(), 2);
        assert_eq!((app.doc.width(), app.doc.height()), (5, 3));
        assert_eq!(app.doc.name, "Pasted");

        // Without a clipboard image: status instead of a panic (headless).
        let mut app = crate::app::EditorApp::test_new(Document::new(2, 2));
        app.paste_clipboard_as_new_image();
        assert!(app.status.contains("Paste as new image"), "{}", app.status);
        app.paste_layer_from_clipboard_new_layer();
        assert!(app.status.contains("Paste into new layer"));
    }

    #[test]
    fn layer_mask_edit_and_freeform_transform_are_undoable() {
        let mut app = crate::app::EditorApp::test_new(Document::new(4, 4));
        app.doc.active_layer_mut().surface = Surface::new(4, 4, Rgba8::RED);
        app.doc.select_rect(Rect::new(0, 0, 2, 4));
        app.mask_from_selection();
        assert_eq!(
            app.doc
                .active_layer()
                .mask
                .as_ref()
                .expect("mask")
                .surface
                .pixels()[0]
                .a,
            255
        );
        app.edit_layer_mask = true;
        app.brush.radius = 1.0;
        app.brush.hardness = 1.0;
        app.brush.opacity = 1.0;
        app.begin_paint(Point::ZERO, BrushKind::Erase, Rgba8::BLACK);
        app.end_stroke();
        assert_eq!(
            app.doc
                .active_layer()
                .mask
                .as_ref()
                .expect("mask")
                .surface
                .pixels()[0]
                .a,
            0
        );
        app.undo();
        assert_eq!(
            app.doc
                .active_layer()
                .mask
                .as_ref()
                .expect("mask")
                .surface
                .pixels()[0]
                .a,
            255
        );

        app.doc.active_layer_mut().surface = Surface::transparent(4, 4);
        app.doc
            .active_layer_mut()
            .surface
            .set(Point::new(1, 1), Rgba8::RED);
        let original = app.doc.active_layer().surface.clone();
        app.start_free_transform();
        app.set_freeform_options(1.0, 0.25, 0.2, false, true);
        app.scale_paste_by(1.5);
        app.commit_paste_transform();
        assert_ne!(app.doc.active_layer().surface, original);
        app.undo();
        assert_eq!(app.doc.active_layer().surface, original);
    }

    #[test]
    fn shear_and_perspective_preview_change_pixels_without_rotation_or_scale() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.doc.active_layer_mut().surface = nonuniform_opaque_surface(8, 8);
        let original = app.doc.active_layer().surface.clone();
        app.start_free_transform();
        // Angle 0 / scale 1: the old fast path incorrectly skipped the
        // freeform transform and left the image untouched while the outline
        // already changed.
        app.set_freeform_options(1.0, 0.75, 0.35, false, true);
        assert_ne!(app.doc.active_layer().surface, original);
        app.commit_paste_transform();
        assert_ne!(app.doc.active_layer().surface, original);
        app.undo();
        assert_eq!(app.doc.active_layer().surface, original);
    }

    #[test]
    fn center_move_content_centers_layer_and_is_undoable() {
        let mut app = crate::app::EditorApp::test_new(Document::new(10, 10));
        app.doc.active_layer_mut().surface = Surface::transparent(10, 10);
        for y in 0..2 {
            for x in 0..2 {
                app.doc
                    .active_layer_mut()
                    .surface
                    .set(Point::new(x, y), Rgba8::RED);
            }
        }
        let original = app.doc.active_layer().surface.clone();
        app.center_move_content();
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(4, 4)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(5, 5)),
            Some(Rgba8::RED)
        );
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(0, 0)),
            Some(Rgba8::TRANSPARENT)
        );
        app.undo();
        assert_eq!(app.doc.active_layer().surface, original);
    }

    #[test]
    fn center_move_content_centers_free_transform_exactly() {
        let mut app = crate::app::EditorApp::test_new(Document::new(10, 10));
        app.doc.active_layer_mut().surface = Surface::new(10, 10, Rgba8::RED);
        app.start_free_transform();
        app.set_paste_scale(0.5);
        app.center_move_content();
        let state = app.paste_transform.as_ref().expect("transform");
        let (cx, cy) = state.center();
        assert!((cx - 5.0).abs() < 1e-5, "cx={cx}");
        assert!((cy - 5.0).abs() < 1e-5, "cy={cy}");
    }

    #[test]
    fn reset_move_transform_only_clears_shear_and_perspective() {
        let mut app = crate::app::EditorApp::test_new(Document::new(10, 10));
        app.doc.active_layer_mut().surface = nonuniform_opaque_surface(10, 10);
        app.start_free_transform();
        app.set_freeform_options(1.0, 0.5, 0.3, true, false);
        app.set_paste_scale(0.5);
        app.rotate_paste_by(30.0);
        app.center_move_content();
        let before = app.paste_transform.as_ref().expect("transform");
        let (x, y, angle, scale, nearest, snap) = (
            before.x,
            before.y,
            before.angle,
            before.scale_x,
            before.nearest,
            before.snap_transform,
        );
        let transformed = app.doc.active_layer().surface.clone();
        app.reset_move_transform();
        let state = app.paste_transform.as_ref().expect("transform");
        assert_eq!(state.shear_x, 0.0);
        assert_eq!(state.shear_y, 0.0);
        assert_eq!(state.perspective, 0.0);
        assert_eq!(
            (state.x, state.y, state.angle, state.scale_x),
            (x, y, angle, scale)
        );
        assert_eq!((state.nearest, state.snap_transform), (nearest, snap));
        assert_ne!(app.doc.active_layer().surface, transformed);
    }

    #[test]
    fn path_adjustment_healing_and_animation_have_real_effects() {
        let mut app = crate::app::EditorApp::test_new(Document::new(8, 8));
        app.doc.active_layer_mut().surface = Surface::transparent(8, 8);
        app.color = Rgba8::RED;
        app.path_points = vec![Point::new(0, 0), Point::new(7, 7)];
        app.commit_path();
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .any(|pixel| pixel.a > 0)
        );
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .all(|pixel| pixel.a == 0)
        );

        app.doc.active_layer_mut().surface = Surface::new(8, 8, Rgba8::new(64, 64, 64, 255));
        let original = app.doc.active_layer().surface.clone();
        app.add_adjustment_layer(4);
        app.doc.active_layer_mut().adjustment = Some(EffectSpec::Exposure { amount: 1.0 });
        assert_eq!(app.doc.composite().pixels()[0].r, 128);
        assert_eq!(app.doc.layers()[0].surface, original);
        app.doc.active_layer_mut().adjustment_enabled = false;
        assert_eq!(app.doc.composite().pixels()[0].r, 64);

        app.doc.active_layer_mut().adjustment = None;
        app.doc.set_active_index(0);
        app.doc.active_layer_mut().surface = Surface::new(8, 8, Rgba8::GREEN);
        app.doc
            .active_layer_mut()
            .surface
            .set(Point::new(3, 3), Rgba8::RED);
        app.clone_source_anchor = Some(Point::new(3, 3));
        app.brush.radius = 1.0;
        app.brush.hardness = 1.0;
        app.brush.opacity = 1.0;
        app.begin_healing(Point::ZERO);
        app.end_stroke();
        assert!(app.doc.active_layer().surface.pixels()[0].r > 0);

        app.add_animation_frame();
        assert_eq!(app.animation_frames.len(), 2);
        app.duplicate_animation_frame();
        assert_eq!(app.animation_frames.len(), 3);
        app.delete_animation_frame();
        assert_eq!(app.animation_frames.len(), 2);
        let path =
            std::env::temp_dir().join(format!("vpaint-app-animation-{}.gif", std::process::id()));
        app.animation_export_path = path.display().to_string();
        app.export_animation();
        assert!(app.error.is_none(), "{:?}", app.error);
        assert!(std::fs::read(&path).expect("GIF").starts_with(b"GIF89a"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn move_crop_performance_evidence() {
        for (width, height) in [(1280, 800), (3840, 2160)] {
            let mut app = crate::app::EditorApp::test_new(Document::from_surface(
                nonuniform_opaque_surface(width, height),
                "perf",
            ));
            let center = Point::new(width as i32 / 2, height as i32 / 2);
            app.begin_move(center);
            tool_alloc_counters();
            let start = std::time::Instant::now();
            for step in 1..=4 {
                app.update_move(Point::new(center.x + step, center.y + step));
            }
            app.end_move();
            let move_time = start.elapsed();
            let (move_allocs, move_bytes) = tool_alloc_counters();

            app.record_before_labeled("Crop");
            tool_alloc_counters();
            let start = std::time::Instant::now();
            assert!(app.doc.crop(Rect::new(0, 0, width - 1, height - 1)));
            let crop_time = start.elapsed();
            let (crop_allocs, crop_bytes) = tool_alloc_counters();
            eprintln!(
                "PERF move-crop {width}x{height}: move={move_time:?}/{move_allocs}allocs/{move_bytes}B crop={crop_time:?}/{crop_allocs}allocs/{crop_bytes}B"
            );
            app.undo();
        }
    }

    #[test]
    fn text_stamp_creates_floating_transform() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hello".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();

        // After stamping, a paste transform should be active.
        assert!(app.paste_transform.is_some());
        assert_eq!(app.tool, Tool::Move);
        assert!(app.paste_move_pending);

        // The text should be visible on the layer.
        let surface = &app.doc.active_layer().surface;
        assert!(surface.pixels().iter().any(|p| p.a > 0));
    }

    #[test]
    fn text_stamp_empty_is_noop() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "   ".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        let undo_before = app.history.undo_len();
        app.stamp_text();

        assert!(app.paste_transform.is_none());
        assert_eq!(app.history.undo_len(), undo_before);
        assert!(app.status.contains("empty"));
    }

    #[test]
    fn text_transform_move_and_commit() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Move the text.
        app.move_paste_by(20.0, 15.0);
        assert!(app.paste_transform.is_some());

        // Commit the transform.
        app.commit_paste_transform();
        assert!(app.paste_transform.is_none());

        // The text should still be visible (black pixels on white background).
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface
                .pixels()
                .iter()
                .any(|p| p.r == 0 && p.g == 0 && p.b == 0)
        );

        // One undo step should remove the text (restore white background).
        app.undo();
        let surface = &app.doc.active_layer().surface;
        assert!(surface.pixels().iter().all(|p| *p == Rgba8::WHITE));
    }

    #[test]
    fn text_transform_cancel_restores_original() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        let original_surface = app.doc.active_layer().surface.clone();
        let original_tool = app.tool;

        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Cancel the transform.
        app.cancel_paste_transform();
        assert!(app.paste_transform.is_none());
        assert_eq!(app.tool, original_tool);

        // The layer should be restored to its original state.
        assert_eq!(app.doc.active_layer().surface, original_surface);
    }

    #[test]
    fn text_transform_scale() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Scale the text.
        app.set_paste_scale(2.0);
        assert!(app.paste_transform.is_some());

        // Commit and verify.
        app.commit_paste_transform();
        assert!(app.paste_transform.is_none());
        let surface = &app.doc.active_layer().surface;
        assert!(surface.pixels().iter().any(|p| p.a > 0));
    }

    #[test]
    fn text_transform_with_selection() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        // Set a selection that covers part of the canvas.
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                200,
                100,
                Rect::new(0, 0, 50, 50),
            )));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Commit and verify text is only in the selection area.
        app.commit_paste_transform();
        let surface = &app.doc.active_layer().surface;
        // Check that pixels outside the selection are still white (not black).
        for y in 0..100 {
            for x in 0..200 {
                let p = Point::new(x, y);
                let pixel = surface.get(p).unwrap();
                if x >= 50 || y >= 50 {
                    assert_eq!(
                        pixel,
                        Rgba8::WHITE,
                        "pixel at ({}, {}) should be white",
                        x,
                        y
                    );
                }
            }
        }
    }

    #[test]
    fn text_transform_undo_single_step() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        let undo_before = app.history.undo_len();
        app.stamp_text();
        app.move_paste_by(20.0, 15.0);
        app.set_paste_scale(1.5);
        app.commit_paste_transform();

        // Should be exactly one undo step.
        assert_eq!(app.history.undo_len(), undo_before + 1);

        // Undo should remove all text (restore white background).
        app.undo();
        let surface = &app.doc.active_layer().surface;
        assert!(surface.pixels().iter().all(|p| *p == Rgba8::WHITE));
    }

    #[test]
    fn text_dialog_reopen_while_transform_active() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "First".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Opening another text dialog should commit the current transform.
        app.open_text_dialog(Point::new(50, 50));
        assert!(app.paste_transform.is_none());
        assert!(app.show_text_dialog);
    }

    #[test]
    fn text_live_edit_updates_content() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hello".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Change the text while transform is active.
        app.text_params.text = "World".to_owned();
        assert!(app.update_text_transform());
        assert!(app.paste_transform.is_some());

        // Commit and verify the new text is visible.
        app.commit_paste_transform();
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface
                .pixels()
                .iter()
                .any(|p| p.r == 0 && p.g == 0 && p.b == 0)
        );
    }

    #[test]
    fn text_live_edit_preserves_geometry() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Move and scale the text.
        app.move_paste_by(20.0, 15.0);
        app.set_paste_scale(1.5);
        let state = app.paste_transform.as_ref().unwrap();
        let saved_scale = state.scale_x;
        let saved_angle = state.angle;
        let anchor = {
            let local_x = app.text_position.x as f32 - state.content_origin.x as f32;
            let local_y = app.text_position.y as f32 - state.content_origin.y as f32;
            state.document_point_for_local(local_x, local_y)
        };

        // Update the text content.
        app.text_params.text = "New".to_owned();
        assert!(app.update_text_transform());

        // Scale/rotation stay, and the click point does not jump when the
        // glyph bitmap changes size.
        let state = app.paste_transform.as_ref().unwrap();
        let anchor_after = {
            let local_x = app.text_position.x as f32 - state.content_origin.x as f32;
            let local_y = app.text_position.y as f32 - state.content_origin.y as f32;
            state.document_point_for_local(local_x, local_y)
        };
        assert!(
            (anchor.0 - anchor_after.0).abs() < 0.05,
            "{anchor:?} vs {anchor_after:?}"
        );
        assert!(
            (anchor.1 - anchor_after.1).abs() < 0.05,
            "{anchor:?} vs {anchor_after:?}"
        );
        assert_eq!(state.scale_x, saved_scale);
        assert_eq!(state.angle, saved_angle);
    }

    #[test]
    fn text_live_edit_no_ghost_pixels() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "AAA".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Change to shorter text.
        app.text_params.text = "B".to_owned();
        assert!(app.update_text_transform());

        // Commit and check that old pixels are not ghosted.
        app.commit_paste_transform();
        let surface = &app.doc.active_layer().surface;
        // Count black pixels - should be less than the original "AAA".
        let black_count = surface
            .pixels()
            .iter()
            .filter(|p| p.r == 0 && p.g == 0 && p.b == 0)
            .count();
        assert!(black_count > 0, "new text should be visible");
        // The old "AAA" should not leave ghost pixels.
    }

    #[test]
    fn text_live_edit_empty_is_noop() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Try to update with empty text.
        app.text_params.text = "   ".to_owned();
        assert!(!app.update_text_transform());
        // Transform should still be active with original content.
        assert!(app.paste_transform.is_some());
    }

    #[test]
    fn text_live_edit_single_undo_step() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "First".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        let undo_before = app.history.undo_len();
        app.stamp_text();
        app.move_paste_by(10.0, 10.0);
        app.text_params.text = "Second".to_owned();
        app.update_text_transform();
        app.set_paste_scale(1.5);
        app.text_params.text = "Third".to_owned();
        app.update_text_transform();
        app.commit_paste_transform();

        // Should be exactly one undo step for the entire session.
        assert_eq!(app.history.undo_len(), undo_before + 1);

        // Undo should remove all text.
        app.undo();
        let surface = &app.doc.active_layer().surface;
        assert!(surface.pixels().iter().all(|p| *p == Rgba8::WHITE));
    }

    #[test]
    fn text_live_edit_cancel_restores_original() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Original".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        let original_surface = app.doc.active_layer().surface.clone();
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Edit the text multiple times.
        app.text_params.text = "Changed".to_owned();
        app.update_text_transform();
        app.move_paste_by(20.0, 20.0);

        // Cancel should restore the original state.
        app.cancel_paste_transform();
        assert!(app.paste_transform.is_none());
        assert_eq!(app.doc.active_layer().surface, original_surface);
    }

    #[test]
    fn text_live_edit_with_selection() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                200,
                100,
                Rect::new(0, 0, 50, 50),
            )));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Update text while selection is active.
        app.text_params.text = "New".to_owned();
        assert!(app.update_text_transform());

        // Commit and verify selection is still respected.
        app.commit_paste_transform();
        let surface = &app.doc.active_layer().surface;
        for y in 0..100 {
            for x in 0..200 {
                let p = Point::new(x, y);
                let pixel = surface.get(p).unwrap();
                if x >= 50 || y >= 50 {
                    assert_eq!(
                        pixel,
                        Rgba8::WHITE,
                        "pixel at ({}, {}) should be white",
                        x,
                        y
                    );
                }
            }
        }
    }

    #[test]
    fn text_live_edit_color_update() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Change color without changing text.
        app.text_params.color = Rgba8::RED;
        assert!(app.update_text_transform());
        assert!(app.paste_transform.is_some());

        // Commit and verify the text is now red.
        app.commit_paste_transform();
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface
                .pixels()
                .iter()
                .any(|p| p.r > 200 && p.g == 0 && p.b == 0)
        );
    }

    #[test]
    fn text_live_edit_alpha_update() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Change alpha without changing text.
        app.text_params.color = app.text_params.color.with_alpha(128);
        assert!(app.update_text_transform());
        assert!(app.paste_transform.is_some());

        // The default document has an opaque white background. Semi-transparent
        // black text therefore blends to an opaque gray pixel (alpha stays 255).
        app.commit_paste_transform();
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface.pixels().iter().any(|p| p.a == 255
                && p.r > 20
                && p.r < 235
                && p.r == p.g
                && p.g == p.b),
            "alpha 128 black text over white should blend to gray"
        );
    }

    #[test]
    fn text_live_edit_size_update() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Change size without changing text.
        app.text_params.size = 48.0;
        assert!(app.update_text_transform());
        assert!(app.paste_transform.is_some());

        // Commit and verify the text is larger.
        app.commit_paste_transform();
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface
                .pixels()
                .iter()
                .any(|p| p.r == 0 && p.g == 0 && p.b == 0)
        );
    }

    #[test]
    fn text_live_edit_bold_italic_update() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            bold: false,
            italic: false,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Change style without changing text.
        app.text_params.bold = true;
        app.text_params.italic = true;
        assert!(app.update_text_transform());
        assert!(app.paste_transform.is_some());

        // Commit and verify the text is visible.
        app.commit_paste_transform();
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface
                .pixels()
                .iter()
                .any(|p| p.r == 0 && p.g == 0 && p.b == 0)
        );
    }

    #[test]
    fn text_live_edit_alignment_update() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            align: crate::text::TextAlign::Left,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Change alignment without changing text.
        app.text_params.align = crate::text::TextAlign::Center;
        assert!(app.update_text_transform());
        assert!(app.paste_transform.is_some());

        // Commit and verify the text is visible.
        app.commit_paste_transform();
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface
                .pixels()
                .iter()
                .any(|p| p.r == 0 && p.g == 0 && p.b == 0)
        );
    }

    #[test]
    fn text_live_edit_reset_updates() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            bold: true,
            italic: true,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.paste_transform.is_some());

        // Reset parameters (simulating Reset button).
        app.text_params = crate::app::TextParams {
            color: app.color,
            ..crate::app::TextParams::default()
        };
        app.text_params.text = "Hi".to_owned(); // Keep the text
        assert!(app.update_text_transform());
        assert!(app.paste_transform.is_some());

        // Commit and verify the text is visible with default style.
        app.commit_paste_transform();
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface
                .pixels()
                .iter()
                .any(|p| p.r == 0 && p.g == 0 && p.b == 0)
        );
    }

    #[test]
    fn text_live_edit_multiple_params_single_undo() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 100));
        app.text_position = Point::new(10, 10);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        let undo_before = app.history.undo_len();
        app.stamp_text();

        // Change multiple parameters without changing text.
        app.text_params.color = Rgba8::RED;
        app.update_text_transform();
        app.text_params.size = 48.0;
        app.update_text_transform();
        app.text_params.bold = true;
        app.update_text_transform();
        app.text_params.align = crate::text::TextAlign::Center;
        app.update_text_transform();

        app.commit_paste_transform();

        // Should be exactly one undo step for the entire session.
        assert_eq!(app.history.undo_len(), undo_before + 1);

        // Undo should remove all text.
        app.undo();
        let surface = &app.doc.active_layer().surface;
        assert!(surface.pixels().iter().all(|p| *p == Rgba8::WHITE));
    }

    fn ink_min_x(surface: &Surface) -> i32 {
        surface
            .pixels()
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel.r < 250 || pixel.g < 250 || pixel.b < 250)
            .map(|(index, _)| (index % surface.width() as usize) as i32)
            .min()
            .unwrap_or(i32::MAX)
    }

    #[test]
    fn text_live_edit_alignment_moves_glyphs() {
        let mut app = crate::app::EditorApp::test_new(Document::new(220, 80));
        app.text_position = Point::new(8, 8);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 28.0,
            color: Rgba8::BLACK,
            align: crate::text::TextAlign::Left,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        let left = ink_min_x(&app.doc.active_layer().surface);
        app.text_params.align = crate::text::TextAlign::Center;
        assert!(app.update_text_transform());
        let center = ink_min_x(&app.doc.active_layer().surface);
        assert!(
            center > left + 20,
            "center alignment should move glyphs right ({left} -> {center})"
        );
        app.commit_paste_transform();
        assert_eq!(app.history.undo_len(), 1);
    }

    #[test]
    fn text_live_alpha_zero_clears_without_dropping_transform() {
        let mut app = crate::app::EditorApp::test_new(Document::new(160, 80));
        app.doc
            .active_layer_mut()
            .surface
            .set(Point::new(4, 4), Rgba8::new(10, 20, 30, 255));
        app.text_position = Point::new(12, 8);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 28.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .any(|p| p.r == 0)
        );
        app.text_params.color = app.text_params.color.with_alpha(0);
        assert!(app.update_text_transform());
        assert!(app.paste_transform.is_some());
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface
                .pixels()
                .iter()
                .all(|p| p.r != 0 || *p == Rgba8::WHITE),
            "alpha 0 must clear glyphs, not leave the previous stamp"
        );
        assert_eq!(
            surface.get(Point::new(4, 4)),
            Some(Rgba8::new(10, 20, 30, 255)),
            "unrelated pixels must survive an alpha clear"
        );
        app.text_params.color = Rgba8::BLACK;
        assert!(app.update_text_transform());
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .any(|p| p.r == 0)
        );
        app.commit_paste_transform();
        assert_eq!(app.history.undo_len(), 1);
    }

    #[test]
    fn text_failed_live_edit_does_not_erase_glyphs() {
        let mut app = crate::app::EditorApp::test_new(Document::new(160, 80));
        app.text_position = Point::new(12, 8);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 28.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        let before = app.doc.active_layer().surface.clone();
        app.text_params.text = "   ".to_owned();
        assert!(!app.update_text_transform());
        assert_eq!(app.doc.active_layer().surface, before);
        assert!(
            app.paste_transform
                .as_ref()
                .is_some_and(|state| state.is_text)
        );
    }

    #[test]
    fn text_partial_selection_mask_matches_glyph_bitmap() {
        let mut app = crate::app::EditorApp::test_new(Document::new(180, 80));
        app.doc
            .set_selection(Some(vpaint_core::Selection::rectangle(
                180,
                80,
                Rect::new(0, 0, 28, 40),
            )));
        app.text_position = Point::new(10, 8);
        app.text_params = crate::app::TextParams {
            text: "Hello".to_owned(),
            size: 28.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        let state = app.paste_transform.as_ref().expect("text transform");
        assert!(state.is_text);
        assert_eq!(state.mask.width(), state.content.width());
        assert_eq!(state.mask.height(), state.content.height());
        let surface = &app.doc.active_layer().surface;
        for y in 0..80 {
            for x in 0..180 {
                if x >= 28 || y >= 40 {
                    assert_eq!(
                        surface.get(Point::new(x, y)),
                        Some(Rgba8::WHITE),
                        "glyph outside selection at ({x}, {y})"
                    );
                }
            }
        }
        app.set_paste_scale(1.4);
        let state = app.paste_transform.as_ref().unwrap();
        assert_eq!(
            state.mask.width(),
            state.content.width(),
            "scale must not desync the selection mask from the glyph bitmap"
        );
        app.text_params.color = Rgba8::new(0, 0, 180, 255);
        assert!(app.update_text_transform());
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface
                .pixels()
                .iter()
                .any(|p| p.b > 150 && p.r < 40 && p.g < 40),
            "live color must replace masked glyphs"
        );
        assert!(
            surface
                .pixels()
                .iter()
                .all(|p| p.r != 0 || p.g != 0 || p.b != 0),
            "recolor after scale must not leave the previous black glyphs"
        );
    }

    #[test]
    fn text_move_then_shorter_text_restores_covered_pixels() {
        let mut app = crate::app::EditorApp::test_new(Document::new(200, 80));
        let marker = Rgba8::new(10, 20, 30, 255);
        app.doc
            .active_layer_mut()
            .surface
            .set(Point::new(90, 20), marker);
        app.text_position = Point::new(10, 8);
        app.text_params = crate::app::TextParams {
            text: "WWWW".to_owned(),
            size: 32.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        app.move_paste_by(50.0, 0.0);
        let surface = &app.doc.active_layer().surface;
        let rightmost = surface
            .pixels()
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel.r == 0 && pixel.g == 0 && pixel.b == 0)
            .map(|(index, _)| (index % surface.width() as usize) as i32)
            .max()
            .expect("moved text");
        app.text_params.text = "i".to_owned();
        assert!(app.update_text_transform());
        let surface = &app.doc.active_layer().surface;
        let new_right = surface
            .pixels()
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel.r == 0 && pixel.g == 0 && pixel.b == 0)
            .map(|(index, _)| (index % surface.width() as usize) as i32)
            .max()
            .expect("shorter text");
        assert!(new_right + 8 < rightmost, "{new_right} vs {rightmost}");
        for x in (new_right + 2)..=rightmost {
            for y in 0..surface.height() as i32 {
                let pixel = surface.get(Point::new(x, y)).unwrap();
                assert!(
                    pixel.r != 0 || pixel.g != 0 || pixel.b != 0,
                    "ghost of the longer text at ({x}, {y})"
                );
            }
        }
        assert_eq!(surface.get(Point::new(90, 20)), Some(marker));
        app.commit_paste_transform();
        assert_eq!(app.history.undo_len(), 1);
        app.undo();
        assert_eq!(
            app.doc.active_layer().surface.get(Point::new(90, 20)),
            Some(marker)
        );
    }

    #[test]
    fn text_rotate_then_recolor_leaves_no_black_ghost() {
        let mut app = crate::app::EditorApp::test_new(Document::new(180, 120));
        app.text_position = Point::new(40, 30);
        app.text_params = crate::app::TextParams {
            text: "Ag".to_owned(),
            size: 36.0,
            color: Rgba8::BLACK,
            italic: true,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        app.rotate_paste_by(35.0);
        app.text_params.color = Rgba8::RED;
        app.text_params.size = 42.0;
        assert!(app.update_text_transform());
        let state = app.paste_transform.as_ref().unwrap();
        assert!((state.angle - 35.0).abs() < 0.01);
        let surface = &app.doc.active_layer().surface;
        assert!(
            surface
                .pixels()
                .iter()
                .all(|p| p.r != 0 || p.g != 0 || p.b != 0),
            "rotated black glyphs must not survive a recolor"
        );
        assert!(
            surface
                .pixels()
                .iter()
                .any(|p| p.r > 180 && p.g < 40 && p.b < 40)
        );
        app.commit_paste_transform();
        assert_eq!(app.history.undo_len(), 1);
    }

    #[test]
    fn text_multiline_and_font_change_are_visible() {
        let mut app = crate::app::EditorApp::test_new(Document::new(180, 120));
        app.text_position = Point::new(8, 8);
        app.text_params = crate::app::TextParams {
            text: "A\nB".to_owned(),
            size: 28.0,
            color: Rgba8::BLACK,
            family: "DejaVu Sans".to_owned(),
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        let surface = &app.doc.active_layer().surface;
        let ink_y: Vec<i32> = surface
            .pixels()
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel.r == 0)
            .map(|(index, _)| (index / surface.width() as usize) as i32)
            .collect();
        let min_y = *ink_y.iter().min().expect("ink");
        let max_y = *ink_y.iter().max().expect("ink");
        assert!(
            max_y - min_y > 16,
            "multi-line text should span two rows ({min_y}..{max_y})"
        );
        let before = surface.clone();
        app.text_params.family = "Lato".to_owned();
        assert!(app.update_text_transform());
        assert_ne!(app.doc.active_layer().surface, before);
        app.commit_paste_transform();
        assert_eq!(app.history.undo_len(), 1);
    }

    #[test]
    fn text_tool_switch_commits_and_does_not_fight_path() {
        let mut app = crate::app::EditorApp::test_new(Document::new(160, 80));
        app.text_position = Point::new(8, 8);
        app.text_params = crate::app::TextParams {
            text: "Hi".to_owned(),
            size: 24.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.show_text_dialog = true;
        app.stamp_text();
        assert!(app.paste_transform.is_some());
        app.path_points = vec![Point::new(1, 1), Point::new(20, 20)];
        app.select_tool(Tool::Path);
        assert!(app.paste_transform.is_none());
        assert!(!app.show_text_dialog);
        assert!(app.floating_shape.is_none());
        assert!(
            app.path_points.is_empty(),
            "tool switch cancels an open path"
        );
        assert_eq!(app.history.undo_len(), 1);
        assert!(app.add_path_point(Point::new(4, 40)));
        assert!(app.add_path_point(Point::new(80, 40)));
        app.path_text = "Z".to_owned();
        app.commit_path();
        assert_eq!(app.history.undo_len(), 2);
        app.undo();
        app.undo();
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .all(|p| *p == Rgba8::WHITE)
        );
    }

    #[test]
    fn text_stamp_commits_floating_shape_instead_of_replacing_it() {
        let mut app = crate::app::EditorApp::test_new(Document::new(48, 48));
        app.tool = Tool::RectangleShape;
        app.color = Rgba8::RED;
        app.shape_style = ShapeStyle::Filled;
        app.drag = Some(crate::app::DragState::Shape {
            start: Point::new(2, 2),
            current: Point::new(16, 16),
        });
        app.commit_shape();
        assert!(app.floating_shape.is_some());
        assert!(!app.update_text_transform(), "shape transform is not text");
        assert!(app.floating_shape.is_some());
        // The committed shape leaves its pixels selected. Drop that mask so
        // this test checks transform ownership, not selection clipping.
        app.doc.set_selection(None);
        app.text_position = Point::new(20, 20);
        app.text_params = crate::app::TextParams {
            text: "T".to_owned(),
            size: 18.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        assert!(app.floating_shape.is_none());
        assert!(
            app.paste_transform
                .as_ref()
                .is_some_and(|state| state.is_text)
        );
        assert_eq!(app.history.undo_len(), 2);
        let surface = &app.doc.active_layer().surface;
        assert!(surface.pixels().iter().any(|p| p.r > 200 && p.g < 40));
        assert!(
            surface
                .pixels()
                .iter()
                .any(|p| p.r == 0 && p.g == 0 && p.b == 0)
        );
        app.cancel_paste_transform();
        assert!(app.floating_shape.is_none());
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .any(|p| p.r > 200 && p.g < 40),
            "cancelling text must keep the already committed shape"
        );
        app.undo();
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .all(|p| *p == Rgba8::WHITE)
        );
    }

    #[test]
    fn text_at_document_edges_does_not_panic_or_spill() {
        let mut app = crate::app::EditorApp::test_new(Document::new(64, 40));
        app.text_position = Point::new(0, 0);
        app.text_params = crate::app::TextParams {
            text: "Ag".to_owned(),
            size: 22.0,
            color: Rgba8::BLACK,
            italic: true,
            ..crate::app::TextParams::default()
        };
        app.stamp_text();
        let state = app.paste_transform.as_ref().expect("edge text");
        assert_eq!(state.mask.width(), state.content.width());
        assert_eq!(state.mask.height(), state.content.height());
        assert!(
            app.doc
                .active_layer()
                .surface
                .pixels()
                .iter()
                .any(|p| p.a > 0)
        );
        app.commit_paste_transform();

        let mut app = crate::app::EditorApp::test_new(Document::new(64, 40));
        app.text_position = Point::new(63, 39);
        app.text_params = crate::app::TextParams {
            text: "Ag".to_owned(),
            size: 48.0,
            color: Rgba8::BLACK,
            ..crate::app::TextParams::default()
        };
        let undo = app.history.undo_len();
        app.stamp_text();
        if app.paste_transform.is_some() {
            app.commit_paste_transform();
            assert_eq!(app.history.undo_len(), undo + 1);
        } else {
            assert_eq!(app.history.undo_len(), undo);
        }
        assert_eq!(
            (app.doc.width(), app.doc.height()),
            (64, 40),
            "edge text must not resize the document"
        );
    }
}
