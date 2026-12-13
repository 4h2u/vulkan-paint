//! Cross-crate tests: dirty-rectangle partial layer uploads
//! (`GpuEngine::composite_with_partial`, `PartialUpload`, `last_upload_bytes`).
//!
//! A partial upload writes only the clipped dirty rect into an existing cached
//! top-level bitmap layer texture (`bytes_per_row = surface width * 4`, origin at
//! the rect), updates the cache signature to the current surface and thereby
//! makes the next unchanged frame free (0 uploads / 0 bytes). Unknown ids,
//! groups, missing cache entries, size changes and empty/clipped-away rects
//! fall back to the normal full-upload path. Rendering stays bit-identical to a
//! full composite (covered by the GPU crate's own headless tests, since the
//! display texture has no public readback).

mod common;

use vpaint_core::{Document, Layer, Point, Rect, Rgba8, Surface};
use vpaint_gpu::PartialUpload;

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
    let layers: Vec<Layer> = (0..layers)
        .map(|index| {
            Layer::new(
                index as u64 + 1,
                format!("Layer {index}"),
                pattern(width, height, (index * 29) as u8),
            )
        })
        .collect();
    Document::from_layers(width, height, "partial", layers).expect("document")
}

fn layer_id(doc: &Document, index: usize) -> u64 {
    doc.layers()[index].id
}

fn change_pixel(doc: &mut Document, index: usize, point: Point, color: Rgba8) {
    doc.layers_mut()[index].surface.set(point, color);
}

// ---------------------------------------------------------------------------
// Bytes / upload accounting
// ---------------------------------------------------------------------------

#[test]
fn full_composite_reports_bytes_and_partial_upload_reports_only_the_rect() {
    let Some(mut engine) = common::gpu::headless_engine("partial-bytes") else {
        return;
    };
    let mut doc = layered_document(8, 6, 3);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 3);
    assert_eq!(
        engine.last_upload_bytes(),
        3 * 8 * 6 * 4,
        "full composite uploads all visible layer bytes"
    );

    // One changed pixel, dirty rect 2x3 on the first layer.
    change_pixel(&mut doc, 0, Point::new(1, 2), Rgba8::opaque(1, 2, 3));
    engine.composite_with_partial(
        &doc,
        Some(PartialUpload {
            layer_id: layer_id(&doc, 0),
            rect: Rect::new(1, 2, 2, 3),
        }),
    );
    assert_eq!(engine.last_layer_uploads(), 1, "only the dirty layer");
    assert_eq!(engine.last_upload_bytes(), 2 * 3 * 4, "rect bytes only");

    // The signature was updated: the next unchanged frame is free.
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);
    assert_eq!(engine.last_upload_bytes(), 0);

    // A repeated partial upload stays authoritative (still writes the rect).
    engine.composite_with_partial(
        &doc,
        Some(PartialUpload {
            layer_id: layer_id(&doc, 0),
            rect: Rect::new(1, 2, 2, 3),
        }),
    );
    assert_eq!(engine.last_upload_bytes(), 2 * 3 * 4);
    engine.composite(&doc);
    assert_eq!(engine.last_upload_bytes(), 0);
}

#[test]
fn partial_upload_handles_every_corner_and_clips_to_the_surface() {
    let Some(mut engine) = common::gpu::headless_engine("partial-corners") else {
        return;
    };
    let mut doc = layered_document(8, 6, 2);
    engine.composite(&doc);
    let id = layer_id(&doc, 0);
    let cases = [
        (Rect::new(0, 0, 3, 2), 3 * 2 * 4),   // top-left
        (Rect::new(5, 0, 3, 2), 3 * 2 * 4),   // top-right
        (Rect::new(0, 4, 3, 2), 3 * 2 * 4),   // bottom-left
        (Rect::new(5, 4, 3, 2), 3 * 2 * 4),   // bottom-right
        (Rect::new(-5, -3, 9, 8), 4 * 5 * 4), // rect ends at (4,5) -> clipped 4x5
        (Rect::new(6, 4, 5, 5), 2 * 2 * 4),   // partially outside -> clipped
    ];
    for (index, (rect, expected_bytes)) in cases.into_iter().enumerate() {
        // Distinct changes keep the signature fresh for every case.
        change_pixel(
            &mut doc,
            0,
            Point::new(0, 0),
            Rgba8::opaque(200 + index as u8, 100, 50),
        );
        engine.composite_with_partial(&doc, Some(PartialUpload { layer_id: id, rect }));
        assert_eq!(
            engine.last_upload_bytes(),
            expected_bytes,
            "clipped rect {rect:?}"
        );
        assert_eq!(engine.last_layer_uploads(), 1, "only the partial layer");
    }
}

#[test]
fn partial_uploads_only_the_dirty_layer() {
    let Some(mut engine) = common::gpu::headless_engine("partial-layer") else {
        return;
    };
    let mut doc = layered_document(6, 5, 3);
    engine.composite(&doc);
    // Change both layer 0 and layer 2, but only declare layer 0 dirty.
    change_pixel(&mut doc, 0, Point::new(0, 0), Rgba8::opaque(9, 8, 7));
    change_pixel(&mut doc, 2, Point::new(1, 1), Rgba8::opaque(7, 8, 9));
    engine.composite_with_partial(
        &doc,
        Some(PartialUpload {
            layer_id: layer_id(&doc, 0),
            rect: Rect::new(0, 0, 1, 1),
        }),
    );
    // The dirty rect is written as 4 bytes; the changed, non-declared layer is
    // still uploaded in full in the same pass (120 bytes) -> 2 uploads / 124 B.
    assert_eq!(engine.last_layer_uploads(), 2);
    assert_eq!(engine.last_upload_bytes(), 4 + 6 * 5 * 4);

    // All signatures are current now: the next frame is free.
    engine.composite(&doc);
    assert_eq!(
        (engine.last_layer_uploads(), engine.last_upload_bytes()),
        (0, 0)
    );
}

#[test]
fn partial_upload_on_second_layer_and_sequential_partials() {
    let Some(mut engine) = common::gpu::headless_engine("partial-second") else {
        return;
    };
    let doc = layered_document(7, 4, 3);
    engine.composite(&doc);
    let second = layer_id(&doc, 1);
    let third = layer_id(&doc, 2);
    for (id, rect, bytes) in [
        (second, Rect::new(2, 1, 3, 2), 3 * 2 * 4),
        (third, Rect::new(0, 0, 2, 2), 2 * 2 * 4),
        (second, Rect::new(6, 3, 4, 4), 4), // clipped to 1x1 at (6,3)
    ] {
        engine.composite_with_partial(&doc, Some(PartialUpload { layer_id: id, rect }));
        assert_eq!(engine.last_layer_uploads(), 1);
        assert_eq!(engine.last_upload_bytes(), bytes, "id {id} rect {rect:?}");
    }
    engine.composite(&doc);
    assert_eq!(
        (engine.last_layer_uploads(), engine.last_upload_bytes()),
        (0, 0)
    );
}

// ---------------------------------------------------------------------------
// Fallbacks
// ---------------------------------------------------------------------------

#[test]
fn unknown_group_and_uncached_partials_fall_back_to_full_upload() {
    let Some(mut engine) = common::gpu::headless_engine("partial-fallback") else {
        return;
    };
    // Unknown layer id with a changed surface -> full upload of that layer.
    let mut doc = layered_document(5, 4, 2);
    engine.composite(&doc);
    change_pixel(&mut doc, 0, Point::new(0, 0), Rgba8::opaque(1, 1, 1));
    engine.composite_with_partial(
        &doc,
        Some(PartialUpload {
            layer_id: 999_999,
            rect: Rect::new(0, 0, 1, 1),
        }),
    );
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_eq!(
        engine.last_upload_bytes(),
        5 * 4 * 4,
        "unknown id -> full layer"
    );

    // Group ids are rejected as partial targets (the synthetic group bitmap is
    // uploaded in full when its composite changes).
    let mut grouped = Document::new(5, 4);
    grouped.active_layer_mut().surface = pattern(5, 4, 1);
    let group = grouped.add_group("Gruppe");
    assert!(grouped.add_layer_to_group(group, "Kind").is_some());
    grouped.layers_mut()[group].children_mut()[0].surface = pattern(5, 4, 2);
    engine.composite(&grouped);
    let group_id = grouped.layers()[group].id;
    grouped.layers_mut()[group].children_mut()[0]
        .surface
        .set(Point::new(0, 0), Rgba8::opaque(5, 5, 5));
    engine.composite_with_partial(
        &grouped,
        Some(PartialUpload {
            layer_id: group_id,
            rect: Rect::new(0, 0, 1, 1),
        }),
    );
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_eq!(
        engine.last_upload_bytes(),
        5 * 4 * 4,
        "group -> full upload"
    );

    // Fresh engine: the partial target has no cache entry yet -> full upload.
    let Some(mut fresh) = common::gpu::headless_engine("partial-fallback-fresh") else {
        return;
    };
    let doc = layered_document(4, 3, 2);
    fresh.composite_with_partial(
        &doc,
        Some(PartialUpload {
            layer_id: layer_id(&doc, 0),
            rect: Rect::new(0, 0, 1, 1),
        }),
    );
    // Both layers are uploaded (full path); the requested layer is not special.
    assert_eq!(fresh.last_layer_uploads(), 2);
    assert_eq!(fresh.last_upload_bytes(), 2 * 4 * 3 * 4);
}

#[test]
fn empty_or_fully_outside_rects_fall_through_to_the_full_path() {
    let Some(mut engine) = common::gpu::headless_engine("partial-empty-rect") else {
        return;
    };
    let mut doc = layered_document(6, 5, 2);
    engine.composite(&doc);
    let id = layer_id(&doc, 0);
    for (index, rect) in [
        Rect::new(0, 0, 0, 0),
        Rect::new(2, 2, 0, 3),
        Rect::new(100, 100, 4, 4),
        Rect::new(-100, 0, 4, 4),
    ]
    .into_iter()
    .enumerate()
    {
        // A real signature change per iteration (the colour differs each time).
        change_pixel(
            &mut doc,
            0,
            Point::new(0, 0),
            Rgba8::opaque(10 + index as u8, 2, 1),
        );
        engine.composite_with_partial(&doc, Some(PartialUpload { layer_id: id, rect }));
        // The clipped rect is empty -> normal full-upload path for the changed
        // layer; unchanged layers stay cached.
        assert_eq!(engine.last_layer_uploads(), 1, "rect {rect:?}");
        assert_eq!(
            engine.last_upload_bytes(),
            6 * 5 * 4,
            "rect {rect:?}: changed layer is uploaded in full"
        );
        // Next frame free again.
        engine.composite(&doc);
        assert_eq!(engine.last_upload_bytes(), 0);
    }
}

#[test]
fn size_change_clears_the_cache_and_reuploads_in_full() {
    let Some(mut engine) = common::gpu::headless_engine("partial-size-change") else {
        return;
    };
    let small = layered_document(4, 3, 2);
    engine.composite(&small);
    assert_eq!(engine.last_upload_bytes(), 2 * 4 * 3 * 4);

    let large = layered_document(9, 6, 2);
    engine.composite_with_partial(
        &large,
        Some(PartialUpload {
            layer_id: layer_id(&large, 0),
            rect: Rect::new(0, 0, 1, 1),
        }),
    );
    assert_eq!(engine.size(), (9, 6));
    assert_eq!(
        engine.last_layer_uploads(),
        2,
        "cache cleared -> full uploads"
    );
    assert_eq!(engine.last_upload_bytes(), 2 * 9 * 6 * 4);
    engine.composite(&large);
    assert_eq!(
        (engine.last_layer_uploads(), engine.last_upload_bytes()),
        (0, 0)
    );
}

#[test]
fn partial_upload_keeps_the_cache_count_stable() {
    let Some(mut engine) = common::gpu::headless_engine("partial-cache-count") else {
        return;
    };
    let mut doc = layered_document(6, 6, 3);
    engine.composite(&doc);
    assert_eq!(engine.cached_layer_count(), 3);
    for step in 0..5 {
        change_pixel(
            &mut doc,
            0,
            Point::new(step % 6, 0),
            Rgba8::opaque(step as u8, 9, 9),
        );
        engine.composite_with_partial(
            &doc,
            Some(PartialUpload {
                layer_id: layer_id(&doc, 0),
                rect: Rect::new(step % 6, 0, 1, 1),
            }),
        );
        assert_eq!(engine.cached_layer_count(), 3, "no cache churn");
        assert_eq!(engine.last_upload_bytes(), 4, "one pixel = 4 bytes");
    }
}
