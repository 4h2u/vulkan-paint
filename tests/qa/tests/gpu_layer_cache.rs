//! Cross-crate tests: the GPU layer-texture cache (`GpuEngine::composite`).
//!
//! The engine caches one `Rgba8Unorm` texture per rendered layer id with an
//! FNV-1a signature over `Surface::as_bytes()`; only changed visible layers are
//! uploaded, removed ids are pruned, hidden layers stay cached and a canvas size
//! change clears the whole cache (full re-upload). Groups are rendered from the
//! synthetic `render_layers()` bitmap (children are not uploaded). Public
//! counters: `last_layer_uploads()` / `cached_layer_count()`.
//!
//! Visual GPU-vs-CPU identity of the compositor is covered by the crate's own
//! headless tests (the display texture has no public readback); this file pins
//! the observable cache/upload behaviour.

mod common;

use vpaint_core::{Document, Layer, Point, Rgba8, Surface};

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

fn layered_document(width: u32, height: u32, layers: usize) -> Document {
    let mut surfaces: Vec<Layer> = (0..layers)
        .map(|index| {
            Layer::new(
                index as u64 + 1,
                format!("Layer {index}"),
                pattern(width, height, (index * 13) as u8),
            )
        })
        .collect();
    if surfaces.is_empty() {
        surfaces.push(Layer::new(1, "Background", pattern(width, height, 0)));
    }
    Document::from_layers(width, height, "gpu-cache", surfaces).expect("document")
}

fn change_layer(doc: &mut Document, index: usize, seed: u8) {
    doc.layers_mut()[index].surface = pattern(doc.width(), doc.height(), seed);
}

// ---------------------------------------------------------------------------
// Upload accounting
// ---------------------------------------------------------------------------

#[test]
fn first_composite_uploads_every_visible_layer() {
    let Some(mut engine) = common::gpu::headless_engine("layer-cache-first") else {
        return;
    };
    let doc = layered_document(6, 4, 3);
    engine.composite(&doc);
    assert_eq!(
        engine.last_layer_uploads(),
        3,
        "initial composite must upload all three layer textures"
    );
    assert_eq!(engine.cached_layer_count(), 3);
    assert_eq!(engine.size(), (6, 4));
}

#[test]
fn unchanged_composite_uploads_nothing() {
    let Some(mut engine) = common::gpu::headless_engine("layer-cache-unchanged") else {
        return;
    };
    let doc = layered_document(6, 4, 3);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 3);
    for frame in 0..3 {
        engine.composite(&doc);
        assert_eq!(
            engine.last_layer_uploads(),
            0,
            "frame {frame}: identical document must be served from the cache"
        );
        assert_eq!(engine.cached_layer_count(), 3);
    }
}

#[test]
fn changing_one_layer_uploads_exactly_one_texture() {
    let Some(mut engine) = common::gpu::headless_engine("layer-cache-one") else {
        return;
    };
    let mut doc = layered_document(6, 4, 4);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 4);

    // Change layer 1 by a single pixel: signature changes -> one upload.
    doc.layers_mut()[1]
        .surface
        .set(Point::new(0, 0), Rgba8::opaque(1, 2, 3));
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_eq!(engine.cached_layer_count(), 4);

    // Change two layers: two uploads.
    change_layer(&mut doc, 0, 77);
    change_layer(&mut doc, 3, 88);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 2);
    assert_eq!(engine.cached_layer_count(), 4);

    // No further changes: back to zero uploads.
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);
}

#[test]
fn added_layers_are_uploaded_and_removed_layers_are_pruned() {
    let Some(mut engine) = common::gpu::headless_engine("layer-cache-add-remove") else {
        return;
    };
    let mut doc = layered_document(5, 3, 2);
    engine.composite(&doc);
    assert_eq!(
        (engine.last_layer_uploads(), engine.cached_layer_count()),
        (2, 2)
    );

    // Add one layer -> exactly one new upload, cache grows by one.
    let added = doc.add_layer("New");
    doc.layers_mut()[added].surface = pattern(5, 3, 99);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_eq!(engine.cached_layer_count(), 3);

    // Remove it -> no upload, the stale id is pruned from the cache.
    assert!(doc.remove_layer(added));
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);
    assert_eq!(engine.cached_layer_count(), 2);
}

#[test]
fn hidden_layers_stay_cached_and_toggling_visibility_does_not_reupload() {
    let Some(mut engine) = common::gpu::headless_engine("layer-cache-hidden") else {
        return;
    };
    let mut doc = layered_document(5, 3, 3);
    engine.composite(&doc);
    assert_eq!(
        (engine.last_layer_uploads(), engine.cached_layer_count()),
        (3, 3)
    );

    // Hide a layer: no new upload and the texture stays cached for fast toggling.
    doc.layers_mut()[1].visible = false;
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);
    assert_eq!(engine.cached_layer_count(), 3, "hidden layers stay cached");

    // Show it again: still no upload (signature/dimensions unchanged).
    doc.layers_mut()[1].visible = true;
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);
    assert_eq!(engine.cached_layer_count(), 3);

    // Edit the hidden layer: no upload while hidden...
    doc.layers_mut()[1].visible = false;
    change_layer(&mut doc, 1, 42);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);
    // ...and exactly one when it becomes visible again.
    doc.layers_mut()[1].visible = true;
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
}

#[test]
fn canvas_size_change_clears_the_cache_and_reuploads() {
    let Some(mut engine) = common::gpu::headless_engine("layer-cache-resize") else {
        return;
    };
    let small = layered_document(4, 3, 2);
    engine.composite(&small);
    assert_eq!(
        (engine.last_layer_uploads(), engine.cached_layer_count()),
        (2, 2)
    );
    assert_eq!(engine.size(), (4, 3));

    // New document at a different size: the cache is cleared, all layers upload.
    let large = layered_document(9, 7, 2);
    engine.composite(&large);
    assert_eq!(engine.last_layer_uploads(), 2);
    assert_eq!(engine.cached_layer_count(), 2);
    assert_eq!(engine.size(), (9, 7));

    // Unchanged at the new size -> cache hit.
    engine.composite(&large);
    assert_eq!(engine.last_layer_uploads(), 0);
}

#[test]
fn group_composites_use_the_synthetic_render_texture() {
    let Some(mut engine) = common::gpu::headless_engine("layer-cache-group") else {
        return;
    };
    // Background + group (2 children): render_layers() yields two visible
    // textures (group children are composited into the synthetic group surface).
    let mut doc = Document::new(6, 5);
    doc.active_layer_mut().surface = pattern(6, 5, 1);
    let group = doc.add_group("Group");
    assert!(doc.add_layer_to_group(group, "Child A").is_some());
    assert!(doc.add_layer_to_group(group, "Child B").is_some());
    doc.layers_mut()[group].children_mut()[0].surface = pattern(6, 5, 2);
    doc.layers_mut()[group].children_mut()[1].surface = pattern(6, 5, 3);

    engine.composite(&doc);
    assert_eq!(
        engine.last_layer_uploads(),
        2,
        "background + synthetic group texture"
    );
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);

    // A child change invalidates the group's synthetic surface -> one upload.
    doc.layers_mut()[group].children_mut()[1]
        .surface
        .set(Point::new(0, 0), Rgba8::opaque(9, 9, 9));
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_eq!(engine.cached_layer_count(), 2);
}

#[test]
fn invisible_and_zero_opacity_layers_are_not_uploaded() {
    let Some(mut engine) = common::gpu::headless_engine("layer-cache-invisible") else {
        return;
    };
    let mut doc = layered_document(5, 4, 3);
    // Layer 2 starts invisible, layer 1 at zero opacity: only one visible layer.
    doc.layers_mut()[2].visible = false;
    doc.layers_mut()[1].opacity = 0.0;
    engine.composite(&doc);
    assert_eq!(
        engine.last_layer_uploads(),
        1,
        "only the visible opaque layer"
    );

    // Making them visible later uploads exactly the two missing textures.
    doc.layers_mut()[2].visible = true;
    doc.layers_mut()[1].opacity = 1.0;
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 2);
    assert_eq!(engine.cached_layer_count(), 3);
}
