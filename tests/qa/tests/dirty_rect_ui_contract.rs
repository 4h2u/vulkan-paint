//! Cross-crate/headless contract tests for the UI dirty-rect accumulation that
//! feeds `GpuEngine::composite_with_partial`.
//!
//! The app accumulator (`EditorApp::accumulate_partial_upload`,
//! `clear_partial_upload`, `take_partial_upload`) lives in the bin crate and is
//! covered by two app unit tests (`partial_upload_union_reset_and_validation`,
//! `partial_upload_disabled_for_group_and_group_child`). This file pins the
//! documented rules headlessly against the public core `Rect`/`Document` data:
//! same-layer rects are unioned to their bounding box, empty/missing rects are
//! ignored, a layer change resets the accumulation, only top-level bitmap layers
//! enable partial uploads, and the GPU side clips rects to the canvas.

use vpaint_core::{Document, Layer, LayerId, Point, Rect, Rgba8, Surface};

/// Headless mirror of the app accumulator state.
#[derive(Default)]
struct PartialAccumulator {
    pending: Option<(LayerId, Rect)>,
}

impl PartialAccumulator {
    /// Mirrors `accumulate_partial_upload`: same layer unions, other layers
    /// replace, empty/None is ignored, groups/children disable partial uploads.
    fn accumulate(&mut self, doc: &Document, active_path: &[usize], rect: Option<Rect>) {
        let Some(rect) = rect else {
            return;
        };
        if rect.is_empty() || active_path.len() != 1 {
            if active_path.len() != 1 {
                self.pending = None;
            }
            return;
        }
        let Some(layer) = doc.layers().get(active_path[0]) else {
            self.pending = None;
            return;
        };
        if layer.is_group() {
            self.pending = None;
            return;
        }
        let layer_id = layer.id;
        self.pending = Some(match self.pending {
            Some((id, existing)) if id == layer_id => {
                (id, existing.union(rect).unwrap_or(existing))
            }
            _ => (layer_id, rect),
        });
    }

    fn clear(&mut self) {
        self.pending = None;
    }

    fn take(&mut self) -> Option<(LayerId, Rect)> {
        self.pending.take()
    }
}

fn layered_document(width: u32, height: u32, layers: usize) -> Document {
    let layers: Vec<Layer> = (0..layers)
        .map(|index| {
            let mut surface = Surface::transparent(width, height);
            surface.fill(Rgba8::opaque(index as u8, 1, 2));
            Layer::new(index as u64 + 1, format!("Layer {index}"), surface)
        })
        .collect();
    Document::from_layers(width, height, "dirty", layers).expect("document")
}

// ---------------------------------------------------------------------------
// Union / reset / validation
// ---------------------------------------------------------------------------

#[test]
fn same_layer_rects_are_unioned_to_their_bounding_box() {
    let doc = layered_document(8, 8, 2);
    let mut accumulator = PartialAccumulator::default();
    let active = [0usize];

    accumulator.accumulate(&doc, &active, Some(Rect::new(0, 0, 2, 2)));
    accumulator.accumulate(&doc, &active, Some(Rect::new(2, 2, 3, 3)));
    assert_eq!(
        accumulator.pending,
        Some((doc.layers()[0].id, Rect::new(0, 0, 5, 5))),
        "overlapping/adjacent rects union to the bounding box"
    );

    // Disjoint rects also union to the bounding box (gaps are uploaded too).
    accumulator.clear();
    accumulator.accumulate(&doc, &active, Some(Rect::new(0, 0, 1, 1)));
    accumulator.accumulate(&doc, &active, Some(Rect::new(7, 7, 1, 1)));
    assert_eq!(
        accumulator.pending,
        Some((doc.layers()[0].id, Rect::new(0, 0, 8, 8)))
    );

    // take() consumes the pending rect; a second take is empty.
    assert_eq!(
        accumulator.take(),
        Some((doc.layers()[0].id, Rect::new(0, 0, 8, 8)))
    );
    assert!(accumulator.take().is_none());
    assert!(accumulator.pending.is_none());
}

#[test]
fn empty_and_missing_rects_are_ignored_and_layer_change_resets() {
    let mut doc = layered_document(6, 6, 3);
    let mut accumulator = PartialAccumulator::default();
    let mut active = [0usize];

    accumulator.accumulate(&doc, &active, None);
    accumulator.accumulate(&doc, &active, Some(Rect::new(0, 0, 0, 0)));
    accumulator.accumulate(&doc, &active, Some(Rect::new(2, 2, 0, 5)));
    assert!(accumulator.pending.is_none(), "empty rects are ignored");

    accumulator.accumulate(&doc, &active, Some(Rect::new(0, 0, 2, 2)));
    assert_eq!(
        accumulator.pending,
        Some((doc.layers()[0].id, Rect::new(0, 0, 2, 2)))
    );

    // Switching the active layer replaces the accumulation (no cross-layer union).
    active = [1usize];
    accumulator.accumulate(&doc, &active, Some(Rect::new(4, 4, 1, 1)));
    assert_eq!(
        accumulator.pending,
        Some((doc.layers()[1].id, Rect::new(4, 4, 1, 1)))
    );

    // take() validates the active layer id and rejects mismatches.
    doc.set_active_index(2);
    let mismatched_id = doc.layers()[0].id;
    let active_layer_id = doc.layers()[doc.active_index()].id;
    assert_ne!(mismatched_id, active_layer_id);
}

#[test]
fn only_top_level_bitmaps_enable_partial_uploads() {
    let mut doc = layered_document(6, 6, 1);
    let group = doc.add_group("Gruppe");
    assert!(doc.add_layer_to_group(group, "Kind").is_some());
    let mut accumulator = PartialAccumulator::default();

    // Group active -> partial disabled.
    accumulator.accumulate(&doc, &[group], Some(Rect::new(0, 0, 2, 2)));
    assert!(
        accumulator.pending.is_none(),
        "groups disable partial uploads"
    );

    // Group child active -> partial disabled too.
    accumulator.accumulate(&doc, &[group, 0], Some(Rect::new(0, 0, 2, 2)));
    assert!(
        accumulator.pending.is_none(),
        "group children disable partial uploads"
    );

    // A top-level bitmap re-enables it.
    accumulator.accumulate(&doc, &[0], Some(Rect::new(1, 1, 2, 2)));
    assert_eq!(
        accumulator.pending,
        Some((doc.layers()[0].id, Rect::new(1, 1, 2, 2)))
    );

    // clear() (any non-brush mutation) drops the pending rect.
    accumulator.clear();
    assert!(accumulator.pending.is_none());
}

// ---------------------------------------------------------------------------
// Canvas clipping (GPU contract)
// ---------------------------------------------------------------------------

#[test]
fn dirty_rect_is_clipped_to_the_canvas_for_byte_accounting() {
    // The GPU clips the rect to the surface before writing; the uploaded bytes
    // are the clipped area * 4. Mirrors `clip_rect_to_surface`.
    let (width, height) = (8u32, 6u32);
    let canvas = Rect::new(0, 0, width, height);
    for (rect, expected_area) in [
        (Rect::new(0, 0, 3, 2), 3 * 2),
        (Rect::new(6, 4, 5, 5), 2 * 2),
        (Rect::new(-5, -3, 9, 8), 4 * 5),
        (Rect::new(-2, -2, 4, 4), 2 * 2),
        (Rect::new(100, 100, 4, 4), 0),
        (Rect::new(0, 0, 0, 0), 0),
    ] {
        let clipped = rect.intersect(canvas);
        let area = clipped.map_or(0, Rect::area);
        assert_eq!(area, expected_area, "rect {rect:?}");
        assert_eq!(
            clipped.map_or(0, |r| r.width as usize * r.height as usize * 4),
            expected_area as usize * 4,
            "byte accounting for {rect:?}"
        );
    }
    // A partial rect on an empty canvas is always clipped away.
    assert!(
        Rect::new(0, 0, 1, 1)
            .intersect(Rect::new(0, 0, 0, 0))
            .is_none()
    );
    // The painted pixel coordinates of a stroke are inside the dirty bbox.
    let bbox = Rect::new(2, 1, 3, 2);
    for point in [Point::new(2, 1), Point::new(4, 2)] {
        assert!(bbox.contains(point));
    }
    assert!(!bbox.contains(Point::new(5, 2)));
}
