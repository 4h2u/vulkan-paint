//! Cross-crate/headless contract tests for the layer thumbnails.
//!
//! The thumbnail helpers (`thumbnail_dimensions`, `thumbnail_image`,
//! `ThumbnailCache`, `refresh_thumbnail_cache`) and the row builder
//! (`layer_tree_rows`) live in the bin crate and are covered by
//! `cargo test -p vpaint-app thumbnail`/`row`. This file pins the headless
//! contract: the documented aspect/clamp formula, the 40 px display box, the
//! LayerId→thumbnail cache source set (including group composites/children and
//! stale removal) and the row/tree consistency.

use std::collections::{HashMap, HashSet};

use vpaint_core::{Document, Layer, LayerId, Point, Rgba8, Surface};

const MAX_THUMBNAIL_SIZE: u32 = 48;
const THUMB_BOX: f32 = 40.0;

/// Independent reference of `thumbs::thumbnail_dimensions`: longest edge at most
/// 48 px, aspect preserved by rounding, both sides at least 1 px, no upscaling,
/// and `(0, 0)` for empty surfaces.
fn thumbnail_dimensions(width: u32, height: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (0, 0);
    }
    let longest = width.max(height);
    if longest <= MAX_THUMBNAIL_SIZE {
        return (width, height);
    }
    let scale = f64::from(MAX_THUMBNAIL_SIZE) / f64::from(longest);
    (
        (f64::from(width) * scale).round().max(1.0) as u32,
        (f64::from(height) * scale).round().max(1.0) as u32,
    )
}

/// Independent reference of the panel's display sizing: fit the thumbnail into a
/// 40 px box (never upscale) and keep at least 1 px.
fn display_size(thumb_width: u32, thumb_height: u32) -> (f32, f32) {
    let (w, h) = (thumb_width as f32, thumb_height as f32);
    let scale = (THUMB_BOX / w.max(h)).min(1.0);
    ((w * scale).max(1.0), (h * scale).max(1.0))
}

/// Headless mirror of `app::layer_tree_rows`: top-level layers topmost-first,
/// expanded group children topmost-first below their group.
fn tree_rows(doc: &Document, collapsed: &HashSet<usize>) -> Vec<(Vec<usize>, LayerId, usize)> {
    let mut rows = Vec::new();
    for top in (0..doc.layers().len()).rev() {
        let layer = &doc.layers()[top];
        rows.push((vec![top], layer.id, 0));
        if layer.is_group() && !collapsed.contains(&top) {
            for child in (0..layer.children().len()).rev() {
                rows.push((vec![top, child], layer.children()[child].id, 1));
            }
        }
    }
    rows
}

/// Headless mirror of `thumbs::thumbnail_sources`: every top-level layer plus
/// group children; group thumbnails use the composited `render_layers()` surface.
fn cache_source_ids(doc: &Document) -> Vec<LayerId> {
    let rendered = doc.render_layers();
    let mut ids = Vec::new();
    for (top, layer) in doc.layers().iter().enumerate() {
        if layer.is_group() {
            if rendered.get(top).is_some() {
                ids.push(layer.id);
            }
            for child in layer.children() {
                ids.push(child.id);
            }
        } else {
            ids.push(layer.id);
        }
    }
    ids
}

fn sample_group_document() -> Document {
    let mut doc = Document::new(8, 6);
    doc.active_layer_mut().surface = Surface::new(8, 6, Rgba8::opaque(10, 20, 30));
    let mut group = Layer::group(2, "Gruppe", 8, 6, vec![]);
    let mut child_a = Layer::new(10, "Kind A", Surface::new(8, 6, Rgba8::RED));
    child_a.surface.set(Point::new(1, 1), Rgba8::WHITE);
    let child_b = Layer::new(11, "Kind B", Surface::new(8, 6, Rgba8::BLUE));
    group.children = vec![child_a, child_b];
    let top = Layer::new(3, "Oben", Surface::new(8, 6, Rgba8::GREEN));
    let mut doc = Document::from_layers(
        8,
        6,
        "rows",
        vec![
            Layer::new(1, "Hintergrund", Surface::new(8, 6, Rgba8::BLACK)),
            top,
            group,
        ],
    )
    .expect("document");
    doc.set_active_index(0);
    doc
}

// ---------------------------------------------------------------------------
// Dimensions / aspect / display box
// ---------------------------------------------------------------------------

#[test]
fn thumbnail_dimensions_reference_keeps_aspect_and_clamps() {
    for (width, height, expected) in [
        (100u32, 50u32, (48u32, 24u32)),
        (50, 100, (24, 48)),
        (48, 48, (48, 48)),
        (49, 49, (48, 48)),
        (40, 20, (40, 20)),
        (1, 1, (1, 1)),
        (1000, 1, (48, 1)),
        (16384, 8192, (48, 24)),
        (95, 47, (48, 24)),
        (97, 49, (48, 24)),
        (1, 100, (1, 48)),
        (999, 999, (48, 48)),
        (0, 10, (0, 0)),
        (10, 0, (0, 0)),
        (0, 0, (0, 0)),
    ] {
        assert_eq!(
            thumbnail_dimensions(width, height),
            expected,
            "{width}x{height}"
        );
    }
}

#[test]
fn thumbnail_dimensions_never_upscale_and_keep_both_sides_positive() {
    for width in (1u32..=200).step_by(7) {
        for height in (1u32..=200).step_by(11) {
            let (thumb_width, thumb_height) = thumbnail_dimensions(width, height);
            assert!(thumb_width >= 1 && thumb_height >= 1, "{width}x{height}");
            let longest = width.max(height);
            if longest <= MAX_THUMBNAIL_SIZE {
                assert_eq!((thumb_width, thumb_height), (width, height), "no upscaling");
            } else {
                assert_eq!(
                    thumb_width.max(thumb_height),
                    MAX_THUMBNAIL_SIZE,
                    "{width}x{height}: the long edge must be clamped to 48"
                );
                // Each side is the rounded scaled value (at least 1 px).
                let scale = f64::from(MAX_THUMBNAIL_SIZE) / f64::from(longest);
                let expected_width = (f64::from(width) * scale).round().max(1.0);
                let expected_height = (f64::from(height) * scale).round().max(1.0);
                assert_eq!(
                    f64::from(thumb_width),
                    expected_width,
                    "{width}x{height} width"
                );
                assert_eq!(
                    f64::from(thumb_height),
                    expected_height,
                    "{width}x{height} height"
                );
            }
            // Nothing is ever upscaled.
            assert!(thumb_width <= width.max(MAX_THUMBNAIL_SIZE));
        }
    }
}

#[test]
fn display_box_fits_thumbnails_into_40_pixels() {
    for (width, height) in [
        (48u32, 24u32),
        (24, 48),
        (48, 48),
        (1, 48),
        (40, 20),
        (8, 8),
    ] {
        let (display_width, display_height) = display_size(width, height);
        assert!(display_width <= THUMB_BOX + 1e-3, "{width}x{height} width");
        assert!(
            display_height <= THUMB_BOX + 1e-3,
            "{width}x{height} height"
        );
        assert!(display_width >= 1.0 && display_height >= 1.0);
        let ratio = display_width / display_height;
        let expected_ratio = width as f32 / height as f32;
        if display_width > 1.0 && display_height > 1.0 {
            assert!(
                (ratio / expected_ratio - 1.0).abs() < 1e-5,
                "{width}x{height}: display aspect"
            );
        }
        // Thumbnails already inside the box are not scaled up.
        if width.max(height) <= THUMB_BOX as u32 {
            assert_eq!(
                (display_width, display_height),
                (width as f32, height as f32)
            );
        }
    }
    // Zero-sized thumbnails never reach the display path (UI placeholder).
    assert_eq!(thumbnail_dimensions(0, 0), (0, 0));
}

// ---------------------------------------------------------------------------
// Cache sources / stale removal
// ---------------------------------------------------------------------------

#[test]
fn cache_sources_match_the_expanded_tree_rows() {
    let doc = sample_group_document();
    let expanded = tree_rows(&doc, &HashSet::new());
    let sources = cache_source_ids(&doc);
    let row_ids: HashSet<LayerId> = expanded.iter().map(|(_, id, _)| *id).collect();
    let source_ids: HashSet<LayerId> = sources.iter().copied().collect();
    assert_eq!(
        row_ids, source_ids,
        "every visible row has a thumbnail source (cache is collected in document order)"
    );
    // Rows are topmost-first: top layer, then the group, then its children.
    assert_eq!(expanded[0].0, vec![2], "topmost layer (group) first");
    assert_eq!(expanded[0].2, 0);
    assert_eq!(
        expanded[1].0,
        vec![2, 1],
        "children topmost-first below the group"
    );
    assert_eq!(expanded[2].0, vec![2, 0]);
    assert_eq!(expanded[3].0, vec![1]);
    assert_eq!(expanded[4].0, vec![0]);
    // Unique ids for all rows (and the cache key set).
    let unique: HashSet<LayerId> = sources.iter().copied().collect();
    assert_eq!(unique.len(), sources.len());
}

#[test]
fn collapsed_groups_hide_children_but_keep_them_cached() {
    let doc = sample_group_document();
    // Group index 2 is the group (layers: 0=Hintergrund, 1=Oben, 2=Gruppe).
    let mut collapsed = HashSet::new();
    collapsed.insert(2);
    let collapsed_rows = tree_rows(&doc, &collapsed);
    assert_eq!(collapsed_rows.len(), 3, "children are hidden");
    assert!(collapsed_rows.iter().all(|(path, _, _)| path.len() == 1));
    // The cache still contains the children so expanding is instant.
    let sources = cache_source_ids(&doc);
    assert_eq!(sources.len(), 5, "background + top + group + 2 children");
    for child in doc.layers()[2].children() {
        assert!(sources.contains(&child.id));
    }
}

#[test]
fn stale_ids_are_removed_from_the_cache() {
    // Model the cache as a LayerId -> (surface size) map like ThumbnailCache.
    let doc = sample_group_document();
    let mut cache: HashMap<LayerId, (u32, u32)> = cache_source_ids(&doc)
        .into_iter()
        .map(|id| (id, (48, 48)))
        .collect();
    assert_eq!(cache.len(), 5);

    // Refresh against a smaller document: only its ids may remain.
    let mut reduced = Document::new(4, 4);
    reduced.active_layer_mut().surface = Surface::new(4, 4, Rgba8::WHITE);
    let keep: HashSet<LayerId> = cache_source_ids(&reduced).into_iter().collect();
    cache.retain(|id, _| keep.contains(id));
    assert_eq!(cache.len(), 1);
    assert!(cache.contains_key(&reduced.layers()[0].id));
    for layer in doc.layers() {
        if layer.id != reduced.layers()[0].id {
            assert!(!cache.contains_key(&layer.id), "stale id must be removed");
        }
    }
}

#[test]
fn group_thumbnails_use_the_rendered_composite_surface() {
    // Large document: group composite has document dimensions, so the thumbnail
    // is derived from render_layers() and clamped like any other surface.
    let mut doc = Document::new(100, 50);
    let group = doc.add_group("Gruppe");
    assert!(doc.add_layer_to_group(group, "Kind").is_some());
    doc.layers_mut()[group].children_mut()[0].surface =
        Surface::new(100, 50, Rgba8::opaque(9, 8, 7));
    let rendered = doc.render_layers();
    let group_layer = rendered
        .iter()
        .find(|layer| layer.is_group())
        .or_else(|| {
            rendered
                .iter()
                .find(|layer| layer.id == doc.layers()[group].id)
        })
        .expect("rendered group placeholder");
    assert_eq!(
        (group_layer.surface.width(), group_layer.surface.height()),
        (100, 50)
    );
    assert_eq!(thumbnail_dimensions(100, 50), (48, 24));
    // Children are thumbnailed from their own surfaces.
    let child = &doc.layers()[group].children()[0];
    assert_eq!(
        thumbnail_dimensions(child.surface.width(), child.surface.height()),
        (48, 24)
    );
}

// ---------------------------------------------------------------------------
// LayerId / tree stability
// ---------------------------------------------------------------------------

#[test]
fn layer_ids_survive_surface_edits_and_undo() {
    let mut doc = Document::new(8, 6);
    let id = doc.layers()[0].id;
    let snapshot = doc.snapshot();
    doc.active_layer_mut().surface.fill(Rgba8::opaque(1, 2, 3));
    assert_eq!(doc.layers()[0].id, id, "surface edits keep the LayerId");
    doc.restore(snapshot);
    assert_eq!(doc.layers()[0].id, id, "undo restores the same LayerId");
    // New layers get fresh unique ids; removed layers disappear from the tree.
    let extra = doc.add_layer("Extra");
    let extra_id = doc.layers()[extra].id;
    assert_ne!(extra_id, id);
    let ids: HashSet<LayerId> = cache_source_ids(&doc).into_iter().collect();
    assert!(ids.contains(&id) && ids.contains(&extra_id));
    assert!(doc.remove_layer(extra));
    let ids: HashSet<LayerId> = cache_source_ids(&doc).into_iter().collect();
    assert!(!ids.contains(&extra_id));
    assert!(ids.contains(&id));
}

#[test]
fn empty_surfaces_have_no_thumbnail_source() {
    // Document::new clamps to >= 1, so empty surfaces can only appear in malformed
    // layer trees; the documented contract is (0, 0) dimensions and no image.
    assert_eq!(thumbnail_dimensions(0, 0), (0, 0));
    assert_eq!(thumbnail_dimensions(0, 5), (0, 0));
    assert_eq!(thumbnail_dimensions(5, 0), (0, 0));
    // A 1x1 document still has a valid thumbnail.
    let doc = Document::from_surface(Surface::new(1, 1, Rgba8::BLACK), "tiny");
    assert_eq!(cache_source_ids(&doc).len(), 1);
    assert_eq!(thumbnail_dimensions(1, 1), (1, 1));
}
