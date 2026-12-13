//! Cross-crate tests: layer groups.
//!
//! Groups are bitmaps-with-children: the children composite into the group
//! surface, then the group's own visibility/opacity/blend mode applies when the
//! group is composited into the document. The tests validate the documented
//! composition against an independent recursive reference, the structure
//! operations (group/ungroup/move/add/active path), recursive canvas
//! transformations, flatten/merge-down, snapshots/undo and the flat
//! `render_layers()` contract the GPU consumes. GPU group rendering itself is
//! covered by the `vpaint-gpu` tests; here we additionally verify that a group
//! document is accepted by the headless engine.

mod common;

use common::gpu::headless_engine;
use vpaint_core::{
    BlendMode, Document, History, Layer, Point, Rect, ResampleFilter, Rgba8, Surface, blend_over,
};

fn px(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn solid(width: u32, height: u32, color: Rgba8) -> Surface {
    Surface::new(width, height, color)
}

/// Independent recursive compositor following the documented rules: skip
/// non-contributing layers, composite group children first, then blend the group
/// as a whole.
fn reference_composite(layers: &[Layer], width: u32, height: u32) -> Surface {
    let mut out = Surface::transparent(width, height);
    for layer in layers {
        if !layer.visible || layer.opacity <= 0.0 {
            continue;
        }
        let source = if layer.is_group() {
            reference_composite(&layer.children, width, height)
        } else {
            layer.surface.clone()
        };
        for (destination, source_pixel) in out.pixels_mut().iter_mut().zip(source.pixels()) {
            *destination = blend_over(*destination, *source_pixel, layer.blend_mode, layer.opacity);
        }
    }
    out
}

fn visual_eq(actual: &Surface, expected: &Surface) -> bool {
    actual.width() == expected.width()
        && actual.height() == expected.height()
        && actual
            .pixels()
            .iter()
            .zip(expected.pixels())
            .all(|(a, e)| (a.a == 0 && e.a == 0) || a == e)
}

/// Bitmap + group + bitmap document with group metadata set by the caller.
fn grouped_document(
    width: u32,
    height: u32,
    group_visible: bool,
    group_opacity: f32,
    group_blend: BlendMode,
) -> Document {
    let background = Layer::new(1, "Background", solid(width, height, Rgba8::BLACK));
    let mut top = Layer::new(3, "Top", solid(width, height, px(10, 200, 30, 128)));
    top.opacity = 0.8;

    let mut group = Layer::group(
        2,
        "Group",
        width,
        height,
        vec![
            Layer::new(10, "red", solid(width, height, px(255, 0, 0, 200))),
            Layer::new(11, "blue", solid(width, height, px(0, 0, 255, 128))),
        ],
    );
    group.visible = group_visible;
    group.opacity = group_opacity;
    group.blend_mode = group_blend;

    Document::from_layers(width, height, "groups", vec![background, group, top]).expect("document")
}

// ---------------------------------------------------------------------------
// Construction / metadata
// ---------------------------------------------------------------------------

#[test]
fn group_construction_flattens_nested_groups() {
    let inner = Layer::group(
        5,
        "inner",
        3,
        2,
        vec![Layer::new(6, "leaf-a", solid(3, 2, Rgba8::WHITE))],
    );
    let outer = Layer::group(
        7,
        "outer",
        3,
        2,
        vec![Layer::new(8, "leaf-b", solid(3, 2, Rgba8::BLACK)), inner],
    );
    assert!(outer.is_group());
    // Nested groups are flattened one level: both leaves are direct bitmaps.
    assert_eq!(outer.children.len(), 2);
    assert!(outer.children.iter().all(|child| !child.is_group()));
    assert_eq!(outer.children[0].name, "leaf-b");
    assert_eq!(outer.children[1].name, "leaf-a");
    // The group placeholder surface is a transparent document-sized bitmap.
    assert_eq!(outer.surface.size(), vpaint_core::Size::new(3, 2));
    assert!(outer.surface.pixels().iter().all(|pixel| pixel.a == 0));
    // A plain bitmap never has children.
    let bitmap = Layer::new(9, "bitmap", solid(3, 2, Rgba8::WHITE));
    assert!(!bitmap.is_group());
    assert!(bitmap.children().is_empty());
}

#[test]
fn group_metadata_is_recursive_and_serialisable() {
    let mut doc = grouped_document(3, 2, true, 0.4, BlendMode::Multiply);
    doc.layers_mut()[1].name = "Folder".into();

    let meta = doc.layer_meta();
    assert_eq!(meta.len(), 3);
    assert!(!meta[0].is_group);
    assert!(meta[1].is_group);
    assert_eq!(meta[1].name, "Folder");
    assert_eq!(meta[1].children.len(), 2);
    assert_eq!(meta[1].children[0].name, "red");
    assert_eq!(meta[1].children[1].name, "blue");
    assert!(!meta[1].children[0].is_group);
    assert!(meta[2].children.is_empty());

    let json = serde_json::to_string(&meta).expect("serialize meta");
    let back: Vec<vpaint_core::LayerMeta> = serde_json::from_str(&json).expect("deserialize meta");
    assert_eq!(back, meta, "LayerMeta tree must round-trip through serde");

    // Opacity clamping: NaN is ignored, out-of-range clamps.
    let mut layer = Layer::new(1, "l", solid(1, 1, Rgba8::WHITE));
    layer.set_opacity(f32::NAN);
    assert_eq!(layer.opacity, 1.0);
    layer.set_opacity(2.0);
    assert_eq!(layer.opacity, 1.0);
    layer.set_opacity(-1.0);
    assert_eq!(layer.opacity, 0.0);
    assert!(!layer.contributes());
    layer.set_opacity(0.5);
    assert!(layer.contributes());
    layer.visible = false;
    assert!(!layer.contributes());
    assert_eq!(doc.total_layer_count(), 5, "3 top-level + 2 children");
}

// ---------------------------------------------------------------------------
// Composition
// ---------------------------------------------------------------------------

#[test]
fn group_composition_matches_the_independent_reference() {
    for group_visible in [true, false] {
        for group_opacity in [0.0f32, 0.4, 1.0] {
            for group_blend in BlendMode::ALL {
                let doc = grouped_document(4, 3, group_visible, group_opacity, group_blend);
                assert_eq!(
                    doc.composite(),
                    reference_composite(doc.layers(), 4, 3),
                    "{group_blend:?} visible={group_visible} opacity={group_opacity}"
                );
            }
        }
    }
}

#[test]
fn group_visibility_opacity_and_blend_semantics() {
    // Group hidden: children do not contribute at all.
    let hidden = grouped_document(2, 2, false, 1.0, BlendMode::Normal);
    let hidden_composite = hidden.composite();
    let without_group = reference_composite(
        &[hidden.layers()[0].clone(), hidden.layers()[2].clone()],
        2,
        2,
    );
    assert_eq!(hidden_composite, without_group);

    // Group opacity 0: same as hidden.
    let transparent = grouped_document(2, 2, true, 0.0, BlendMode::Normal);
    assert_eq!(transparent.composite(), without_group);

    // Group children composite first; group opacity then scales that result.
    let full = grouped_document(2, 2, true, 1.0, BlendMode::Normal);
    let half = grouped_document(2, 2, true, 0.5, BlendMode::Normal);
    let group_surface = reference_composite(&full.layers()[1].children, 2, 2);
    let background = full.layers()[0].surface.clone();
    let mut expected_half = Surface::transparent(2, 2);
    for (index, slot) in expected_half.pixels_mut().iter_mut().enumerate() {
        *slot = blend_over(
            background.pixels()[index],
            group_surface.pixels()[index],
            BlendMode::Normal,
            0.5,
        );
    }
    // Compose the top layer on top for a direct comparison.
    let top = full.layers()[2].clone();
    for (destination, source) in expected_half
        .pixels_mut()
        .iter_mut()
        .zip(top.surface.pixels())
    {
        *destination = blend_over(*destination, *source, top.blend_mode, top.opacity);
    }
    assert_eq!(half.composite(), expected_half);
}

#[test]
fn hidden_group_child_is_ignored() {
    let mut doc = grouped_document(2, 2, true, 1.0, BlendMode::Normal);
    doc.layers_mut()[0].visible = true;
    doc.layers_mut()[2].visible = false; // hide the top bitmap for clarity
    doc.layers_mut()[1].children[0].visible = false; // hide the red child
    let composite = doc.composite();
    // Only background black + semi-transparent blue child over it.
    let blue = px(0, 0, 255, 128);
    let expected = blend_over(Rgba8::BLACK, blue, BlendMode::Normal, 1.0);
    assert_eq!(composite.get(Point::new(0, 0)), Some(expected));
}

#[test]
fn empty_group_is_transparent() {
    let mut doc = Document::new(3, 2);
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    let before = doc.composite();
    let index = doc.add_group("empty");
    assert_eq!(doc.layer_count(), 2);
    assert_eq!(
        doc.composite(),
        before,
        "empty group over background changes nothing"
    );

    let mut transparent = Document::new(3, 2);
    transparent.active_layer_mut().surface = Surface::transparent(3, 2);
    transparent.add_group("only group");
    transparent.layers_mut()[0].visible = false;
    assert!(
        transparent
            .composite()
            .pixels()
            .iter()
            .all(|pixel| pixel.a == 0)
    );
    assert_eq!(doc.layers()[index].children.len(), 0);
}

#[test]
fn render_layers_returns_synthetic_bitmaps_for_groups() {
    let mut doc = grouped_document(4, 3, true, 0.6, BlendMode::Screen);
    doc.layers_mut()[1].name = "Folder".into();
    let rendered = doc.render_layers();
    assert_eq!(
        rendered.len(),
        doc.layer_count(),
        "flat render list per top-level entry"
    );

    let bitmap = &rendered[0];
    assert!(!bitmap.is_group());
    assert_eq!(bitmap.id, doc.layers()[0].id);

    let synthetic = &rendered[1];
    assert!(!synthetic.is_group(), "GPU list has no groups");
    assert!(synthetic.children().is_empty());
    assert_eq!(synthetic.id, doc.layers()[1].id);
    assert_eq!(synthetic.name, "Folder");
    assert!(synthetic.visible);
    assert_eq!(synthetic.opacity, 0.6);
    assert_eq!(synthetic.blend_mode, BlendMode::Screen);
    assert_eq!(
        synthetic.surface,
        reference_composite(&doc.layers()[1].children, 4, 3),
        "synthetic surface must be the composited children"
    );
    assert_eq!(synthetic.surface.size(), doc.size());

    // Compositing the flat list equals compositing the tree.
    assert_eq!(
        reference_composite(&rendered, 4, 3),
        doc.composite(),
        "flat render list must composite identically"
    );
}

// ---------------------------------------------------------------------------
// Structure operations
// ---------------------------------------------------------------------------

#[test]
fn add_group_and_add_layer_to_group() {
    let mut doc = Document::new(4, 3);
    let group = doc.add_group("Group");
    assert_eq!(group, 1);
    assert_eq!(doc.layer_count(), 2);
    assert_eq!(doc.active_path(), &[1]);
    assert!(doc.layers()[1].is_group());

    let child = doc.add_layer_to_group(group, "child").expect("child");
    assert_eq!(child, 0);
    assert_eq!(doc.active_path(), &[1, 0]);
    assert_eq!(doc.total_layer_count(), 3);
    let child_id = doc.layers()[1].children[0].id;
    assert_ne!(child_id, doc.layers()[1].id, "child ids are unique");
    assert!(!doc.layers()[1].children[0].is_group());

    // Guards: missing group / bitmap target.
    assert!(doc.add_layer_to_group(0, "x").is_none());
    assert!(doc.add_layer_to_group(99, "x").is_none());

    // Painting goes to the active child.
    let mut doc2 = Document::new(2, 2);
    let group = doc2.add_group("g");
    let child = doc2.add_layer_to_group(group, "c").unwrap();
    doc2.active_layer_mut().surface.fill(Rgba8::WHITE);
    assert_eq!(
        doc2.layers()[group].children[child]
            .surface
            .get(Point::new(0, 0)),
        Some(Rgba8::WHITE),
        "active_layer_mut must address the child"
    );
    assert_eq!(
        doc2.layers()[0].surface.get(Point::new(0, 0)),
        Some(Rgba8::WHITE),
        "background untouched"
    );
}

#[test]
fn group_layer_wraps_a_bitmap_and_rejects_groups() {
    let mut doc = Document::new(2, 2);
    doc.layers_mut()[0].surface.fill(Rgba8::RED);
    let index = doc.group_layer(0, "wrapped").expect("wrap bitmap");
    assert_eq!(index, 0);
    assert!(doc.layers()[0].is_group());
    assert_eq!(doc.layers()[0].children.len(), 1);
    assert_eq!(doc.layers()[0].children[0].surface, solid(2, 2, Rgba8::RED));
    assert_eq!(doc.active_path(), &[0, 0]);
    assert_eq!(doc.total_layer_count(), 2);

    // A group cannot be wrapped again; out-of-range is rejected.
    assert!(doc.group_layer(0, "again").is_none());
    assert!(doc.group_layer(99, "x").is_none());
    assert!(doc.layer_count() == 1);
}

#[test]
fn ungroup_moves_children_to_the_top_level() {
    let mut doc = Document::from_layers(
        2,
        2,
        "ungroup",
        vec![
            Layer::new(1, "bottom", solid(2, 2, Rgba8::BLACK)),
            Layer::group(
                2,
                "group",
                2,
                2,
                vec![
                    Layer::new(10, "a", solid(2, 2, Rgba8::RED)),
                    Layer::new(11, "b", solid(2, 2, Rgba8::GREEN)),
                ],
            ),
            Layer::new(3, "top", solid(2, 2, Rgba8::BLUE)),
        ],
    )
    .expect("document");
    doc.set_active_path(&[1, 0]);
    assert!(doc.ungroup(1));
    assert_eq!(doc.layer_count(), 4);
    let names: Vec<&str> = doc.layers().iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["bottom", "a", "b", "top"]);
    assert!(doc.layers().iter().all(|layer| !layer.is_group()));
    assert_eq!(doc.active_path(), &[1], "active child becomes top-level");
    assert_eq!(doc.total_layer_count(), 4);

    // Guards: non-group, out-of-range.
    assert!(!doc.ungroup(0));
    assert!(!doc.ungroup(99));
}

#[test]
fn ungroup_rejects_dissolving_the_only_empty_group() {
    let mut doc = Document::new(2, 2);
    doc.layers_mut()[0].visible = false;
    let mut only =
        Document::from_layers(2, 2, "only", vec![Layer::group(1, "g", 2, 2, Vec::new())])
            .expect("document");
    assert!(
        !only.ungroup(0),
        "removing the last (empty) layer via ungroup must be rejected"
    );
    assert_eq!(only.layer_count(), 1);
    // With another top-level layer present, dissolving an empty group works.
    let mut doc2 = Document::new(2, 2);
    doc2.add_group("empty");
    assert!(doc2.ungroup(1));
    assert_eq!(doc2.layer_count(), 1);
    let _ = &mut doc;
}

#[test]
fn move_layer_into_group_adjusts_indices_and_active_path() {
    let mut doc = Document::from_layers(
        2,
        2,
        "move",
        vec![
            Layer::new(1, "base", solid(2, 2, Rgba8::BLACK)),
            Layer::new(2, "mover", solid(2, 2, Rgba8::WHITE)),
            Layer::group(3, "group", 2, 2, Vec::new()),
        ],
    )
    .expect("document");
    doc.set_active_index(1);
    assert!(doc.move_layer_into_group(1, 2));
    assert_eq!(doc.layer_count(), 2);
    let group = &doc.layers()[1];
    assert!(group.is_group());
    assert_eq!(group.children.len(), 1);
    assert_eq!(group.children[0].surface, solid(2, 2, Rgba8::WHITE));
    assert_eq!(
        doc.active_path(),
        &[1, 0],
        "active layer follows into the group"
    );

    // Guards: cannot move a group into a group, cannot move into itself/bitmap.
    assert!(!doc.move_layer_into_group(1, 1));
    assert!(!doc.move_layer_into_group(0, 0));
    assert!(!doc.move_layer_into_group(0, 99));
}

#[test]
fn active_path_validation_and_child_addressing() {
    let mut doc = grouped_document(2, 2, true, 1.0, BlendMode::Normal);
    // Valid top-level and child paths.
    assert!(doc.set_active_path(&[0]));
    assert_eq!(doc.active_index(), 0);
    assert_eq!(doc.active_child_index(), None);
    assert!(doc.set_active_path(&[1, 1]));
    assert_eq!(doc.active_index(), 1);
    assert_eq!(doc.active_child_index(), Some(1));
    assert_eq!(doc.active_layer().name, "blue");
    doc.active_layer_mut().opacity = 0.25;
    assert_eq!(doc.layers()[1].children[1].opacity, 0.25);

    // Invalid paths leave the active path unchanged.
    let before = doc.active_path().to_vec();
    for path in [vec![], vec![0, 0], vec![2, 0], vec![1, 2], vec![1, 0, 0]] {
        assert!(
            !doc.set_active_path(&path),
            "path {path:?} must be rejected"
        );
        assert_eq!(doc.active_path(), before.as_slice());
    }
    // The bitmap at index 0 is not a group, so [0, child] is invalid.
    assert!(!doc.set_active_path(&[0, 0]));

    // set_active_index resets the path to a top-level layer.
    doc.set_active_index(2);
    assert_eq!(doc.active_path(), &[2]);
    assert_eq!(doc.active_child_index(), None);
    doc.set_active_index(99);
    assert_eq!(doc.active_path(), &[2], "out-of-range index is ignored");
}

#[test]
fn snapshots_deep_copy_groups_and_active_path() {
    let mut doc = grouped_document(3, 2, true, 0.5, BlendMode::Multiply);
    doc.set_active_path(&[1, 0]);
    let snapshot = doc.snapshot();
    assert_eq!(snapshot.active_path, vec![1, 0]);
    assert_eq!(snapshot.layers.len(), 3);

    // Mutate the tree deeply: snapshot must not change.
    doc.layers_mut()[1].children[0].surface.fill(Rgba8::WHITE);
    doc.layers_mut()[1].opacity = 0.1;
    doc.add_layer("new");
    assert_eq!(
        snapshot.layers[1].children[0].surface,
        solid(3, 2, px(255, 0, 0, 200)),
        "snapshot children are deep copies"
    );
    assert_eq!(snapshot.layers.len(), 3);
    assert_eq!(snapshot.layers[1].opacity, 0.5);

    // Restore brings back the whole tree and the active path.
    doc.restore(snapshot);
    assert_eq!(doc.active_path(), &[1, 0]);
    assert_eq!(doc.layer_count(), 3);
    assert_eq!(doc.layers()[1].opacity, 0.5);
    assert_eq!(
        doc.layers()[1].children[0].surface,
        solid(3, 2, px(255, 0, 0, 200))
    );
}

#[test]
fn structural_group_edits_are_undoable() {
    let mut doc = Document::new(3, 2);
    let mut history = History::new(8);
    let initial = doc.snapshot();
    history.record(initial.clone());

    let group = doc.add_group("group");
    history.record(doc.snapshot());
    doc.add_layer_to_group(group, "child");
    history.record(doc.snapshot());
    assert!(doc.ungroup(group));
    assert_eq!(
        doc.total_layer_count(),
        2,
        "background + child at top level"
    );

    // Undo ungroup -> group with child again.
    let previous = history.undo(&doc).expect("undo ungroup");
    doc.restore(previous);
    assert_eq!(doc.layer_count(), 2);
    assert!(doc.layers()[group].is_group());
    assert_eq!(doc.layers()[group].children.len(), 1);

    // Undo add-child -> empty group.
    let previous = history.undo(&doc).expect("undo add child");
    doc.restore(previous);
    assert_eq!(doc.layers()[group].children.len(), 0);

    // Undo add-group -> initial single background layer.
    let previous = history.undo(&doc).expect("undo add group");
    doc.restore(previous);
    assert_eq!(doc.layer_count(), 1);
    assert_eq!(doc.snapshot().layers, initial.layers);
}

// ---------------------------------------------------------------------------
// Recursive transformations / flatten / merge-down
// ---------------------------------------------------------------------------

#[test]
fn recursive_transformations_apply_to_group_children() {
    // Rotation / flip: every child surface is transformed like its original.
    let mut rotated = grouped_document(3, 2, true, 1.0, BlendMode::Normal);
    let originals: Vec<Surface> = rotated.layers()[1]
        .children
        .iter()
        .map(|child| child.surface.clone())
        .collect();
    assert!(rotated.rotate_90_cw());
    assert_eq!(rotated.size(), vpaint_core::Size::new(2, 3));
    for (child, original) in rotated.layers()[1].children.iter().zip(&originals) {
        assert_eq!(child.surface, original.rotated_90_cw());
        assert_eq!(child.surface.size(), vpaint_core::Size::new(2, 3));
    }
    assert!(rotated.selection().is_none());

    let mut flipped = grouped_document(3, 2, true, 1.0, BlendMode::Normal);
    let originals: Vec<Surface> = flipped.layers()[1]
        .children
        .iter()
        .map(|child| child.surface.clone())
        .collect();
    assert!(flipped.flip_horizontal());
    for (child, original) in flipped.layers()[1].children.iter().zip(&originals) {
        assert_eq!(child.surface, original.flipped_horizontal());
    }

    // Crop: every child is cropped to the same window.
    let mut cropped = grouped_document(4, 3, true, 1.0, BlendMode::Normal);
    let originals: Vec<Surface> = cropped.layers()[1]
        .children
        .iter()
        .map(|child| child.surface.clone())
        .collect();
    assert!(cropped.crop(Rect::new(1, 1, 2, 2)));
    for (child, original) in cropped.layers()[1].children.iter().zip(&originals) {
        assert_eq!(
            child.surface,
            original.cropped(Rect::new(1, 1, 2, 2)).unwrap()
        );
    }

    // Resize: every child is resampled with the requested filter.
    let mut resized = grouped_document(3, 2, true, 1.0, BlendMode::Normal);
    let originals: Vec<Surface> = resized.layers()[1]
        .children
        .iter()
        .map(|child| child.surface.clone())
        .collect();
    assert!(resized.resize_image(6, 4, ResampleFilter::Bilinear));
    for (child, original) in resized.layers()[1].children.iter().zip(&originals) {
        assert_eq!(
            child.surface,
            original.resampled(6, 4, ResampleFilter::Bilinear)
        );
    }
}

#[test]
fn flatten_collapses_the_group_tree() {
    let mut doc = grouped_document(4, 3, true, 0.5, BlendMode::Multiply);
    let composed = doc.composite();
    doc.flatten();
    assert_eq!(doc.layer_count(), 1);
    assert_eq!(doc.total_layer_count(), 1);
    assert!(!doc.layers()[0].is_group());
    assert!(doc.layers()[0].children.is_empty());
    assert_eq!(doc.active_path(), &[0]);
    assert!(
        visual_eq(&doc.composite(), &composed),
        "flatten must preserve the visible composite"
    );
}

#[test]
fn merge_down_reduces_groups_to_bitmaps() {
    // Group above a bitmap: the group composites internally, then merges down.
    let width = 4;
    let height = 3;
    let doc = grouped_document(width, height, true, 0.7, BlendMode::Screen);
    let mut merged = doc.clone();
    let lower = doc.layers()[0].clone();
    let upper = doc.layers()[1].clone();
    let expected_upper = reference_composite(&upper.children, width, height);
    let mut expected = Surface::transparent(width, height);
    for (index, slot) in expected.pixels_mut().iter_mut().enumerate() {
        let base = lower.surface.pixels()[index].scaled_alpha(lower.opacity);
        *slot = blend_over(
            base,
            expected_upper.pixels()[index],
            upper.blend_mode,
            upper.opacity,
        );
    }
    assert!(merged.merge_down(1), "group can merge down onto a bitmap");
    assert_eq!(merged.layer_count(), 2);
    assert!(!merged.layers()[0].is_group(), "lower becomes a bitmap");
    assert_eq!(merged.layers()[0].surface, expected);
    assert_eq!(merged.layers()[0].blend_mode, BlendMode::Normal);
    assert_eq!(merged.layers()[0].opacity, 1.0);

    // Mixed visibility is rejected, bottom layer cannot merge.
    let mut mixed = grouped_document(2, 2, true, 1.0, BlendMode::Normal);
    mixed.layers_mut()[1].visible = false;
    let mixed_before = mixed.snapshot();
    assert!(!mixed.merge_down(1));
    assert_eq!(
        mixed.snapshot().layers,
        mixed_before.layers,
        "rejected merge changes nothing"
    );
    let mut bottom = grouped_document(2, 2, true, 1.0, BlendMode::Normal);
    assert!(!bottom.merge_down(0));
}

#[test]
fn duplicate_group_gets_fresh_ids_and_independent_surfaces() {
    let mut doc = grouped_document(2, 2, true, 1.0, BlendMode::Normal);
    let original_ids: Vec<u64> = {
        let mut ids = vec![doc.layers()[1].id];
        ids.extend(doc.layers()[1].children.iter().map(|child| child.id));
        ids
    };
    let duplicated = doc.duplicate_layer(1).expect("duplicate group");
    assert_eq!(duplicated, 2);
    let copy = doc.layers()[2].clone();
    assert!(copy.is_group());
    assert_eq!(copy.children.len(), 2);
    assert!(copy.name.ends_with("copy"));
    assert!(!original_ids.contains(&copy.id));
    for child in &copy.children {
        assert!(!original_ids.contains(&child.id), "child ids must be fresh");
    }
    assert_eq!(
        copy.children[0].surface,
        doc.layers()[1].children[0].surface,
        "pixels copied"
    );
    // Editing the copy does not affect the original.
    doc.layers_mut()[2].children[0].surface.fill(Rgba8::BLACK);
    assert_eq!(
        doc.layers()[1].children[0].surface,
        solid(2, 2, px(255, 0, 0, 200))
    );

    // Removing the original group keeps the copy and clamps the active path.
    assert!(doc.remove_layer(1));
    assert_eq!(doc.layer_count(), 3, "background + copy + top");
    assert!(doc.layers()[1].is_group());
    assert!(doc.active_path()[0] < doc.layer_count());
}

#[test]
fn ui_enable_rules_for_group_operations_are_enforced_by_the_core() {
    // Headless mirrors of the UI enable rules: groups can only wrap bitmaps,
    // ungroup only touches groups, moving into a group needs a bitmap target,
    // and the active path is at most two levels deep.
    let mut doc = Document::from_layers(
        2,
        2,
        "ui",
        vec![
            Layer::new(1, "bitmap", solid(2, 2, Rgba8::BLACK)),
            Layer::group(2, "group", 2, 2, Vec::new()),
        ],
    )
    .expect("document");

    // New group allowed; active path top-level.
    let group = doc.add_group("new group");
    assert_eq!(doc.active_path(), &[group]);

    // Wrap: only top-level bitmaps.
    assert!(doc.group_layer(0, "wrap bitmap").is_some());
    assert_eq!(doc.active_path(), &[0, 0]);

    // Ungroup: only groups (both the wrapped one and the empty one).
    assert!(doc.ungroup(0));
    assert!(!doc.ungroup(0), "bitmap cannot be ungrouped");

    // Move into group: source must be a bitmap, target a group.
    let bitmap_index = doc
        .layers()
        .iter()
        .position(|layer| !layer.is_group())
        .expect("bitmap present");
    let group_index = doc
        .layers()
        .iter()
        .position(|layer| layer.is_group())
        .expect("group present");
    assert!(doc.move_layer_into_group(bitmap_index, group_index));
    let moved_group = doc
        .layers()
        .iter()
        .position(|layer| layer.is_group() && !layer.children.is_empty())
        .expect("group with the moved child");
    assert_eq!(doc.active_path(), &[moved_group, 0]);

    // Depth limiting: only one child level can be active.
    assert!(!doc.set_active_path(&[moved_group, 0, 0]));
    // A bitmap has no child path; the empty remaining group has no children.
    let empty_group = doc
        .layers()
        .iter()
        .position(|layer| layer.is_group() && layer.children.is_empty())
        .expect("empty group");
    assert!(!doc.set_active_path(&[empty_group, 0]));
}

#[test]
fn gpu_engine_accepts_group_documents() {
    // The GPU consumes `render_layers()`. Pixel parity of group rendering is
    // tested exhaustively in `vpaint-gpu` (6 group tests); here we verify from
    // the QA side that a grouped document is accepted end-to-end.
    let Some(mut engine) = headless_engine("layer-groups") else {
        return;
    };
    let doc = grouped_document(13, 7, true, 0.5, BlendMode::Multiply);
    let _view = engine.composite(&doc);
    assert_eq!(engine.size(), (13, 7));
    assert!(engine.backend_info().to_lowercase().contains("vulkan"));
}
