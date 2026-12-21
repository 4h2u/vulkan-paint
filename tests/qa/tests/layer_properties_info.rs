//! Cross-crate/headless contract tests for "Layer Properties" and
//! "Image Info" (`task-177`).
//!
//! The dialogs live in the `vpaint-app` bin crate and are covered by
//! `cargo test -p vpaint-app` (`layer_name_sanitizing_and_info_rows`,
//! `layer_properties_apply_in_one_history_step_and_undo`). This file pins the
//! documented contracts headlessly against the public core data:
//! name sanitizing (trim, 128 chars, non-empty), dialog defaults,
//! one-history-step apply + undo/redo/no-op, group metadata independence and the
//! read-only image-info rows (size/DPI/layer counts/active path/selection/GPU).

mod common;

use vpaint_core::{
    BlendMode, Document, History, Layer, LayerId, Point, Rect, Rgba8, Selection, Surface,
    sanitize_dpi,
};

/// Mirror of `sanitize_layer_name`: trim, reject empty, cap at 128 characters.
fn sanitize_layer_name(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(128).collect())
}

/// Mirror of `format_dpi_value`/`format_dpi`.
fn format_dpi_value(value: f32) -> String {
    let value = sanitize_dpi(value);
    if (value - value.round()).abs() < 0.05 {
        format!("{}", value.round() as i64)
    } else {
        format!("{value:.1}")
    }
}

fn format_dpi(dpi_x: f32, dpi_y: f32) -> String {
    format!(
        "{}×{} DPI",
        format_dpi_value(dpi_x),
        format_dpi_value(dpi_y)
    )
}

/// Mirror of `format_active_path`.
fn format_active_path(path: &[usize]) -> String {
    match path {
        [] => "(none)".to_owned(),
        [top] => format!("Layer {}", top + 1),
        [top, child] => format!("Layer {} / child {}", top + 1, child + 1),
        _ => "(invalid)".to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct PropertiesDraft {
    path: Vec<usize>,
    name: String,
    visible: bool,
    opacity: f32,
    blend: BlendMode,
}

impl Default for PropertiesDraft {
    fn default() -> Self {
        Self {
            path: Vec::new(),
            name: String::new(),
            visible: true,
            opacity: 1.0,
            blend: BlendMode::Normal,
        }
    }
}

/// Mirror of `apply_layer_properties` for a top-level or group-child index path.
fn apply_properties(doc: &mut Document, path: &[usize], draft: &PropertiesDraft) -> bool {
    let Some(name) = sanitize_layer_name(&draft.name) else {
        return false;
    };
    let opacity = if draft.opacity.is_nan() {
        1.0
    } else {
        draft.opacity.clamp(0.0, 1.0)
    };
    let (Some(top), child) = (path.first().copied(), path.get(1).copied()) else {
        return false;
    };
    let layer = match child {
        None => doc.layers().get(top),
        Some(child) => doc
            .layers()
            .get(top)
            .and_then(|layer| layer.children().get(child)),
    };
    let Some(layer) = layer else {
        return false;
    };
    let unchanged = layer.name == name
        && layer.visible == draft.visible
        && (layer.opacity - opacity).abs() < 1e-6
        && layer.blend_mode == draft.blend;
    if unchanged {
        return false;
    }
    let target = match child {
        None => doc.layers_mut().get_mut(top),
        Some(child) => doc
            .layers_mut()
            .get_mut(top)
            .and_then(|layer| layer.children_mut().get_mut(child)),
    };
    let Some(target) = target else {
        return false;
    };
    target.name = name;
    target.visible = draft.visible;
    target.set_opacity(opacity);
    target.set_blend_mode(draft.blend);
    true
}

fn pattern(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31).wrapping_add(seed),
                    (y as u8).wrapping_mul(47).wrapping_add(seed),
                    ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                    255,
                ),
            );
        }
    }
    surface
}

fn grouped_document() -> Document {
    let mut doc = Document::new_with_dpi(8, 6, 300.0, 150.0);
    doc.active_layer_mut().surface = pattern(8, 6, 1);
    let group = doc.add_group("Group");
    assert!(doc.add_layer_to_group(group, "Child A").is_some());
    assert!(doc.add_layer_to_group(group, "Child B").is_some());
    doc.layers_mut()[group].children_mut()[0].surface = pattern(8, 6, 2);
    doc.layers_mut()[group].children_mut()[1].surface = pattern(8, 6, 3);
    doc
}

// ---------------------------------------------------------------------------
// Name sanitizing / dialog defaults
// ---------------------------------------------------------------------------

#[test]
fn layer_name_sanitizing_trims_rejects_empty_and_caps_at_128_chars() {
    assert_eq!(
        sanitize_layer_name("  Layer 1  ").as_deref(),
        Some("Layer 1")
    );
    assert_eq!(sanitize_layer_name("A  B"), sanitize_layer_name("  A  B  "));
    assert_eq!(
        sanitize_layer_name("Group / child").as_deref(),
        Some("Group / child")
    );
    assert_eq!(sanitize_layer_name(""), None);
    assert_eq!(sanitize_layer_name("   \t\n "), None);
    assert_eq!(
        sanitize_layer_name("\u{00a0}"),
        None,
        "non-breaking space is trimmed"
    );
    // 128 characters (not bytes) are kept; multibyte names are cut on a char boundary.
    let long = "x".repeat(300);
    let sanitized = sanitize_layer_name(&long).expect("name");
    assert_eq!(sanitized.chars().count(), 128);
    let umlauts = "ä".repeat(200);
    let sanitized = sanitize_layer_name(&umlauts).expect("name");
    assert_eq!(sanitized.chars().count(), 128);
    assert!(std::str::from_utf8(sanitized.as_bytes()).is_ok());
    // Default dialog values (name empty, visible, 100 %, Normal).
    let draft = PropertiesDraft::default();
    assert!(draft.path.is_empty());
    assert!(draft.name.is_empty());
    assert!(draft.visible);
    assert_eq!(draft.opacity, 1.0);
    assert_eq!(draft.blend, BlendMode::Normal);
    // `from_layer` copies every field (name/visible/opacity/blend/path).
    let mut doc = Document::new(4, 4);
    doc.layers_mut()[0].name = "Layer X".to_owned();
    doc.layers_mut()[0].visible = false;
    doc.layers_mut()[0].opacity = 0.4;
    doc.layers_mut()[0].blend_mode = BlendMode::Screen;
    let layer = &doc.layers()[0];
    let draft = PropertiesDraft {
        path: vec![0],
        name: layer.name.clone(),
        visible: layer.visible,
        opacity: layer.opacity,
        blend: layer.blend_mode,
    };
    assert_eq!(draft.path, vec![0]);
    assert_eq!(draft.name, "Layer X");
    assert!(!draft.visible);
    assert_eq!(draft.opacity, 0.4);
    assert_eq!(draft.blend, BlendMode::Screen);
}

// ---------------------------------------------------------------------------
// Apply: one history step, undo/redo, no-op, groups
// ---------------------------------------------------------------------------

#[test]
fn apply_all_properties_is_one_history_step_and_undoes_atomically() {
    let mut doc = Document::new(8, 8);
    let top = doc.layers().len() - 1;
    let mut history = History::new(4);
    let before = doc.snapshot();
    let draft = PropertiesDraft {
        path: vec![top],
        name: "  New Name  ".to_owned(),
        visible: false,
        opacity: 0.5,
        blend: BlendMode::Multiply,
    };
    assert!(apply_properties(&mut doc, &[top], &draft));
    history.record_labeled(before, "Layer: properties");
    assert_eq!(history.undo_len(), 1, "exactly one history step");

    let layer = &doc.layers()[top];
    assert_eq!(layer.name, "New Name");
    assert!(!layer.visible);
    assert!((layer.opacity - 0.5).abs() < 1e-6);
    assert_eq!(layer.blend_mode, BlendMode::Multiply);

    let undo = history.undo(&doc).expect("undo");
    doc.restore(undo);
    let layer = &doc.layers()[top];
    assert_eq!(layer.name, "Background", "undo restores the original name");
    assert!(layer.visible);
    assert!((layer.opacity - 1.0).abs() < 1e-6);
    assert_eq!(layer.blend_mode, BlendMode::Normal);

    let redo = history.redo(&doc).expect("redo");
    doc.restore(redo);
    let layer = &doc.layers()[top];
    assert!(!layer.visible);
    assert_eq!(layer.blend_mode, BlendMode::Multiply);

    // Unchanged values are a no-op (no extra snapshot); empty names are rejected.
    let unchanged = PropertiesDraft {
        path: vec![top],
        name: "New Name".to_owned(),
        visible: false,
        opacity: 0.5,
        blend: BlendMode::Multiply,
    };
    assert!(!apply_properties(&mut doc, &[top], &unchanged));
    assert_eq!(history.undo_len(), 1);
    let empty = PropertiesDraft {
        path: vec![top],
        name: "   ".to_owned(),
        ..unchanged.clone()
    };
    assert!(!apply_properties(&mut doc, &[top], &empty));
    assert_eq!(doc.layers()[top].name, "New Name");
    assert_eq!(history.undo_len(), 1);
}

#[test]
fn opacity_is_clamped_and_nan_defaults_to_one() {
    // `Layer::set_opacity` clamps finite values and ignores NaN.
    let mut layer = Layer::new(1, "L", Surface::transparent(2, 2));
    layer.set_opacity(0.5);
    assert_eq!(layer.opacity, 0.5);
    layer.set_opacity(-3.0);
    assert_eq!(layer.opacity, 0.0);
    layer.set_opacity(5.0);
    assert_eq!(layer.opacity, 1.0);
    layer.set_opacity(f32::NAN);
    assert_eq!(layer.opacity, 1.0, "NaN is ignored (keeps previous)");
    // The dialog maps NaN to 1.0 and clamps before applying.
    let mut doc = Document::new(2, 2);
    let top = doc.layers().len() - 1;
    let draft = PropertiesDraft {
        path: vec![top],
        name: "L".to_owned(),
        visible: true,
        opacity: f32::NAN,
        blend: BlendMode::Normal,
    };
    assert!(apply_properties(&mut doc, &[top], &draft));
    assert!((doc.layers()[top].opacity - 1.0).abs() < 1e-6);
    let draft = PropertiesDraft {
        opacity: -0.5,
        ..draft
    };
    assert!(apply_properties(&mut doc, &[top], &draft));
    assert_eq!(doc.layers()[top].opacity, 0.0);
}

#[test]
fn group_properties_apply_to_the_group_node_without_touching_children() {
    let mut doc = grouped_document();
    let group = doc.layers().len() - 1;
    assert!(doc.layers()[group].is_group());
    let child_names: Vec<String> = doc.layers()[group]
        .children()
        .iter()
        .map(|child| child.name.clone())
        .collect();

    let before = doc.snapshot();
    let draft = PropertiesDraft {
        path: vec![group],
        name: "New group".to_owned(),
        visible: false,
        opacity: 0.25,
        blend: BlendMode::Screen,
    };
    assert!(apply_properties(&mut doc, &[group], &draft));
    let target = &doc.layers()[group];
    assert_eq!(target.name, "New group");
    assert!(!target.visible);
    assert_eq!(target.opacity, 0.25);
    assert_eq!(target.blend_mode, BlendMode::Screen);
    // Children are untouched.
    let child_names_after: Vec<String> = doc.layers()[group]
        .children()
        .iter()
        .map(|child| child.name.clone())
        .collect();
    assert_eq!(child_names, child_names_after);
    assert!(
        doc.layers()[group]
            .children()
            .iter()
            .all(|child| child.visible)
    );
    assert!(
        doc.layers()[group]
            .children()
            .iter()
            .all(|child| child.blend_mode == BlendMode::Normal)
    );

    doc.restore(before);
    assert!(!doc.layers()[group].name.is_empty());
    assert_eq!(doc.layers()[group].name, "Group");

    // Group children can be edited through their path independently.
    let child_draft = PropertiesDraft {
        path: vec![group, 1],
        name: "Child B new".to_owned(),
        visible: false,
        opacity: 0.7,
        blend: BlendMode::Overlay,
    };
    assert!(apply_properties(&mut doc, &[group, 1], &child_draft));
    assert_eq!(doc.layers()[group].children()[1].name, "Child B new");
    assert!(!doc.layers()[group].children()[1].visible);
    assert_eq!(
        doc.layers()[group].children()[1].blend_mode,
        BlendMode::Overlay
    );
    assert_eq!(doc.layers()[group].children()[0].name, "Child A");
    assert!(doc.layers()[group].children()[0].visible);
}

#[test]
fn group_metadata_roundtrips_through_project_and_undo() {
    let dir = common::TempDir::new("properties-group");
    let path = dir.file("group.vpaint");
    let mut doc = grouped_document();
    let group = doc.layers().len() - 1;
    doc.layers_mut()[group].name = "Metadaten".to_owned();
    doc.layers_mut()[group].visible = false;
    doc.layers_mut()[group].opacity = 0.35;
    doc.layers_mut()[group].blend_mode = BlendMode::ColorBurn;
    vpaint_io::save_project(&doc, &path).expect("save group project");
    let loaded = vpaint_io::load_project(&path).expect("load group project");
    let loaded_group = &loaded.layers()[group];
    assert_eq!(loaded_group.name, "Metadaten");
    assert!(!loaded_group.visible);
    assert!((loaded_group.opacity - 0.35).abs() < 1e-6);
    assert_eq!(loaded_group.blend_mode, BlendMode::ColorBurn);
}

// ---------------------------------------------------------------------------
// Image info rows (read-only)
// ---------------------------------------------------------------------------

fn info_value(rows: &[(&'static str, String)], label: &str) -> String {
    rows.iter()
        .find(|(key, _)| *key == label)
        .map(|(_, value)| value.clone())
        .unwrap_or_else(|| panic!("missing info row {label}"))
}

/// Mirror of `image_info_rows`.
fn info_rows(doc: &Document, backend: &str) -> Vec<(&'static str, String)> {
    let selection = match doc.selection() {
        None => "no selection".to_owned(),
        Some(selection) => match selection.bounds() {
            Some(bounds) => format!(
                "{}×{} at ({}, {})",
                bounds.width, bounds.height, bounds.x, bounds.y
            ),
            None => "empty selection".to_owned(),
        },
    };
    let (dpi_x, dpi_y) = doc.dpi();
    vec![
        ("Dimensions", format!("{}×{} px", doc.width(), doc.height())),
        ("Resolution", format_dpi(dpi_x, dpi_y)),
        (
            "Layers",
            format!(
                "{} top-level, {} total",
                doc.layers().len(),
                doc.total_layer_count()
            ),
        ),
        ("Active path", format_active_path(doc.active_path())),
        ("Selection", selection),
        ("GPU backend", backend.to_owned()),
    ]
}

#[test]
fn image_info_rows_report_size_dpi_layers_path_selection_and_backend() {
    let mut doc = grouped_document();
    doc.set_selection(Some(Selection::rectangle(8, 6, Rect::new(1, 2, 3, 4))));
    doc.set_active_path(&[0]);
    let rows = info_rows(&doc, "Vulkan · RADV PHOENIX");
    assert_eq!(rows.len(), 6, "six read-only fields");
    assert_eq!(info_value(&rows, "Dimensions"), "8×6 px");
    assert_eq!(info_value(&rows, "Resolution"), "300×150 DPI");
    assert_eq!(info_value(&rows, "Layers"), "2 top-level, 4 total");
    assert_eq!(info_value(&rows, "Active path"), "Layer 1");
    assert_eq!(info_value(&rows, "Selection"), "3×4 at (1, 2)");
    assert_eq!(info_value(&rows, "GPU backend"), "Vulkan · RADV PHOENIX");

    // Read-only contract: computing the rows never mutates the document.
    let snapshot = doc.snapshot();
    let _ = info_rows(&doc, "CPU");
    assert_eq!(doc.snapshot().width, snapshot.width);
    assert_eq!(doc.layers().len(), snapshot.layers.len());
    assert_eq!(doc.dpi(), (300.0, 150.0));

    // Group child path and empty selection variants.
    doc.set_active_path(&[1, 1]);
    doc.set_selection(None);
    let rows = info_rows(&doc, "CPU");
    assert_eq!(info_value(&rows, "Active path"), "Layer 2 / child 2");
    assert_eq!(info_value(&rows, "Selection"), "no selection");
    doc.set_selection(Some(Selection::empty(8, 6)));
    let rows = info_rows(&doc, "CPU");
    assert_eq!(info_value(&rows, "Selection"), "empty selection");
}

#[test]
fn image_info_formatting_helpers_match_the_dialog() {
    // DPI formatting: integer values without decimals, one decimal otherwise.
    assert_eq!(format_dpi(96.0, 96.0), "96×96 DPI");
    assert_eq!(format_dpi(300.0, 150.0), "300×150 DPI");
    assert_eq!(format_dpi(72.5, 144.5), "72.5×144.5 DPI");
    assert_eq!(format_dpi(96.04, 95.97), "96×96 DPI");
    assert_eq!(format_dpi(f32::NAN, 5000.0), "96×1000 DPI");
    // Active path formatting.
    assert_eq!(format_active_path(&[]), "(none)");
    assert_eq!(format_active_path(&[0]), "Layer 1");
    assert_eq!(format_active_path(&[2, 1]), "Layer 3 / child 2");
    assert_eq!(format_active_path(&[0, 1, 2]), "(invalid)");
}

#[test]
fn layer_id_and_defaults_stay_unique_for_new_dialogs() {
    // Dialog identity uses the stable layer id, not the position.
    let mut doc = Document::new(4, 4);
    let first_id: LayerId = doc.layers()[0].id;
    let second = doc.add_layer("Top");
    let second_id = doc.layers()[second].id;
    assert_ne!(first_id, second_id);
    assert_eq!(doc.add_layer("Still above"), doc.layers().len() - 1);
    // A group gets its own id and keeps children ids.
    let group = doc.add_group("Group");
    let group_id = doc.layers()[group].id;
    assert_ne!(group_id, first_id);
    assert_ne!(group_id, second_id);
    let child = doc.layers()[group].children().first().map(|child| child.id);
    assert!(child.is_none(), "fresh group has no children");
}
