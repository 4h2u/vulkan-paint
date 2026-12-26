//! Menu, toolbar, layers/color/brush panels, status bar and dialogs.

use eframe::egui;
use std::path::PathBuf;
use vpaint_core::{
    EffectSpec, GradientKind, Rgba8, SelectionCombineMode, ShapeStyle, Tool, blend::BlendMode,
    surface::ResampleFilter,
};

use crate::app::{FileDialog, PasteCanvasChoice, PendingAction, ResizeDialogState};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConfirmShortcut {
    Save,
    SaveCopy,
    Discard,
    Cancel,
}
fn confirm_shortcut(input: &egui::InputState) -> Option<ConfirmShortcut> {
    let ctrl = input.modifiers.ctrl || input.modifiers.command;
    if input.key_pressed(egui::Key::Escape) {
        return Some(ConfirmShortcut::Cancel);
    }
    if ctrl && input.modifiers.shift && input.key_pressed(egui::Key::S) {
        return Some(ConfirmShortcut::SaveCopy);
    }
    if ctrl && input.key_pressed(egui::Key::S) {
        return Some(ConfirmShortcut::Save);
    }
    if ctrl && input.key_pressed(egui::Key::D) {
        return Some(ConfirmShortcut::Discard);
    }
    None
}

/// Submenu trigger in the chip/button look. Style must be set directly on the
/// parent UI (no ui.scope), otherwise the submenu stays open while hovering
/// other entries.
fn submenu_button<R>(
    ui: &mut egui::Ui,
    title: impl Into<egui::WidgetText>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let previous_style = ui.style().clone();
    crate::theme::style_menu_submenu_button(ui);
    let response = ui.menu_button(title, add_contents);
    ui.set_style(previous_style);
    response
}

#[derive(Clone, Copy)]
enum LayerIcon {
    AddLayer,
    AddGroup,
    AddChild,
    AddAdjustment,
    Group,
    Ungroup,
    Duplicate,
    Delete,
    Up,
    Down,
    Flatten,
    Mask,
}

/// Vector-drawn compact action icon for the Layers panel (no text buttons).
fn layer_icon_button(
    ui: &mut egui::Ui,
    icon: LayerIcon,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let size = egui::vec2(27.0, 27.0);
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, 5.0, ui.visuals().widgets.hovered.bg_fill);
    }
    let color = if enabled {
        ui.visuals().widgets.inactive.fg_stroke.color
    } else {
        ui.visuals().widgets.noninteractive.fg_stroke.color
    };
    let painter = ui.painter().with_clip_rect(rect);
    let stroke = egui::Stroke::new(1.6_f32, color);
    let c = rect.center();
    let line = |a: egui::Pos2, b: egui::Pos2| painter.line_segment([a, b], stroke);
    let arrow = |tip: egui::Pos2, dx: f32, dy: f32| {
        let back = egui::pos2(tip.x + dx, tip.y + dy);
        painter.add(egui::Shape::convex_polygon(
            vec![tip, back, egui::pos2(tip.x, tip.y + dy)],
            color,
            egui::Stroke::NONE,
        ));
    };
    let layer_rect =
        |offset: egui::Vec2| egui::Rect::from_center_size(c + offset, egui::vec2(13.0, 10.0));
    let folder = |offset: egui::Vec2| {
        let body = egui::Rect::from_center_size(c + offset, egui::vec2(15.0, 10.0));
        painter.rect_stroke(body, 1.5, stroke, egui::StrokeKind::Inside);
        let tab = egui::Rect::from_min_size(
            egui::pos2(body.left() + 1.0, body.top() - 3.0),
            egui::vec2(6.0, 3.0),
        );
        painter.rect_stroke(tab, 1.0, stroke, egui::StrokeKind::Inside);
    };
    let plus = |p: egui::Pos2| {
        line(egui::pos2(p.x - 3.5, p.y), egui::pos2(p.x + 3.5, p.y));
        line(egui::pos2(p.x, p.y - 3.5), egui::pos2(p.x, p.y + 3.5));
    };
    match icon {
        LayerIcon::AddLayer | LayerIcon::AddAdjustment => {
            painter.rect_stroke(
                layer_rect(egui::vec2(-1.0, 1.0)),
                1.5,
                stroke,
                egui::StrokeKind::Inside,
            );
            plus(egui::pos2(c.x + 6.0, c.y - 6.0));
        }
        LayerIcon::AddGroup => {
            folder(egui::vec2(-1.0, 1.0));
            plus(egui::pos2(c.x + 6.0, c.y - 6.0));
        }
        LayerIcon::AddChild => {
            painter.rect_stroke(
                layer_rect(egui::vec2(-2.0, 2.0)),
                1.5,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                egui::Rect::from_center_size(c + egui::vec2(2.0, -2.0), egui::vec2(7.0, 5.0)),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            plus(egui::pos2(c.x + 7.0, c.y - 6.0));
        }
        LayerIcon::Group => folder(egui::Vec2::ZERO),
        LayerIcon::Ungroup => {
            folder(egui::vec2(-2.0, 1.0));
            line(
                egui::pos2(c.x + 3.0, c.y - 2.0),
                egui::pos2(c.x + 8.0, c.y - 7.0),
            );
            line(
                egui::pos2(c.x + 5.0, c.y - 7.0),
                egui::pos2(c.x + 8.0, c.y - 7.0),
            );
            line(
                egui::pos2(c.x + 8.0, c.y - 7.0),
                egui::pos2(c.x + 8.0, c.y - 4.0),
            );
        }
        LayerIcon::Duplicate => {
            painter.rect_stroke(
                egui::Rect::from_center_size(c + egui::vec2(-2.5, -2.5), egui::vec2(11.0, 11.0)),
                1.5,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                egui::Rect::from_center_size(c + egui::vec2(2.5, 2.5), egui::vec2(11.0, 11.0)),
                1.5,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        LayerIcon::Delete => {
            line(
                egui::pos2(c.x - 7.0, c.y - 6.0),
                egui::pos2(c.x + 7.0, c.y - 6.0),
            );
            line(
                egui::pos2(c.x - 3.0, c.y - 8.0),
                egui::pos2(c.x + 3.0, c.y - 8.0),
            );
            painter.rect_stroke(
                egui::Rect::from_center_size(c + egui::vec2(0.0, 2.0), egui::vec2(11.0, 10.0)),
                1.5,
                stroke,
                egui::StrokeKind::Inside,
            );
            line(egui::pos2(c.x - 2.5, c.y), egui::pos2(c.x - 2.5, c.y + 5.0));
            line(egui::pos2(c.x + 2.5, c.y), egui::pos2(c.x + 2.5, c.y + 5.0));
        }
        LayerIcon::Up => arrow(egui::pos2(c.x, c.y - 6.0), -6.0, 7.0),
        LayerIcon::Down => arrow(egui::pos2(c.x, c.y + 6.0), -6.0, -7.0),
        LayerIcon::Flatten => {
            line(egui::pos2(c.x, c.y - 7.0), egui::pos2(c.x, c.y + 2.0));
            line(egui::pos2(c.x - 4.0, c.y - 1.0), egui::pos2(c.x, c.y + 3.0));
            line(egui::pos2(c.x + 4.0, c.y - 1.0), egui::pos2(c.x, c.y + 3.0));
            line(
                egui::pos2(c.x - 8.0, c.y + 7.0),
                egui::pos2(c.x + 8.0, c.y + 7.0),
            );
        }
        LayerIcon::Mask => {
            painter.circle_stroke(c, 7.0, stroke);
            painter.rect_stroke(
                egui::Rect::from_center_size(c, egui::vec2(3.5, 3.5)),
                0.5,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
    }
    response.on_hover_text(tooltip)
}

/// Keyboard shortcut for radial actions; None when the action has none.
fn radial_action_hotkey(action: &crate::radial::RadialAction) -> Option<String> {
    use crate::radial::RadialAction;
    match action {
        RadialAction::Tool(tool) => tool
            .shortcut()
            .map(|key| key.to_ascii_uppercase().to_string()),
        RadialAction::Undo => Some("Ctrl+Z".to_owned()),
        RadialAction::Redo => Some("Ctrl+Y".to_owned()),
        RadialAction::AddLayer => Some("Ctrl+Shift+N".to_owned()),
        RadialAction::DuplicateLayer => Some("Ctrl+Shift+D".to_owned()),
        RadialAction::DeleteLayer => Some("Ctrl+Shift+Del".to_owned()),
        RadialAction::SettingsDialog => Some("Alt+X".to_owned()),
        _ => None,
    }
}

impl super::app::EditorApp {
    // ---------------------------------------------------------------- Menu

    pub(crate) fn menu_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("vpaint_menubar")
            .show_separator_line(false)
            .frame(crate::theme::surface_frame(&ctx.style(), self.theme))
            .show(ctx, |ui| {
                egui::menu::bar(ui, |ui| {
                    ui.menu_button("File", |ui| {
                        if crate::theme::button(ui, "New…    Ctrl+N").clicked() {
                            self.request_new();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Open…    Ctrl+O").clicked() {
                            self.open_dialog(FileDialog::Open);
                            ui.close_menu();
                        }
                        submenu_button(ui, "Recently Opened", |ui| {
                            let recent = self.recent_files.clone();
                            if recent.is_empty() {
                                ui.label("(no files)");
                            }
                            for path in recent {
                                let exists = path.exists();
                                let label = path
                                    .file_name()
                                    .map(|name| name.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| path.display().to_string());
                                let response = ui
                                    .add_enabled(exists, crate::theme::CornerButton::new(label))
                                    .on_hover_text(path.display().to_string());
                                let response = if exists {
                                    response
                                } else {
                                    response.on_disabled_hover_text("File no longer exists")
                                };
                                if response.clicked() {
                                    self.request_open(path);
                                    ui.close_menu();
                                }
                            }
                            ui.separator();
                            if ui
                                .add_enabled(
                                    !self.recent_files.is_empty(),
                                    crate::theme::CornerButton::new("Clear list"),
                                )
                                .clicked()
                            {
                                self.clear_recent_files();
                                ui.close_menu();
                            }
                        });
                        if crate::theme::button(ui, "Import as Layer…").clicked() {
                            self.open_dialog(FileDialog::ImportLayer);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Batch folder…").clicked() {
                            self.open_batch_dialog();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "G'MIC external filter…").clicked() {
                            self.open_gmic_dialog();
                            ui.close_menu();
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Save    Ctrl+S").clicked() {
                            self.save_current();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Save As…    Ctrl+Shift+S").clicked() {
                            self.save_as_dialog();
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                self.any_dirty_session(),
                                crate::theme::CornerButton::new("Save All    Ctrl+Alt+S"),
                            )
                            .clicked()
                        {
                            self.save_all();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Export as Image…").clicked() {
                            self.export_dialog();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Export as PDF…").clicked() {
                            self.open_dialog(FileDialog::ExportPdf);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Print…    Ctrl+P").clicked() {
                            self.open_print_dialog();
                            ui.close_menu();
                        }
                        submenu_button(ui, "Acquire", |ui| {
                            if crate::theme::button(ui, "Screenshot…").clicked() {
                                self.acquire_screenshot();
                                ui.close_menu();
                            }
                            if crate::theme::button(ui, "From clipboard").clicked() {
                                self.acquire_clipboard_image();
                                ui.close_menu();
                            }
                            if crate::theme::button(ui, "Scanner…").clicked() {
                                self.open_scanner_dialog();
                                ui.close_menu();
                            }
                        });
                        if crate::theme::button(ui, "Save as Paint.NET (.pdn)…").clicked() {
                            self.open_dialog(FileDialog::SavePdn);
                            ui.close_menu();
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Beenden    Ctrl+W").clicked() {
                            self.request_quit(ctx);
                            ui.close_menu();
                        }
                    });

                    ui.menu_button("Edit", |ui| {
                        if ui
                            .add_enabled(
                                self.history.can_undo(),
                                crate::theme::CornerButton::new("Undo    Ctrl+Z"),
                            )
                            .clicked()
                        {
                            self.undo();
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                self.history.can_redo(),
                                crate::theme::CornerButton::new("Redo    Ctrl+Y"),
                            )
                            .clicked()
                        {
                            self.redo();
                            ui.close_menu();
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Select All    Ctrl+A").clicked() {
                            self.select_all_selection();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Invert Selection    Ctrl+I").clicked() {
                            self.invert_selection();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(
                                self.doc.selection().is_some(),
                                crate::theme::CornerButton::new("Deselect    Ctrl+D"),
                            )
                            .clicked()
                        {
                            self.deselect();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Delete Selection    Del").clicked() {
                            self.delete_selection();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Fill Selection (primary color)    Backspace")
                            .clicked()
                        {
                            self.fill_selection_with_primary();
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                self.doc.selection().is_some(),
                                crate::theme::CornerButton::new("Blur Selection…"),
                            )
                            .clicked()
                        {
                            self.open_feather_dialog();
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                self.doc.selection().is_some(),
                                crate::theme::CornerButton::new("Transform Selection…"),
                            )
                            .clicked()
                        {
                            self.open_selection_transform_dialog();
                            ui.close_menu();
                        }
                        ui.separator();
                        let has_bitmap = !self.active_is_group();
                        if ui
                            .add_enabled(
                                has_bitmap,
                                crate::theme::CornerButton::new("Copy    Ctrl+C"),
                            )
                            .clicked()
                        {
                            self.copy_active_layer_to_clipboard();
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                has_bitmap,
                                crate::theme::CornerButton::new("Cut    Ctrl+X"),
                            )
                            .clicked()
                        {
                            self.cut_active_layer_to_clipboard();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Paste    Ctrl+V").clicked() {
                            self.paste_layer_from_clipboard();
                            ui.close_menu();
                        }
                        if ui.button("Paste into New Layer    Ctrl+Shift+V").clicked() {
                            self.paste_layer_from_clipboard_new_layer();
                            ui.close_menu();
                        }
                        if ui.button("Paste into New Image    Ctrl+Alt+V").clicked() {
                            self.paste_clipboard_as_new_image();
                            ui.close_menu();
                        }
                        if ui.button("Copy (merged)    Ctrl+Shift+C").clicked() {
                            self.copy_merged_to_clipboard();
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                self.doc
                                    .selection()
                                    .is_some_and(|selection| selection.bounds().is_some()),
                                crate::theme::CornerButton::new("Copy Selection"),
                            )
                            .clicked()
                        {
                            self.copy_selection_to_clipboard();
                            ui.close_menu();
                        }
                        submenu_button(ui, "Paste Selection", |ui| {
                            for (mode, label) in [
                                (SelectionCombineMode::Replace, "Replace"),
                                (SelectionCombineMode::Add, "Add (Union)"),
                                (SelectionCombineMode::Subtract, "Subtract"),
                                (SelectionCombineMode::Intersect, "Intersect"),
                                (SelectionCombineMode::Xor, "Xor"),
                            ] {
                                if ui
                                    .add_enabled(
                                        self.copied_selection.is_some(),
                                        crate::theme::CornerButton::new(label),
                                    )
                                    .clicked()
                                {
                                    self.paste_selection_from_clipboard(mode);
                                    ui.close_menu();
                                }
                            }
                        });
                        ui.separator();
                        if crate::theme::button(ui, "Settings…    Alt+X").clicked() {
                            self.show_settings_dialog = true;
                            ui.close_menu();
                        }
                    });

                    ui.menu_button("Image", |ui| {
                        let has_selection = self.doc.selection().is_some();
                        if ui
                            .add_enabled(
                                has_selection,
                                crate::theme::CornerButton::new(
                                    "Crop to Selection    Ctrl+Shift+X",
                                ),
                            )
                            .clicked()
                        {
                            self.crop_to_selection();
                            ui.close_menu();
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Scale Image…    Ctrl+R").clicked() {
                            self.open_resize_dialog();
                            ui.close_menu();
                        }

                        if crate::theme::button(ui, "Canvas Size…    Ctrl+Shift+R").clicked() {
                            self.open_canvas_size_dialog();
                            ui.close_menu();
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Rotate 90° clockwise    Ctrl+H").clicked() {
                            self.rotate_quarter(true);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Rotate 90° counterclockwise    Ctrl+G")
                            .clicked()
                        {
                            self.rotate_quarter(false);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Rotate…").clicked() {
                            self.open_rotate_dialog();
                            ui.close_menu();
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Flip Horizontally").clicked() {
                            self.flip_image(true);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Flip Vertically").clicked() {
                            self.flip_image(false);
                            ui.close_menu();
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Informationen…").clicked() {
                            self.open_image_info_dialog();
                            ui.close_menu();
                        }
                        ui.label(format!(
                            "Document: {}×{}",
                            self.doc.width(),
                            self.doc.height()
                        ));
                    });

                    ui.menu_button("Layer", |ui| {
                        if crate::theme::button(ui, "New Layer    Ctrl+Shift+N").clicked() {
                            self.add_layer();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "New group").clicked() {
                            self.add_group();
                            ui.close_menu();
                        }
                        let path = self.active_path();
                        let can_group = crate::app::can_group_path(self.doc.layers(), &path);
                        if ui
                            .add_enabled(
                                can_group,
                                crate::theme::CornerButton::new("Convert layer into group"),
                            )
                            .clicked()
                        {
                            self.group_active_layer();
                            ui.close_menu();
                        }
                        let can_ungroup = crate::app::can_ungroup_path(self.doc.layers(), &path);
                        if ui
                            .add_enabled(can_ungroup, crate::theme::CornerButton::new("Ungroup"))
                            .clicked()
                        {
                            self.ungroup_active_group();
                            ui.close_menu();
                        }
                        let can_child = crate::app::can_add_child_to_path(self.doc.layers(), &path);
                        if ui
                            .add_enabled(
                                can_child,
                                crate::theme::CornerButton::new("New layer in group"),
                            )
                            .clicked()
                        {
                            self.add_layer_to_group();
                            ui.close_menu();
                        }
                        let can_transform =
                            crate::app::can_transform_layer(self.doc.layers(), &path);
                        ui.add_enabled_ui(can_transform, |ui| {
                            submenu_button(ui, "Transform layer", |ui| {
                                if crate::theme::button(ui, "90° clockwise").clicked() {
                                    self.rotate_active_layer(90.0);
                                    ui.close_menu();
                                }
                                if crate::theme::button(ui, "90° counterclockwise").clicked() {
                                    self.rotate_active_layer(-90.0);
                                    ui.close_menu();
                                }
                                if crate::theme::button(ui, "Rotate 180°").clicked() {
                                    self.rotate_active_layer(180.0);
                                    ui.close_menu();
                                }
                                ui.separator();
                                if crate::theme::button(ui, "Flip Horizontally").clicked() {
                                    self.flip_active_layer(true);
                                    ui.close_menu();
                                }
                                if crate::theme::button(ui, "Flip Vertically").clicked() {
                                    self.flip_active_layer(false);
                                    ui.close_menu();
                                }
                            });
                        });
                        if !can_transform {
                            ui.label("(group selected: no bitmap transformations)");
                        }
                        if ui
                            .add_enabled(
                                can_transform,
                                crate::theme::CornerButton::new("Rotate/Scale Layer…"),
                            )
                            .clicked()
                        {
                            self.open_layer_transform_dialog();
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Eigenschaften…    F4").clicked() {
                            self.open_layer_properties_dialog();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(
                                crate::app::can_duplicate_path(&path),
                                crate::theme::CornerButton::new("Duplicate Layer    Ctrl+Shift+D"),
                            )
                            .clicked()
                        {
                            self.duplicate_active_layer();
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                crate::app::can_delete_path(self.doc.layers(), &path),
                                crate::theme::CornerButton::new(
                                    "Delete Layer/Child    Ctrl+Shift+Delete",
                                ),
                            )
                            .clicked()
                        {
                            self.delete_active_layer();
                            ui.close_menu();
                        }
                        ui.separator();
                        let block = crate::app::can_merge_down_path(self.doc.layers(), &path);
                        let merge = ui.add_enabled(
                            block.is_none(),
                            crate::theme::CornerButton::new("Merge Down    Ctrl+M"),
                        );
                        let merge = match block {
                            Some(reason) => {
                                merge.on_disabled_hover_text(format!("Not possible: {reason}."))
                            }
                            None => merge,
                        };
                        if merge.clicked() {
                            self.merge_down_active();
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui
                            .add_enabled(
                                crate::app::can_move_path_up(self.doc.layers(), &path),
                                crate::theme::CornerButton::new("Layer up"),
                            )
                            .clicked()
                        {
                            self.move_active_layer(1);
                            ui.close_menu();
                        }
                        if ui
                            .add_enabled(
                                crate::app::can_move_path_down(self.doc.layers(), &path),
                                crate::theme::CornerButton::new("Layer down"),
                            )
                            .clicked()
                        {
                            self.move_active_layer(-1);
                            ui.close_menu();
                        }
                        ui.separator();
                        let can_move_in =
                            crate::app::can_move_into_group_path(self.doc.layers(), &path);
                        let groups: Vec<(usize, String)> = self
                            .doc
                            .layers()
                            .iter()
                            .enumerate()
                            .filter(|(_, layer)| layer.is_group())
                            .map(|(index, layer)| (index, layer.name.clone()))
                            .collect();
                        if groups.is_empty() {
                            ui.add_enabled(
                                false,
                                crate::theme::CornerButton::new("Move into Group…"),
                            );
                        } else {
                            ui.add_enabled_ui(can_move_in, |ui| {
                                submenu_button(ui, "Move into Group…", |ui| {
                                    for (index, name) in groups {
                                        ui.push_id(index, |ui| {
                                            if crate::theme::button(ui, name).clicked() {
                                                self.move_active_layer_into_group(index);
                                                ui.close_menu();
                                            }
                                        });
                                    }
                                });
                            });
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Merge layers").clicked() {
                            self.flatten_document();
                            ui.close_menu();
                        }
                    });

                    ui.menu_button("Effects", |ui| {
                        if crate::theme::button(ui, "Scribble Colorize…")
                            .on_hover_text("Paint strokes, then propagate color. The layer changes only on Apply.")
                            .clicked()
                        {
                            self.open_scribble_dialog();
                            ui.close_menu();
                        }
                        self.show_effects_menu(ui);
                    });

                    ui.menu_button("Plugins", |ui| {
                        let has_active = !self.active_is_group();
                        let entries: Vec<(usize, String)> = self
                            .plugin_host
                            .effects()
                            .iter()
                            .enumerate()
                            .map(|(index, effect)| (index, effect.label()))
                            .collect();
                        if self.plugin_host.is_empty() {
                            ui.add_enabled(
                                false,
                                crate::theme::CornerButton::new("No plugins loaded"),
                            );
                            ui.label(format!("Folder: {}", self.plugin_dir().display()));
                        } else {
                            for (index, label) in entries {
                                if ui
                                    .add_enabled(has_active, crate::theme::CornerButton::new(label))
                                    .clicked()
                                {
                                    self.open_plugin_dialog(index);
                                    ui.close_menu();
                                }
                            }
                        }
                        for error in self.plugin_host.errors() {
                            ui.colored_label(
                                egui::Color32::from_rgb(255, 110, 110),
                                format!("⚠ {}", error.message),
                            );
                        }
                        ui.separator();
                        ui.label("Native effect plugins (ABI v1/v2, in-process).");
                    });

                    for (plugin_name, entries) in self.plugin_host.top_level_menus() {
                        ui.menu_button(plugin_name, |ui| {
                            for (index, effect_name) in entries {
                                let enabled = self
                                    .plugin_host
                                    .effects()
                                    .get(index)
                                    .is_some_and(|effect| effect.preview_composite)
                                    || !self.active_is_group();
                                if ui
                                    .add_enabled(enabled, crate::theme::CornerButton::new(effect_name))
                                    .clicked()
                                {
                                    self.open_plugin_dialog(index);
                                    ui.close_menu();
                                }
                            }
                        });
                    }

                    ui.menu_button("View", |ui| {
                        if crate::theme::button(ui, "Next Tab    Ctrl+Tab").clicked() {
                            self.select_next_tab();
                            ui.close_menu();
                        }
                        if ui.button("Previous Tab    Ctrl+Shift+Tab").clicked() {
                            self.select_previous_tab();
                            ui.close_menu();
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Zoom In    +").clicked() {
                            self.zoom_by(1.25);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Zoom out    −").clicked() {
                            self.zoom_by(0.8);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "100 %    Ctrl+0").clicked() {
                            self.set_zoom(1.0);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Fit to Window    Ctrl+B").clicked() {
                            self.fit_pending = true;
                            ui.close_menu();
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Audio Visualizer…")
                            .on_hover_text("Spectrum above the status bar. Output monitor only.")
                            .clicked()
                        {
                            self.show_visualizer_dialog = true;
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Zoom to Selection    Ctrl+Shift+B").clicked() {
                            self.zoom_to_selection();
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.checkbox(&mut self.show_guides, "Show guides");
                        ui.checkbox(&mut self.show_timeline, "Show timeline");
                        if crate::theme::button(ui, "Add vertical guide").clicked() {
                            self.add_guide(true, self.doc.width() as f32 / 2.0);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Add horizontal guide").clicked() {
                            self.add_guide(false, self.doc.height() as f32 / 2.0);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Clear guides").clicked() {
                            self.clear_guides();
                            ui.close_menu();
                        }
                        ui.separator();
                        if crate::theme::button(ui, "Recomposite on GPU").clicked() {
                            self.gpu_dirty = true;
                            ui.close_menu();
                        }
                    });

                    ui.menu_button("Window", |ui| {
                        for panel in crate::app::PanelKind::ALL {
                            let mut visible = self.panel_visible(panel);
                            let shortcut = panel.function_key();
                            let label = format!("{}    {:?}", panel.label(), shortcut);
                            if ui
                                .checkbox(&mut visible, label)
                                .on_hover_text(format!(
                                    "Ctrl+Shift+{:?} = always show",
                                    shortcut
                                ))
                                .changed()
                            {
                                if visible {
                                    self.show_panel(panel);
                                } else {
                                    self.toggle_panel(panel);
                                }
                            }
                        }
                        ui.separator();
                        submenu_button(
                            ui,
                            format!("Window design: {}", self.window_design.label()),
                            |ui| {
                                for design in crate::settings::WindowDesign::ALL {
                                    if crate::theme::selectable(
                                        ui,
                                        self.window_design == design,
                                        design.label(),
                                    )
                                    .clicked()
                                    {
                                        self.set_window_design(design);
                                        ui.close_menu();
                                    }
                                }
                            },
                        );
                        ui.separator();
                        if crate::theme::button(ui, "Show All Panels").clicked() {
                            self.set_all_panels_visible(true);
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "Hide All Panels").clicked() {
                            self.set_all_panels_visible(false);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Help", |ui| {
                        if crate::theme::button(ui, "Keyboard Shortcuts").clicked() {
                            self.show_shortcuts = true;
                            ui.close_menu();
                        }
                        if crate::theme::button(ui, "About Vulkan Paint").clicked() {
                            self.show_about = true;
                            ui.close_menu();
                        }
                    });
                });
                // Washi chrome: brand mark on the right, rose hairline at the bottom.
                crate::theme::paint_brand(ui, self.theme);
                crate::theme::chrome_rule(ui, self.theme, true);
            });
    }

    // ------------------------------------------------------------- Toolbar

    /// Firefox-style custom title/tab strip. It is the topmost panel (the
    /// menu bar sits below it), drags the window, and owns the window buttons.
    pub(crate) fn tab_bar(&mut self, ctx: &egui::Context) {
        let tabs: Vec<(usize, String, bool)> = self
            .sessions
            .iter()
            .enumerate()
            .map(|(index, session)| {
                let dirty = if index == self.active_session {
                    self.dirty
                } else {
                    session.dirty
                };
                let name = if session.name.is_empty() {
                    format!("Unnamed {}", index + 1)
                } else {
                    session.name.clone()
                };
                (index, name, dirty)
            })
            .collect();
        let mut switch_to = None;
        let mut close_tab = None;
        let mut new_tab = false;
        egui::TopBottomPanel::top("vpaint_tabbar")
            .show_separator_line(false)
            .frame(crate::theme::surface_frame(&ctx.style(), self.theme))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    for (index, name, dirty) in &tabs {
                        let label = if *dirty {
                            format!("{name} •")
                        } else {
                            name.clone()
                        };
                        if crate::theme::selectable(ui, *index == self.active_session, label)
                            .clicked()
                        {
                            switch_to = Some(*index);
                        }
                        if crate::theme::icon_button(ui, "×")
                            .on_hover_text("Close tab (Ctrl+W)")
                            .clicked()
                        {
                            close_tab = Some(*index);
                        }
                    }
                    if crate::theme::icon_button(ui, "+")
                        .on_hover_text(
                            "New tab. Uses the clipboard image size when one is copied; otherwise 1280×800. Does not paste the pixels.",
                        )
                        .clicked()
                    {
                        new_tab = true;
                    }
                    // Leave a draggable title-bar area between the tabs and
                    // the window buttons. Buttons themselves stay outside it.
                    const WINDOW_CONTROLS_WIDTH: f32 = 92.0;
                    let remaining = ui.available_width();
                    if remaining > WINDOW_CONTROLS_WIDTH + 8.0 {
                        let (drag_rect, drag_response) = ui.allocate_exact_size(
                            egui::vec2(remaining - WINDOW_CONTROLS_WIDTH, 26.0),
                            egui::Sense::click_and_drag(),
                        );
                        if drag_response.drag_started() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                        if drag_response.double_clicked() {
                            let maximized =
                                ctx.input(|input| input.viewport().maximized.unwrap_or(false));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                        }
                        if drag_response.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
                        }
                        let _ = drag_rect;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if crate::theme::icon_button(ui, "×")
                            .on_hover_text("Close window")
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        let maximized =
                            ctx.input(|input| input.viewport().maximized.unwrap_or(false));
                        if crate::theme::icon_button(ui, if maximized { "▢" } else { "□" })
                            .on_hover_text(if maximized {
                                "Restore window"
                            } else {
                                "Maximize window"
                            })
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                        }
                        if crate::theme::icon_button(ui, "−")
                            .on_hover_text("Minimize window")
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                    });
                });
                crate::theme::chrome_rule(ui, self.theme, true);
            });
        if new_tab {
            self.new_empty_tab();
        }
        if let Some(index) = switch_to {
            self.switch_session(index);
        }
        if let Some(index) = close_tab {
            self.close_session(index);
        }
    }

    pub(crate) fn toolbar(&mut self, ctx: &egui::Context) {
        if self.window_design.uses_floating_panels() {
            return;
        }
        let open = self.show_tools_panel;
        if !open {
            // Disabled means really gone: no collapsed rail/expand chevron.
            // Reopen through Window menu or F5.
            return;
        }
        let amount = crate::theme::fold_amount(ctx, "vpaint_tools_fold", open);
        let tool_scale = self.ui_font_size.clamp(12.0, 30.0) / 18.0;
        let width = crate::theme::fold_width(amount, 200.0 * tool_scale);
        let frame = crate::theme::toolbar_frame(&ctx.style(), self.theme)
            .inner_margin(egui::Margin::same(6));
        egui::SidePanel::left("vpaint_toolbar")
            .resizable(false)
            .exact_width(width)
            .show_separator_line(false)
            .frame(frame)
            .show(ctx, |ui| {
                crate::theme::paint_panel_motif(ui, self.theme, false);
                self.toolbar_fold_row(ui, width);
                if width < 96.0 {
                    return;
                }
                self.tools_content(ui);
            });
    }

    fn tools_content(&mut self, ui: &mut egui::Ui) {
        let available_width = ui.available_width();
        let tool_scale = self.ui_font_size.clamp(12.0, 30.0) / 18.0;
        if self.window_design.uses_floating_panels() || available_width < 170.0 * tool_scale {
            self.compact_tools_content(ui, tool_scale);
            return;
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(4.0);
            ui.label(format!("Zoom: {:.0} %", self.zoom * 100.0));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if crate::theme::icon_button(ui, "−").clicked() {
                    self.zoom_by(0.8);
                }
                if crate::theme::icon_button(ui, "+").clicked() {
                    self.zoom_by(1.25);
                }
                ui.separator();
                if crate::theme::small_button(ui, "1:1").clicked() {
                    self.set_zoom(1.0);
                }
                if crate::theme::small_button(ui, "Fit").clicked() {
                    self.fit_pending = true;
                }
            });
            if !self.window_design.uses_floating_panels() {
                crate::theme::jp_heading(ui, "VIEW", "表示");
            }
            ui.separator();
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        for tool in Tool::ALL {
                            let group = match tool {
                                Tool::Brush => Some(("PAINT", "筆")),
                                Tool::RectSelect => Some(("SELECT", "選択")),
                                Tool::RectangleShape => Some(("SHAPES", "形")),
                                Tool::Zoom => Some(("NAVIGATE", "移動")),
                                Tool::Smudge => Some(("RETOUCH", "修正")),
                                _ => None,
                            };
                            if let Some((en, jp)) = group {
                                ui.add_space(5.0);
                                crate::theme::tool_group_heading(ui, en, jp);
                            }
                            let hint = match tool.shortcut() {
                                Some(key) if tool.shortcut_group().is_some() => format!(
                                    "{} (group: press repeatedly, Shift backwards) — {}",
                                    key.to_ascii_uppercase(),
                                    tool.label()
                                ),
                                Some(key) => {
                                    format!("{} — {}", key.to_ascii_uppercase(), tool.label())
                                }
                                None => format!("{} (drag)", tool.label()),
                            };
                            if crate::tool_icon::tool_row(ui, self.tool == tool, tool)
                                .on_hover_text(hint)
                                .clicked()
                            {
                                self.select_tool(tool);
                            }
                        }
                    });
                });
        });
    }

    fn compact_tools_content(&mut self, ui: &mut egui::Ui, scale: f32) {
        self.compact_tools_content_with_scroll(ui, scale, true, None);
    }

    fn compact_tools_content_with_scroll(
        &mut self,
        ui: &mut egui::Ui,
        scale: f32,
        scrollable: bool,
        width_override: Option<f32>,
    ) {
        let cell = 26.0 * scale;
        let gap = 6.0 * scale;
        // Grow the grid horizontally with the resized toolbar, but never go
        // below the two-column compact baseline.
        let available_width = width_override.unwrap_or_else(|| ui.available_width());
        let columns = (((available_width + gap) / (cell + gap)).floor() as usize)
            .max(2)
            .min(Tool::COUNT);
        let grid_width = columns as f32 * cell + (columns - 1) as f32 * gap;
        let rows = Tool::COUNT.div_ceil(columns) as f32;
        let grid_height = rows * cell + (rows - 1.0) * gap;
        // Straight top-down layout: icon grid first, then the vertical zoom
        // controls. The old bottom-up wrapper let the vertical zoom column
        // overlap the grid and collapsed the scroll area to a few rows.
        let zoom_widths = ui
            .ctx()
            .data(|data| data.get_temp::<[f32; 4]>(egui::Id::new("vpaint_tools_zoom_widths")))
            .unwrap_or([18.0, 18.0, 28.0, 26.0]);
        let zoom_heights = ui
            .ctx()
            .data(|data| data.get_temp::<[f32; 4]>(egui::Id::new("vpaint_tools_zoom_heights")))
            .unwrap_or([22.0; 4]);
        let zoom_columns = if columns <= 2 {
            1
        } else {
            (((grid_width + gap) / (18.0 + gap)).floor() as usize).clamp(1, 4)
        };
        let mut zoom_row_width = 0.0;
        let mut zoom_row_count = 0usize;
        let mut zoom_row_height = 0.0f32;
        let mut zoom_height = 0.0;
        for (index, width) in zoom_widths.into_iter().enumerate() {
            let needed = if zoom_row_width == 0.0 {
                width
            } else {
                zoom_row_width + gap + width
            };
            if zoom_row_count >= zoom_columns || (zoom_row_width > 0.0 && needed > grid_width) {
                zoom_height += zoom_row_height + gap;
                zoom_row_width = width;
                zoom_row_count = 1;
                zoom_row_height = zoom_heights[index];
            } else {
                zoom_row_width = needed;
                zoom_row_count += 1;
                zoom_row_height = zoom_row_height.max(zoom_heights[index]);
            }
        }
        zoom_height += zoom_row_height;
        ui.allocate_ui_with_layout(
            egui::vec2(grid_width, grid_height + zoom_height + 2.0 * gap),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                let content_top = ui.min_rect().top();
                let max_grid_height = ui.available_height().max(2.0 * cell).min(grid_height);
                let mut grid = |ui: &mut egui::Ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
                    for chunk in Tool::ALL.chunks(columns) {
                        let row_width =
                            chunk.len() as f32 * cell + chunk.len().saturating_sub(1) as f32 * gap;
                        ui.allocate_ui_with_layout(
                            egui::vec2(row_width, cell),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for tool in chunk {
                                    let hint = match tool.shortcut() {
                                        Some(key) if tool.shortcut_group().is_some() => format!(
                                            "{} (group: press repeatedly, Shift backwards) — {}",
                                            key.to_ascii_uppercase(),
                                            tool.label()
                                        ),
                                        Some(key) => format!(
                                            "{} — {}",
                                            key.to_ascii_uppercase(),
                                            tool.label()
                                        ),
                                        None => format!("{} (drag)", tool.label()),
                                    };
                                    let response = crate::tool_icon::tool_icon_button(
                                        ui,
                                        self.tool == *tool,
                                        *tool,
                                    );
                                    #[cfg(test)]
                                    ui.ctx().data_mut(|data| {
                                        data.insert_temp(
                                            egui::Id::new(("vpaint_test_tool_rect", *tool)),
                                            response.rect,
                                        );
                                    });
                                    if response.on_hover_text(hint).clicked() {
                                        self.select_tool(*tool);
                                    }
                                }
                            },
                        );
                    }
                };
                if scrollable {
                    let scroll = egui::ScrollArea::vertical()
                        .id_salt("vpaint_compact_tools_scroll")
                        .auto_shrink([true, true])
                        // Match the viewport minimum to the current grid;
                        // auto_shrink can then contract to the actual row width.
                        .min_scrolled_width(grid_width)
                        .min_scrolled_height(max_grid_height)
                        .max_height(max_grid_height)
                        .max_width(grid_width)
                        .show(ui, |ui| grid(ui));
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(egui::Id::new("vpaint_test_compact_scroll_id"), scroll.id);
                    });
                } else {
                    grid(ui);
                }
                ui.add(egui::Separator::default().shrink(ui.available_width() - grid_width));
                let zoom = ui.allocate_ui_with_layout(
                    egui::vec2(grid_width, zoom_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let mut row_width = 0.0;
                        let mut row_start = ui.cursor().min;
                        let mut row_count = 0usize;
                        let mut row_height = 0.0f32;
                        let mut actual_widths = [0.0; 4];
                        let mut actual_heights = [0.0; 4];
                        for (index, name) in
                            ["minus", "plus", "reset", "fit"].into_iter().enumerate()
                        {
                            let width = zoom_widths[index];
                            let needed = if row_width == 0.0 {
                                width
                            } else {
                                row_width + gap + width
                            };
                            if row_count >= zoom_columns || (row_width > 0.0 && needed > grid_width)
                            {
                                row_width = 0.0;
                                row_count = 0;
                                row_start = egui::pos2(row_start.x, row_start.y + row_height + gap);
                                row_height = 0.0;
                            }
                            let height = zoom_heights[index];
                            let rect = egui::Rect::from_min_size(
                                row_start + egui::vec2(row_width, 0.0),
                                egui::vec2(width, height),
                            );
                            let response =
                                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(rect), |ui| {
                                    match index {
                                        0 => crate::theme::icon_button(ui, "−"),
                                        1 => crate::theme::icon_button(ui, "+"),
                                        2 => crate::theme::small_button_no_wrap(ui, "1:1"),
                                        _ => crate::theme::small_button_no_wrap(ui, "Fit"),
                                    }
                                });
                            let response = response.inner;
                            actual_widths[index] = response.rect.width();
                            actual_heights[index] = response.rect.height();
                            row_height = row_height.max(height);
                            #[cfg(test)]
                            ui.ctx().data_mut(|data| {
                                data.insert_temp(
                                    egui::Id::new(("vpaint_test_zoom_rect", name)),
                                    response.rect,
                                );
                            });
                            match index {
                                0 if response.clicked() => self.zoom_by(0.8),
                                1 if response.clicked() => self.zoom_by(1.25),
                                2 if response.clicked() => self.set_zoom(1.0),
                                3 if response.clicked() => self.fit_pending = true,
                                _ => {}
                            }
                            row_width = if row_count == 0 {
                                width
                            } else {
                                row_width + gap + width
                            };
                            row_count += 1;
                        }
                        ui.ctx().data_mut(|data| {
                            data.insert_temp(
                                egui::Id::new("vpaint_tools_zoom_widths"),
                                actual_widths,
                            );
                            data.insert_temp(
                                egui::Id::new("vpaint_tools_zoom_heights"),
                                actual_heights,
                            );
                        });
                    },
                );
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        egui::Id::new("vpaint_tools_zoom_height"),
                        zoom.response.rect.height(),
                    );
                    data.insert_temp(
                        egui::Id::new("vpaint_tools_natural_height"),
                        zoom.response.rect.bottom() - content_top,
                    );
                });
            },
        );
    }

    fn toolbar_fold_row(&mut self, ui: &mut egui::Ui, width: f32) {
        if width >= 96.0 {
            crate::theme::jp_heading(ui, "TOOLS", "道具");
        }
    }

    // ------------------------------------------------------- Rechtes Panel

    pub(crate) fn side_panel(&mut self, ctx: &egui::Context) {
        if self.window_design.uses_floating_panels() {
            return;
        }
        let open = self.show_side_panel
            || self.show_layers_panel
            || self.show_colors_panel
            || self.show_history_panel;
        if !open {
            // Disabled means really gone: no collapsed rail/expand chevron.
            // Reopen through Window menu or F9.
            return;
        }
        let amount = crate::theme::fold_amount(ctx, "vpaint_side_fold", open);
        let fully_open = open && amount > 0.999;
        let width = crate::theme::fold_width(amount, self.side_open_width);
        let frame = crate::theme::toolbar_frame(&ctx.style(), self.theme)
            .inner_margin(egui::Margin::same(6));
        let mut panel = egui::SidePanel::right("vpaint_side")
            .show_separator_line(true)
            .frame(frame);
        if fully_open {
            panel = panel
                .resizable(true)
                .default_width(self.side_open_width)
                .width_range(260.0..=1200.0);
        } else {
            panel = panel.resizable(false).exact_width(width);
        }
        let shown = panel.show(ctx, |ui| {
            crate::theme::use_toolbar_fill(ui, self.theme);
            crate::theme::enlarge_panel_text(ui);
            crate::theme::paint_panel_motif(ui, self.theme, true);
            if self.show_rulers {
                ui.add_space(crate::app::RULER_THICKNESS);
            }
            if width >= 120.0 {
                crate::theme::jp_heading(ui, "SETTINGS", "設定");
            }
            if width < 120.0 {
                return;
            }
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                if self.show_side_panel {
                    self.theme_and_font_content(ui);
                    ui.separator();
                }
                if self.show_layers_panel {
                    self.layers_section(ui);
                    ui.separator();
                    self.layer_properties_section(ui);
                    ui.separator();
                }
                if self.show_colors_panel {
                    self.color_section(ui);
                }
                if self.show_side_panel {
                    self.tool_settings_section(ui);
                }
                if self.show_history_panel {
                    ui.separator();
                    self.history_section(ui);
                }
            });
        });
        if fully_open {
            let measured = shown.response.rect.width();
            if (260.0..=1200.0).contains(&measured) {
                self.side_open_width = measured;
            }
        }
    }

    fn window_design_selector(&mut self, ui: &mut egui::Ui, id: &str) {
        ui.horizontal(|ui| {
            ui.label("Window design:");
            egui::ComboBox::from_id_salt(id)
                .selected_text(self.window_design.label())
                .show_ui(ui, |ui| {
                    for design in crate::settings::WindowDesign::ALL {
                        if crate::theme::selectable(
                            ui,
                            self.window_design == design,
                            design.label(),
                        )
                        .clicked()
                        {
                            self.set_window_design(design);
                        }
                    }
                });
        });
    }

    fn selection_fill_transparency_slider(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Selection marker transparency:");
            crate::theme::note_slider(ui.ctx());
            let mut transparency = self.selection_fill_transparency.min(100);
            if ui
                .add(egui::Slider::new(&mut transparency, 0..=100).suffix("%"))
                .on_hover_text(
                    "Transparency of the filled selection marker (0% opaque, 100% invisible).",
                )
                .changed()
            {
                self.selection_fill_transparency = transparency;
            }
        });
    }

    fn theme_and_font_content(&mut self, ui: &mut egui::Ui) {
        self.window_design_selector(ui, "vpaint_window_design_sidebar");
        ui.horizontal(|ui| {
            ui.label("Theme:");
            egui::ComboBox::from_id_salt("vpaint_theme_sidebar")
                .selected_text(self.theme.label())
                .show_ui(ui, |ui| {
                    for theme in crate::settings::Theme::ALL {
                        crate::theme::selectable_value(ui, &mut self.theme, theme, theme.label());
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.label("Theme color:");
            let mut rgb = self.theme_accent;
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                self.theme_accent = rgb;
                self.status = "Theme color updated".to_owned();
            }
            if crate::theme::button(ui, "Sakura")
                .on_hover_text("Reset theme color to Sakura rose")
                .clicked()
            {
                self.theme_accent = crate::settings::DEFAULT_THEME_ACCENT;
                self.status = "Theme color reset to Sakura".to_owned();
            }
        });
        self.font_selector(ui, "vpaint_font_sidebar");
        self.vector_zoom_content(ui, "sidebar");
        self.selection_fill_transparency_slider(ui);
    }

    fn vector_zoom_content(&mut self, ui: &mut egui::Ui, id_salt: &str) {
        let mut enabled = self.vector_zoom;
        let mut mode = self.vector_zoom_mode;
        let enabled_before = enabled;
        let mode_before = mode;
        ui.horizontal(|ui| {
            ui.checkbox(&mut enabled, "Vector zoom").on_hover_text(
                "Enhance image display when zoomed in; does not change the UI or document pixels.",
            );
            ui.add_enabled_ui(enabled, |ui| {
                egui::ComboBox::from_id_salt(format!("vpaint_vector_zoom_{id_salt}"))
                    .selected_text(mode.label())
                    .show_ui(ui, |ui| {
                        for choice in crate::settings::VectorZoomMode::ALL {
                            crate::theme::selectable_value(ui, &mut mode, choice, choice.label());
                        }
                    });
            });
        });
        if enabled != enabled_before || mode != mode_before {
            self.set_vector_zoom(enabled, mode);
        }
    }

    fn settings_content(&mut self, ui: &mut egui::Ui) {
        if crate::theme::button(ui, "Audio Visualizer…")
            .on_hover_text("Open the visualizer settings. Enabled by default.")
            .clicked()
        {
            self.show_visualizer_dialog = true;
        }
        ui.separator();
        self.theme_and_font_content(ui);
        ui.separator();
        self.radial_settings_section(ui, "sidebar");
        ui.separator();
        self.color_management_section(ui, "sidebar");
        ui.separator();
        self.tool_settings_section(ui);
    }

    fn radial_settings_section(&mut self, ui: &mut egui::Ui, id_salt: &str) {
        crate::theme::heading(ui, "Radial panels");
        let mut radius = self.radial_outer_radius;
        crate::theme::note_slider(ui.ctx());
        if ui
            .add(
                egui::Slider::new(
                    &mut radius,
                    crate::settings::MIN_RADIAL_OUTER_RADIUS
                        ..=crate::settings::MAX_RADIAL_OUTER_RADIUS,
                )
                .text("Radial size")
                .fixed_decimals(0),
            )
            .changed()
        {
            self.set_radial_outer_radius(radius);
        }
        ui.horizontal(|ui| {
            ui.label("Activate with:");
            let mut clicked = self.radial_click_button;
            let mut choice = None;
            egui::ComboBox::from_id_salt(format!("{id_salt}_radial_click"))
                .selected_text(clicked.label())
                .show_ui(ui, |ui| {
                    for button in crate::settings::RadialClickButton::ALL {
                        if crate::theme::selectable_value(ui, &mut clicked, button, button.label())
                            .changed()
                        {
                            choice = Some(button);
                        }
                    }
                });
            if let Some(button) = choice {
                self.set_radial_click_button(button);
            }
        });
        ui.label("Left-drag moves a radial panel; the other mouse button never activates it.");
        ui.label("Custom radial colors (RGB, max. 64 unique swatches):");
        let mut colors = self.effective_radial_palette();
        let mut edited = None;
        let mut removed = None;
        egui::ScrollArea::vertical()
            .id_salt(format!("{id_salt}_radial_palette"))
            .max_height(180.0)
            .show(ui, |ui| {
                for (index, color) in colors.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let mut rgb = [color.r, color.g, color.b];
                        if ui.color_edit_button_srgb(&mut rgb).changed() {
                            edited = Some((index, rgb));
                        }
                        ui.label(crate::color_ui::format_hex(*color));
                        if crate::theme::small_button(ui, "×").clicked() {
                            removed = Some(index);
                        }
                    });
                }
            });
        if let Some((index, rgb)) = edited {
            colors[index] = Rgba8::opaque(rgb[0], rgb[1], rgb[2]);
            self.set_radial_palette(colors);
        } else if let Some(index) = removed {
            colors.remove(index);
            self.set_radial_palette(colors);
        }
        ui.horizontal(|ui| {
            if crate::theme::button(ui, "Add current primary")
                .on_hover_text("Append the primary color; duplicates are removed")
                .clicked()
            {
                let mut colors = self.effective_radial_palette();
                colors.push(self.color);
                self.set_radial_palette(colors);
            }
            if crate::theme::button(ui, "Built-in palette").clicked() {
                self.radial_palette = None;
                self.radial_pages[crate::app::PanelKind::Colors as usize] = 0;
            }
        });
        if crate::theme::button(ui, "Reset radial settings").clicked() {
            self.reset_radial_settings();
        }
    }

    fn color_management_section(&mut self, ui: &mut egui::Ui, id_salt: &str) {
        crate::theme::heading(ui, "Color management");
        ui.horizontal(|ui| {
            ui.label("Display ICC:");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.display_profile_input)
                        .hint_text("sRGB / path to ICC"),
                )
                .changed()
            {
                self.display_profile = (!self.display_profile_input.trim().is_empty())
                    .then(|| PathBuf::from(self.display_profile_input.trim()));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Softproof ICC:");
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.softproof_profile_input)
                        .hint_text("Path to target ICC"),
                )
                .changed()
            {
                self.softproof_profile = (!self.softproof_profile_input.trim().is_empty())
                    .then(|| PathBuf::from(self.softproof_profile_input.trim()));
            }
        });
        if ui
            .checkbox(&mut self.softproof, "Enable softproof preview")
            .changed()
        {
            self.gpu_dirty = true;
        }
        ui.horizontal(|ui| {
            ui.label("Rendering intent:");
            egui::ComboBox::from_id_salt(format!("{id_salt}_rendering_intent"))
                .selected_text(self.rendering_intent.label())
                .show_ui(ui, |ui| {
                    for intent in crate::settings::RenderingIntent::ALL {
                        crate::theme::selectable_value(
                            ui,
                            &mut self.rendering_intent,
                            intent,
                            intent.label(),
                        );
                    }
                });
        });
        ui.checkbox(&mut self.export_icc, "Embed sRGB ICC when exporting PNG");
        ui.label("Softproof uses sRGB → target → display (CPU preview). ICC embedding is currently PNG-only.");
    }

    fn panel_content(&mut self, panel: crate::app::PanelKind, ui: &mut egui::Ui) {
        crate::theme::use_toolbar_fill(ui, self.theme);
        crate::theme::enlarge_panel_text(ui);
        match panel {
            crate::app::PanelKind::Tools => self.tools_content(ui),
            crate::app::PanelKind::History => self.history_section(ui),
            crate::app::PanelKind::Layers => {
                self.layers_section(ui);
                ui.separator();
                self.layer_properties_section(ui);
            }
            crate::app::PanelKind::Colors => self.color_section(ui),
            crate::app::PanelKind::Settings => self.settings_content(ui),
        }
    }

    fn radial_panel_model(&self, panel: crate::app::PanelKind) -> crate::radial::RadialPanelModel {
        use crate::radial::{RadialAction, RadialItem, RadialPanelModel, RadialRing};
        let current_page = self.radial_pages[panel as usize];
        match panel {
            crate::app::PanelKind::Tools => {
                let (start, end, page) = crate::radial::page_bounds(Tool::COUNT, 8, current_page);
                let mut items: Vec<RadialItem> = Tool::ALL[start..end]
                    .iter()
                    .map(|tool| RadialItem {
                        selected: self.tool == *tool,
                        ..RadialItem::new(
                            tool.label(),
                            RadialAction::Tool(*tool),
                            RadialRing::Outer,
                        )
                    })
                    .collect();
                items.push(RadialItem {
                    selected: true,
                    ..RadialItem::new(
                        self.tool.label(),
                        RadialAction::Tool(self.tool),
                        RadialRing::Inner,
                    )
                });
                items.push(RadialItem::new(
                    "Tool settings",
                    RadialAction::SettingsDialog,
                    RadialRing::Inner,
                ));
                let pages = crate::radial::page_count(Tool::COUNT, 8);
                let mut model = RadialPanelModel::new(format!("Tools\n{}/{}", page + 1, pages));
                model.items = items;
                model.center_action = if pages > 1 {
                    RadialAction::NextPage
                } else {
                    RadialAction::NoAction
                };
                model.top_title = "TOOLS 道具";
                model.bottom_title = "TOOL SETTINGS";
                model
            }
            crate::app::PanelKind::History => {
                let mut items = vec![
                    RadialItem {
                        enabled: self.history.can_undo(),
                        ..RadialItem::new("Undo", RadialAction::Undo, RadialRing::Outer)
                    },
                    RadialItem {
                        enabled: self.history.can_redo(),
                        ..RadialItem::new("Redo", RadialAction::Redo, RadialRing::Outer)
                    },
                ];
                items.extend(self.history.undo_labels().take(6).enumerate().map(
                    |(index, label)| {
                        RadialItem::new(
                            label,
                            RadialAction::UndoSteps(crate::app::undo_steps_for_entry(index)),
                            RadialRing::Inner,
                        )
                    },
                ));
                items.extend(self.history.redo_labels().take(4).enumerate().map(
                    |(index, label)| {
                        RadialItem::new(
                            label,
                            RadialAction::RedoSteps(crate::app::redo_steps_for_entry(index)),
                            RadialRing::Inner,
                        )
                    },
                ));
                let mut model = RadialPanelModel::new(format!(
                    "History\n{} / {}",
                    self.history.undo_len(),
                    self.history.redo_len()
                ));
                model.items = items;
                model.top_title = "HISTORY 履歴";
                model.bottom_title = "UNDO / REDO";
                model
            }
            crate::app::PanelKind::Colors => {
                let palette = self.effective_radial_palette();
                let target_color = self.target_color(self.color_target);
                let (start, end, page) =
                    crate::radial::page_bounds(palette.len(), 10, current_page);
                let mut items: Vec<RadialItem> = palette[start..end]
                    .iter()
                    .map(|color| RadialItem {
                        selected: target_color == *color,
                        color: Some(*color),
                        ..RadialItem::new(
                            crate::color_ui::format_hex(*color),
                            RadialAction::Primary(*color),
                            RadialRing::Outer,
                        )
                    })
                    .collect();
                items.push(RadialItem {
                    selected: self.color_target == crate::color_ui::ColorTarget::Primary,
                    color: Some(self.color),
                    ..RadialItem::new(
                        "Primary",
                        RadialAction::SelectColorTarget(crate::color_ui::ColorTarget::Primary),
                        RadialRing::Inner,
                    )
                });
                items.push(RadialItem {
                    selected: self.color_target == crate::color_ui::ColorTarget::Secondary,
                    color: Some(self.color2),
                    ..RadialItem::new(
                        "Secondary",
                        RadialAction::SelectColorTarget(crate::color_ui::ColorTarget::Secondary),
                        RadialRing::Inner,
                    )
                });
                items.push(RadialItem::new(
                    "Edit colors",
                    RadialAction::SettingsDialog,
                    RadialRing::Inner,
                ));
                let pages = crate::radial::page_count(palette.len(), 10);
                let mut model = RadialPanelModel::new(format!(
                    "{}\n{}/{}",
                    crate::color_ui::format_hex(target_color),
                    page + 1,
                    pages
                ));
                model.items = items;
                model.center_action = RadialAction::NextPage;
                model.top_title = "COLORS 色";
                model.bottom_title = "PRIMARY / SECONDARY";
                model
            }
            crate::app::PanelKind::Layers => {
                let path = self.active_path();
                let path = path.as_slice();
                let layers = self.doc.layers();
                let actions = [
                    ("+ Layer", RadialAction::AddLayer, true),
                    ("+ Group", RadialAction::AddGroup, true),
                    (
                        "+ Child",
                        RadialAction::AddChild,
                        crate::app::can_add_child_to_path(layers, path),
                    ),
                    (
                        "Group",
                        RadialAction::GroupLayer,
                        crate::app::can_group_path(layers, path),
                    ),
                    (
                        "Ungroup",
                        RadialAction::UngroupLayer,
                        crate::app::can_ungroup_path(layers, path),
                    ),
                    (
                        "Duplicate",
                        RadialAction::DuplicateLayer,
                        crate::app::can_duplicate_path(path),
                    ),
                    (
                        "Delete",
                        RadialAction::DeleteLayer,
                        crate::app::can_delete_path(layers, path),
                    ),
                    (
                        "Flatten",
                        RadialAction::FlattenLayers,
                        self.doc.total_layer_count() > 1,
                    ),
                    ("Visibility", RadialAction::ToggleLayerVisibility, true),
                    ("Properties", RadialAction::LayerProperties, true),
                ];
                let rows = crate::app::layer_tree_rows(&self.doc, &self.collapsed_groups);
                let (start, end, page) = crate::radial::page_bounds(rows.len(), 8, current_page);
                let mut items: Vec<RadialItem> = actions
                    .into_iter()
                    .map(|(label, action, enabled)| RadialItem {
                        enabled,
                        ..RadialItem::new(label, action, RadialRing::Outer)
                    })
                    .collect();
                items.extend(rows[start..end].iter().map(|row| RadialItem {
                    selected: row.selected,
                    ..RadialItem::new(
                        row.name.clone(),
                        RadialAction::SelectLayer(row.path.clone()),
                        RadialRing::Inner,
                    )
                }));
                let pages = crate::radial::page_count(rows.len(), 8);
                let mut model = RadialPanelModel::new(format!("Layers\n{}/{}", page + 1, pages));
                model.items = items;
                model.center_action = if pages > 1 {
                    RadialAction::NextPage
                } else {
                    RadialAction::NoAction
                };
                model.top_title = "LAYERS 層";
                model.bottom_title = "PROPERTIES 特性";
                model
            }
            crate::app::PanelKind::Settings => {
                let theme_index = crate::settings::Theme::ALL
                    .iter()
                    .position(|theme| *theme == self.theme)
                    .unwrap_or(0);
                let next_theme = crate::settings::Theme::ALL
                    [(theme_index + 1) % crate::settings::Theme::ALL.len()];
                let design_index = crate::settings::WindowDesign::ALL
                    .iter()
                    .position(|design| *design == self.window_design)
                    .unwrap_or(0);
                let next_design = crate::settings::WindowDesign::ALL
                    [(design_index + 1) % crate::settings::WindowDesign::ALL.len()];
                let mut items = vec![
                    RadialItem::new(
                        format!("Theme: {}", next_theme.label()),
                        RadialAction::ThemeNext,
                        RadialRing::Outer,
                    ),
                    RadialItem::new(
                        "Sakura accent",
                        RadialAction::AccentReset,
                        RadialRing::Outer,
                    ),
                    RadialItem::new("Font…", RadialAction::FontDialog, RadialRing::Outer),
                    RadialItem::new(
                        format!("Design: {}", next_design.label()),
                        RadialAction::DesignNext,
                        RadialRing::Outer,
                    ),
                    RadialItem::new("Settings…", RadialAction::SettingsDialog, RadialRing::Outer),
                    RadialItem::new(
                        "Tool settings",
                        RadialAction::SettingsDialog,
                        RadialRing::Inner,
                    ),
                    RadialItem::new(
                        "Custom colors",
                        RadialAction::SettingsDialog,
                        RadialRing::Inner,
                    ),
                    RadialItem::new(
                        "Radial settings",
                        RadialAction::SettingsDialog,
                        RadialRing::Inner,
                    ),
                ];
                items[1].selected = self.theme_accent == crate::settings::DEFAULT_THEME_ACCENT;
                items[4].selected = self.show_settings_dialog;
                let mut model = RadialPanelModel::new("Settings");
                model.items = items;
                model.top_title = "SETTINGS 設定";
                model.bottom_title = "CUSTOMIZE";
                model
            }
        }
    }

    fn apply_radial_action(
        &mut self,
        panel: crate::app::PanelKind,
        action: crate::radial::RadialAction,
        secondary: bool,
    ) {
        use crate::radial::RadialAction;
        match action {
            RadialAction::NoAction => {}
            RadialAction::NextPage => {
                let total = match panel {
                    crate::app::PanelKind::Tools => Tool::COUNT,
                    crate::app::PanelKind::Colors => self.effective_radial_palette().len(),
                    crate::app::PanelKind::Layers => self.doc.total_layer_count(),
                    _ => 1,
                };
                let per_page = if panel == crate::app::PanelKind::Colors {
                    10
                } else {
                    8
                };
                self.radial_pages[panel as usize] = (self.radial_pages[panel as usize] + 1)
                    % crate::radial::page_count(total, per_page);
            }
            RadialAction::Tool(tool) => self.select_tool(tool),
            RadialAction::Undo => self.undo(),
            RadialAction::Redo => self.redo(),
            RadialAction::UndoSteps(steps) => self.jump_history_undo(steps),
            RadialAction::RedoSteps(steps) => self.jump_history_redo(steps),
            RadialAction::SelectColorTarget(target) => {
                self.color_target = target;
                self.status = format!("Color target: {}", target.label());
            }
            RadialAction::Primary(color) => {
                let target = if secondary {
                    crate::color_ui::ColorTarget::Secondary
                } else {
                    self.color_target
                };
                let alpha = self.target_color(target).a;
                self.set_target_color(target, color.with_alpha(alpha));
            }
            RadialAction::SelectLayer(path) => self.set_active_path(&path),
            RadialAction::AddLayer => self.add_layer(),
            RadialAction::AddGroup => self.add_group(),
            RadialAction::AddChild => self.add_layer_to_group(),
            RadialAction::GroupLayer => self.group_active_layer(),
            RadialAction::UngroupLayer => self.ungroup_active_group(),
            RadialAction::DuplicateLayer => self.duplicate_active_layer(),
            RadialAction::DeleteLayer => self.delete_active_layer(),
            RadialAction::FlattenLayers => self.flatten_document(),
            RadialAction::ToggleLayerVisibility => self.toggle_active_layer_visibility(),
            RadialAction::LayerProperties => self.open_layer_properties_dialog(),
            RadialAction::ThemeNext => {
                let index = crate::settings::Theme::ALL
                    .iter()
                    .position(|theme| *theme == self.theme)
                    .unwrap_or(0);
                self.theme =
                    crate::settings::Theme::ALL[(index + 1) % crate::settings::Theme::ALL.len()];
            }
            RadialAction::AccentReset => {
                self.theme_accent = crate::settings::DEFAULT_THEME_ACCENT;
            }
            RadialAction::FontDialog => self.open_dialog(FileDialog::ImportFont),
            RadialAction::SettingsDialog => self.show_settings_dialog = true,
            RadialAction::DesignNext => {
                let index = crate::settings::WindowDesign::ALL
                    .iter()
                    .position(|design| *design == self.window_design)
                    .unwrap_or(0);
                let design = crate::settings::WindowDesign::ALL
                    [(index + 1) % crate::settings::WindowDesign::ALL.len()];
                self.set_window_design(design);
            }
        }
    }

    /// Map an external selection (hotkey, toolbar, layer list) onto the matching wheel:
    /// the right side, and rotate the right segment to the top.
    fn sync_radial_selection(&mut self, panel: crate::app::PanelKind) {
        use crate::app::PanelKind;
        match panel {
            PanelKind::Tools => {
                if self.radial_synced_tool != self.tool {
                    self.radial_synced_tool = self.tool;
                    let index = Tool::ALL
                        .iter()
                        .position(|tool| *tool == self.tool)
                        .unwrap_or(0);
                    let per_page = 8;
                    let page = index / per_page;
                    self.radial_pages[PanelKind::Tools as usize] = page;
                    let start = page * per_page;
                    let segments = Tool::COUNT.saturating_sub(start).min(per_page).max(1);
                    self.rotate_radial_to_slot(PanelKind::Tools, index - start, segments);
                }
            }
            PanelKind::Layers => {
                let path = self.active_path();
                if path != self.radial_synced_path {
                    self.radial_synced_path = path.clone();
                    let rows = crate::app::layer_tree_rows(&self.doc, &self.collapsed_groups);
                    if let Some(index) = rows.iter().position(|row| row.path == path) {
                        let per_page = 8;
                        let page = index / per_page;
                        self.radial_pages[PanelKind::Layers as usize] = page;
                        let start = page * per_page;
                        let segments = rows.len().saturating_sub(start).min(per_page).max(1);
                        self.rotate_radial_to_slot(PanelKind::Layers, index - start, segments);
                    }
                }
            }
            _ => {}
        }
    }

    fn draw_radial_panel(&mut self, ctx: &egui::Context, panel: crate::app::PanelKind) {
        use crate::radial::{RadialAction, RadialWheel};
        self.sync_radial_selection(panel);
        let model = self.radial_panel_model(panel);
        let stored = self.panel_rect(panel);
        let outer = self.radial_radii[panel as usize];
        let panel_index = panel as usize;
        let target = self.radial_rotation_target[panel_index];
        let delta = target - self.radial_rotation[panel_index];
        if delta.abs() > 0.0005 {
            let dt = ctx.input(|input| input.stable_dt).min(0.05);
            let step = 1.0 - (-dt * 14.0).exp();
            self.radial_rotation[panel_index] += delta * step;
            ctx.request_repaint();
        } else {
            self.radial_rotation[panel_index] = target;
        }
        let rotation = self.radial_rotation[panel_index];
        let pad = 16.0;
        let origin = egui::pos2(stored.x, stored.y);
        let center = origin + egui::vec2(outer + pad, outer + pad);
        let mut wheel = RadialWheel::with_outer_radius(center, model.items.len(), outer);
        wheel.start_angle = rotation;
        let has_titles = !model.top_title.is_empty() || !model.bottom_title.is_empty();
        let title_band = if has_titles {
            (outer * 0.18).clamp(18.0, 28.0)
        } else {
            0.0
        };
        let content_outer = (outer - title_band).max(outer * 0.55);
        let mut content_wheel =
            RadialWheel::with_outer_radius(center, model.items.len(), content_outer);
        content_wheel.start_angle = rotation;
        let activation = if self.radial_click_button == crate::settings::RadialClickButton::Right {
            egui::PointerButton::Secondary
        } else {
            egui::PointerButton::Primary
        };
        let mut action = RadialAction::NoAction;
        egui::Area::new(egui::Id::new(format!("vpaint_radial_panel_{panel:?}")))
            .order(egui::Order::Foreground)
            .current_pos(origin)
            .constrain(false)
            .interactable(true)
            .show(ctx, |ui| {
                let diameter = (outer + pad) * 2.0;
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(diameter, diameter),
                    egui::Sense::click_and_drag(),
                );
                let painter = ui.painter_at(rect);
                let accent = self.accent_color();
                let base = crate::theme::toolbar_fill(self.theme);
                let surface = crate::theme::surface_fill(self.theme);
                let text = ui.visuals().text_color();
                painter.circle_filled(center, outer, base);
                painter.circle_filled(center, content_outer, surface);
                let pointer = response.hover_pos().or_else(|| ctx.pointer_hover_pos());
                let outer_count = model
                    .items
                    .iter()
                    .filter(|item| item.ring == crate::radial::RadialRing::Outer)
                    .count();
                let inner_count = model.items.len().saturating_sub(outer_count);
                let hovered = pointer.and_then(|point| {
                    crate::radial::radial_ring_hit(content_wheel, point, outer_count, inner_count)
                });
                for (index, item) in model.items.iter().enumerate() {
                    let ring_index = model.items[..index]
                        .iter()
                        .filter(|other| other.ring == item.ring)
                        .count();
                    let ring_segments = if item.ring == crate::radial::RadialRing::Outer {
                        outer_count
                    } else {
                        inner_count
                    };
                    let item_wheel =
                        crate::radial::ring_wheel(content_wheel, item.ring, ring_segments);
                    let hot = hovered == Some((item.ring, ring_index)) && item.enabled;
                    let progress = ctx.animate_bool_with_time_and_easing(
                        egui::Id::new((
                            "vpaint_radial_segment_fill",
                            panel as usize,
                            item.ring,
                            item.label.clone(),
                        )),
                        hot || item.selected,
                        0.30,
                        egui::emath::easing::cubic_out,
                    );
                    if progress > 0.0 && progress < 1.0 {
                        ctx.request_repaint();
                    }
                    let points = crate::radial::sector_points(item_wheel, ring_index, 18);
                    if points.len() >= 3 {
                        painter.add(egui::Shape::convex_polygon(
                            points,
                            base,
                            egui::Stroke::new(1.0_f32, surface),
                        ));
                    }
                    if progress > 0.0 {
                        let fill_points = crate::radial::sector_fraction_points(
                            item_wheel, ring_index, progress, 18,
                        );
                        if fill_points.len() >= 3 {
                            painter.add(egui::Shape::convex_polygon(
                                fill_points,
                                accent,
                                egui::Stroke::new(1.0_f32, accent),
                            ));
                        }
                    }
                    if let RadialAction::Tool(tool) = &item.action
                        && let Some(layout) = crate::radial::tool_layout(item_wheel, ring_index)
                    {
                        let label_radius = layout.label.distance(center);
                        let chord = 2.0
                            * label_radius
                            * (std::f32::consts::PI / ring_segments.max(1) as f32).sin();
                        let font_size = (outer * 0.075).clamp(9.0, 11.5);
                        let icon_size = layout.icon.width();
                        let gap = (font_size * 0.5).max(3.0);
                        let (label, _font) = crate::radial::fit_label(
                            &painter,
                            &item.label,
                            (chord * 0.80 - icon_size - gap).max(12.0),
                            font_size,
                            text,
                        );
                        let center_angle = item_wheel
                            .segment_angles(ring_index)
                            .map(|(start, end)| (start + end) * 0.5)
                            .unwrap_or(-std::f32::consts::FRAC_PI_2);
                        let bottom = center_angle.sin() > 0.0;
                        let direction = if bottom { -1.0 } else { 1.0 };
                        let text_width = painter
                            .layout_no_wrap(
                                label.clone(),
                                crate::radial::radial_font(font_size),
                                text,
                            )
                            .size()
                            .x;
                        let before_angle = center_angle
                            - direction
                                * (text_width / label_radius * 0.5
                                    + (gap + icon_size * 0.5) / label_radius);
                        let icon_center = center
                            + egui::vec2(before_angle.cos(), before_angle.sin()) * label_radius;
                        let icon_rect = egui::Rect::from_center_size(
                            icon_center,
                            egui::vec2(icon_size, icon_size),
                        );
                        crate::tool_icon::paint(&painter, icon_rect, *tool, text);
                        crate::radial::paint_arc_text(
                            &painter,
                            center,
                            label_radius,
                            center_angle,
                            &label,
                            font_size,
                            text,
                            bottom,
                        );
                    } else if let Some(label_at) = item_wheel.segment_midpoint(
                        ring_index,
                        item_wheel.inner_radius
                            + (item_wheel.outer_radius - item_wheel.inner_radius) * 0.55,
                    ) {
                        let label_radius = label_at.distance(center);
                        let chord = 2.0
                            * label_radius
                            * (std::f32::consts::PI / ring_segments.max(1) as f32).sin();
                        let font_size = (outer * 0.075).clamp(9.0, 11.5);
                        let swatch = (font_size * 0.42).clamp(3.0, 5.0);
                        let gap = (font_size * 0.5).max(3.0);
                        let reserve = if item.color.is_some() {
                            swatch * 2.0 + gap
                        } else {
                            0.0
                        };
                        let label_color = if item.enabled {
                            text
                        } else {
                            text.gamma_multiply(0.45)
                        };
                        let (label, _font) = crate::radial::fit_label(
                            &painter,
                            &item.label,
                            (chord * 0.80 - reserve).max(12.0),
                            font_size,
                            label_color,
                        );
                        let center_angle = item_wheel
                            .segment_angles(ring_index)
                            .map(|(start, end)| (start + end) * 0.5)
                            .unwrap_or(-std::f32::consts::FRAC_PI_2);
                        let bottom = center_angle.sin() > 0.0;
                        let direction = if bottom { -1.0 } else { 1.0 };
                        let text_width = painter
                            .layout_no_wrap(
                                label.clone(),
                                crate::radial::radial_font(font_size),
                                label_color,
                            )
                            .size()
                            .x;
                        if let Some(color) = item.color {
                            let before_angle = center_angle
                                - direction
                                    * (text_width / label_radius * 0.5
                                        + (gap + swatch) / label_radius);
                            let swatch_center = center
                                + egui::vec2(before_angle.cos(), before_angle.sin()) * label_radius;
                            painter.circle_filled(
                                swatch_center,
                                swatch,
                                egui::Color32::from_rgba_unmultiplied(
                                    color.r, color.g, color.b, color.a,
                                ),
                            );
                        }
                        crate::radial::paint_arc_text(
                            &painter,
                            center,
                            label_radius,
                            center_angle,
                            &label,
                            font_size,
                            label_color,
                            bottom,
                        );
                    }
                }
                painter.circle_filled(center, content_wheel.inner_radius - 2.0, surface);
                let hovered_item = hovered.and_then(|(ring, ring_index)| {
                    model
                        .items
                        .iter()
                        .filter(|item| item.ring == ring)
                        .nth(ring_index)
                });
                let selected_hotkey = model
                    .items
                    .iter()
                    .find(|item| item.selected)
                    .and_then(|item| radial_action_hotkey(&item.action));
                let (center_label, hotkey) = if let Some(item) = hovered_item {
                    (
                        item.label.clone(),
                        radial_action_hotkey(&item.action).or(selected_hotkey),
                    )
                } else {
                    (model.center_label.clone(), selected_hotkey)
                };
                let center_font_size = (outer * 0.095).clamp(10.0, 14.0);
                let hotkey_font_size = (center_font_size * 0.68).clamp(8.0, 10.0);
                let max_center_width = (content_wheel.inner_radius - 4.0) * 2.0;
                let mut center_lines: Vec<(String, egui::FontId, egui::Color32)> = Vec::new();
                for line in center_label.split('\n') {
                    let (label, font) = crate::radial::fit_label(
                        &painter,
                        line,
                        max_center_width,
                        center_font_size,
                        text,
                    );
                    center_lines.push((label, font, text));
                }
                if let Some(hotkey) = hotkey {
                    let display = format!("({hotkey})");
                    let (label, font) = crate::radial::fit_label(
                        &painter,
                        &display,
                        max_center_width,
                        hotkey_font_size,
                        accent,
                    );
                    center_lines.push((label, font, accent));
                }
                let line_heights: Vec<f32> = center_lines
                    .iter()
                    .map(|(line, font, color)| {
                        painter
                            .layout_no_wrap(line.clone(), font.clone(), *color)
                            .size()
                            .y
                    })
                    .collect();
                let total_height: f32 = line_heights.iter().sum();
                let mut y = center.y - total_height * 0.5;
                for ((line, font, color), height) in center_lines.iter().zip(line_heights.iter()) {
                    painter.text(
                        egui::pos2(center.x, y + height * 0.5),
                        egui::Align2::CENTER_CENTER,
                        line.clone(),
                        font.clone(),
                        *color,
                    );
                    y += *height;
                }
                if has_titles {
                    let band_center = content_outer + title_band * 0.5;
                    let title_font_size = (outer * 0.095).clamp(10.0, 13.0);
                    let safe_radius = band_center + title_font_size * 0.55;
                    let max_title_width =
                        (2.0 * (outer * outer - safe_radius * safe_radius).max(0.0).sqrt() - 10.0)
                            .max(18.0);
                    for (title, sign) in
                        [(model.top_title, -1.0_f32), (model.bottom_title, 1.0_f32)]
                    {
                        if title.is_empty() {
                            continue;
                        }
                        let (text, _font) = crate::radial::fit_label(
                            &painter,
                            title,
                            max_title_width,
                            title_font_size,
                            accent,
                        );
                        crate::radial::paint_arc_text(
                            &painter,
                            center,
                            band_center,
                            if sign < 0.0 {
                                -std::f32::consts::FRAC_PI_2
                            } else {
                                std::f32::consts::FRAC_PI_2
                            },
                            &text,
                            title_font_size,
                            accent,
                            sign > 0.0,
                        );
                    }
                }
                painter.circle_stroke(
                    center,
                    (outer - 0.5).max(1.0),
                    egui::Stroke::new(1.0_f32, accent.gamma_multiply(0.75)),
                );
                painter.circle_stroke(center, content_outer, egui::Stroke::new(1.0_f32, surface));
                let edge_inner = if has_titles {
                    (content_outer - 2.0).max(0.0)
                } else {
                    (outer - 8.0).max(0.0)
                };
                let in_edge_zone = |point: egui::Pos2| {
                    let distance = (point - center).length();
                    distance >= edge_inner && distance <= outer + 6.0
                };
                let near_edge = pointer.is_some_and(in_edge_zone);
                if near_edge && response.hovered() {
                    let dx = pointer.map_or(0.0, |point| point.x - center.x);
                    let dy = pointer.map_or(0.0, |point| point.y - center.y);
                    ctx.set_cursor_icon(if dx * dy >= 0.0 {
                        egui::CursorIcon::ResizeNwSe
                    } else {
                        egui::CursorIcon::ResizeNeSw
                    });
                }
                // Resize intent must be captured on the mouse press: egui only
                // reports drag_started after the pointer has already moved,
                // often past a narrow edge tolerance.
                let press_origin = ctx.input(|input| input.pointer.press_origin());
                if self.radial_resize_panel.is_none()
                    && response.hovered()
                    // Only the actual press frame: while moving, press_origin
                    // stays fixed on screen and would otherwise enter the
                    // moved wheel's rim after dragging far enough.
                    && ctx.input(|input| input.pointer.primary_pressed())
                    && response.is_pointer_button_down_on()
                    && let Some(origin) = press_origin
                    && in_edge_zone(origin)
                {
                    self.radial_resize_panel = Some(panel);
                    self.radial_resize_start_radius = outer;
                    self.radial_resize_start_distance = origin.distance(center);
                }
                if response.clicked_by(activation)
                    && !response.dragged_by(egui::PointerButton::Primary)
                    && !response.dragged_by(egui::PointerButton::Secondary)
                    && let Some(point) = response.interact_pointer_pos()
                {
                    if let Some((ring, ring_index)) = crate::radial::radial_ring_hit(
                        content_wheel,
                        point,
                        outer_count,
                        inner_count,
                    ) {
                        if let Some(item) = model
                            .items
                            .iter()
                            .filter(|item| item.ring == ring)
                            .nth(ring_index)
                            .filter(|item| item.enabled)
                        {
                            let segments = if ring == crate::radial::RadialRing::Outer {
                                outer_count
                            } else {
                                inner_count
                            };
                            self.rotate_radial_to_slot(panel, ring_index, segments);
                            action = item.action.clone();
                        }
                    } else if crate::radial::radial_center_hit(content_wheel, point) {
                        action = model.center_action.clone();
                    }
                }
                if response.dragged_by(egui::PointerButton::Primary) {
                    if self.radial_resize_panel == Some(panel) {
                        if let Some(point) = response.interact_pointer_pos() {
                            let distance = point.distance(center);
                            let radius = (self.radial_resize_start_radius + distance
                                - self.radial_resize_start_distance)
                                .clamp(
                                    crate::settings::MIN_RADIAL_OUTER_RADIUS,
                                    crate::settings::MAX_RADIAL_OUTER_RADIUS,
                                );
                            if (radius - outer).abs() > 0.01 {
                                self.set_radial_panel_radius(panel, radius);
                                let origin = center - egui::vec2(radius + pad, radius + pad);
                                self.set_panel_rect(
                                    panel,
                                    crate::settings::PanelWindowRect::new(
                                        origin.x,
                                        origin.y,
                                        (radius + pad) * 2.0,
                                        (radius + pad) * 2.0,
                                    ),
                                );
                            }
                        }
                    } else {
                        let moved = wheel.center + response.drag_delta();
                        self.set_panel_rect(
                            panel,
                            crate::settings::PanelWindowRect::new(
                                moved.x - outer - pad,
                                moved.y - outer - pad,
                                diameter,
                                diameter,
                            ),
                        );
                    }
                }
                if self.radial_resize_panel == Some(panel)
                    && !ctx.input(|input| input.pointer.primary_down())
                {
                    self.radial_resize_panel = None;
                }
            });
        let secondary = ctx.input(|input| {
            input.modifiers.ctrl || input.modifiers.command || input.modifiers.shift
        });
        self.apply_radial_action(panel, action, secondary);
    }

    pub(crate) fn floating_panels(&mut self, ctx: &egui::Context) {
        if !self.window_design.uses_floating_panels() {
            return;
        }
        // Never let a released press keep a stale resize mode.
        if !ctx.input(|input| input.pointer.primary_down()) {
            self.radial_resize_panel = None;
        }
        if self.window_design == crate::settings::WindowDesign::Radial {
            for panel in crate::app::PanelKind::ALL {
                if self.panel_visible(panel) {
                    self.draw_radial_panel(ctx, panel);
                }
            }
            return;
        }
        for panel in crate::app::PanelKind::ALL {
            if !self.panel_visible(panel) {
                continue;
            }
            let mut stored = self.panel_rect(panel);
            // Recover geometry poisoned by the old width-feedback loop:
            // widths at the sanitizer ceiling are not a meaningful user size.
            if stored.width >= 1_999.0 {
                stored.width = crate::settings::default_panel_geometry()[panel as usize].width;
            }
            let mut open = true;
            // `stored` is the outer window rect. egui's `.default_size`
            // expects the inner content size; subtracting the window margin
            // avoids width feedback on restart. Do NOT call
            // `ui.set_max_width(stored.width)` here: that forces content to
            // the outer width, making the outer rect grow by the frame margin
            // every frame.
            let frame_margin = ctx.style().spacing.window_margin.sum();
            let window_frame = egui::Frame::window(&ctx.style());
            let window_chrome = window_frame.total_margin().sum();
            let heading_width_id = egui::Id::new("vpaint_floating_heading_width");
            let tool_scale = self.ui_font_size.clamp(12.0, 30.0) / 18.0;
            let default_inner = egui::vec2(
                (stored.width - frame_margin.x).max(if panel == crate::app::PanelKind::Tools {
                    26.0 * tool_scale
                } else {
                    120.0
                }),
                (stored.height - frame_margin.y).max(80.0),
            );
            let compact_tools = panel == crate::app::PanelKind::Tools;
            let manual_tools_size = if compact_tools {
                self.floating_tools_manual_size
            } else {
                [false, false]
            };
            // Once the compact width has shrunk, deriving the column count from
            // the stored width can lock the toolbar into one column forever.
            // The floating toolbar is always a 2-column icon grid; its width is
            // computed from that grid below.
            let compact_columns = 2;
            // `Window::default_size` feeds egui's persistent Resize state. Its
            // desired size wins over ScrollArea::auto_shrink, so changing only
            // the grid cannot shrink an existing 160/220 px window. Constrain
            // the compact window itself to its real grid plus frame/scrollbar.
            let compact_width = compact_columns as f32 * 26.0 * tool_scale
                + (compact_columns - 1) as f32 * 6.0 * tool_scale
                + ctx.style().spacing.scroll.allocated_width()
                + window_chrome.x;
            let compact_inner_width = compact_width - window_chrome.x;
            let title_inner_height = ctx.style().text_styles[&egui::TextStyle::Heading]
                .size
                .max(ctx.style().spacing.interact_size.y)
                + window_frame.inner_margin.sum().y;
            let title_button_size = ctx
                .style()
                .spacing
                .icon_width
                .min(title_inner_height - window_frame.inner_margin.sum().y);
            let title_left_pad =
                ((title_inner_height - window_frame.inner_margin.sum().y - title_button_size)
                    / 2.0)
                    .round();
            let close_chrome_inner_width =
                2.0 * (title_left_pad + title_button_size + ctx.style().spacing.item_spacing.x);
            let compact_inner_width = compact_inner_width.max(close_chrome_inner_width);
            let compact_width = compact_inner_width + window_chrome.x;
            let compact_auto_height = if compact_tools {
                let cell = 26.0 * tool_scale;
                let gap = 6.0 * tool_scale;
                let rows = Tool::COUNT.div_ceil(2) as f32;
                let grid = rows * cell + (rows - 1.0) * gap;
                let zoom = ctx
                    .data(|data| data.get_temp::<f32>(egui::Id::new("vpaint_tools_zoom_height")))
                    .unwrap_or(4.0 * 27.0);
                grid + zoom + 2.0 * gap
            } else {
                stored.height
            };
            if compact_tools && !manual_tools_size.iter().any(|manual| *manual) {
                stored.height = ctx
                    .data(|data| data.get_temp::<f32>(egui::Id::new("vpaint_tools_natural_height")))
                    .map_or(compact_auto_height, |height| {
                        height + title_inner_height + window_chrome.y
                    });
            }
            let default_inner = if compact_tools {
                egui::vec2(compact_inner_width, compact_auto_height)
            } else {
                default_inner
            };
            let auto_scroll_panel = matches!(
                panel,
                crate::app::PanelKind::History | crate::app::PanelKind::Layers
            );
            // Keep the theme-colored heading in the title bar (next to the
            // close button), but not the white "Window" title. Toolbar has no
            // heading at all.
            let title = match panel {
                crate::app::PanelKind::Colors => "COLOR 色",
                crate::app::PanelKind::History => "HISTORY 履歴",
                crate::app::PanelKind::Layers => "LAYERS 層",
                crate::app::PanelKind::Settings => "SETTINGS 設定",
                crate::app::PanelKind::Tools => "",
            };
            let title = egui::RichText::new(title)
                .heading()
                .color(self.accent_color());
            if compact_tools {
                let edge_id = egui::Id::new(egui::LayerId::new(
                    egui::Order::Middle,
                    egui::Id::new("vpaint_panel_Tools_compact"),
                ))
                .with("edge_drag");
                for (axis, edges) in [(0, ["left", "right"]), (1, ["top", "bottom"])] {
                    if edges.iter().any(|edge| {
                        ctx.read_response(edge_id.with(*edge))
                            .is_some_and(|response| {
                                response.dragged() || response.is_pointer_button_down_on()
                            })
                    }) {
                        self.floating_tools_manual_size[axis] = true;
                    }
                }
            }
            let window_id = if panel == crate::app::PanelKind::Tools {
                egui::Id::new("vpaint_panel_Tools_compact")
            } else {
                egui::Id::new(format!("vpaint_panel_{panel:?}"))
            };
            let mut window = egui::Window::new(title)
                .id(window_id)
                .collapsible(false)
                .movable(true)
                // Compact toolbar and History/Layers auto-height; Settings and
                // the other panels keep their resizable height.
                .resizable(if compact_tools {
                    [true, true]
                } else if auto_scroll_panel {
                    [true, false]
                } else {
                    [true, true]
                })
                // Let the window shrink below its content's natural minimum and
                // scroll instead (important for the tall Settings panel).
                .min_size(if compact_tools {
                    egui::vec2(compact_width, 80.0)
                } else {
                    egui::vec2(160.0, 120.0)
                })
                .current_pos(egui::pos2(stored.x, stored.y));
            if !compact_tools || !manual_tools_size.iter().any(|manual| *manual) {
                window = window.default_size(default_inner);
            }
            if panel == crate::app::PanelKind::Settings || auto_scroll_panel {
                window = window.scroll([false, false]);
            } else if compact_tools {
                window = window
                    // The inner icon ScrollArea owns vertical scrolling; an
                    // outer window scrollbar would duplicate it.
                    .scroll([false, false])
                    .resize(|resize| {
                        resize.with_stroke(manual_tools_size.iter().any(|manual| *manual))
                    })
                    .min_width(compact_width);
            } else {
                window = window.scroll([true, true]);
            }
            // The Colors content is short and fixed-height; forcing the stored
            // panel height leaves a large empty area below the palette. Let
            // egui size it to its actual content in floating mode.
            if panel == crate::app::PanelKind::Colors {
                window = window.auto_sized();
            }
            let response = window.open(&mut open).show(ctx, |ui| {
                // Auto-sized egui windows may report a screen-wide
                // available rect to decorative heading rules. Give the
                // heading code the real stored content width without
                // forcing the window width.
                ui.data_mut(|data| {
                    data.insert_temp(heading_width_id, (default_inner.x - 4.0).max(40.0));
                });
                if panel == crate::app::PanelKind::Settings {
                    egui::ScrollArea::both()
                        .id_salt("vpaint_floating_settings_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            self.panel_content(panel, ui);
                        });
                } else if auto_scroll_panel {
                    egui::ScrollArea::vertical()
                        .id_salt(format!("vpaint_floating_{panel:?}_scroll"))
                        .auto_shrink([false, true])
                        .max_height((ctx.screen_rect().height() * 0.7).max(180.0))
                        .show(ui, |ui| {
                            self.panel_content(panel, ui);
                        });
                } else {
                    if compact_tools {
                        // The grid owns its content width; the window edge
                        // owns user resizing. Never feed the automatic
                        // width back as a content maximum.
                    }
                    if compact_tools {
                        let compact_content_width = if manual_tools_size[0] {
                            ui.available_width()
                                .min((stored.width - window_chrome.x).max(compact_inner_width))
                        } else {
                            compact_inner_width
                        };
                        self.compact_tools_content_with_scroll(
                            ui,
                            tool_scale,
                            true,
                            Some(compact_content_width),
                        );
                    } else {
                        self.panel_content(panel, ui);
                    }
                }
                ui.data_mut(|data| {
                    data.remove::<f32>(heading_width_id);
                });
            });
            if let Some(response) = response {
                let rect = response.response.rect;
                self.set_panel_rect(
                    panel,
                    crate::settings::PanelWindowRect::new(
                        rect.left(),
                        rect.top(),
                        rect.width(),
                        rect.height(),
                    ),
                );
            }
            if !open && self.panel_visible(panel) {
                self.toggle_panel(panel);
            }
        }
    }

    /// Font selection, including persisted custom TTF/OTF files.
    fn font_selector(&mut self, ui: &mut egui::Ui, id_salt: &str) {
        let custom_fonts = self.custom_fonts.clone();
        let selected_label = self
            .custom_font
            .as_ref()
            .and_then(|path| custom_font_label(path))
            .unwrap_or_else(|| self.ui_font.label().to_owned());
        ui.horizontal(|ui| {
            ui.label("Font:");
            egui::ComboBox::from_id_salt(id_salt)
                .selected_text(selected_label)
                .show_ui(ui, |ui| {
                    for font in crate::settings::UiFont::ALL {
                        let selected = self.custom_font.is_none() && self.ui_font == font;
                        if crate::theme::selectable(ui, selected, font.label()).clicked() {
                            self.ui_font = font;
                            self.custom_font = None;
                        }
                    }
                    if !custom_fonts.is_empty() {
                        ui.separator();
                        for path in &custom_fonts {
                            let label = custom_font_label(path)
                                .unwrap_or_else(|| path.display().to_string());
                            let selected = self.custom_font.as_ref() == Some(path);
                            if crate::theme::selectable(ui, selected, label)
                                .on_hover_text(path.display().to_string())
                                .clicked()
                            {
                                self.custom_font = Some(path.clone());
                            }
                        }
                    }
                });
        });
        crate::theme::note_slider(ui.ctx());
        if ui
            .add(egui::Slider::new(&mut self.ui_font_size, 12.0..=30.0).text("UI font size"))
            .changed()
        {
            self.ui_font_size = self.ui_font_size.clamp(12.0, 30.0);
            crate::theme::install_ui_font_size(ui.ctx(), self.ui_font_size);
            ui.ctx().request_repaint();
        }
        ui.label("Text only; panel size and document zoom stay unchanged.");
        ui.horizontal(|ui| {
            if crate::theme::button(ui, "Add custom font…").clicked() {
                self.open_dialog(FileDialog::ImportFont);
            }
            if let Some(path) = self.custom_font.clone()
                && crate::theme::button(ui, "Remove custom font")
                    .on_hover_text(path.display().to_string())
                    .clicked()
            {
                self.remove_custom_font(&path);
            }
        });
    }

    fn tool_settings_section(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        crate::theme::heading(ui, self.tool.label());
        match self.tool {
            Tool::Brush
            | Tool::Eraser
            | Tool::Smudge
            | Tool::BlurBrush
            | Tool::SharpenBrush
            | Tool::Dodge
            | Tool::Burn
            | Tool::CloneStamp
            | Tool::Recolor
            | Tool::Healing => {
                self.brush_section(ui);
                if self.tool == Tool::Healing {
                    crate::theme::note_slider(ui.ctx());
                    ui.add(
                        egui::Slider::new(&mut self.healing_strength, 0.0..=1.0)
                            .text("Healing strength"),
                    );
                    ui.label("Alt+click sets the source, dragging repairs matching areas.");
                }
                if self.tool == Tool::Recolor {
                    ui.separator();
                    self.recolor_section(ui);
                }
                if self.tool == Tool::CloneStamp {
                    ui.label("Alt+click sets the source, dragging stamps.");
                }
            }
            Tool::Gradient => self.gradient_section(ui),
            Tool::RectangleShape
            | Tool::EllipseShape
            | Tool::LineShape
            | Tool::CurveShape
            | Tool::FreeformShape
            | Tool::RoundedRect => self.shape_section(ui),
            Tool::Pencil => {
                ui.label("1-px line in the primary color.");
            }
            Tool::RectSelect | Tool::EllipseSelect | Tool::LassoSelect | Tool::MagicWand => {
                self.selection_section(ui);
            }
            Tool::Text => self.text_tool_section(ui),
            Tool::Fill => {
                ui.label("Click fills the connected area with the primary color.");
                crate::theme::note_slider(ui.ctx());
                ui.add(egui::Slider::new(&mut self.fill_tolerance, 0..=255).text("Threshold"));
                ui.label("0 = exact seed color. Higher values accept similar RGB/A colors (maximum channel difference).");
                ui.checkbox(&mut self.fill_aggressive, "Aggressive fill")
                    .on_hover_text(
                        "Force every pixel in the selection — or the whole layer, if nothing is selected — to the primary color. Ignores threshold and partial blending.",
                    );
            }
            Tool::Eyedropper => {
                ui.label("Click picks the color under the pointer as the primary color.");
            }
            Tool::Zoom => {
                ui.label("Left-click zooms in, right-click zooms out.");
            }
            Tool::Pan => {
                ui.label("Drag pans the view.");
            }
            Tool::Move => {
                ui.label("Drag moves the active layer.");
                if crate::theme::button(ui, "Free transform active layer").clicked() {
                    self.start_free_transform();
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Center")
                        .on_hover_text("Center the active layer or free-transform content exactly in the document.")
                        .clicked()
                    {
                        self.center_move_content();
                    }
                    if crate::theme::button(ui, "Reset")
                        .on_hover_text("Reset Shear X, Shear Y and Perspective to zero.")
                        .clicked()
                    {
                        self.reset_move_transform();
                    }
                });
                if let Some(state) = self.paste_transform.as_ref() {
                    let (mut shear_x, mut shear_y, mut perspective) =
                        (state.shear_x, state.shear_y, state.perspective);
                    let (mut nearest, mut snap) = (state.nearest, state.snap_transform);
                    crate::theme::note_slider(ui.ctx());
                    let sx = ui
                        .add(egui::Slider::new(&mut shear_x, -4.0..=4.0).text("Shear X"))
                        .changed();
                    crate::theme::note_slider(ui.ctx());
                    let sy = ui
                        .add(egui::Slider::new(&mut shear_y, -4.0..=4.0).text("Shear Y"))
                        .changed();
                    crate::theme::note_slider(ui.ctx());
                    let perspective_changed = ui
                        .add(egui::Slider::new(&mut perspective, -0.9..=0.9).text("Perspective"))
                        .changed();
                    let nearest_changed = ui
                        .checkbox(&mut nearest, "Nearest-neighbor interpolation")
                        .changed();
                    let snap_changed = ui
                        .checkbox(&mut snap, "Snap position to whole pixels")
                        .changed();
                    if sx || sy || perspective_changed || nearest_changed || snap_changed {
                        self.set_freeform_options(shear_x, shear_y, perspective, nearest, snap);
                    }
                }
            }
            Tool::MoveSelection => {
                ui.label("Drag moves the selection.");
            }
            Tool::Liquify => {
                egui::ComboBox::from_id_salt("liquify_mode")
                    .selected_text(self.liquify_mode.label())
                    .show_ui(ui, |ui| {
                        for mode in vpaint_core::LiquifyMode::ALL {
                            crate::theme::selectable_value(
                                ui,
                                &mut self.liquify_mode,
                                mode,
                                mode.label(),
                            );
                        }
                    });
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.liquify_options.radius, 1.0..=512.0)
                        .text("Brush size"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.liquify_options.strength, 0.0..=1.0)
                        .text("Strength"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.liquify_options.hardness, 0.0..=1.0)
                        .text("Hardness"),
                );
                ui.label("Drag warps the active layer. The complete stroke is undoable.");
            }
            Tool::Path => {
                // The text box is the first control, above the sliders, so a
                // short sidebar/floating panel shows it without scrolling.
                ui.label("Text on path (optional) — type in this box:");
                let accent = ui.visuals().selection.stroke.color;
                let text_response = egui::Frame::NONE
                    .stroke(egui::Stroke::new(1.5_f32, accent))
                    .inner_margin(egui::Margin::same(4))
                    .corner_radius(egui::CornerRadius::same(4))
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.path_text)
                                .id(egui::Id::new("vpaint_path_text"))
                                .hint_text("Type here — preview updates live")
                                .desired_width(f32::INFINITY),
                        )
                    })
                    .inner;
                let can_undo_point = !self.path_points.is_empty();
                let can_commit = self.path_points.len() >= 2;
                ui.label(format!(
                    "Points: {} · Backspace or Ctrl+Z removes only the last point. Right-click does too.",
                    self.path_points.len()
                ));
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            can_undo_point,
                            crate::theme::CornerButton::new("Undo last point"),
                        )
                        .clicked()
                    {
                        self.undo_last_path_point();
                    }
                    if ui
                        .add_enabled(
                            can_undo_point,
                            crate::theme::CornerButton::new("Clear points"),
                        )
                        .clicked()
                    {
                        self.clear_path_points();
                    }
                });
                ui.label(
                    "Click the canvas for points. Enter or Commit paints (needs 2). Empty text = stroke only. Esc discards.",
                );
                crate::theme::note_slider(ui.ctx());
                let stroke_slider = ui.add(
                    egui::Slider::new(&mut self.path_stroke_width, 1.0..=64.0).text("Stroke width"),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(egui::Slider::new(&mut self.path_text_size, 8.0..=256.0).text("Text size"));
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.path_offset, -256.0..=256.0).text("Text offset"),
                );
                if !self.path_text.is_empty() {
                    ui.label("Preview follows the path. Commit uses DejaVu Sans.");
                }
                if ui
                    .add_enabled(
                        can_commit,
                        crate::theme::CornerButton::new("Commit path (Enter / double-click)"),
                    )
                    .clicked()
                {
                    self.commit_path();
                }
                if !can_commit {
                    ui.label("Commit needs at least 2 points.");
                }
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        egui::Id::new("vpaint_path_text_top"),
                        text_response.rect.min.y,
                    );
                    data.insert_temp(
                        egui::Id::new("vpaint_path_slider_top"),
                        stroke_slider.rect.min.y,
                    );
                    data.insert_temp(egui::Id::new("vpaint_path_text_rect"), text_response.rect);
                    data.insert_temp(egui::Id::new("vpaint_path_commit_enabled"), can_commit);
                });
            }
            Tool::Crop => {
                ui.label("Drag out a rectangle. Releasing crops the document.");
            }
            Tool::Measure => {
                ui.checkbox(&mut self.show_guides, "Show guides");
                ui.checkbox(&mut self.snap_to_guides, "Snap to guides");
                ui.horizontal(|ui| {
                    ui.label("Guide color:");
                    let mut rgb = self.guide_color;
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        self.guide_color = rgb;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Units:");
                    egui::ComboBox::from_id_salt("measure_units")
                        .selected_text(self.measure_unit.label())
                        .show_ui(ui, |ui| {
                            for unit in crate::settings::MeasureUnit::ALL {
                                crate::theme::selectable_value(
                                    ui,
                                    &mut self.measure_unit,
                                    unit,
                                    unit.label(),
                                );
                            }
                        });
                });
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.angle_snap, 0.0..=90.0)
                        .text("Angle snap")
                        .suffix("°"),
                );
                if crate::theme::button(ui, "Clear guides").clicked() {
                    self.clear_guides();
                }
                ui.label("Drag from a ruler to create a guide. Drag on the image to measure distance and angle.");
            }
        }
    }

    fn text_tool_section(&mut self, ui: &mut egui::Ui) {
        ui.add(
            egui::DragValue::new(&mut self.text_params.size)
                .range(crate::text::MIN_TEXT_SIZE..=crate::text::MAX_TEXT_SIZE)
                .speed(1.0)
                .prefix("Size "),
        );
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.text_params.bold, "Bold");
            ui.checkbox(&mut self.text_params.italic, "Italic");
        });
        ui.horizontal(|ui| {
            for align in [
                crate::text::TextAlign::Left,
                crate::text::TextAlign::Center,
                crate::text::TextAlign::Right,
            ] {
                ui.radio_value(&mut self.text_params.align, align, align.label());
            }
        });
        ui.label("Click on the canvas opens the text and stamps it.");
    }

    fn layers_section(&mut self, ui: &mut egui::Ui) {
        let previous_styles = ui.style().text_styles.clone();
        crate::theme::enlarge_layers_text(ui);
        if !self.window_design.uses_floating_panels() {
            crate::theme::jp_heading(ui, "LAYERS", "層");
        }
        ui.horizontal(|ui| {
            ui.label("Adjustment:");
            egui::ComboBox::from_id_salt("adjustment_kind")
                .selected_text(
                    [
                        "Brightness/Contrast",
                        "Levels",
                        "Threshold",
                        "Hue/Saturation",
                        "Exposure",
                        "Curves",
                    ][self.adjustment_choice],
                )
                .show_ui(ui, |ui| {
                    for (index, label) in [
                        "Brightness/Contrast",
                        "Levels",
                        "Threshold",
                        "Hue/Saturation",
                        "Exposure",
                        "Curves",
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        crate::theme::selectable_value(
                            ui,
                            &mut self.adjustment_choice,
                            index,
                            label,
                        );
                    }
                });
            if layer_icon_button(ui, LayerIcon::AddAdjustment, true, "Add adjustment layer")
                .clicked()
            {
                self.add_adjustment_layer(self.adjustment_choice);
            }
        });
        let path = self.active_path();
        let total_layers = self.doc.total_layer_count();

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
            if layer_icon_button(ui, LayerIcon::AddLayer, true, "New top-level layer").clicked() {
                self.add_layer();
            }
            if layer_icon_button(ui, LayerIcon::AddGroup, true, "New empty group").clicked() {
                self.add_group();
            }
            let can_child = crate::app::can_add_child_to_path(self.doc.layers(), &path);
            if layer_icon_button(
                ui,
                LayerIcon::AddChild,
                can_child,
                "New layer in active group",
            )
            .clicked()
            {
                self.add_layer_to_group();
            }
            ui.add_space(3.0);
            if layer_icon_button(
                ui,
                LayerIcon::Group,
                crate::app::can_group_path(self.doc.layers(), &path),
                "Group active layer",
            )
            .clicked()
            {
                self.group_active_layer();
            }
            if layer_icon_button(
                ui,
                LayerIcon::Ungroup,
                crate::app::can_ungroup_path(self.doc.layers(), &path),
                "Ungroup active group",
            )
            .clicked()
            {
                self.ungroup_active_group();
            }
            if layer_icon_button(
                ui,
                LayerIcon::Duplicate,
                crate::app::can_duplicate_path(&path),
                "Duplicate layer",
            )
            .clicked()
            {
                self.duplicate_active_layer();
            }
            if layer_icon_button(
                ui,
                LayerIcon::Delete,
                crate::app::can_delete_path(self.doc.layers(), &path),
                "Delete layer/child",
            )
            .clicked()
            {
                self.delete_active_layer();
            }
            ui.add_space(3.0);
            if layer_icon_button(
                ui,
                LayerIcon::Up,
                crate::app::can_move_path_up(self.doc.layers(), &path),
                "Move up",
            )
            .clicked()
            {
                self.move_active_layer(1);
            }
            if layer_icon_button(
                ui,
                LayerIcon::Down,
                crate::app::can_move_path_down(self.doc.layers(), &path),
                "Move down",
            )
            .clicked()
            {
                self.move_active_layer(-1);
            }
            if layer_icon_button(
                ui,
                LayerIcon::Flatten,
                total_layers > 1,
                "Flatten all layers",
            )
            .clicked()
            {
                self.flatten_document();
            }
            if self.doc.active_layer().mask.is_none()
                && layer_icon_button(
                    ui,
                    LayerIcon::Mask,
                    self.doc.selection().is_some(),
                    "Mask from selection",
                )
                .clicked()
            {
                self.mask_from_selection();
            }
        });

        ui.separator();
        if self.doc.active_layer().mask.is_some() {
            ui.horizontal(|ui| {
                let mut enabled = self
                    .doc
                    .active_layer()
                    .mask
                    .as_ref()
                    .is_some_and(|mask| mask.enabled);
                if ui.checkbox(&mut enabled, "Enable mask").changed() {
                    self.record_before_labeled("Layer: mask enable");
                    if let Some(mask) = self.doc.active_layer_mut().mask.as_mut() {
                        mask.enabled = enabled;
                    }
                }
                let mut invert = self
                    .doc
                    .active_layer()
                    .mask
                    .as_ref()
                    .is_some_and(|mask| mask.invert);
                if ui.checkbox(&mut invert, "Invert").changed() {
                    self.record_before_labeled("Layer: mask invert");
                    if let Some(mask) = self.doc.active_layer_mut().mask.as_mut() {
                        mask.invert = invert;
                    }
                }
                if layer_icon_button(ui, LayerIcon::Delete, true, "Delete layer mask").clicked() {
                    self.delete_layer_mask();
                }
            });
            let mut density = self
                .doc
                .active_layer()
                .mask
                .as_ref()
                .map_or(1.0, |mask| mask.density);
            crate::theme::note_slider(ui.ctx());
            let response = ui.add(egui::Slider::new(&mut density, 0.0..=1.0).text("Mask density"));
            if response.drag_started() || (response.changed() && !response.dragged()) {
                self.record_before_labeled("Layer: mask density");
            }
            if response.changed() {
                if let Some(mask) = self.doc.active_layer_mut().mask.as_mut() {
                    mask.density = density;
                }
            }
            let mut feather = self
                .doc
                .active_layer()
                .mask
                .as_ref()
                .map_or(0.0, |mask| mask.feather);
            crate::theme::note_slider(ui.ctx());
            let response = ui.add(egui::Slider::new(&mut feather, 0.0..=64.0).text("Mask feather"));
            if response.drag_started() || (response.changed() && !response.dragged()) {
                self.record_before_labeled("Layer: mask feather");
            }
            if response.changed() {
                if let Some(mask) = self.doc.active_layer_mut().mask.as_mut() {
                    mask.feather = feather;
                }
            }
            ui.checkbox(&mut self.edit_layer_mask, "Edit mask with brush/eraser");
        }

        self.adjustment_editor(ui);

        egui::ScrollArea::vertical()
            .id_salt("vpaint_layer_list")
            .max_height(260.0)
            .show(ui, |ui| {
                for row in crate::app::layer_tree_rows(&self.doc, &self.collapsed_groups) {
                    let row_id = egui::Id::new(("vpaint_layer_drag", row.id));
                    let (zone, dropped) =
                        ui.dnd_drop_zone::<Vec<usize>, _>(egui::Frame::NONE, |ui| {
                            ui.dnd_drag_source(row_id, row.path.clone(), |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    if row.depth > 0 {
                                        ui.add_space(20.0);
                                    } else if row.is_group {
                                        let arrow = if row.group_collapsed { "▸" } else { "▾" };
                                        if crate::theme::small_button(ui, arrow)
                                            .on_hover_text("Expand/collapse group")
                                            .clicked()
                                        {
                                            self.toggle_group_collapsed(row.path[0]);
                                        }
                                    } else {
                                        ui.add_space(20.0);
                                    }
                                    // Thumbnail (max. 40 px box, aspect preserved) before checkbox/name.
                                    const THUMB_BOX: f32 = 40.0;
                                    if let Some(texture) = self.layer_thumbnails.get(row.id) {
                                        let size = texture.size();
                                        let (width, height) = (size[0] as f32, size[1] as f32);
                                        let scale = (THUMB_BOX / width.max(height)).min(1.0);
                                        let display = egui::vec2(
                                            (width * scale).max(1.0),
                                            (height * scale).max(1.0),
                                        );
                                        ui.add(egui::Image::new((texture.id(), display)))
                                            .on_hover_text("Layer preview");
                                    } else {
                                        let (rect, _) = ui.allocate_exact_size(
                                            egui::vec2(THUMB_BOX, THUMB_BOX),
                                            egui::Sense::hover(),
                                        );
                                        ui.painter().rect_filled(
                                            rect,
                                            2.0,
                                            egui::Color32::from_gray(54),
                                        );
                                        ui.painter().rect_stroke(
                                            rect,
                                            2.0,
                                            egui::Stroke::new(
                                                1.0_f32,
                                                egui::Color32::from_gray(90),
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    let mut visible = row.visible;
                                    if ui
                                        .checkbox(&mut visible, "")
                                        .on_hover_text("Visible")
                                        .changed()
                                    {
                                        self.record_before_labeled("Layer: visibility");
                                        self.set_layer_visible_at(&row.path, visible);
                                    }
                                    let label = if row.is_group {
                                        format!(
                                            "{}  [group · {} children]",
                                            row.name, row.child_count
                                        )
                                    } else {
                                        row.name.clone()
                                    };
                                    let response =
                                        crate::theme::selectable(ui, row.selected, label)
                                            .on_hover_text(if row.is_group {
                                                "Select group (bitmap actions disabled)"
                                            } else {
                                                "Select layer"
                                            });
                                    if response.clicked() {
                                        self.set_active_path(&row.path);
                                    }
                                    if response.double_clicked() {
                                        // Double-clicking the layer name opens properties.
                                        self.open_layer_properties_for_path(&row.path);
                                    }
                                });
                            });
                        });
                    if let Some(source) = dropped {
                        let pointer = ui
                            .ctx()
                            .input(|input| {
                                input
                                    .pointer
                                    .interact_pos()
                                    .or_else(|| input.pointer.latest_pos())
                            })
                            .unwrap_or(zone.response.rect.center());
                        let after = pointer.y > zone.response.rect.center().y;
                        self.move_layer_path_relative(source.as_slice(), &row.path, after);
                    }
                }
            });
        ui.style_mut().text_styles = previous_styles;
    }

    fn adjustment_editor(&mut self, ui: &mut egui::Ui) {
        let Some(mut spec) = self.doc.active_layer().adjustment else {
            return;
        };
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!("Adjustment: {}", spec.label()));
            let mut enabled = self.doc.active_layer().adjustment_enabled;
            if ui.checkbox(&mut enabled, "Enabled").changed() {
                self.record_before_labeled("Layer: adjustment enable");
                self.doc.active_layer_mut().adjustment_enabled = enabled;
            }
        });
        let mut changed = false;
        match &mut spec {
            EffectSpec::BrightnessContrast {
                brightness,
                contrast,
            } => {
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(egui::Slider::new(brightness, -1.0..=1.0).text("Brightness"))
                    .changed();
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(egui::Slider::new(contrast, -1.0..=1.0).text("Contrast"))
                    .changed();
            }
            EffectSpec::Levels {
                black,
                white,
                gamma,
            } => {
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(egui::Slider::new(black, 0.0..=1.0).text("Black"))
                    .changed();
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(egui::Slider::new(white, 0.0..=1.0).text("White"))
                    .changed();
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(egui::Slider::new(gamma, 0.1..=10.0).text("Gamma"))
                    .changed();
            }
            EffectSpec::Threshold { level } => {
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(egui::Slider::new(level, 0.0..=1.0).text("Threshold"))
                    .changed();
            }
            EffectSpec::HueSaturation {
                hue,
                saturation,
                lightness,
            } => {
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(egui::Slider::new(hue, -180.0..=180.0).text("Hue"))
                    .changed();
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(egui::Slider::new(saturation, -1.0..=1.0).text("Saturation"))
                    .changed();
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(egui::Slider::new(lightness, -1.0..=1.0).text("Lightness"))
                    .changed();
            }
            EffectSpec::Exposure { amount } => {
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(egui::Slider::new(amount, -5.0..=5.0).text("Exposure"))
                    .changed();
            }
            EffectSpec::Curves { points } => {
                for (index, point) in points.iter_mut().enumerate() {
                    crate::theme::note_slider(ui.ctx());
                    changed |= ui
                        .add(egui::Slider::new(point, 0..=255).text(format!("Curve {index}")))
                        .changed();
                }
            }
            _ => {}
        }
        if changed {
            if !self.adjustment_edit {
                self.record_before_labeled("Layer: adjustment parameters");
                self.adjustment_edit = true;
            }
            self.doc.active_layer_mut().adjustment = Some(spec);
        } else if !ui.input(|input| input.pointer.primary_down()) {
            self.adjustment_edit = false;
        }
    }

    fn layer_properties_section(&mut self, ui: &mut egui::Ui) {
        crate::theme::jp_heading(ui, "PROPERTIES", "特性");
        let (name, is_group) = {
            let layer = self.doc.active_layer();
            (layer.name.clone(), layer.is_group())
        };
        if is_group {
            ui.colored_label(
                egui::Color32::from_rgb(255, 180, 60),
                format!("{name} (group)"),
            );
            ui.label("Bitmap tools and effects are disabled for groups.");
        } else {
            ui.label(name);
        }

        let mut opacity = self.doc.active_layer().opacity;
        crate::theme::note_slider(ui.ctx());
        let response = ui.add(
            egui::Slider::new(&mut opacity, 0.0..=1.0)
                .text("Opacity")
                .fixed_decimals(2),
        );
        if response.changed() {
            if !self.opacity_edit {
                self.record_before_labeled("Layer: opacity");
                self.opacity_edit = true;
            }
            self.set_active_layer_opacity(opacity);
        }
        if !response.dragged() {
            self.opacity_edit = false;
        }

        let mut blend = self.doc.active_layer().blend_mode;
        let before = blend;
        egui::ComboBox::from_id_salt("vpaint_layer_blend")
            .selected_text(blend.label())
            .show_ui(ui, |ui| {
                for mode in BlendMode::ALL {
                    crate::theme::selectable_value(ui, &mut blend, mode, mode.label());
                }
            });
        if blend != before {
            self.record_before_labeled("Layer: blend mode");
            self.set_active_layer_blend(blend);
        }
    }

    fn history_section(&mut self, ui: &mut egui::Ui) {
        if !self.window_design.uses_floating_panels() {
            crate::theme::jp_heading(ui, "HISTORY", "履歴");
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.history.can_undo(),
                    crate::theme::CornerButton::new("Undo"),
                )
                .on_hover_text(
                    self.history
                        .undo_label()
                        .map_or("Undo (Ctrl+Z)", |label| label),
                )
                .clicked()
            {
                self.undo();
            }
            if ui
                .add_enabled(
                    self.history.can_redo(),
                    crate::theme::CornerButton::new("Redo"),
                )
                .on_hover_text(
                    self.history
                        .redo_label()
                        .map_or("Redo (Ctrl+Shift+Z)", |label| label),
                )
                .clicked()
            {
                self.redo();
            }
        });
        ui.label(
            egui::RichText::new(format!(
                "Memory: {}",
                crate::app::history_memory_text(
                    self.history.memory_usage(),
                    self.history.memory_limit(),
                )
            ))
            .monospace(),
        );
        let compressed = self.history.compressed_count();
        ui.label(egui::RichText::new(crate::app::history_compressed_text(compressed)).monospace());
        if !self.history.can_undo() && !self.history.can_redo() {
            ui.label("(no history)");
            return;
        }

        // Undo-Liste: neueste zuerst; Klick macht entsprechend viele Schritte.
        ui.label("Undo (newest first):");
        let undo_labels: Vec<String> = self.history.undo_labels().map(str::to_owned).collect();
        if undo_labels.is_empty() {
            ui.label("(empty)");
        }
        let mut undo_steps = None;
        egui::ScrollArea::vertical()
            .id_salt("vpaint_history_undo")
            .max_height(120.0)
            .show(ui, |ui| {
                for (index, label) in undo_labels.iter().enumerate() {
                    if crate::theme::selectable(ui, false, label.as_str())
                        .on_hover_text(format!(
                            "{} step(s) undone",
                            crate::app::undo_steps_for_entry(index)
                        ))
                        .clicked()
                    {
                        undo_steps = Some(crate::app::undo_steps_for_entry(index));
                    }
                }
            });
        if let Some(steps) = undo_steps {
            self.jump_history_undo(steps);
        }

        ui.separator();
        ui.label("Redo:");
        let redo_labels: Vec<String> = self.history.redo_labels().map(str::to_owned).collect();
        if redo_labels.is_empty() {
            ui.label("(empty)");
        }
        let mut redo_steps = None;
        egui::ScrollArea::vertical()
            .id_salt("vpaint_history_redo")
            .max_height(120.0)
            .show(ui, |ui| {
                for (index, label) in redo_labels.iter().enumerate() {
                    if crate::theme::selectable(ui, false, label.as_str())
                        .on_hover_text(format!(
                            "{} step(s) to redo",
                            crate::app::redo_steps_for_entry(index)
                        ))
                        .clicked()
                    {
                        redo_steps = Some(crate::app::redo_steps_for_entry(index));
                    }
                }
            });
        if let Some(steps) = redo_steps {
            self.jump_history_redo(steps);
        }
    }

    fn target_color(&self, target: crate::color_ui::ColorTarget) -> Rgba8 {
        match target {
            crate::color_ui::ColorTarget::Primary => self.color,
            crate::color_ui::ColorTarget::Secondary => self.color2,
        }
    }

    fn set_target_color(&mut self, target: crate::color_ui::ColorTarget, color: Rgba8) {
        match target {
            crate::color_ui::ColorTarget::Primary => self.color = color,
            crate::color_ui::ColorTarget::Secondary => self.color2 = color,
        }
    }

    fn color_section(&mut self, ui: &mut egui::Ui) {
        if !self.window_design.uses_floating_panels() {
            crate::theme::jp_heading(ui, "COLOR", "色");
        }
        ui.horizontal(|ui| {
            ui.label("Picker for:");
            ui.radio_value(
                &mut self.color_target,
                crate::color_ui::ColorTarget::Primary,
                "Primary",
            );
            ui.radio_value(
                &mut self.color_target,
                crate::color_ui::ColorTarget::Secondary,
                "Secondary",
            );
        });
        ui.horizontal(|ui| {
            ui.label("Primary:");
            let mut rgb = [self.color.r, self.color.g, self.color.b];
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                self.color = Rgba8::new(rgb[0], rgb[1], rgb[2], self.color.a);
            }
            let mut alpha = u32::from(self.color.a);
            crate::theme::note_slider(ui.ctx());
            if ui
                .add(egui::Slider::new(&mut alpha, 0..=255).text("Alpha"))
                .changed()
            {
                self.color = self.color.with_alpha(alpha as u8);
            }
        });
        ui.horizontal(|ui| {
            ui.label("Secondary:");
            let mut rgb = [self.color2.r, self.color2.g, self.color2.b];
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                self.color2 = Rgba8::new(rgb[0], rgb[1], rgb[2], self.color2.a);
            }
            let mut alpha = u32::from(self.color2.a);
            crate::theme::note_slider(ui.ctx());
            if ui
                .add(egui::Slider::new(&mut alpha, 0..=255).text("Alpha"))
                .changed()
            {
                self.color2 = self.color2.with_alpha(alpha as u8);
            }
        });

        let target = self.color_target;
        let target_color = self.target_color(target);
        let alpha = target_color.a;

        // HSV sliders for the chosen target color.
        let mut hsv = crate::color_ui::rgb_to_hsv(target_color);
        let mut hsv_changed = false;
        crate::theme::note_slider(ui.ctx());
        hsv_changed |= ui
            .add(
                egui::Slider::new(&mut hsv.h, 0.0..=360.0)
                    .text("H")
                    .suffix("°")
                    .fixed_decimals(0),
            )
            .changed();
        let mut saturation = hsv.s * 100.0;
        crate::theme::note_slider(ui.ctx());
        if ui
            .add(
                egui::Slider::new(&mut saturation, 0.0..=100.0)
                    .text("S")
                    .fixed_decimals(0),
            )
            .changed()
        {
            hsv.s = saturation / 100.0;
            hsv_changed = true;
        }
        let mut value = hsv.v * 100.0;
        crate::theme::note_slider(ui.ctx());
        if ui
            .add(
                egui::Slider::new(&mut value, 0.0..=100.0)
                    .text("V")
                    .fixed_decimals(0),
            )
            .changed()
        {
            hsv.v = value / 100.0;
            hsv_changed = true;
        }
        if hsv_changed {
            self.set_target_color(target, crate::color_ui::hsv_to_rgb(hsv, alpha));
        }

        // Hex field: invalid input changes nothing.
        ui.horizontal(|ui| {
            ui.label("Hex:");
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.color_hex_input)
                    .desired_width(90.0)
                    .hint_text("#RRGGBB"),
            );
            if response.changed() {
                if let Some(parsed) = crate::color_ui::parse_hex(&self.color_hex_input) {
                    self.color_hex_invalid = false;
                    self.set_target_color(target, parsed.with_alpha(alpha));
                } else {
                    self.color_hex_invalid = true;
                }
            }
            if self.color_hex_invalid {
                ui.colored_label(egui::Color32::from_rgb(230, 120, 90), "invalid (unchanged)");
            } else if !response.has_focus() {
                let expected = crate::color_ui::format_hex(self.target_color(target));
                if self.color_hex_input != expected {
                    self.color_hex_input = expected;
                    self.color_hex_invalid = false;
                }
            }
        });

        // default palette: click = primary, right-click/Ctrl/Shift = secondary.
        ui.label("Palette (click = primary, right-click/Ctrl = secondary):");
        for row in crate::color_ui::PALETTE.chunks(12) {
            ui.horizontal(|ui| {
                for color in row {
                    let response = ui
                        .add(
                            egui::Button::new(" ")
                                .fill(egui::Color32::from_rgba_unmultiplied(
                                    color.r, color.g, color.b, color.a,
                                ))
                                .stroke(egui::Stroke::NONE)
                                .min_size(egui::vec2(20.0, 20.0)),
                        )
                        .on_hover_text(crate::color_ui::format_hex(*color));
                    let modifier =
                        ui.input(|i| i.modifiers.ctrl || i.modifiers.command || i.modifiers.shift);
                    if response.secondary_clicked() || (response.clicked() && modifier) {
                        self.color2 = color.with_alpha(self.color2.a);
                    } else if response.clicked() {
                        self.color = color.with_alpha(self.color.a);
                    }
                }
            });
        }

        let selected = self.target_color(self.color_target);
        ui.label(
            egui::RichText::new(format!(
                "{}: {} · RGBA {},{},{},{}",
                self.color_target.label(),
                crate::color_ui::format_hex(selected),
                selected.r,
                selected.g,
                selected.b,
                selected.a
            ))
            .monospace(),
        );
    }

    fn gradient_section(&mut self, ui: &mut egui::Ui) {
        egui::ComboBox::from_id_salt("vpaint_gradient_kind")
            .selected_text(crate::app::gradient_kind_label(self.gradient_kind))
            .show_ui(ui, |ui| {
                for kind in GradientKind::ALL {
                    crate::theme::selectable_value(
                        ui,
                        &mut self.gradient_kind,
                        kind,
                        crate::app::gradient_kind_label(kind),
                    );
                }
            });
        ui.label("Start color = current primary color, end color = second color.");
        ui.horizontal(|ui| {
            ui.label("Second color:");
            let mut rgb = [self.color2.r, self.color2.g, self.color2.b];
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                let alpha = self.color2.a;
                self.color2 = vpaint_core::Rgba8::new(rgb[0], rgb[1], rgb[2], alpha);
            }
            let mut alpha = u32::from(self.color2.a);
            crate::theme::note_slider(ui.ctx());
            if ui
                .add(egui::Slider::new(&mut alpha, 0..=255).text("Alpha"))
                .changed()
            {
                self.color2 = self.color2.with_alpha(alpha as u8);
            }
        });
        if !crate::app::can_paint_bitmap_layer(self.doc.layers(), &self.active_path()) {
            ui.label("Group active: gradient only works on bitmap layers.");
        }
    }

    fn recolor_section(&mut self, ui: &mut egui::Ui) {
        crate::theme::note_slider(ui.ctx());
        if ui
            .add(egui::Slider::new(&mut self.recolor_tolerance, 0..=255).text("Tolerance"))
            .changed()
        {
            self.refresh_recolor_preview();
        }
        ui.horizontal(|ui| {
            ui.label("Target color:");
            match self.recolor_target {
                Some(color) => {
                    let mut rgb = [color.r, color.g, color.b];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        self.recolor_target =
                            Some(vpaint_core::Rgba8::new(rgb[0], rgb[1], rgb[2], color.a));
                        self.refresh_recolor_preview();
                    }
                    ui.label(
                        egui::RichText::new(format!(
                            "RGBA({},{},{},{})",
                            color.r, color.g, color.b, color.a
                        ))
                        .monospace(),
                    );
                }
                None => {
                    ui.label("(not sampled yet — click on the layer)");
                }
            }
        });
        ui.label(
            "Click samples the target color, dragging replaces matching pixels with the primary color (alpha stays).",
        );
        if !crate::app::can_paint_bitmap_layer(self.doc.layers(), &self.active_path()) {
            ui.label("Group active: replace color only works on bitmap layers.");
        }
    }

    fn brush_section(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Preset:");
            egui::ComboBox::from_id_salt("brush_presets")
                .selected_text(self.brush_preset_name.clone())
                .show_ui(ui, |ui| {
                    for (index, preset) in self.brush_presets.clone().iter().enumerate() {
                        if crate::theme::selectable(ui, false, &preset.name).clicked() {
                            self.apply_brush_preset(index);
                        }
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.brush_preset_name)
                    .hint_text("Preset name")
                    .char_limit(32),
            );
            if crate::theme::small_button(ui, "Save preset").clicked() {
                self.save_brush_preset();
            }
        });
        crate::theme::note_slider(ui.ctx());
        ui.add(
            egui::Slider::new(&mut self.brush.radius, 1.0..=128.0)
                .text("Radius")
                .logarithmic(true)
                .fixed_decimals(1),
        );
        crate::theme::note_slider(ui.ctx());
        ui.add(
            egui::Slider::new(&mut self.brush.hardness, 0.0..=1.0)
                .text("Hardness")
                .fixed_decimals(2),
        );
        crate::theme::note_slider(ui.ctx());
        ui.add(
            egui::Slider::new(&mut self.brush.opacity, 0.01..=1.0)
                .text("Opacity")
                .fixed_decimals(2),
        );
        crate::theme::note_slider(ui.ctx());
        ui.add(
            egui::Slider::new(&mut self.brush.spacing, 0.01..=10.0)
                .text("Spacing")
                .fixed_decimals(2),
        );
        crate::theme::note_slider(ui.ctx());
        ui.add(
            egui::Slider::new(&mut self.brush.flow, 0.01..=1.0)
                .text("Flow")
                .fixed_decimals(2),
        );
        ui.checkbox(&mut self.brush.airbrush, "Airbrush");
        ui.checkbox(&mut self.brush.dynamics_size, "Dynamics: size by speed");
        ui.checkbox(
            &mut self.brush.dynamics_opacity,
            "Dynamics: opacity by speed",
        );
        if crate::theme::small_button(ui, "Reset").clicked() {
            self.apply_brush_preset(0);
        }
    }

    fn shape_section(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.shape_style, ShapeStyle::Filled, "Filled");
            ui.radio_value(&mut self.shape_style, ShapeStyle::Outline, "Outline");
        });
        crate::theme::note_slider(ui.ctx());
        ui.add(
            egui::Slider::new(&mut self.shape_stroke_width, 1.0..=64.0)
                .text("Outline width")
                .fixed_decimals(1),
        );
        ui.label("Outline width applies to rectangle, ellipse, freeform, and curve. Lines use it as width.");
        ui.label("While drawing or floating: F = Filled, O = Outline. Enter commits; Esc cancels. Handles move/scale/rotate.");
        ui.label("Line Outline is a hollow 1 px capsule border inside the selected line width; very thick ellipse/line outlines stay empty instead of becoming filled.");
        if self.tool == Tool::RoundedRect {
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.shape_corner_radius, 0.0..=64.0)
                    .text("Corner radius")
                    .fixed_decimals(0),
            );
        }

        if self.tool == Tool::CurveShape {
            ui.separator();
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.curve_bend, -2.0..=2.0)
                    .text("Curvature")
                    .step_by(0.01)
                    .fixed_decimals(2),
            );
            ui.label(
                "0 = straight; positive/negative values bend toward the respective normal side.",
            );
        }

        if self.tool == Tool::FreeformShape {
            ui.separator();
            ui.label(format!(
                "Freeform: {} point(s) — click adds, double-click/Enter closes.",
                self.freeform_points.len()
            ));
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        self.freeform_points.len() >= 3,
                        crate::theme::CornerButton::new("Close (Enter)"),
                    )
                    .clicked()
                {
                    self.close_freeform_shape();
                }
                if ui
                    .add_enabled(
                        !self.freeform_points.is_empty(),
                        crate::theme::CornerButton::new("Discard (Esc)"),
                    )
                    .clicked()
                {
                    self.discard_freeform_shape();
                }
            });
        }
    }

    fn selection_section(&mut self, ui: &mut egui::Ui) {
        ui.label("Selection mode:");
        let mut mode = self.selection_mode;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
            for candidate in vpaint_core::SelectionCombineMode::ALL {
                let selected = mode == candidate;
                let response = crate::theme::selectable(
                    ui,
                    selected,
                    crate::selection_ui::combine_label(candidate),
                )
                .on_hover_text(match candidate {
                    vpaint_core::SelectionCombineMode::Replace => {
                        "Replace the old selection with the new shape"
                    }
                    vpaint_core::SelectionCombineMode::Add => {
                        "Add new shape to the old selection (Shift)"
                    }
                    vpaint_core::SelectionCombineMode::Subtract => {
                        "Subtract new shape from the old selection (Alt)"
                    }
                    vpaint_core::SelectionCombineMode::Intersect => {
                        "Keep only the overlap (Shift+Alt)"
                    }
                    vpaint_core::SelectionCombineMode::Xor => {
                        "Exclude overlap (Ctrl); old selection inside the new one is removed"
                    }
                });
                if response.clicked() {
                    mode = candidate;
                }
            }
        });
        if mode != self.selection_mode {
            self.selection_mode = mode;
            self.status = format!(
                "Selection mode: {}",
                crate::selection_ui::combine_label(mode)
            );
        }
        ui.label("Shift = add · Alt = subtract · Shift+Alt = intersect · Ctrl = XOR");

        match self.doc.selection().and_then(|sel| sel.bounds()) {
            Some(bounds) => ui.label(format!(
                "{}×{} at ({}, {})",
                bounds.width, bounds.height, bounds.x, bounds.y
            )),
            None => ui.label("No selection"),
        };
        if ui
            .add_enabled(
                self.doc.selection().is_some(),
                crate::theme::CornerButton::new("Deselect (Esc)"),
            )
            .clicked()
        {
            self.deselect();
        }
        if ui
            .add_enabled(
                self.doc.selection().is_some(),
                crate::theme::CornerButton::new("Blur…"),
            )
            .clicked()
        {
            self.open_feather_dialog();
        }

        ui.separator();
        ui.label("Content-aware fill");
        crate::theme::note_slider(ui.ctx());
        ui.add(
            egui::Slider::new(&mut self.content_fill_options.sample_radius, 1..=256)
                .text("Sample radius"),
        );
        crate::theme::note_slider(ui.ctx());
        ui.add(
            egui::Slider::new(&mut self.content_fill_options.patch_size, 1..=32).text("Patch size"),
        );
        ui.add(egui::DragValue::new(&mut self.content_fill_options.seed).prefix("Seed "));
        crate::theme::note_slider(ui.ctx());
        ui.add(egui::Slider::new(&mut self.content_fill_options.blend, 0.0..=1.0).text("Blend"));
        if ui
            .add_enabled(
                self.doc.selection().is_some(),
                crate::theme::CornerButton::new("Fill from surroundings"),
            )
            .clicked()
        {
            self.apply_content_aware_fill();
        }

        if self.tool == Tool::MagicWand {
            ui.separator();
            let old_tolerance = self.magic_wand_tolerance;
            let old_contiguous = self.magic_wand_contiguous;
            crate::theme::note_slider(ui.ctx());
            ui.add(
                egui::Slider::new(&mut self.magic_wand_tolerance, 0..=255)
                    .text("Tolerance")
                    .integer(),
            );
            ui.checkbox(&mut self.magic_wand_contiguous, "Contiguous");
            if self.magic_wand_tolerance != old_tolerance
                || self.magic_wand_contiguous != old_contiguous
            {
                self.refresh_magic_wand_preview();
            }
        }
    }

    // ----------------------------------------------------------- Statusbar

    pub(crate) fn timeline(&mut self, ctx: &egui::Context) {
        if !self.show_timeline {
            return;
        }
        egui::TopBottomPanel::bottom("vpaint_timeline")
            .resizable(true)
            .default_height(100.0)
            .show(ctx, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for index in 0..self.animation_frames.len() {
                        if crate::theme::selectable(
                            ui,
                            index == self.animation_index,
                            format!("Frame {}", index + 1),
                        )
                        .clicked()
                        {
                            self.switch_animation_frame(index);
                        }
                    }
                    if crate::theme::small_button(ui, "+ Add").clicked() {
                        self.add_animation_frame();
                    }
                    if crate::theme::small_button(ui, "Duplicate").clicked() {
                        self.duplicate_animation_frame();
                    }
                    if ui
                        .add_enabled(
                            self.animation_frames.len() > 1,
                            crate::theme::CornerButton::new("Delete").small(),
                        )
                        .clicked()
                    {
                        self.delete_animation_frame();
                    }
                });
                ui.horizontal(|ui| {
                    crate::theme::note_slider(ui.ctx());
                    ui.add(egui::Slider::new(&mut self.animation_fps, 1..=60).text("FPS"));
                    let delay = &mut self.animation_frames[self.animation_index].delay_ms;
                    ui.add(
                        egui::DragValue::new(delay)
                            .range(10..=10_000)
                            .prefix("Delay ms "),
                    );
                    ui.checkbox(&mut self.animation_looped, "Loop");
                    crate::theme::note_slider(ui.ctx());
                    if ui.checkbox(&mut self.onion_skin, "Onion skin").changed() {
                        self.gpu_dirty = true;
                    }
                    if ui
                        .add(
                            egui::Slider::new(&mut self.onion_opacity, 0.0..=1.0)
                                .text("Onion opacity"),
                        )
                        .changed()
                    {
                        self.gpu_dirty = true;
                    }
                    let label = if self.animation_playing {
                        "Pause"
                    } else {
                        "Play"
                    };
                    if crate::theme::button(ui, label).clicked() {
                        self.animation_playing = !self.animation_playing;
                        self.animation_last_tick = std::time::Instant::now();
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.animation_export_path)
                            .hint_text("animation.gif / animation.webp"),
                    );
                    if crate::theme::button(ui, "Export animation").clicked() {
                        self.export_animation();
                    }
                });
            });
    }

    pub(crate) fn tick_visualizer(&mut self, ctx: &egui::Context) {
        let bars = self.visualizer.sanitized().bars as usize;
        self.audio.sync(self.visualizer.enabled, bars);
        if self.audio.is_running() {
            let raw = self.audio.raw_bands();
            self.visualizer_bands = crate::visualizer::smooth_bands(
                &self.visualizer_bands,
                &raw,
                self.visualizer.smoothing,
            );
        } else if self.visualizer_bands.len() != bars
            || self.visualizer_bands.iter().any(|band| *band != 0.0)
        {
            self.visualizer_bands.clear();
            self.visualizer_bands.resize(bars, 0.0);
        }
        let listening = if self.visualizer.enabled {
            self.audio.device().and_then(|device| {
                let prefix = "Listening: ";
                let same = self.visualizer_status.starts_with(prefix)
                    && &self.visualizer_status[prefix.len()..] == device;
                if same {
                    Some(None)
                } else {
                    Some(Some(format!("{prefix}{device}")))
                }
            })
        } else {
            None
        };
        if let Some(Some(text)) = listening {
            self.visualizer_status = text;
        } else if listening.is_none() {
            let status = if !self.visualizer.enabled {
                "Off"
            } else if let Some(error) = self.audio.error() {
                error
            } else {
                "Starting output monitor…"
            };
            if self.visualizer_status != status {
                self.visualizer_status = status.to_owned();
            }
        }
        if self.visualizer.enabled {
            // The strip has to move with the audio. 33 ms is one frame at ~30 fps.
            // Theme, font and the slider walk stay skipped unless their inputs changed.
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
    }

    pub(crate) fn visualizer_strip(&mut self, ctx: &egui::Context) {
        let settings = self.visualizer.sanitized();
        if settings.strip_height() == 0.0 {
            return;
        }
        let accent = self.accent_color();
        let theme = self.theme;
        let bands = self.visualizer_bands.clone();
        egui::TopBottomPanel::bottom("vpaint_visualizer")
            .exact_height(settings.height)
            .show_separator_line(false)
            .frame(crate::theme::surface_frame(&ctx.style(), theme))
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                paint_visualizer(ui.painter(), rect, &settings, &bands, accent, theme);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if crate::theme::small_button(ui, "Visualizer")
                        .on_hover_text("Audio visualizer settings")
                        .clicked()
                    {
                        self.show_visualizer_dialog = true;
                    }
                });
            });
    }

    fn visualizer_dialog(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut cancel = false;
        egui::Window::new("Audio Visualizer")
            .id(egui::Id::new("vpaint_visualizer_dialog"))
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label("Output monitor only. The microphone is never opened.");
                let mut enabled = self.visualizer.enabled;
                if ui
                    .checkbox(&mut enabled, "Enable")
                    .on_hover_text(
                        "Show the strip above the status bar and listen to the default output.",
                    )
                    .changed()
                {
                    self.visualizer.enabled = enabled;
                    if enabled {
                        self.audio.retry_now();
                    }
                    self.settings_dirty = true;
                }
                ui.label(&self.visualizer_status);
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Start")
                        .on_hover_text("Enable and retry the output monitor.")
                        .clicked()
                    {
                        self.visualizer.enabled = true;
                        self.audio.retry_now();
                        self.settings_dirty = true;
                    }
                    if crate::theme::button(ui, "Stop")
                        .on_hover_text("Hide the strip and stop parec.")
                        .clicked()
                    {
                        self.visualizer.enabled = false;
                        self.audio.stop();
                        self.settings_dirty = true;
                    }
                });
                ui.separator();
                let mut bars = self.visualizer.bars.clamp(24, 48);
                crate::theme::note_slider(ui.ctx());
                if ui
                    .add(egui::Slider::new(&mut bars, 24..=48).text("Bars"))
                    .changed()
                {
                    self.visualizer.bars = bars;
                    self.settings_dirty = true;
                }
                if ui
                    .add(
                        egui::Slider::new(&mut self.visualizer.height, 28.0..=120.0)
                            .text("Height")
                            .fixed_decimals(0),
                    )
                    .changed()
                {
                    self.settings_dirty = true;
                }
                if ui
                    .add(
                        egui::Slider::new(&mut self.visualizer.sensitivity, 0.2..=4.0)
                            .text("Sensitivity")
                            .fixed_decimals(2),
                    )
                    .changed()
                {
                    self.settings_dirty = true;
                }
                if ui
                    .add(
                        egui::Slider::new(&mut self.visualizer.smoothing, 0.0..=0.95)
                            .text("Smoothing")
                            .fixed_decimals(2),
                    )
                    .changed()
                {
                    self.settings_dirty = true;
                }
                ui.horizontal(|ui| {
                    ui.label("Style:");
                    for style in crate::visualizer::VisualizerStyle::ALL {
                        if crate::theme::selectable(
                            ui,
                            self.visualizer.style == style,
                            style.label(),
                        )
                        .clicked()
                        {
                            self.visualizer.style = style;
                            self.settings_dirty = true;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Color:");
                    for mode in crate::visualizer::VisualizerColorMode::ALL {
                        let response = crate::theme::selectable(
                            ui,
                            self.visualizer.color_mode == mode,
                            mode.label(),
                        )
                        .on_hover_text(mode.description());
                        if response.clicked() {
                            self.visualizer.color_mode = mode;
                            self.settings_dirty = true;
                        }
                    }
                });
                ui.weak(self.visualizer.color_mode.description());
                crate::theme::note_slider(ui.ctx());
                if self.visualizer.color_mode != crate::visualizer::VisualizerColorMode::Accent {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(self.visualizer.color_mode.gradient_start_label());
                        if ui
                            .color_edit_button_srgb(&mut self.visualizer.custom_color)
                            .on_hover_text(if self.visualizer.color_mode.is_gradient() {
                                "Start color of the gradient"
                            } else {
                                "Visualizer color"
                            })
                            .changed()
                        {
                            self.settings_dirty = true;
                        }
                        if self.visualizer.color_mode.is_gradient() {
                            ui.label(self.visualizer.color_mode.gradient_end_label());
                            if ui
                                .color_edit_button_srgb(&mut self.visualizer.gradient_end)
                                .on_hover_text("End color of the gradient")
                                .changed()
                            {
                                self.settings_dirty = true;
                            }
                        }
                    });
                }
                if ui.checkbox(&mut self.visualizer.mirror, "Mirror").changed() {
                    self.settings_dirty = true;
                }
                if ui
                    .add(
                        egui::Slider::new(&mut self.visualizer.background, 0.0..=1.0)
                            .text("Background")
                            .fixed_decimals(2),
                    )
                    .on_hover_text("0 is transparent, 1 is the panel color.")
                    .changed()
                {
                    self.settings_dirty = true;
                }
                ui.separator();
                let preview = if self.audio.is_running() {
                    self.visualizer_bands.clone()
                } else {
                    demo_bands(self.visualizer.bars as usize)
                };
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 48.0),
                    egui::Sense::hover(),
                );
                paint_visualizer(
                    ui.painter(),
                    rect,
                    &self.visualizer.sanitized(),
                    &preview,
                    self.accent_color(),
                    self.theme,
                );
                ui.label(if self.audio.is_running() {
                    "Live preview"
                } else {
                    "Demo preview until audio starts"
                });
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                if crate::theme::button(ui, "Reset")
                    .on_hover_text("Restore defaults and stop listening.")
                    .clicked()
                {
                    self.visualizer = crate::visualizer::VisualizerSettings::default();
                    self.audio.stop();
                    self.audio.retry_now();
                    self.settings_dirty = true;
                }
            });
        if cancel || !open {
            self.show_visualizer_dialog = false;
        }
        self.visualizer = self.visualizer.sanitized();
    }

    /// Dismissible, non-modal startup banner for an available git update.
    pub(crate) fn update_notice_banner(&mut self, ctx: &egui::Context) {
        let Some(message) = self.update_notice.clone() else {
            return;
        };
        let mut dismiss = false;
        let mut install = false;
        egui::Area::new(egui::Id::new("vpaint_update_notice"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 76.0))
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_max_width(760.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(message).strong());
                        if self.update_can_install
                            && crate::theme::small_button(ui, "Update").clicked()
                        {
                            install = true;
                        }
                        if crate::theme::small_button(ui, "Dismiss").clicked() {
                            dismiss = true;
                        }
                    });
                });
            });
        if install {
            self.start_update_install(ctx);
        }
        if dismiss {
            self.update_notice = None;
            self.update_can_install = false;
        }
    }

    pub(crate) fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("vpaint_status")
            .show_separator_line(false)
            .frame(crate::theme::surface_frame(&ctx.style(), self.theme))
            .show(ctx, |ui| {
                if self.theme == crate::settings::Theme::Sakura {
                    let rect = ui.max_rect();
                    ui.painter().hline(
                        rect.x_range(),
                        rect.top() + 0.5,
                        egui::Stroke::new(1.5_f32, self.accent_color()),
                    );
                }
                // Let the status items wrap to a new line instead of overlapping
                // the right-aligned GPU backend text on narrow windows.
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("{}×{}", self.doc.width(), self.doc.height()));
                    ui.separator();
                    let (dpi_x, dpi_y) = self.doc.dpi();
                    ui.label(crate::app::format_dpi(dpi_x, dpi_y));
                    ui.separator();
                    ui.label(format!("Zoom {:.0} %", self.zoom * 100.0));
                    ui.separator();
                    match self.cursor_doc {
                        Some(p) => ui.label(format!("({}, {})", p.x, p.y)),
                        None => ui.label("(–, –)"),
                    };
                    ui.separator();
                    ui.label(self.tool.label());
                    ui.separator();
                    ui.label(format!(
                        "{} layers ({} top-level)",
                        self.doc.total_layer_count(),
                        self.doc.layers().len()
                    ));
                    ui.separator();
                    ui.label(format!(
                        "Undo {} · Redo {}",
                        self.history.undo_len(),
                        if self.history.can_redo() {
                            "✓"
                        } else {
                            "–"
                        }
                    ));
                    ui.separator();
                    if self.dirty {
                        let dot = match self.theme {
                            crate::settings::Theme::Sakura => crate::theme::YAMABUKI,
                            _ => egui::Color32::from_rgb(255, 180, 60),
                        };
                        ui.colored_label(dot, "● unsaved");
                    }
                    match &self.path {
                        Some(path) => {
                            ui.label(path.display().to_string());
                        }
                        None => {
                            ui.label("not saved");
                        }
                    }
                    ui.separator();
                    ui.label(self.gpu.backend_info());
                });
                if let Some(error) = &self.error {
                    ui.colored_label(egui::Color32::from_rgb(255, 110, 110), format!("⚠ {error}"));
                } else {
                    ui.label(&self.status);
                }
            });
    }

    // ------------------------------------------------------------ Dialoge

    /// Generic live-preview plugin dialog. ABI v2 parameters are rendered
    /// according to their declared kind; v1 parameters are floats.
    fn plugin_dialog_window(&mut self, ctx: &egui::Context) {
        let Some(index) = self.plugin_dialog else {
            return;
        };
        let Some(effect) = self.plugin_host.effects().get(index).cloned() else {
            self.plugin_dialog = None;
            self.plugin_preview.clear();
            return;
        };
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        let mut reset = false;
        egui::Window::new(format!("Plugin: {}", effect.name))
            .id(egui::Id::new("vpaint_plugin_dialog"))
            .collapsible(false)
            .movable(true)
            .resizable(true)
            .default_pos(egui::pos2(80.0, 80.0))
            .pivot(egui::Align2::LEFT_TOP)
            .default_size(egui::vec2(440.0, 640.0))
            .min_size(egui::vec2(360.0, 220.0))
            .scroll([true, true])
            .open(&mut window_open)
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(format!(
                    "Plugin: {} — effect: {}",
                    effect.plugin, effect.name
                ));
                if effect.preview_composite {
                    ui.label("Preview: all visible layers (wallpaper/document composite).");
                    ui.label("Apply targets the active bitmap layer only.");
                } else {
                    ui.label(format!(
                        "Target: active layer {} of {}",
                        self.doc.active_index() + 1,
                        self.doc.layers().len()
                    ));
                }
                if self.doc.selection().is_some() && !effect.preview_composite {
                    ui.label("Selection active: preview and Apply are masked.");
                } else if !effect.preview_composite {
                    ui.label("Without a selection the whole layer is edited.");
                }
                if effect.preview_only {
                    ui.label("This plugin is preview-only; it does not modify the image.");
                }
                ui.separator();
                for (param_index, param) in effect.params.iter().enumerate() {
                    let mut value = self
                        .plugin_params
                        .get(param_index)
                        .copied()
                        .unwrap_or(param.default_value);
                    let changed = match &param.kind {
                        crate::plugins::PluginParamKind::Bool => {
                            let mut checked = value >= 0.5;
                            let changed = ui.checkbox(&mut checked, &param.name).changed();
                            if changed {
                                value = if checked { 1.0 } else { 0.0 };
                            }
                            changed
                        }
                        crate::plugins::PluginParamKind::Choice(labels) => {
                            let mut selected = value.round().max(0.0) as usize;
                            selected = selected.min(labels.len().saturating_sub(1));
                            let mut changed = false;
                            egui::ComboBox::from_id_salt(("vpaint_plugin_param", index, param_index))
                                .selected_text(
                                    labels
                                        .get(selected)
                                        .map(String::as_str)
                                        .unwrap_or("?"),
                                )
                                .show_ui(ui, |ui| {
                                    for (choice_index, label) in labels.iter().enumerate() {
                                        if ui
                                            .selectable_label(choice_index == selected, label)
                                            .clicked()
                                        {
                                            selected = choice_index;
                                            changed = true;
                                        }
                                    }
                                });
                            if changed {
                                value = selected as f32;
                            }
                            changed
                        }
                        crate::plugins::PluginParamKind::Color => {
                            let packed = value.round().max(0.0) as u32;
                            let mut rgb = [
                                ((packed >> 16) & 0xff) as u8,
                                ((packed >> 8) & 0xff) as u8,
                                (packed & 0xff) as u8,
                            ];
                            let changed = ui
                                .horizontal(|ui| {
                                    ui.label(&param.name);
                                    ui.color_edit_button_srgb(&mut rgb).changed()
                                })
                                .inner;
                            if changed {
                                value = (((rgb[0] as u32) << 16)
                                    | ((rgb[1] as u32) << 8)
                                    | rgb[2] as u32) as f32;
                            }
                            changed
                        }
                        crate::plugins::PluginParamKind::Int => {
                            crate::theme::note_slider(ui.ctx());
                            ui.add(
                                egui::Slider::new(&mut value, param.min..=param.max)
                                    .text(&param.name)
                                    .step_by(f64::from(param.step))
                                    .fixed_decimals(0),
                            )
                            .changed()
                        }
                        crate::plugins::PluginParamKind::Float => {
                            crate::theme::note_slider(ui.ctx());
                            ui.add(
                                egui::Slider::new(&mut value, param.min..=param.max)
                                    .text(&param.name)
                                    .step_by(f64::from(param.step))
                                    .fixed_decimals(2),
                            )
                            .changed()
                        }
                    };
                    if changed && let Some(slot) = self.plugin_params.get_mut(param_index) {
                        *slot = value;
                    }
                }
                if effect.params.is_empty() {
                    ui.label("This effect has no parameters.");
                }
                ui.separator();
                if effect.preview_composite || effect.preview_only {
                    ui.label("Live preview is shown on the main canvas at the document aspect ratio, zoom and pan. Close this window to restore the original view.");
                    if let Some(error) = self.plugin_preview.error() {
                        ui.colored_label(egui::Color32::from_rgb(255, 110, 110), format!("⚠ {error}"));
                    }
                } else {
                    let preview_base = self.doc.active_layer().surface.clone();
                    let preview_selection = self.doc.selection().cloned();
                    let preview = self.plugin_preview.texture(
                        ui.ctx(), &preview_base, preview_selection.as_ref(), &effect, &self.plugin_params,
                    );
                    if let Some((texture, (width, height))) = preview {
                        let texture_size = egui::vec2(width as f32, height as f32);
                        let max_size = egui::vec2(500.0, 300.0);
                        let scale = (max_size.x / texture_size.x).min(max_size.y / texture_size.y).min(1.0);
                        ui.add(egui::Image::new((texture, texture_size * scale)));
                        ui.label(format!("Live preview: {width}×{height} (CPU)"));
                    } else {
                        ui.label("Live preview not available.");
                    }
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        reset = true;
                    }
                    if !effect.preview_only && crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if reset {
            self.reset_plugin_params();
        }
        if apply {
            self.plugin_dialog = None;
            self.plugin_preview.clear();
            let params = self.plugin_params.clone();
            self.apply_plugin_effect(index, &params);
        } else if cancel || !window_open {
            self.plugin_dialog = None;
            self.plugin_preview.clear();
        }
    }

    pub(crate) fn show_windows(&mut self, ctx: &egui::Context) {
        if let Some(kind) = self.dialog {
            self.path_dialog(ctx, kind);
        }
        if self.show_pdf_dialog {
            self.pdf_options_dialog(ctx);
        }
        if self.show_print_dialog {
            self.print_dialog_window(ctx);
        }
        if self.show_scanner_dialog {
            self.scanner_dialog(ctx);
        }
        if self.show_settings_dialog {
            self.settings_dialog(ctx);
        }
        self.show_scribble_dialog(ctx);
        self.show_ai_colorize_dialog(ctx);
        if self.show_visualizer_dialog {
            self.visualizer_dialog(ctx);
        }
        if self.show_new_dialog {
            self.new_document_dialog(ctx);
        }
        if self.show_batch_dialog {
            self.batch_dialog(ctx);
        }
        self.show_effect_dialogs(ctx);
        if self.plugin_dialog.is_some() {
            self.plugin_dialog_window(ctx);
        }
        if self.show_gmic_dialog {
            self.gmic_dialog(ctx);
        }
        if self.show_resize_dialog {
            self.resize_dialog(ctx);
        }
        if self.show_ai_upscale_dialog {
            self.ai_upscale_dialog(ctx);
        }
        if self.show_ai_denoise_dialog {
            self.ai_denoise_dialog(ctx);
        }
        if self.show_ai_sharpen_dialog {
            self.ai_sharpen_dialog(ctx);
        }
        if self.show_ai_eraser_dialog {
            self.ai_eraser_dialog(ctx);
        }
        if self.show_ai_matte_dialog {
            self.ai_matte_dialog(ctx);
        }
        if self.show_ai_models_dialog {
            self.ai_models_dialog(ctx);
        }
        if self.show_feather_dialog {
            self.feather_dialog(ctx);
        }
        if self.show_selection_transform_dialog {
            self.selection_transform_dialog(ctx);
        }
        if self.pending_paste.is_some() {
            self.paste_canvas_dialog(ctx);
        }
        if self.show_canvas_size_dialog {
            self.canvas_size_dialog(ctx);
        }
        if self.show_rotate_dialog {
            self.rotate_dialog(ctx);
        }
        if self.show_layer_transform_dialog {
            self.layer_transform_dialog(ctx);
        }
        if self.show_layer_properties_dialog {
            self.layer_properties_dialog(ctx);
        }
        if self.show_image_info_dialog {
            self.image_info_dialog(ctx);
        }
        if self.show_text_dialog {
            self.text_dialog(ctx);
        }
        if self.pending.is_some() {
            self.confirm_dialog(ctx);
        }
        if self.show_about {
            self.about_window(ctx);
        }
        if self.show_shortcuts {
            self.shortcuts_window(ctx);
        }
    }

    fn paste_canvas_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_paste.as_ref() else {
            return;
        };
        let expand_width = self.doc.width().max(
            (pending.at.x.max(0) as u64 + pending.image.width as u64).min(u32::MAX as u64) as u32,
        );
        let expand_height = self.doc.height().max(
            (pending.at.y.max(0) as u64 + pending.image.height as u64).min(u32::MAX as u64) as u32,
        );
        let mut window_open = true;
        let mut choice = None;
        egui::Window::new("Paste — Canvas Size")
            .id(egui::Id::new("vpaint_paste_canvas_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(460.0);
                ui.label(format!(
                    "The clipboard image is {}×{}; the document is {}×{}.",
                    pending.image.width,
                    pending.image.height,
                    self.doc.width(),
                    self.doc.height()
                ));
                ui.label(format!(
                    "Expand Canvas grows to {expand_width}×{expand_height}. Keep Canvas clips at the current bounds."
                ));
                if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    choice = Some(PasteCanvasChoice::Expand);
                }
                if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
                    choice = Some(PasteCanvasChoice::Cancel);
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Expand Canvas").clicked() {
                        choice = Some(PasteCanvasChoice::Expand);
                    }
                    if crate::theme::button(ui, "Keep Canvas (clip)").clicked() {
                        choice = Some(PasteCanvasChoice::Keep);
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        choice = Some(PasteCanvasChoice::Cancel);
                    }
                });
            });
        if !window_open && choice.is_none() {
            choice = Some(PasteCanvasChoice::Cancel);
        }
        if let Some(choice) = choice {
            self.resolve_paste_canvas(choice);
        }
    }

    fn layer_properties_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Layer Properties")
            .id(egui::Id::new("vpaint_layer_properties_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(440.0);
                ui.label(format!(
                    "Path: {}",
                    crate::app::format_active_path(&self.layer_properties.path)
                ));
                ui.horizontal(|ui| {
                    ui.label("Name:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.layer_properties.name)
                            .desired_width(260.0)
                            .char_limit(128),
                    );
                    ui.label(format!(
                        "{}/128",
                        self.layer_properties.name.chars().count()
                    ));
                });
                let valid_name = self.layer_properties.sanitized_name().is_some();
                if !valid_name {
                    ui.colored_label(
                        egui::Color32::from_rgb(230, 120, 90),
                        "Name must not be empty.",
                    );
                }
                ui.checkbox(&mut self.layer_properties.visible, "Visible");
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.layer_properties.opacity, 0.0..=1.0)
                        .text("Opacity")
                        .fixed_decimals(2),
                );
                ui.horizontal(|ui| {
                    ui.label("Blend mode:");
                    egui::ComboBox::from_id_salt("vpaint_layer_properties_blend")
                        .selected_text(self.layer_properties.blend.label())
                        .show_ui(ui, |ui| {
                            for mode in BlendMode::ALL {
                                crate::theme::selectable_value(
                                    ui,
                                    &mut self.layer_properties.blend,
                                    mode,
                                    mode.label(),
                                );
                            }
                        });
                });
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(valid_name, crate::theme::CornerButton::new("Apply"))
                        .clicked()
                    {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            let state = self.layer_properties.clone();
            self.apply_layer_properties(
                &state.path,
                &state.name,
                state.visible,
                state.opacity,
                state.blend,
            );
            self.show_layer_properties_dialog = false;
        } else if cancel || !window_open {
            self.show_layer_properties_dialog = false;
        }
    }

    fn image_info_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut close = false;
        egui::Window::new("Image Information")
            .id(egui::Id::new("vpaint_image_info_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                egui::Grid::new("vpaint_image_info_grid")
                    .num_columns(2)
                    .spacing([18.0, 4.0])
                    .show(ui, |ui| {
                        for (label, value) in
                            crate::app::image_info_rows(&self.doc, self.gpu.backend_info())
                        {
                            ui.label(label);
                            ui.label(egui::RichText::new(value).monospace());
                            ui.end_row();
                        }
                    });
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
                if crate::theme::button(ui, "Close").clicked() {
                    close = true;
                }
            });
        if close || !window_open {
            self.show_image_info_dialog = false;
        }
    }

    fn settings_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut ok = false;
        let mut cancel = false;
        egui::Window::new("Settings")
            .id(egui::Id::new("vpaint_settings_dialog"))
            .collapsible(false)
            .resizable(true)
            .min_size(egui::vec2(240.0, 160.0))
            .default_size(egui::vec2(520.0, 700.0))
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(220.0);
                egui::ScrollArea::both()
                    .id_salt("vpaint_settings_dialog_scroll")
                    .auto_shrink([false, false])
                    .max_height((ctx.screen_rect().height() * 0.7).max(300.0))
                    .show(ui, |ui| {
                        let mut limit = self.undo_limit.clamp(1, 256) as u32;
                        ui.horizontal(|ui| {
                            ui.label("Undo-Limit:");
                            crate::theme::note_slider(ui.ctx());
                            if ui
                                .add(egui::Slider::new(&mut limit, 1..=256).text("Steps"))
                                .changed()
                            {
                                self.undo_limit = limit as usize;
                                self.history.set_limit(self.undo_limit);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Undo memory:");
                            let mut memory = self.undo_memory_mb.clamp(64, 8192);
                            crate::theme::note_slider(ui.ctx());
                            if ui
                                .add(egui::Slider::new(&mut memory, 64..=8192).text("MiB"))
                                .changed()
                            {
                                self.undo_memory_mb = memory;
                                self.history
                                    .set_memory_limit(crate::app::undo_memory_limit_bytes(memory));
                            }
                        });
                        ui.separator();
                        self.window_design_selector(ui, "vpaint_window_design_dialog");
                        if crate::theme::button(ui, "Audio Visualizer…")
                            .on_hover_text("CAVA-style output monitor, above the status bar.")
                            .clicked()
                        {
                            self.show_visualizer_dialog = true;
                        }
                        ui.horizontal(|ui| {
                            ui.label("Theme:");
                            egui::ComboBox::from_id_salt("vpaint_theme")
                                .selected_text(self.theme.label())
                                .show_ui(ui, |ui| {
                                    for theme in crate::settings::Theme::ALL {
                                        crate::theme::selectable_value(
                                            ui,
                                            &mut self.theme,
                                            theme,
                                            theme.label(),
                                        );
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label("Theme color:");
                            let mut rgb = self.theme_accent;
                            if ui.color_edit_button_srgb(&mut rgb).changed() {
                                self.theme_accent = rgb;
                            }
                            if crate::theme::button(ui, "Sakura")
                                .on_hover_text("Reset theme color to Sakura rose")
                                .clicked()
                            {
                                self.theme_accent = crate::settings::DEFAULT_THEME_ACCENT;
                            }
                        });
                        self.font_selector(ui, "vpaint_font");
                        self.vector_zoom_content(ui, "dialog");
                        self.selection_fill_transparency_slider(ui);
                        ui.separator();
                        self.radial_settings_section(ui, "dialog");
                        ui.separator();
                        self.color_management_section(ui, "dialog");
                        ui.separator();
                        self.tool_settings_section(ui);
                        ui.separator();
                        ui.checkbox(&mut self.checkerboard, "Show transparency as checkerboard");
                        crate::theme::note_slider(ui.ctx());
                        ui.add_enabled(
                            self.checkerboard,
                            egui::Slider::new(&mut self.checker_size, 4..=64).text("Cell size"),
                        );
                        ui.label(
                    "The cell size scales with zoom; the area outside the canvas stays unchanged.",
                );
                        ui.separator();
                        ui.checkbox(&mut self.show_grid, "Show document grid");
                        crate::theme::note_slider(ui.ctx());
                        ui.add_enabled(
                            self.show_grid,
                            egui::Slider::new(&mut self.grid_size, 4..=256).text("Grid spacing"),
                        );
                        ui.label(
                    "Grid lines in document grid (scales with zoom, anchored at the image origin).",
                );
                        ui.checkbox(&mut self.show_rulers, "Show rulers at top/left");
                        ui.separator();
                        ui.label("GPU backend:");
                        ui.label(egui::RichText::new(self.gpu.backend.clone()).monospace());
                        if let Some(error) = &self.gpu.error {
                            ui.colored_label(egui::Color32::from_rgb(230, 120, 90), error);
                        }
                        ui.label("Changes are applied immediately and saved automatically.");
                        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                            cancel = true;
                        }
                        ui.horizontal(|ui| {
                            if crate::theme::button(ui, "Reset").clicked() {
                                let (
                                    limit,
                                    checkerboard,
                                    checker_size,
                                    show_grid,
                                    grid_size,
                                    show_rulers,
                                    undo_memory_mb,
                                ) = crate::app::reset_settings_values();
                                self.theme = crate::settings::Theme::Sakura;
                                self.theme_accent = crate::settings::DEFAULT_THEME_ACCENT;
                                self.set_vector_zoom(
                                    false,
                                    crate::settings::VectorZoomMode::Smooth,
                                );
                                self.selection_fill_transparency =
                                    crate::settings::DEFAULT_SELECTION_FILL_TRANSPARENCY;
                                self.undo_limit = limit;
                                self.checkerboard = checkerboard;
                                self.checker_size = checker_size;
                                self.show_grid = show_grid;
                                self.grid_size = grid_size;
                                self.show_rulers = show_rulers;
                                self.undo_memory_mb = undo_memory_mb;
                                self.history.set_limit(limit);
                                self.history
                                    .set_memory_limit(crate::app::undo_memory_limit_bytes(
                                        undo_memory_mb,
                                    ));
                            }
                            if crate::theme::button(ui, "OK").clicked() {
                                ok = true;
                            }
                        });
                    });
            });

        if ok || cancel || !window_open {
            self.show_settings_dialog = false;
        }
    }

    fn pdf_options_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut export = false;
        let mut cancel = false;
        egui::Window::new("PDF export")
            .id(egui::Id::new("vpaint_pdf_export_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(440.0);
                match &self.pdf_path {
                    Some(path) => ui.label(format!("Target: {}", path.display())),
                    None => ui.label("No target path chosen."),
                };
                ui.add_space(4.0);
                ui.label("Page size:");
                ui.horizontal(|ui| {
                    for page in [
                        vpaint_io::PdfPageSize::A4,
                        vpaint_io::PdfPageSize::Letter,
                        vpaint_io::PdfPageSize::ImageSize,
                    ] {
                        ui.radio_value(&mut self.pdf_page, page, crate::app::pdf_page_label(page));
                    }
                });
                let image_size = self.pdf_page == vpaint_io::PdfPageSize::ImageSize;
                crate::theme::note_slider(ui.ctx());
                ui.add_enabled(
                    !image_size,
                    egui::Slider::new(&mut self.pdf_margin, 0.0..=crate::app::MAX_PDF_MARGIN_PT)
                        .text("Margin")
                        .suffix(" pt")
                        .fixed_decimals(0),
                )
                .changed();
                if image_size {
                    ui.label("Image size: page = image size (1 px = 1 pt), no margin.");
                } else {
                    ui.label("The image is fitted proportionally into the page, white background.");
                }
                ui.label("Visible layers are merged; alpha over white.");
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            crate::app::pdf_export_ready(self.pdf_path.as_deref(), &self.doc),
                            crate::theme::CornerButton::new("Export"),
                        )
                        .clicked()
                    {
                        export = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if export {
            if let Some(path) = self.pdf_path.clone() {
                self.show_pdf_dialog = false;
                self.pdf_path = None;
                self.export_pdf_to(&path, self.pdf_page, self.pdf_margin);
            }
        } else if cancel || !window_open {
            self.show_pdf_dialog = false;
            self.pdf_path = None;
        }
    }

    /// Always-visible bar of folders recently opened in vkpaint.
    /// Returns the clicked folder when one was chosen.
    pub(crate) fn recent_folder_bar(&self, ui: &mut egui::Ui) -> Option<std::path::PathBuf> {
        let dirs: Vec<std::path::PathBuf> = self
            .recent_dirs
            .iter()
            .filter(|dir| dir.is_dir())
            .take(crate::settings::MAX_RECENT_DIRS)
            .cloned()
            .collect();
        let mut picked = None;
        ui.label(
            egui::RichText::new("Recent folders")
                .strong()
                .size(14.0)
                .color(ui.visuals().selection.stroke.color),
        );
        if dirs.is_empty() {
            ui.weak("(no vkpaint folders yet)");
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(10.0, 6.0);
            for dir in dirs {
                let home = crate::app::home_dir();
                let display = match dir.strip_prefix(&home) {
                    Ok(relative) if relative.as_os_str().is_empty() => "~".to_owned(),
                    Ok(relative) => format!("~/{}", relative.display()),
                    Err(_) => dir.display().to_string(),
                };
                let label = format!("📁 {}", crate::picker::truncate_name(&display, 48));
                let response =
                    crate::theme::button(ui, label).on_hover_text(dir.display().to_string());
                if response.clicked() {
                    picked = Some(dir.clone());
                }
            }
        });
        picked
    }

    fn path_dialog(&mut self, ctx: &egui::Context, kind: FileDialog) {
        if kind.shows_image_wizard() {
            self.image_picker_dialog(ctx, kind);
            return;
        }
        let mut window_open = true;
        let mut submit = false;
        let mut cancel = false;
        let mut navigate: Option<std::path::PathBuf> = None;
        let mut double_clicked: Option<(std::path::PathBuf, bool)> = None;
        let mut clicked_name: Option<String> = None;
        let mut reload = false;
        let entries = self.browser_entries.clone();
        let dir = self.browser_dir.clone();
        let error = self.browser_error.clone();
        egui::Window::new(kind.title())
            .id(egui::Id::new("vpaint_path_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(580.0);
                ui.label(kind.hint());
                if matches!(kind, FileDialog::SaveAs | FileDialog::Export) {
                    let formats: &[crate::app::SaveFormat] = if kind == FileDialog::SaveAs {
                        &crate::app::SaveFormat::SAVE_ALL
                    } else {
                        &crate::app::SaveFormat::EXPORT
                    };
                    let current = crate::app::SaveFormat::from_filename(&self.browser_filename);
                    let mut chosen = None;
                    ui.horizontal(|ui| {
                        ui.label("Format:");
                        egui::ComboBox::from_id_salt("vpaint_save_format")
                            .selected_text(current.label())
                            .show_ui(ui, |ui| {
                                for format in formats {
                                    if crate::theme::selectable(
                                        ui,
                                        current == *format,
                                        format.label(),
                                    )
                                    .clicked()
                                    {
                                        chosen = Some(*format);
                                    }
                                }
                            });
                    });
                    if let Some(format) = chosen {
                        self.browser_filename =
                            crate::app::save_filename_with_format(&self.browser_filename, format);
                    }
                }
                ui.horizontal(|ui| {
                    if ui.button("..").on_hover_text("Parent directory").clicked()
                        && let Some(parent) = crate::app::browser_parent_dir(&dir)
                    {
                        navigate = Some(parent);
                    }
                    if crate::theme::button(ui, "Home").clicked() {
                        navigate = Some(crate::app::home_dir());
                    }
                    if crate::theme::button(ui, "Refresh").clicked() {
                        reload = true;
                    }
                    let folder = dir.display().to_string();
                    let chars = (ui.available_width() / 7.0).floor().clamp(16.0, 96.0) as usize;
                    ui.label(format!(
                        "Folder: {}",
                        crate::picker::truncate_name(&folder, chars)
                    ))
                    .on_hover_text(&folder);
                });
                if let Some(error) = &error {
                    ui.colored_label(egui::Color32::from_rgb(255, 110, 110), format!("⚠ {error}"));
                }
                if let Some(path) = self.recent_folder_bar(ui) {
                    navigate = Some(path);
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("vpaint_file_browser")
                    .max_height(220.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if entries.is_empty() {
                            ui.label("(no matching entries)");
                        }
                        for entry in &entries {
                            let label = if entry.is_dir {
                                format!("📁 {}", entry.name)
                            } else {
                                format!("📄 {}", entry.name)
                            };
                            let selected = !entry.is_dir && self.browser_filename == entry.name;
                            let response = crate::theme::selectable(
                                ui,
                                selected,
                                crate::picker::truncate_name(&label, 72),
                            )
                            .on_hover_text(&label);
                            if response.double_clicked() {
                                double_clicked = Some((dir.join(&entry.name), entry.is_dir));
                            } else if response.clicked() {
                                clicked_name = Some(entry.name.clone());
                            }
                        }
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("File name:");
                    let response = ui.add_sized(
                        [440.0, 22.0],
                        egui::TextEdit::singleline(&mut self.browser_filename)
                            .hint_text("filename.png"),
                    );
                    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        submit = true;
                    }
                });
                let target = crate::app::browser_target_path(&dir, self.browser_filename.trim())
                    .display()
                    .to_string();
                let chars = (ui.available_width() / 7.0).floor().clamp(24.0, 96.0) as usize;
                ui.label(format!(
                    "Target: {}",
                    crate::picker::truncate_name(&target, chars)
                ))
                .on_hover_text(&target);
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "OK").clicked() {
                        submit = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if reload {
            self.refresh_browser(kind);
        }
        if let Some(path) = navigate {
            self.browser_navigate(path, kind);
        }
        if let Some(name) = clicked_name {
            self.browser_filename = name;
        }
        if let Some((path, is_dir)) = double_clicked {
            if is_dir {
                self.browser_navigate(path, kind);
            } else {
                self.browser_filename = crate::app::browser_file_name(&path);
                submit = true;
            }
        }
        if submit {
            self.browser_submit(kind);
        } else if cancel || !window_open {
            self.dialog = None;
        }
    }

    fn print_dialog_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut print = false;
        let mut preview = false;
        let mut cancel = false;
        egui::Window::new("Print")
            .id(egui::Id::new("vpaint_print_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(360.0);
                ui.label("Prints via lp (CUPS). Without lp please use \"Export as PDF…\".");
                ui.horizontal(|ui| {
                    ui.label("Page size:");
                    let mut page = self.print_state.page;
                    for candidate in [
                        vpaint_io::PdfPageSize::A4,
                        vpaint_io::PdfPageSize::Letter,
                        vpaint_io::PdfPageSize::ImageSize,
                    ] {
                        crate::theme::selectable_value(
                            ui,
                            &mut page,
                            candidate,
                            crate::app::pdf_page_label(candidate),
                        );
                    }
                    self.print_state.page = page;
                });
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(
                        &mut self.print_state.margin,
                        crate::app::MIN_PRINT_MARGIN_PT..=crate::app::MAX_PRINT_MARGIN_PT,
                    )
                    .text("Margin (pt)")
                    .fixed_decimals(0),
                )
                .changed();
                ui.horizontal(|ui| {
                    ui.label("Copies:");
                    ui.add(
                        egui::DragValue::new(&mut self.print_state.copies)
                            .range(crate::app::MIN_PRINT_COPIES..=crate::app::MAX_PRINT_COPIES)
                            .speed(1.0),
                    );
                });
                self.print_state = self.print_state.sanitized();
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Print").clicked() {
                        print = true;
                    }
                    if crate::theme::button(ui, "PDF preview").clicked() {
                        preview = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if print {
            self.show_print_dialog = false;
            self.print_document(
                self.print_state.page,
                self.print_state.margin,
                self.print_state.copies,
            );
        } else if preview {
            self.preview_print_pdf(self.print_state.page, self.print_state.margin);
        } else if cancel || !window_open {
            self.show_print_dialog = false;
        }
    }

    fn batch_dialog(&mut self, ctx: &egui::Context) {
        let mut open = true;
        let mut run = false;
        egui::Window::new("Batch folder")
            .id(egui::Id::new("vpaint_batch_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_min_width(460.0);
                ui.label("Apply one effect to every supported image in a folder.");
                ui.horizontal(|ui| {
                    ui.label("Input folder:");
                    ui.add(egui::TextEdit::singleline(&mut self.batch_input));
                });
                ui.horizontal(|ui| {
                    ui.label("Output folder:");
                    ui.add(egui::TextEdit::singleline(&mut self.batch_output));
                });
                ui.horizontal(|ui| {
                    ui.label("Effect:");
                    egui::ComboBox::from_id_salt("batch_effect")
                        .selected_text(
                            [
                                "Brightness/Contrast",
                                "Exposure",
                                "Gaussian Blur",
                                "Hue/Saturation",
                            ][self.batch_effect],
                        )
                        .show_ui(ui, |ui| {
                            for (index, label) in [
                                "Brightness/Contrast",
                                "Exposure",
                                "Gaussian Blur",
                                "Hue/Saturation",
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                crate::theme::selectable_value(
                                    ui,
                                    &mut self.batch_effect,
                                    index,
                                    label,
                                );
                            }
                        });
                });
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.batch_amount, -5.0..=64.0).text("Effect amount"),
                );
                ui.horizontal(|ui| {
                    ui.label("Output:");
                    egui::ComboBox::from_id_salt("batch_format")
                        .selected_text(self.batch_format.clone())
                        .show_ui(ui, |ui| {
                            for format in ["png", "jpg", "webp"] {
                                crate::theme::selectable_value(
                                    ui,
                                    &mut self.batch_format,
                                    format.to_owned(),
                                    format,
                                );
                            }
                        });
                    ui.label("Suffix:");
                    ui.add(egui::TextEdit::singleline(&mut self.batch_suffix).char_limit(32));
                });
                ui.add(
                    egui::DragValue::new(&mut self.batch_resize_width)
                        .range(0..=vpaint_io::MAX_IMAGE_DIMENSION)
                        .prefix("Resize width (0 = original) "),
                );
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Run batch").clicked() {
                        run = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        self.show_batch_dialog = false;
                    }
                });
            });
        if run {
            self.run_batch();
        } else if !open {
            self.show_batch_dialog = false;
        }
    }

    fn new_document_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut create = false;
        let mut cancel = false;
        egui::Window::new("New document")
            .id(egui::Id::new("vpaint_new_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(320.0);
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    ui.add(
                        egui::DragValue::new(&mut self.new_width)
                            .range(1..=16384)
                            .speed(1.0),
                    );
                    ui.label("Height:");
                    ui.add(
                        egui::DragValue::new(&mut self.new_height)
                            .range(1..=16384)
                            .speed(1.0),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("DPI X:");
                    ui.add(
                        egui::DragValue::new(&mut self.new_dpi_x)
                            .range(1.0..=1000.0)
                            .speed(1.0),
                    );
                    ui.label("DPI Y:");
                    ui.add(
                        egui::DragValue::new(&mut self.new_dpi_y)
                            .range(1.0..=1000.0)
                            .speed(1.0),
                    );
                });
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "1280×800").clicked() {
                        self.new_width = 1280;
                        self.new_height = 800;
                    }
                    if crate::theme::button(ui, "1920×1080").clicked() {
                        self.new_width = 1920;
                        self.new_height = 1080;
                    }
                    if crate::theme::button(ui, "800×600").clicked() {
                        self.new_width = 800;
                        self.new_height = 600;
                    }
                });
                ui.label("Background: white");
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Create").clicked() {
                        create = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if create {
            self.show_new_dialog = false;
            self.new_document_with_dpi(
                self.new_width,
                self.new_height,
                self.new_dpi_x,
                self.new_dpi_y,
            );
        } else if cancel || !window_open {
            self.show_new_dialog = false;
        }
    }

    /// “Resize image…” dialog: width/height, aspect-ratio lock, filter.
    fn gmic_dialog(&mut self, ctx: &egui::Context) {
        let mut run = false;
        let mut open = true;
        egui::Window::new("G'MIC external filter")
            .id(egui::Id::new("vpaint_gmic_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_min_width(460.0);
                ui.label("Optional external G'MIC process (separate GPL project; not linked).");
                ui.horizontal(|ui| {
                    ui.label("Executable:");
                    ui.add(egui::TextEdit::singleline(&mut self.gmic_path).hint_text("gmic"));
                });
                ui.horizontal(|ui| {
                    ui.label("Command:");
                    ui.add(egui::TextEdit::singleline(&mut self.gmic_command).hint_text("blur 2"));
                });
                ui.label("The active layer is exchanged through temporary PNG files. One undo step on success.");
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Run external filter").clicked() {
                        run = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        self.show_gmic_dialog = false;
                    }
                });
            });
        if run {
            self.run_gmic();
        } else if !open {
            self.show_gmic_dialog = false;
        }
    }

    fn resize_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Scale image")
            .id(egui::Id::new("vpaint_resize_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.label(format!(
                    "Current: {}×{}",
                    self.doc.width(),
                    self.doc.height()
                ));

                let max = vpaint_io::MAX_IMAGE_DIMENSION;
                let mut width = self.resize_state.width;
                let mut height = self.resize_state.height;
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    let width_response =
                        ui.add(egui::DragValue::new(&mut width).range(1..=max).speed(1.0));
                    ui.label("Height:");
                    let height_response =
                        ui.add(egui::DragValue::new(&mut height).range(1..=max).speed(1.0));
                    if width_response.changed() && !height_response.changed() {
                        self.resize_state.width_changed(width);
                    } else if height_response.changed() && !width_response.changed() {
                        self.resize_state.height_changed(height);
                    } else {
                        self.resize_state.width = width;
                        self.resize_state.height = height;
                    }
                });

                let mut keep_aspect = self.resize_state.keep_aspect;
                if ui.checkbox(&mut keep_aspect, "Keep aspect ratio").changed() {
                    self.resize_state.set_keep_aspect(keep_aspect);
                }

                ui.horizontal(|ui| {
                    ui.label("Filter:");
                    ui.radio_value(
                        &mut self.resize_state.filter,
                        ResampleFilter::Nearest,
                        ResampleFilter::Nearest.label(),
                    );
                    ui.radio_value(
                        &mut self.resize_state.filter,
                        ResampleFilter::Bilinear,
                        ResampleFilter::Bilinear.label(),
                    );
                });

                ui.horizontal(|ui| {
                    ui.label("DPI X:");
                    ui.add(
                        egui::DragValue::new(&mut self.resize_state.dpi_x)
                            .range(1.0..=1000.0)
                            .speed(1.0),
                    );
                    ui.label("DPI Y:");
                    ui.add(
                        egui::DragValue::new(&mut self.resize_state.dpi_y)
                            .range(1.0..=1000.0)
                            .speed(1.0),
                    );
                });
                ui.label(format!(
                    "Target: {}×{}{}",
                    self.resize_state.width,
                    self.resize_state.height,
                    if self.resize_state.keep_aspect {
                        " · aspect ratio locked"
                    } else {
                        ""
                    }
                ));
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Original size").clicked() {
                        let (dpi_x, dpi_y) = self.doc.dpi();
                        self.resize_state = ResizeDialogState::with_dpi(
                            self.doc.width(),
                            self.doc.height(),
                            dpi_x,
                            dpi_y,
                        );
                    }
                    if crate::theme::button(ui, "Scale").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_resize_dialog = false;
            match self.resize_state.request() {
                Some((width, height, filter, dpi_x, dpi_y)) => {
                    self.resize_image_to_with_dpi(width, height, filter, dpi_x, dpi_y)
                }
                None => self.error = Some("Scale image: invalid size.".to_owned()),
            }
        } else if cancel || !window_open {
            self.show_resize_dialog = false;
        }
    }

    /// “Feather selection” dialog (feather, radius 0..=64).
    fn feather_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Blur selection")
            .id(egui::Id::new("vpaint_feather_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.label("Blurs the edge of the current selection (Gaussian).");
                crate::theme::note_slider(ui.ctx());
                let radius_changed = ui
                    .add(
                        egui::Slider::new(
                            &mut self.feather_radius,
                            0.0..=crate::selection_ui::MAX_FEATHER_RADIUS,
                        )
                        .text("Radius")
                        .fixed_decimals(1),
                    )
                    .changed();
                if radius_changed {
                    self.preview_feather_selection();
                }
                ui.label("Radius 0 = unchanged (no undo step).");
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.feather_radius = crate::selection_ui::DEFAULT_FEATHER_RADIUS;
                        self.preview_feather_selection();
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_feather_dialog = false;
            self.feather_selection();
        } else if cancel || !window_open {
            self.show_feather_dialog = false;
            self.cancel_selection_preview();
        }
    }

    /// “Canvas size” dialog: width/height, 3×3 anchor, info, apply.
    fn canvas_size_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Canvas Size")
            .id(egui::Id::new("vpaint_canvas_size_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(400.0);
                ui.label(format!(
                    "Current image: {}×{}",
                    self.doc.width(),
                    self.doc.height()
                ));

                let max = vpaint_io::MAX_IMAGE_DIMENSION;
                ui.horizontal(|ui| {
                    ui.label("Width:");
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.canvas_size_state.width)
                                .range(1..=max)
                                .speed(1.0),
                        )
                        .changed()
                    {
                        self.canvas_size_state.width =
                            crate::app::CanvasSizeDialogState::clamp_dimension(
                                self.canvas_size_state.width,
                            );
                    }
                    ui.label("Height:");
                    if ui
                        .add(
                            egui::DragValue::new(&mut self.canvas_size_state.height)
                                .range(1..=max)
                                .speed(1.0),
                        )
                        .changed()
                    {
                        self.canvas_size_state.height =
                            crate::app::CanvasSizeDialogState::clamp_dimension(
                                self.canvas_size_state.height,
                            );
                    }
                });

                ui.add_space(4.0);
                ui.label("Anchor point (existing pixels stay here):");
                for row in crate::app::CANVAS_ANCHOR_GRID {
                    ui.horizontal(|ui| {
                        for anchor in row {
                            let selected = self.canvas_size_state.anchor == anchor;
                            let response = ui.add_sized(
                                [36.0, 28.0],
                                egui::SelectableLabel::new(selected, canvas_anchor_symbol(anchor)),
                            );
                            if response
                                .on_hover_text(crate::app::canvas_anchor_label(anchor))
                                .clicked()
                            {
                                self.canvas_size_state.anchor = anchor;
                            }
                        }
                    });
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Background color (new area):");
                    let mut rgb = [
                        self.canvas_size_state.fill.r,
                        self.canvas_size_state.fill.g,
                        self.canvas_size_state.fill.b,
                    ];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        let alpha = self.canvas_size_state.fill.a;
                        self.canvas_size_state.fill =
                            vpaint_core::Rgba8::new(rgb[0], rgb[1], rgb[2], alpha);
                    }
                    let mut alpha = u32::from(self.canvas_size_state.fill.a);
                    crate::theme::note_slider(ui.ctx());
                    if ui
                        .add(egui::Slider::new(&mut alpha, 0..=255).text("Alpha"))
                        .changed()
                    {
                        self.canvas_size_state.fill =
                            self.canvas_size_state.fill.with_alpha(alpha as u8);
                    }
                });
                ui.horizontal(|ui| {
                    if crate::theme::small_button(ui, "Transparent").clicked() {
                        self.canvas_size_state.fill = vpaint_core::Rgba8::TRANSPARENT;
                    }
                    if crate::theme::small_button(ui, "White").clicked() {
                        self.canvas_size_state.fill = vpaint_core::Rgba8::WHITE;
                    }
                    if crate::theme::small_button(ui, "Current color").clicked() {
                        self.canvas_size_state.fill = self.color;
                    }
                });

                let (new_width, new_height) =
                    (self.canvas_size_state.width, self.canvas_size_state.height);
                let (old_width, old_height) = (self.doc.width(), self.doc.height());
                ui.label(format!(
                    "New canvas area: {new_width}×{new_height} (anchor: {})",
                    crate::app::canvas_anchor_label(self.canvas_size_state.anchor)
                ));
                let grows = new_width > old_width || new_height > old_height;
                let shrinks = new_width < old_width || new_height < old_height;
                if grows && shrinks {
                    ui.label("Mixed: partly filled with the background color, partly clipped.");
                } else if grows {
                    if self.canvas_size_state.fill.a == 0 {
                        ui.label("New area is filled transparent.");
                    } else {
                        ui.label("New area is filled with the background color.");
                    }
                } else if shrinks {
                    ui.label("Pixels outside are clipped.");
                } else {
                    ui.label("Size unchanged.");
                }

                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Original size").clicked() {
                        self.canvas_size_state = crate::app::CanvasSizeDialogState::new(
                            self.doc.width(),
                            self.doc.height(),
                        );
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_canvas_size_dialog = false;
            match self.canvas_size_state.request() {
                Some((width, height, anchor, fill)) => {
                    self.resize_canvas_anchored(width, height, anchor, fill);
                }
                None => {
                    self.error = Some("Canvas size: invalid dimensions.".to_owned());
                }
            }
        } else if cancel || !window_open {
            self.show_canvas_size_dialog = false;
        }
    }

    /// “Rotate” dialog (free rotation, -180..=180 in 0.1° steps).
    fn layer_transform_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Rotate/scale layer")
            .id(egui::Id::new("vpaint_layer_transform_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(460.0);
                ui.label(format!(
                    "Active layer: {} ({}×{} document-wide)",
                    self.doc.active_layer().name,
                    self.doc.width(),
                    self.doc.height()
                ));
                ui.label(
                    "Rotates and scales only the active bitmap layer around its center;                      the document size stays, outside becomes transparent.",
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.layer_transform_angle, -180.0..=180.0)
                        .text("Angle")
                        .suffix("°")
                        .step_by(0.1)
                        .fixed_decimals(1),
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.layer_transform_scale, 0.1..=4.0)
                        .text("Scale")
                        .step_by(0.01)
                        .fixed_decimals(2),
                );
                ui.horizontal(|ui| {
                    for (label, angle) in [
                        ("−90°", -90.0_f32),
                        ("0°", 0.0),
                        ("+90°", 90.0),
                        ("180°", 180.0),
                    ] {
                        if crate::theme::small_button(ui, label).clicked() {
                            self.layer_transform_angle = angle;
                        }
                    }
                    if crate::theme::small_button(ui, "Scale 1").clicked() {
                        self.layer_transform_scale = 1.0;
                    }
                });
                let angle =
                    crate::app::sanitize_rotation_degrees(self.layer_transform_angle);
                let scale = crate::app::sanitize_layer_scale(self.layer_transform_scale);
                if crate::app::layer_transform_is_noop(angle, scale) {
                    ui.label("Neutral: no change (no undo step).");
                } else {
                    ui.label(format!(
                        "Effective: angle {angle:.1}°, scale {scale:.2} (one undo step)."
                    ));
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.layer_transform_angle = 0.0;
                        self.layer_transform_scale = 1.0;
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_layer_transform_dialog = false;
            self.apply_layer_transform(self.layer_transform_angle, self.layer_transform_scale);
        } else if cancel || !window_open {
            self.show_layer_transform_dialog = false;
        }
    }

    fn rotate_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Rotate")
            .id(egui::Id::new("vpaint_rotate_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(440.0);
                ui.label(format!(
                    "Current image: {}×{}",
                    self.doc.width(),
                    self.doc.height()
                ));
                ui.label(
                    "Rotates every layer clockwise. The canvas grows to the \
                     rotated bounds and the corners become transparent. Multiples of 90° \
                     stay pixel-exact.",
                );
                crate::theme::note_slider(ui.ctx());
                ui.add(
                    egui::Slider::new(&mut self.rotate_degrees, -180.0..=180.0)
                        .text("Angle")
                        .suffix("°")
                        .step_by(0.1)
                        .fixed_decimals(1),
                );
                ui.horizontal(|ui| {
                    for (label, angle) in [
                        ("−90°", -90.0_f32),
                        ("0°", 0.0),
                        ("+90°", 90.0),
                        ("180°", 180.0),
                    ] {
                        if crate::theme::small_button(ui, label).clicked() {
                            self.rotate_degrees = angle;
                        }
                    }
                });

                let degrees = crate::app::sanitize_rotation_degrees(self.rotate_degrees);
                let (new_width, new_height) =
                    vpaint_core::rotated_canvas_size(self.doc.width(), self.doc.height(), degrees);
                ui.label(format!("Expected canvas size: {new_width}×{new_height}"));
                if crate::app::rotation_is_noop(degrees) {
                    ui.label("0° = no change (no undo step).");
                }

                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        self.rotate_degrees = 0.0;
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });

        if apply {
            self.show_rotate_dialog = false;
            self.rotate_image_degrees(self.rotate_degrees);
        } else if cancel || !window_open {
            self.show_rotate_dialog = false;
        }
    }

    /// Text-tool dialog (multiline, size, color).
    fn selection_transform_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        let mut reset = false;
        let mut changed = false;
        egui::Window::new("Transform selection")
            .id(egui::Id::new("vpaint_selection_transform_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.label(
                    "Scales and rotates the active selection mask (soft edges are preserved).",
                );
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(
                        egui::Slider::new(
                            &mut self.selection_transform_state.scale_x_percent,
                            crate::app::SELECTION_TRANSFORM_MIN_PERCENT
                                ..=crate::app::SELECTION_TRANSFORM_MAX_PERCENT,
                        )
                        .text("Scale X (%)")
                        .step_by(1.0)
                        .fixed_decimals(0),
                    )
                    .changed();
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(
                        egui::Slider::new(
                            &mut self.selection_transform_state.scale_y_percent,
                            crate::app::SELECTION_TRANSFORM_MIN_PERCENT
                                ..=crate::app::SELECTION_TRANSFORM_MAX_PERCENT,
                        )
                        .text("Scale Y (%)")
                        .step_by(1.0)
                        .fixed_decimals(0),
                    )
                    .changed();
                crate::theme::note_slider(ui.ctx());
                changed |= ui
                    .add(
                        egui::Slider::new(
                            &mut self.selection_transform_state.angle_degrees,
                            crate::app::SELECTION_TRANSFORM_MIN_ANGLE
                                ..=crate::app::SELECTION_TRANSFORM_MAX_ANGLE,
                        )
                        .text("Rotation")
                        .suffix("°")
                        .step_by(1.0)
                        .fixed_decimals(0),
                    )
                    .changed();
                let state = self.selection_transform_state.sanitized();
                if state.is_identity() {
                    ui.label("100 % / 100 % / 0° = no change (no undo step).");
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        reset = true;
                    }
                    if crate::theme::button(ui, "Apply").clicked() {
                        apply = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if changed {
            self.preview_selection_transform();
        }
        if reset {
            self.selection_transform_state = crate::app::SelectionTransformDialogState::default();
            self.preview_selection_transform();
        }
        if apply {
            self.show_selection_transform_dialog = false;
            self.apply_selection_transform();
        } else if cancel || !window_open {
            self.show_selection_transform_dialog = false;
            self.cancel_selection_preview();
        }
    }

    fn scanner_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut scan = false;
        let mut cancel = false;
        egui::Window::new("Scanner")
            .id(egui::Id::new("vpaint_scanner_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(380.0);
                ui.label("Capture a scan via SANE (scanimage) and open it as a new tab.");
                ui.horizontal(|ui| {
                    ui.label("Resolution:");
                    egui::ComboBox::from_id_salt("vpaint_scan_dpi")
                        .selected_text(format!("{} dpi", self.scan_dpi))
                        .show_ui(ui, |ui| {
                            for dpi in crate::acquire::SCAN_DPI_OPTIONS {
                                crate::theme::selectable_value(
                                    ui,
                                    &mut self.scan_dpi,
                                    dpi,
                                    format!("{dpi} dpi"),
                                );
                            }
                        });
                });
                ui.label("Note: requires \"sane-utils\" (scanimage) and a configured scanner.");
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Scan").clicked() {
                        scan = true;
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if scan {
            self.acquire_scan();
        } else if cancel || !window_open {
            self.show_scanner_dialog = false;
        }
    }

    fn text_dialog(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        let mut apply = false;
        let mut cancel = false;
        let mut commit = false;
        let has_active_transform = self.paste_transform.is_some();
        egui::Window::new("Text")
            .id(egui::Id::new("vpaint_text_dialog"))
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .pivot(egui::Align2::CENTER_CENTER)
            .default_pos(ctx.screen_rect().center())
            .show(ctx, |ui| {
                ui.set_min_width(460.0);
                ui.label(format!(
                    "Position: ({}, {}) · layer {}",
                    self.text_position.x,
                    self.text_position.y,
                    self.doc.active_index() + 1
                ));
                if has_active_transform {
                    ui.colored_label(
                        egui::Color32::from_rgb(100, 180, 255),
                        "Editing active text — transform handles remain visible. Move/scale/rotate with handles, edit text below.",
                    );
                }
                let mut params_changed = false;
                ui.horizontal(|ui| {
                    ui.label("Font:");
                    let families = crate::text::system_families();
                    let family_response = egui::ComboBox::from_id_salt("vpaint_text_family")
                        .selected_text(self.text_params.family.clone())
                        .width(240.0)
                        .show_ui(ui, |ui| {
                            for family in &families {
                                crate::theme::selectable_value(
                                    ui,
                                    &mut self.text_params.family,
                                    family.clone(),
                                    family,
                                );
                            }
                        });
                    if family_response.response.changed() {
                        params_changed = true;
                    }
                    if !families
                        .iter()
                        .any(|family| family == &self.text_params.family)
                    {
                        ui.label("(Fallback: DejaVu Sans)");
                    }
                });
                ui.label("Text (Enter = new line, wraps at canvas width):");
                let text_response = ui.add(
                    egui::TextEdit::multiline(&mut self.text_params.text)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .hint_text("Enter text…"),
                );
                if text_response.changed() {
                    params_changed = true;
                }

                ui.horizontal(|ui| {
                    ui.label("Size:");
                    let size_response = ui.add(
                        egui::DragValue::new(&mut self.text_params.size)
                            .range(crate::text::MIN_TEXT_SIZE..=crate::text::MAX_TEXT_SIZE)
                            .speed(1.0),
                    );
                    if size_response.changed() {
                        params_changed = true;
                    }
                    ui.label("Color:");
                    let mut rgb = [
                        self.text_params.color.r,
                        self.text_params.color.g,
                        self.text_params.color.b,
                    ];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        let alpha = self.text_params.color.a;
                        self.text_params.color =
                            vpaint_core::Rgba8::new(rgb[0], rgb[1], rgb[2], alpha);
                        params_changed = true;
                    }
                    let mut alpha = u32::from(self.text_params.color.a);
                    crate::theme::note_slider(ui.ctx());
                    if ui
                        .add(egui::Slider::new(&mut alpha, 0..=255).text("Alpha"))
                        .changed()
                    {
                        self.text_params.color = self.text_params.color.with_alpha(alpha as u8);
                        params_changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    if ui.checkbox(&mut self.text_params.bold, "Bold").changed() {
                        params_changed = true;
                    }
                    if ui.checkbox(&mut self.text_params.italic, "Italic").changed() {
                        params_changed = true;
                    }
                    ui.separator();
                    ui.label("Alignment:");
                    for align in [
                        crate::text::TextAlign::Left,
                        crate::text::TextAlign::Center,
                        crate::text::TextAlign::Right,
                    ] {
                        if ui.radio_value(&mut self.text_params.align, align, align.label()).changed() {
                            params_changed = true;
                        }
                    }
                });
                if !crate::text::fonts_loaded() {
                    ui.label("Note: not all embedded font variants loaded — fallback is Regular.");
                }
                let text_style = crate::text::TextStyle {
                    bold: self.text_params.bold,
                    italic: self.text_params.italic,
                };
                ui.label(format!(
                    "Style: {} · Alignment: {}",
                    text_style.label(),
                    self.text_params.align.label()
                ));
                if let Some(note) =
                    crate::text::family_style_status(&self.text_params.family, text_style)
                {
                    ui.colored_label(egui::Color32::from_rgb(200, 140, 40), note);
                }

                if self.doc.selection().is_some() {
                    ui.label("Selection active: the text is stamped masked.");
                } else {
                    ui.label("Without a selection the stamp goes directly onto the active layer.");
                }
                if self.text_params.text.trim().is_empty() {
                    ui.label("Empty text = no change.");
                }

                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                ui.horizontal(|ui| {
                    if crate::theme::button(ui, "Reset").clicked() {
                        // Keep the typed string; Reset restores style only, then
                        // the live update below repaints the floating text.
                        let text = std::mem::take(&mut self.text_params.text);
                        self.text_params = crate::app::TextParams {
                            text,
                            color: self.color,
                            ..crate::app::TextParams::default()
                        };
                        params_changed = true;
                    }
                    let can_apply = !self.text_params.text.trim().is_empty();
                    if has_active_transform {
                        // While a transform is active, show Update and Commit buttons.
                        if ui
                            .add_enabled(can_apply, crate::theme::CornerButton::new("Update"))
                            .clicked()
                        {
                            apply = true;
                        }
                        if crate::theme::button(ui, "Commit").clicked() {
                            commit = true;
                        }
                    } else {
                        // No active transform: show Apply button.
                        if ui
                            .add_enabled(can_apply, crate::theme::CornerButton::new("Apply"))
                            .clicked()
                        {
                            apply = true;
                        }
                    }
                    if crate::theme::button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                });

                // Live update: if any text parameter changed while transform is active, update immediately.
                if has_active_transform && params_changed {
                    self.update_text_transform();
                }
            });

        if apply {
            if has_active_transform {
                // Update the existing transform with new content.
                self.update_text_transform();
            } else {
                // Create a new text transform.
                self.stamp_text();
            }
            // Keep the dialog open for further editing.
        } else if commit {
            self.show_text_dialog = false;
            self.commit_paste_transform();
        } else if cancel || !window_open {
            self.show_text_dialog = false;
            if has_active_transform {
                self.cancel_paste_transform();
            }
        }
    }

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending.clone() else {
            return;
        };
        let (title, detail) = match &pending {
            PendingAction::OpenInActiveTab(path) => (
                "Unsaved Changes",
                format!(
                    "Discard changes and open \"{}\" in the active tab?",
                    path.display()
                ),
            ),
            PendingAction::CloseTab(index) => (
                "Close tab",
                format!(
                    "Tab \"{}\" has unsaved changes. Discard and close?",
                    self.sessions
                        .get(*index)
                        .map(|session| session.name.as_str())
                        .unwrap_or("Unnamed")
                ),
            ),
            PendingAction::Quit => ("Unsaved Changes", "Quit and discard changes?".to_owned()),
        };

        let mut save = false;
        let mut save_copy = false;
        let mut discard = false;
        let mut cancel = false;
        if let Some(shortcut) = ctx.input(confirm_shortcut) {
            match shortcut {
                ConfirmShortcut::Save => save = true,
                ConfirmShortcut::SaveCopy => save_copy = true,
                ConfirmShortcut::Discard => discard = true,
                ConfirmShortcut::Cancel => cancel = true,
            }
            ctx.input_mut(|input| {
                input.events.retain(|event| {
                    !matches!(
                        event,
                        egui::Event::Key {
                            key: egui::Key::S | egui::Key::D | egui::Key::Escape,
                            ..
                        }
                    )
                })
            });
        }
        egui::Window::new(title)
            .id(egui::Id::new("vpaint_confirm_dialog"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                ui.label(detail);
                ui.add_space(4.0);
                let copy_path = self.copy_save_path();
                let copy_name = copy_path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| copy_path.display().to_string());
                ui.weak(format!("Copy name: {copy_name}"))
                    .on_hover_text(copy_path.display().to_string());
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if crate::theme::hotkey_button(ui, "Save and continue", "Ctrl+S").clicked() {
                        save = true;
                    }
                    if crate::theme::hotkey_button(ui, "Save under new name", "Ctrl+Shift+S")
                        .on_hover_text(format!("Save as {} and continue", copy_path.display()))
                        .clicked()
                    {
                        save_copy = true;
                    }
                    if crate::theme::hotkey_button(ui, "Discard", "Ctrl+D").clicked() {
                        discard = true;
                    }
                    if crate::theme::hotkey_button(ui, "Cancel", "Esc").clicked() {
                        cancel = true;
                    }
                });
            });

        if save {
            self.save_then_continue(ctx);
        } else if save_copy {
            self.save_copy_then_continue(ctx);
        } else if discard {
            self.perform_pending(ctx);
        } else if cancel {
            self.pending = None;
        }
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        egui::Window::new("About Vulkan Paint")
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                crate::theme::heading(ui, "Vulkan Paint");
                ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
                ui.label("Native Paint.NET alternative built on Rust + egui/eframe + Vulkan/wgpu.");
                ui.label("Document model: vpaint-core · compositing: vpaint-gpu · I/O: vpaint-io");
                ui.separator();
                ui.label("Paint.NET hotkeys (v1.51): tools incl. group cycle <1 s;");
                ui.label("unsupported features are documented in the code:");
                for feature in crate::app::UNSUPPORTED_HOTKEY_FEATURES {
                    ui.label(format!("  • {feature}"));
                }
                ui.separator();
                ui.label(format!("GPU: {}", self.gpu.backend_info()));
                if !self.gpu.is_gpu() {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 160, 80),
                        "No GPU composition active (CPU fallback).",
                    );
                }
                if let Some(error) = self.gpu.error_message() {
                    ui.colored_label(egui::Color32::from_rgb(255, 110, 110), error);
                }
            });
        if !window_open {
            self.show_about = false;
        }
    }

    fn shortcuts_window(&mut self, ctx: &egui::Context) {
        let mut window_open = true;
        egui::Window::new("Keyboard Shortcuts")
            .collapsible(false)
            .resizable(false)
            .open(&mut window_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                    crate::theme::heading(ui, "Tools");
                    for (keys, action) in [
                        ("B/E/F/G/P/L/R/K/T", "Brush/Eraser/Fill/Gradient/Pencil/Clone Stamp/Recolor/Eyedropper/Text"),
                        ("Z/H", "Zoom (left in, right out) / Pan"),
                        ("S (repeatedly)", "Rectangle → Lasso → Ellipse → Magic Wand"),
                        ("O (repeatedly)", "Line → Rectangle → Ellipse → Freeform"),
                        ("M (repeatedly)", "Move → Move Selection"),
                        ("Shift + key", "Cycle group backwards"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(keys).monospace().strong());
                            ui.label(action);
                        });
                    }
                    ui.separator();
                    crate::theme::heading(ui, "Menu shortcuts (Paint.NET)");
                    for (keys, action) in crate::app::PAINTNET_MENU_SHORTCUTS {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(*keys).monospace().strong());
                            ui.label(*action);
                        });
                    }
                    ui.separator();
                    ui.label(egui::RichText::new("Mouse").strong());
                    for (keys, action) in [
                        ("Alt+click (clone stamp)", "Set source"),
                        ("Drag middle mouse button", "Pan"),
                        ("Mausrad", "Scroll/pan, Ctrl+mouse wheel = zoom"),
                    ] {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(keys).monospace().strong());
                            ui.label(action);
                        });
                    }
                    ui.separator();
                    ui.label(egui::RichText::new("Not supported").strong());
                    for feature in crate::app::UNSUPPORTED_HOTKEY_FEATURES {
                        ui.label(format!("  • {feature}"));
                    }
                });
            });
        if !window_open {
            self.show_shortcuts = false;
        }
    }
}

/// Compact symbol for the 3×3 anchor picker in the canvas-size dialog.
fn canvas_anchor_symbol(anchor: vpaint_core::CanvasAnchor) -> &'static str {
    use vpaint_core::CanvasAnchor;
    match anchor {
        CanvasAnchor::TopLeft => "↖",
        CanvasAnchor::Top => "↑",
        CanvasAnchor::TopRight => "↗",
        CanvasAnchor::Left => "←",
        CanvasAnchor::Center => "·",
        CanvasAnchor::Right => "→",
        CanvasAnchor::BottomLeft => "↙",
        CanvasAnchor::Bottom => "↓",
        CanvasAnchor::BottomRight => "↘",
    }
}

fn custom_font_label(path: &std::path::Path) -> Option<String> {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
}

fn demo_bands(bars: usize) -> Vec<f32> {
    (0..bars)
        .map(|index| 0.15 + 0.55 * (index as f32 / bars.max(1) as f32 * 6.0).sin().abs())
        .collect()
}

fn paint_visualizer(
    painter: &egui::Painter,
    rect: egui::Rect,
    settings: &crate::visualizer::VisualizerSettings,
    bands: &[f32],
    accent: egui::Color32,
    theme: crate::settings::Theme,
) {
    let panel = match theme {
        crate::settings::Theme::Dark => egui::Color32::from_rgb(24, 26, 32),
        _ => egui::Color32::from_rgb(248, 244, 246),
    };
    let alpha = (settings.background.clamp(0.0, 1.0) * 255.0).round() as u8;
    if alpha > 0 {
        painter.rect_filled(rect, 0.0, panel.gamma_multiply(alpha as f32 / 255.0));
    }
    let bars = settings.bars.clamp(24, 48) as usize;
    let count = bars.max(1);
    let gap = 2.0;
    let slot = (rect.width() / count as f32).max(1.0);
    let blend_color = |from: [u8; 3], to: [u8; 3], t: f32| -> egui::Color32 {
        let t = t.clamp(0.0, 1.0);
        egui::Color32::from_rgb(
            (from[0] as f32 + (to[0] as f32 - from[0] as f32) * t) as u8,
            (from[1] as f32 + (to[1] as f32 - from[1] as f32) * t) as u8,
            (from[2] as f32 + (to[2] as f32 - from[2] as f32) * t) as u8,
        )
    };
    // `t_x` runs left-to-right, `t_y` top-to-bottom. All modes get the same
    // level-dependent brightness shaping; the two gradient modes only differ
    // in which axis drives the Start → End blend.
    let color_at = |t_x: f32, t_y: f32, level: f32| -> egui::Color32 {
        let base = match settings.color_mode {
            crate::visualizer::VisualizerColorMode::Accent => accent,
            crate::visualizer::VisualizerColorMode::Custom => egui::Color32::from_rgb(
                settings.custom_color[0],
                settings.custom_color[1],
                settings.custom_color[2],
            ),
            crate::visualizer::VisualizerColorMode::GradientHorizontal => {
                blend_color(settings.custom_color, settings.gradient_end, t_x)
            }
            crate::visualizer::VisualizerColorMode::GradientVertical => {
                blend_color(settings.custom_color, settings.gradient_end, t_y)
            }
        };
        base.gamma_multiply(0.45 + 0.55 * level)
    };
    let color_at_pos = |position: egui::Pos2, level: f32| -> egui::Color32 {
        let t_x = (position.x - rect.left()) / rect.width().max(1.0);
        let t_y = (position.y - rect.top()) / rect.height().max(1.0);
        color_at(t_x, t_y, level)
    };
    match settings.style {
        crate::visualizer::VisualizerStyle::Wave => {
            let mut points = Vec::with_capacity(count);
            for index in 0..count {
                let level = crate::visualizer::scaled_level(
                    bands.get(index).copied().unwrap_or(0.0),
                    settings.sensitivity,
                );
                let x = rect.left() + slot * (index as f32 + 0.5);
                let y = if settings.mirror {
                    rect.center().y - level * rect.height() * 0.45
                } else {
                    rect.bottom() - 4.0 - level * (rect.height() - 8.0)
                };
                points.push(egui::pos2(x, y));
            }
            for segment in points.windows(2) {
                let midpoint = segment[0] + (segment[1] - segment[0]) * 0.5;
                painter.line_segment(
                    [segment[0], segment[1]],
                    egui::Stroke::new(2.0_f32, color_at_pos(midpoint, 1.0)),
                );
            }
        }
        crate::visualizer::VisualizerStyle::Bars => {
            for index in 0..count {
                let level = crate::visualizer::scaled_level(
                    bands.get(index).copied().unwrap_or(0.0),
                    settings.sensitivity,
                );
                let x = rect.left() + slot * index as f32 + gap * 0.5;
                let width = (slot - gap).max(1.0);
                let height = (level * (rect.height() - 6.0)).max(1.0);
                let bar = if settings.mirror {
                    egui::Rect::from_center_size(
                        egui::pos2(x + width * 0.5, rect.center().y),
                        egui::vec2(width, height),
                    )
                } else {
                    egui::Rect::from_min_size(
                        egui::pos2(x, rect.bottom() - 3.0 - height),
                        egui::vec2(width, height),
                    )
                };
                if settings.color_mode == crate::visualizer::VisualizerColorMode::GradientVertical {
                    // A per-bar mesh gives every bar its own vertical
                    // Start(top) → End(bottom) transition.
                    let mut mesh = egui::Mesh::default();
                    let left = bar.left();
                    let right = bar.right();
                    let top = bar.top();
                    let bottom = bar.bottom();
                    let top_color = color_at_pos(egui::pos2((left + right) * 0.5, top), level);
                    let bottom_color =
                        color_at_pos(egui::pos2((left + right) * 0.5, bottom), level);
                    mesh.colored_vertex(egui::pos2(left, top), top_color);
                    mesh.colored_vertex(egui::pos2(right, top), top_color);
                    mesh.colored_vertex(egui::pos2(left, bottom), bottom_color);
                    mesh.colored_vertex(egui::pos2(right, bottom), bottom_color);
                    mesh.add_triangle(0, 1, 2);
                    mesh.add_triangle(2, 1, 3);
                    painter.add(egui::Shape::mesh(mesh));
                } else {
                    let center = bar.center();
                    painter.rect_filled(bar, 1.5, color_at_pos(center, level));
                }
            }
        }
        crate::visualizer::VisualizerStyle::Filled => {
            // Filled area silhouette: sample the spectrum across the full
            // width and triangulate the region down to the baseline.
            let samples = count.saturating_mul(4).max(2);
            let level_at = |position: f32| -> f32 {
                let scaled = position.clamp(0.0, 1.0) * (count.saturating_sub(1)) as f32;
                let left = scaled.floor() as usize;
                let right = (left + 1).min(count.saturating_sub(1));
                let blend = scaled - left as f32;
                let a = crate::visualizer::scaled_level(
                    bands.get(left).copied().unwrap_or(0.0),
                    settings.sensitivity,
                );
                let b = crate::visualizer::scaled_level(
                    bands.get(right).copied().unwrap_or(0.0),
                    settings.sensitivity,
                );
                a + (b - a) * blend
            };
            let fill_half = |top: bool| {
                let mut mesh = egui::Mesh::default();
                let baseline = if settings.mirror {
                    rect.center().y
                } else {
                    rect.bottom() - 3.0
                };
                let amplitude = (rect.height() - 6.0) * if settings.mirror { 0.45 } else { 1.0 };
                for step in 0..=samples {
                    let position = step as f32 / samples as f32;
                    let level = level_at(position);
                    let x = rect.left() + rect.width() * position;
                    let offset = level * amplitude;
                    let edge_y = if top {
                        baseline - offset
                    } else {
                        baseline + offset
                    };
                    let baseline_y = baseline;
                    let edge_color = color_at_pos(egui::pos2(x, edge_y), level);
                    let baseline_color = color_at_pos(egui::pos2(x, baseline_y), level);
                    mesh.colored_vertex(egui::pos2(x, edge_y), edge_color);
                    mesh.colored_vertex(egui::pos2(x, baseline_y), baseline_color);
                }
                for step in 0..samples {
                    let base = (step * 2) as u32;
                    if top {
                        mesh.add_triangle(base, base + 1, base + 2);
                        mesh.add_triangle(base + 2, base + 1, base + 3);
                    } else {
                        mesh.add_triangle(base, base + 2, base + 1);
                        mesh.add_triangle(base + 2, base + 3, base + 1);
                    }
                }
                painter.add(egui::Shape::mesh(mesh));
            };
            fill_half(true);
            if settings.mirror {
                fill_half(false);
            }
        }
    }
}

mod tests {
    use super::*;
    use crate::radial::RadialAction;

    #[test]
    fn path_text_box_is_above_the_sliders_and_accepts_typing() {
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(40, 24));
        app.tool = vpaint_core::Tool::Path;
        app.add_path_point(vpaint_core::geom::Point::new(2, 4));
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(280.0, 160.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input.clone(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.tool_settings_section(ui);
            });
        });
        let text_top = ctx
            .data(|data| data.get_temp::<f32>(egui::Id::new("vpaint_path_text_top")))
            .expect("text field laid out");
        let slider_top = ctx
            .data(|data| data.get_temp::<f32>(egui::Id::new("vpaint_path_slider_top")))
            .expect("stroke slider laid out");
        let text_rect = ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::new("vpaint_path_text_rect")))
            .expect("text rect");
        let commit_enabled = ctx
            .data(|data| data.get_temp::<bool>(egui::Id::new("vpaint_path_commit_enabled")))
            .expect("commit flag");
        assert!(
            text_top < slider_top,
            "text box must sit above the sliders ({text_top} vs {slider_top})"
        );
        assert!(
            text_rect.height() >= 12.0 && text_rect.width() > 80.0,
            "text box must be an obvious field, got {text_rect:?}"
        );
        assert!(
            text_rect.max.y < 140.0,
            "text box must be visible in a short panel without scrolling, bottom={}",
            text_rect.max.y
        );
        assert!(!commit_enabled, "one point must not enable commit");

        let click = egui::RawInput {
            events: vec![
                egui::Event::PointerMoved(text_rect.center()),
                egui::Event::PointerButton {
                    pos: text_rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
                egui::Event::PointerButton {
                    pos: text_rect.center(),
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                },
            ],
            ..input.clone()
        };
        let _ = ctx.run(click, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.tool_settings_section(ui);
            });
        });
        let typed = egui::RawInput {
            events: vec![egui::Event::Text("Hi".to_owned())],
            screen_rect: input.screen_rect,
            ..Default::default()
        };
        let _ = ctx.run(typed, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.tool_settings_section(ui);
            });
        });
        assert_eq!(
            app.path_text, "Hi",
            "typing in the box must update the live path text"
        );
        app.add_path_point(vpaint_core::geom::Point::new(30, 12));
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                app.tool_settings_section(ui);
            });
        });
        assert!(
            ctx.data(|data| data.get_temp::<bool>(egui::Id::new("vpaint_path_commit_enabled")))
                .unwrap_or(false),
            "two points enable commit"
        );
    }

    fn floating_tool_input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 900.0),
            )),
            ..Default::default()
        }
    }

    fn floating_tool_passes(
        ctx: &egui::Context,
        app: &mut crate::app::EditorApp,
        count: usize,
    ) -> Vec<f32> {
        let mut widths = Vec::new();
        for _ in 0..count {
            app.apply_theme(ctx);
            let _ = ctx.run(floating_tool_input(), |ctx| {
                app.floating_panels(ctx);
                let area_id = egui::Id::new("vpaint_panel_Tools_compact");
                if let Some(rect) = ctx.memory(|memory| memory.area_rect(area_id)) {
                    widths.push(rect.width());
                }
            });
        }
        widths
    }

    fn compact_tool_rects(ctx: &egui::Context) -> Vec<egui::Rect> {
        Tool::ALL
            .iter()
            .filter_map(|tool| {
                ctx.data(|data| data.get_temp(egui::Id::new(("vpaint_test_tool_rect", *tool))))
            })
            .collect()
    }

    fn expected_compact_width(ctx: &egui::Context, columns: usize, scale: f32) -> f32 {
        let grid = columns as f32 * 26.0 * scale
            + columns.saturating_sub(1) as f32 * 6.0 * scale
            + ctx.style().spacing.scroll.allocated_width();
        let frame = egui::Frame::window(&ctx.style());
        let title_height = ctx
            .style()
            .spacing
            .interact_size
            .y
            .max(ctx.style().text_styles[&egui::TextStyle::Heading].size)
            + frame.inner_margin.sum().y;
        let button_size = ctx
            .style()
            .spacing
            .icon_width
            .min(title_height - frame.inner_margin.sum().y);
        let left_pad = ((title_height - frame.inner_margin.sum().y - button_size) / 2.0).round();
        let close_chrome = 2.0 * (left_pad + button_size + ctx.style().spacing.item_spacing.x);
        grid.max(close_chrome) + frame.total_margin().sum().x
    }

    #[test]
    fn compact_floating_toolbar_shrinks_stored_width_to_its_icon_grid() {
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
        app.window_design = crate::settings::WindowDesign::Floating;
        app.set_all_panels_visible(false);
        app.show_tools_panel = true;
        app.apply_theme(&ctx);
        let expected = expected_compact_width(&ctx, 2, 1.0);
        for stored_width in [160.0, 220.0] {
            app.set_panel_rect(
                crate::app::PanelKind::Tools,
                crate::settings::PanelWindowRect::new(16.0, 80.0, stored_width, 520.0),
            );
            let widths = floating_tool_passes(&ctx, &mut app, 4);
            assert_eq!(widths.len(), 4, "floating Tools window must render");
            let measured = app.panel_rect(crate::app::PanelKind::Tools).width;
            assert!(
                widths.iter().all(|width| (*width - expected).abs() <= 1.0),
                "stored {stored_width}: rendered widths {widths:?}, expected {expected}"
            );
            assert!((measured - expected).abs() <= 1.0);
            assert!(measured < 100.0, "compact outer width was {measured}");
            let outer = ctx
                .memory(|memory| memory.area_rect(egui::Id::new("vpaint_panel_Tools_compact")))
                .expect("outer rect");
            let icons = compact_tool_rects(&ctx);
            assert_eq!(icons.len(), Tool::COUNT, "all tool icons must be visible");
            assert!(icons.iter().all(|rect| outer.contains_rect(*rect)));
            assert!(icons.iter().any(|rect| rect.left() > outer.left() + 30.0));

            let target = icons[2].center();
            let mut click = floating_tool_input();
            click.events = vec![
                egui::Event::PointerMoved(target),
                egui::Event::PointerButton {
                    pos: target,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: target,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let _ = ctx.run(click, |ctx| app.floating_panels(ctx));
            assert_eq!(app.tool, Tool::ALL[2], "compact icon must remain clickable");
        }
    }

    #[test]
    fn compact_toolbar_supports_font_scaling_and_wide_mode() {
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
        app.window_design = crate::settings::WindowDesign::Floating;
        app.set_all_panels_visible(false);
        app.show_tools_panel = true;
        app.apply_theme(&ctx);
        app.set_panel_rect(
            crate::app::PanelKind::Tools,
            crate::settings::PanelWindowRect::new(16.0, 80.0, 160.0, 520.0),
        );
        let widths = floating_tool_passes(&ctx, &mut app, 4);
        let expected = expected_compact_width(&ctx, 2, 1.0);
        assert!(
            widths.iter().all(|width| (*width - expected).abs() <= 1.0),
            "{widths:?} != {expected}"
        );

        app.ui_font_size = 30.0;
        app.set_panel_rect(
            crate::app::PanelKind::Tools,
            crate::settings::PanelWindowRect::new(16.0, 80.0, 160.0, 520.0),
        );
        let widths = floating_tool_passes(&ctx, &mut app, 4);
        let scale = 30.0 / 18.0;
        let expected = expected_compact_width(&ctx, 2, scale);
        assert!(
            widths.iter().all(|width| (*width - expected).abs() <= 1.0),
            "{widths:?} != {expected}"
        );

        // Even a wide stored geometry keeps the floating toolbar compact: the
        // icon grid is the floating-mode contract, while the docked toolbar
        // keeps the text labels.
        app.set_panel_rect(
            crate::app::PanelKind::Tools,
            crate::settings::PanelWindowRect::new(16.0, 80.0, 300.0, 520.0),
        );
        let widths = floating_tool_passes(&ctx, &mut app, 4);
        let expected = expected_compact_width(&ctx, 2, scale);
        assert!(
            widths.iter().all(|width| (*width - expected).abs() <= 1.0),
            "floating toolbar must stay compact: {widths:?} != {expected}"
        );
    }

    #[test]
    fn compact_floating_toolbar_renders_two_columns_at_every_ui_scale() {
        for font_size in [18.0, 21.5, 30.0] {
            let ctx = egui::Context::default();
            let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
            app.window_design = crate::settings::WindowDesign::Floating;
            app.set_all_panels_visible(false);
            app.show_tools_panel = true;
            app.ui_font_size = font_size;
            app.apply_theme(&ctx);
            app.set_panel_rect(
                crate::app::PanelKind::Tools,
                crate::settings::PanelWindowRect::new(16.0, 80.0, 160.0, 520.0),
            );
            let widths = floating_tool_passes(&ctx, &mut app, 4);
            let icons = compact_tool_rects(&ctx);
            let scale = font_size / 18.0;
            let expected = expected_compact_width(&ctx, 2, scale);
            let mut columns: Vec<f32> = icons.iter().map(|rect| rect.left()).collect();
            columns.sort_by(f32::total_cmp);
            columns.dedup_by(|a, b| (*a - *b).abs() < 0.01);
            assert_eq!(
                columns.len(),
                2,
                "font {font_size}: widths {widths:?}, icon x positions {columns:?}"
            );
            assert_eq!(icons.len(), Tool::COUNT);
            let left_count = icons
                .iter()
                .filter(|rect| (rect.left() - columns[0]).abs() < 0.01)
                .count();
            let right_count = icons
                .iter()
                .filter(|rect| (rect.left() - columns[1]).abs() < 0.01)
                .count();
            assert_eq!((left_count, right_count), (17, 16));
            assert!((columns[1] - columns[0] - 32.0 * scale).abs() <= 1.0);
            assert!(
                widths.iter().all(|width| (*width - expected).abs() <= 1.0),
                "font {font_size}: widths {widths:?}, expected {expected}"
            );
            eprintln!(
                "compact toolbar font={font_size}: outer={:?}, grid={}, columns={columns:?}, counts={left_count}/{right_count}",
                widths.last(),
                58.0 * scale,
            );
        }
    }

    #[test]
    fn compact_floating_toolbar_recomputes_columns_and_width_on_live_font_change() {
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
        app.window_design = crate::settings::WindowDesign::Floating;
        app.set_all_panels_visible(false);
        app.show_tools_panel = true;
        app.apply_theme(&ctx);
        app.set_panel_rect(
            crate::app::PanelKind::Tools,
            crate::settings::PanelWindowRect::new(16.0, 80.0, 160.0, 520.0),
        );
        for font_size in [18.0, 21.5, 30.0, 18.0] {
            app.ui_font_size = font_size;
            let widths = floating_tool_passes(&ctx, &mut app, 4);
            let icons = compact_tool_rects(&ctx);
            let scale = font_size / 18.0;
            let mut columns: Vec<f32> = icons.iter().map(|rect| rect.left()).collect();
            columns.sort_by(f32::total_cmp);
            columns.dedup_by(|a, b| (*a - *b).abs() < 0.01);
            assert_eq!(columns.len(), 2, "font {font_size}: {columns:?}");
            assert!((columns[1] - columns[0] - 32.0 * scale).abs() <= 1.0);
            let expected = expected_compact_width(&ctx, 2, scale);
            assert!(
                widths.iter().all(|width| (*width - expected).abs() <= 1.0),
                "font {font_size}: {widths:?} != {expected}"
            );
        }
    }

    #[test]
    fn compact_content_keeps_two_columns_even_with_narrow_available_width() {
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
        app.apply_theme(&ctx);
        let mut grid_width = 0.0;
        let _ = ctx.run(floating_tool_input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.allocate_new_ui(
                    egui::UiBuilder::new()
                        .max_rect(egui::Rect::from_min_size(
                            ui.cursor().min,
                            egui::vec2(26.0, 600.0),
                        ))
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                    |ui| {
                        app.compact_tools_content(ui, 1.0);
                        grid_width = ui.min_rect().width();
                    },
                );
            });
        });
        let icons = compact_tool_rects(&ctx);
        let mut columns: Vec<f32> = icons.iter().map(|rect| rect.left()).collect();
        columns.sort_by(f32::total_cmp);
        columns.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        assert_eq!(columns.len(), 2, "icon x positions: {columns:?}");
        assert!(grid_width >= 58.0);
    }

    fn floating_tool_event_pass(
        ctx: &egui::Context,
        app: &mut crate::app::EditorApp,
        events: Vec<egui::Event>,
    ) {
        let mut input = floating_tool_input();
        input.events = events;
        let _ = ctx.run(input, |ctx| app.floating_panels(ctx));
    }

    fn floating_tool_drag(
        ctx: &egui::Context,
        app: &mut crate::app::EditorApp,
        start: egui::Pos2,
        end: egui::Pos2,
    ) {
        floating_tool_event_pass(ctx, app, vec![egui::Event::PointerMoved(start)]);
        floating_tool_event_pass(
            ctx,
            app,
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        floating_tool_event_pass(ctx, app, Vec::new());
        floating_tool_event_pass(ctx, app, vec![egui::Event::PointerMoved(end)]);
        floating_tool_event_pass(
            ctx,
            app,
            vec![egui::Event::PointerButton {
                pos: end,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
    }

    #[test]
    fn compact_toolbar_edge_drags_resize_and_persist_both_axes() {
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
        app.window_design = crate::settings::WindowDesign::Floating;
        app.set_all_panels_visible(false);
        app.show_tools_panel = true;
        app.apply_theme(&ctx);
        app.set_panel_rect(
            crate::app::PanelKind::Tools,
            crate::settings::PanelWindowRect::new(16.0, 80.0, 160.0, 520.0),
        );
        let _ = floating_tool_passes(&ctx, &mut app, 4);
        let initial = app.panel_rect(crate::app::PanelKind::Tools);
        let initial_outer = ctx
            .memory(|memory| memory.area_rect(egui::Id::new("vpaint_panel_Tools_compact")))
            .expect("initial auto rect");
        assert!(
            initial_outer.height() <= 710.0,
            "initial auto height must contain grid/zoom, not stored 520px feedback: {initial_outer:?}"
        );
        let edge_id = egui::Id::new(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("vpaint_panel_Tools_compact"),
        ))
        .with("edge_drag");
        let outer = ctx
            .memory(|memory| memory.area_rect(egui::Id::new("vpaint_panel_Tools_compact")))
            .expect("compact outer rect");
        let bottom = egui::pos2(outer.left() + 12.0, outer.bottom());
        floating_tool_event_pass(&ctx, &mut app, vec![egui::Event::PointerMoved(bottom)]);
        floating_tool_event_pass(&ctx, &mut app, vec![egui::Event::PointerMoved(bottom)]);
        assert!(
            ctx.read_response(edge_id.with("bottom"))
                .is_some_and(|response| response.hovered()),
            "bottom resize edge must exist and hover"
        );
        let corner = outer.right_bottom();
        floating_tool_event_pass(&ctx, &mut app, vec![egui::Event::PointerMoved(corner)]);
        floating_tool_event_pass(&ctx, &mut app, vec![egui::Event::PointerMoved(corner)]);
        assert!(
            ctx.read_response(edge_id.with("right_bottom"))
                .is_some_and(|response| response.hovered()),
            "visible bottom-right resize handle must hover"
        );

        let right = egui::pos2(initial_outer.right(), initial_outer.center().y);
        floating_tool_event_pass(&ctx, &mut app, vec![egui::Event::PointerMoved(right)]);
        floating_tool_drag(&ctx, &mut app, right, right + egui::vec2(45.0, 0.0));
        let _ = floating_tool_passes(&ctx, &mut app, 4);
        let widened = app.panel_rect(crate::app::PanelKind::Tools);
        assert!(
            widened.width >= initial.width + 40.0,
            "{initial:?} -> {widened:?}"
        );

        floating_tool_drag(
            &ctx,
            &mut app,
            egui::pos2(widened.x + 12.0, widened.y + widened.height),
            egui::pos2(widened.x + 12.0, widened.y + widened.height - 100.0),
        );
        let _ = floating_tool_passes(&ctx, &mut app, 4);
        let shortened = app.panel_rect(crate::app::PanelKind::Tools);
        assert!(
            shortened.height <= widened.height - 95.0,
            "{widened:?} -> {shortened:?}"
        );
        assert!((shortened.width - widened.width).abs() <= 1.0);
        let icons = compact_tool_rects(&ctx);
        let mut columns: Vec<f32> = icons.iter().map(|rect| rect.left()).collect();
        columns.sort_by(f32::total_cmp);
        columns.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        assert!(
            columns.len() >= 3,
            "widened toolbar should gain columns: {columns:?}"
        );
        assert_eq!(icons.len(), Tool::COUNT);

        floating_tool_drag(
            &ctx,
            &mut app,
            egui::pos2(
                shortened.x + shortened.width,
                shortened.y + shortened.height * 0.5,
            ),
            egui::pos2(
                shortened.x + shortened.width - 25.0,
                shortened.y + shortened.height * 0.5,
            ),
        );
        let _ = floating_tool_passes(&ctx, &mut app, 4);
        let narrowed = app.panel_rect(crate::app::PanelKind::Tools);
        assert!(
            narrowed.width < shortened.width,
            "{shortened:?} -> {narrowed:?}"
        );
        // Narrowing can reduce the column count and therefore require more
        // rows; the content height follows the new grid instead of clipping it.
        assert!(narrowed.height >= shortened.height);

        let title_start = egui::pos2(narrowed.x + narrowed.width * 0.5, narrowed.y + 12.0);
        floating_tool_drag(
            &ctx,
            &mut app,
            title_start,
            title_start + egui::vec2(30.0, 20.0),
        );
        let _ = floating_tool_passes(&ctx, &mut app, 4);
        let moved = app.panel_rect(crate::app::PanelKind::Tools);
        assert!((moved.width - narrowed.width).abs() <= 1.0);
        assert!((moved.height - narrowed.height).abs() <= 1.0);
        assert!(
            moved.x > narrowed.x || moved.y > narrowed.y,
            "panel drag must still move"
        );
        eprintln!(
            "compact resize: initial={initial:?}, widened={widened:?}, shortened={shortened:?}, narrowed={narrowed:?}, moved={moved:?}"
        );
    }

    #[test]
    fn compact_toolbar_wide_geometry_uses_available_columns_and_updates_height() {
        let ctx = egui::Context::default();
        let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
        app.window_design = crate::settings::WindowDesign::Floating;
        app.set_all_panels_visible(false);
        app.show_tools_panel = true;
        app.apply_theme(&ctx);
        app.set_panel_rect(
            crate::app::PanelKind::Tools,
            crate::settings::PanelWindowRect::new(16.0, 80.0, 160.0, 520.0),
        );
        let _ = floating_tool_passes(&ctx, &mut app, 4);
        let initial = app.panel_rect(crate::app::PanelKind::Tools);
        let initial_icons = compact_tool_rects(&ctx);
        let initial_last = initial_icons
            .iter()
            .map(|rect| rect.bottom())
            .fold(f32::NEG_INFINITY, f32::max);

        let right = egui::pos2(initial.x + initial.width, initial.y + initial.height * 0.5);
        floating_tool_drag(&ctx, &mut app, right, egui::pos2(400.0, right.y));
        let _ = floating_tool_passes(&ctx, &mut app, 4);
        let wide = app.panel_rect(crate::app::PanelKind::Tools);
        let icons = compact_tool_rects(&ctx);
        let mut columns: Vec<f32> = icons.iter().map(|rect| rect.left()).collect();
        columns.sort_by(f32::total_cmp);
        columns.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        let expected_columns = (((wide.width - 12.0 + 6.0) / 32.0).floor() as usize).max(2);
        assert!(wide.width >= 380.0, "wide resize did not persist: {wide:?}");
        assert_eq!(
            columns.len(),
            expected_columns,
            "wide={wide:?}, x={columns:?}"
        );
        assert!(
            columns.len() >= 10,
            "400px toolbar still has only a few columns: {columns:?}"
        );
        let scroll_id = ctx
            .data(|data| data.get_temp(egui::Id::new("vpaint_test_compact_scroll_id")))
            .expect("inner scroll id");
        assert!(
            egui::scroll_area::State::load(&ctx, scroll_id).is_some(),
            "inner grid scroll area must exist"
        );
        let outer_scroll_id = egui::Id::new("vpaint_panel_Tools_compact").with("scroll");
        assert!(
            egui::scroll_area::State::load(&ctx, outer_scroll_id).is_none(),
            "compact window must not create an outer scrollbar"
        );
        let last = icons
            .iter()
            .map(|rect| rect.bottom())
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            last < initial_last - 200.0,
            "grid height did not collapse: {initial_last} -> {last}"
        );

        let narrow_target = initial.x + initial.width;
        floating_tool_drag(
            &ctx,
            &mut app,
            egui::pos2(wide.x + wide.width, wide.y + wide.height * 0.5),
            egui::pos2(narrow_target, wide.y + wide.height * 0.5),
        );
        let _ = floating_tool_passes(&ctx, &mut app, 4);
        let narrowed = app.panel_rect(crate::app::PanelKind::Tools);
        let icons = compact_tool_rects(&ctx);
        let mut columns: Vec<f32> = icons.iter().map(|rect| rect.left()).collect();
        columns.sort_by(f32::total_cmp);
        columns.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        assert!(
            narrowed.width < wide.width - 200.0,
            "narrow resize failed: {wide:?} -> {narrowed:?}"
        );
        assert!(
            columns.len() < expected_columns,
            "columns did not shrink: {columns:?}"
        );
        eprintln!(
            "dynamic widths initial={initial:?} wide={wide:?} narrowed={narrowed:?}; wide_columns={expected_columns}, narrow_columns={}",
            columns.len()
        );
    }

    #[test]
    fn compact_zoom_controls_flow_with_toolbar_width_and_remain_clickable() {
        for font_size in [18.0, 21.5, 30.0] {
            let ctx = egui::Context::default();
            let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
            app.window_design = crate::settings::WindowDesign::Floating;
            app.set_all_panels_visible(false);
            app.show_tools_panel = true;
            app.ui_font_size = font_size;
            app.apply_theme(&ctx);
            app.set_panel_rect(
                crate::app::PanelKind::Tools,
                crate::settings::PanelWindowRect::new(16.0, 80.0, 160.0, 520.0),
            );
            let _ = floating_tool_passes(&ctx, &mut app, 4);
            let initial = app.panel_rect(crate::app::PanelKind::Tools);
            let narrow_zoom = compact_zoom_rects(&ctx);
            assert_eq!(narrow_zoom.len(), 4);
            assert_eq!(
                unique_rows(&narrow_zoom),
                4,
                "font {font_size}: narrow={narrow_zoom:?}"
            );

            let right = egui::pos2(initial.x + initial.width, initial.y + initial.height * 0.5);
            floating_tool_drag(&ctx, &mut app, right, egui::pos2(400.0, right.y));
            let _ = floating_tool_passes(&ctx, &mut app, 4);
            let wide = app.panel_rect(crate::app::PanelKind::Tools);
            let wide_zoom = compact_zoom_rects(&ctx);
            assert_eq!(wide_zoom.len(), 4);
            assert!(
                unique_rows(&wide_zoom) < 4,
                "font {font_size}: wide={wide_zoom:?}"
            );
            assert!(
                wide_zoom[0].top() == wide_zoom[1].top(),
                "−/+ should share first row: {wide_zoom:?}"
            );
            assert!(wide_zoom[0].left() < wide_zoom[1].left());
            assert!(wide_zoom[2].left() < wide_zoom[3].left());
            assert!(wide_zoom[3].bottom() <= wide.y + wide.height + 1.0);

            let zoom_before = app.zoom;
            let target = wide_zoom[1].center();
            let mut click = floating_tool_input();
            click.events = vec![
                egui::Event::PointerMoved(target),
                egui::Event::PointerButton {
                    pos: target,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
                egui::Event::PointerButton {
                    pos: target,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let _ = ctx.run(click, |ctx| app.floating_panels(ctx));
            assert!(app.zoom > zoom_before, "+ button must remain clickable");

            floating_tool_drag(
                &ctx,
                &mut app,
                egui::pos2(wide.x + wide.width, wide.y + wide.height * 0.5),
                egui::pos2(initial.x + initial.width, wide.y + wide.height * 0.5),
            );
            let _ = floating_tool_passes(&ctx, &mut app, 4);
            let narrow_again = compact_zoom_rects(&ctx);
            assert_eq!(
                unique_rows(&narrow_again),
                4,
                "font {font_size}: narrow again={narrow_again:?}"
            );
            eprintln!(
                "zoom font={font_size}: narrow={narrow_zoom:?}, wide={wide_zoom:?}, wide_panel={wide:?}"
            );
        }
    }

    fn compact_zoom_rects(ctx: &egui::Context) -> Vec<egui::Rect> {
        ["minus", "plus", "reset", "fit"]
            .iter()
            .filter_map(|name| {
                ctx.data(|data| data.get_temp(egui::Id::new(("vpaint_test_zoom_rect", *name))))
            })
            .collect()
    }

    fn unique_rows(rects: &[egui::Rect]) -> usize {
        let mut rows: Vec<f32> = rects.iter().map(|rect| rect.top()).collect();
        rows.sort_by(f32::total_cmp);
        rows.dedup_by(|a, b| (*a - *b).abs() < 0.01);
        rows.len()
    }

    #[test]
    fn confirm_shortcuts_are_specific_and_prioritize_save_as() {
        let event = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        let mut input = egui::InputState::default();
        input.modifiers = egui::Modifiers {
            ctrl: true,
            shift: true,
            ..Default::default()
        };
        input.events = vec![event(egui::Key::S, input.modifiers)];
        assert_eq!(confirm_shortcut(&input), Some(ConfirmShortcut::SaveCopy));
        input.modifiers = egui::Modifiers {
            ctrl: true,
            ..Default::default()
        };
        input.events = vec![event(egui::Key::S, input.modifiers)];
        assert_eq!(confirm_shortcut(&input), Some(ConfirmShortcut::Save));
        input.events = vec![event(egui::Key::D, input.modifiers)];
        assert_eq!(confirm_shortcut(&input), Some(ConfirmShortcut::Discard));
        input = egui::InputState::default();
        input.events = vec![event(egui::Key::Escape, egui::Modifiers::NONE)];
        assert_eq!(confirm_shortcut(&input), Some(ConfirmShortcut::Cancel));
    }

    #[test]
    fn every_radial_panel_has_actions_and_uses_existing_state() {
        let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
        app.window_design = crate::settings::WindowDesign::Radial;
        for panel in crate::app::PanelKind::ALL {
            assert!(!app.radial_panel_model(panel).items.is_empty(), "{panel:?}");
        }
        let layer_model = app.radial_panel_model(crate::app::PanelKind::Layers);
        assert_eq!(layer_model.top_title, "LAYERS 層");
        assert_eq!(layer_model.bottom_title, "PROPERTIES 特性");
        assert_eq!(
            layer_model
                .items
                .iter()
                .filter(|item| item.ring == crate::radial::RadialRing::Outer)
                .count(),
            10
        );

        app.apply_radial_action(
            crate::app::PanelKind::Tools,
            RadialAction::Tool(Tool::RectSelect),
            false,
        );
        assert_eq!(app.tool, Tool::RectSelect);

        app.record_before_labeled("test");
        app.apply_radial_action(crate::app::PanelKind::History, RadialAction::Undo, false);
        assert!(!app.history.can_undo());
        app.apply_radial_action(crate::app::PanelKind::History, RadialAction::Redo, false);
        assert!(app.history.can_undo());

        let swatch = crate::color_ui::PALETTE[0];
        app.apply_radial_action(
            crate::app::PanelKind::Colors,
            RadialAction::Primary(swatch),
            false,
        );
        assert_eq!(app.color, swatch);
        app.apply_radial_action(
            crate::app::PanelKind::Colors,
            RadialAction::Primary(swatch),
            true,
        );
        assert_eq!(app.color2, swatch);

        // Explicit Primary/Secondary target selection for the radial palette.
        let primary_before = app.color;
        let secondary_swatch = crate::color_ui::PALETTE[1];
        app.apply_radial_action(
            crate::app::PanelKind::Colors,
            RadialAction::SelectColorTarget(crate::color_ui::ColorTarget::Secondary),
            false,
        );
        app.apply_radial_action(
            crate::app::PanelKind::Colors,
            RadialAction::Primary(secondary_swatch),
            false,
        );
        assert_eq!(app.color, primary_before);
        assert_eq!(app.color2, secondary_swatch);
        app.apply_radial_action(
            crate::app::PanelKind::Colors,
            RadialAction::SelectColorTarget(crate::color_ui::ColorTarget::Primary),
            false,
        );

        app.apply_radial_action(crate::app::PanelKind::Layers, RadialAction::AddLayer, false);
        app.doc.set_active_index(0);
        app.apply_radial_action(
            crate::app::PanelKind::Layers,
            RadialAction::SelectLayer(vec![1]),
            false,
        );
        assert_eq!(app.active_path(), &[1]);

        app.theme_accent = [1, 2, 3];
        app.apply_radial_action(
            crate::app::PanelKind::Settings,
            RadialAction::AccentReset,
            false,
        );
        assert_eq!(app.theme_accent, crate::settings::DEFAULT_THEME_ACCENT);
        app.apply_radial_action(
            crate::app::PanelKind::Settings,
            RadialAction::SettingsDialog,
            false,
        );
        assert!(app.show_settings_dialog);
        app.apply_radial_action(
            crate::app::PanelKind::Settings,
            RadialAction::DesignNext,
            false,
        );
        assert_eq!(app.window_design, crate::settings::WindowDesign::Docked);
    }

    #[test]
    fn radial_pages_cover_tools_and_palette_without_global_state() {
        let app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
        let tools = app.radial_panel_model(crate::app::PanelKind::Tools);
        assert_eq!(
            tools
                .items
                .iter()
                .filter(|item| item.ring == crate::radial::RadialRing::Outer)
                .count(),
            8
        );
        assert_eq!(
            tools
                .items
                .iter()
                .filter(|item| item.ring == crate::radial::RadialRing::Inner)
                .count(),
            2
        );
        assert!(matches!(tools.center_action, RadialAction::NextPage));
        assert!(tools.center_label.contains("1/"));
        let colors = app.radial_panel_model(crate::app::PanelKind::Colors);
        assert_eq!(
            colors
                .items
                .iter()
                .filter(|item| item.ring == crate::radial::RadialRing::Outer)
                .count(),
            10
        );
        assert_eq!(
            colors
                .items
                .iter()
                .filter(|item| item.ring == crate::radial::RadialRing::Inner)
                .count(),
            3
        );
        assert!(matches!(colors.center_action, RadialAction::NextPage));
        assert_eq!(app.radial_pages, [0; 5]);
    }

    #[test]
    fn custom_radial_palette_drives_paging_and_empty_is_safe() {
        let mut app = crate::app::EditorApp::test_new(vpaint_core::Document::new(8, 8));
        let colors: Vec<Rgba8> = (0..12).map(|value| Rgba8::opaque(value, 1, 2)).collect();
        app.set_radial_palette(colors.clone());
        let first = app.radial_panel_model(crate::app::PanelKind::Colors);
        let outer = first
            .items
            .iter()
            .filter(|item| item.ring == crate::radial::RadialRing::Outer)
            .count();
        assert_eq!(outer, 10);
        assert!(
            first
                .items
                .iter()
                .filter(|item| item.ring == crate::radial::RadialRing::Outer)
                .all(|item| item.color.is_some())
        );
        app.apply_radial_action(crate::app::PanelKind::Colors, RadialAction::NextPage, false);
        let second = app.radial_panel_model(crate::app::PanelKind::Colors);
        assert_eq!(
            second
                .items
                .iter()
                .filter(|item| item.ring == crate::radial::RadialRing::Outer)
                .count(),
            2
        );
        assert!(second.center_label.contains("2/2"));

        app.set_radial_palette(Vec::new());
        let empty = app.radial_panel_model(crate::app::PanelKind::Colors);
        assert_eq!(
            empty
                .items
                .iter()
                .filter(|item| item.ring == crate::radial::RadialRing::Outer)
                .count(),
            0
        );
        assert_eq!(
            empty
                .items
                .iter()
                .filter(|item| item.ring == crate::radial::RadialRing::Inner)
                .count(),
            3
        );
        app.apply_radial_action(crate::app::PanelKind::Colors, empty.center_action, false);
        assert_eq!(
            app.radial_panel_model(crate::app::PanelKind::Colors)
                .items
                .iter()
                .filter(|item| item.ring == crate::radial::RadialRing::Outer)
                .count(),
            0
        );
    }
}
