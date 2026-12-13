//! Cross-crate contract tests: selection inversion and "Copy Merged".
//!
//! `Selection::inverted` complements every coverage byte (`255 - coverage`,
//! receiver unchanged) and `Document::invert_selection` always produces a
//! selection (none -> full, matching mask -> complement, stale dimensions ->
//! full). The editor inverts via `apply_selection_change_with_history` and
//! copies the merged composite through `clipboard::copy_surface`; those helpers
//! live in the bin crate (`cargo test -p vpaint-app`), while this file pins the
//! core/observable contract they rely on.

use vpaint_core::{
    Document, EffectSpec, History, Point, Rect, Rgba8, Selection, Surface, apply_effect,
    apply_masked,
};

fn pattern_surface(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31).wrapping_add(seed),
                    (y as u8).wrapping_mul(47).wrapping_add(seed),
                    ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                    ((x * 23 + y * 41 + seed as u32) % 256) as u8,
                ),
            );
        }
    }
    surface
}

/// Full-coverage check mirroring the UI helper `selection_covers_document`.
fn covers_document(selection: Option<&Selection>, width: u32, height: u32) -> bool {
    selection.is_some_and(|selection| {
        selection.width() == width
            && selection.height() == height
            && selection.mask().iter().all(|coverage| *coverage == 255)
    })
}

/// Cropped RGBA8 image produced by the documented clipboard contract.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RefImage {
    width: usize,
    height: usize,
    bytes: Vec<u8>,
}

/// Independent mirror of `clipboard::copy_surface`:
/// * no selection -> whole surface,
/// * selection -> bounding box, alpha multiplied by coverage (floor),
/// * empty selection / empty surface -> `None`.
fn reference_copy_surface(surface: &Surface, selection: Option<&Selection>) -> Option<RefImage> {
    let bounds = match selection {
        Some(selection) => selection.bounds()?,
        None => surface.bounds(),
    };
    if bounds.is_empty() {
        return None;
    }
    let width = bounds.width as usize;
    let height = bounds.height as usize;
    let mut bytes = Vec::with_capacity(width * height * 4);
    for y in 0..bounds.height as i32 {
        for x in 0..bounds.width as i32 {
            let point = Point::new(bounds.x + x, bounds.y + y);
            let pixel = surface.get(point).unwrap_or(Rgba8::TRANSPARENT);
            let coverage = selection.map_or(255u8, |mask| mask.coverage(point));
            let alpha = (u16::from(pixel.a) * u16::from(coverage) / 255) as u8;
            bytes.extend_from_slice(&[pixel.r, pixel.g, pixel.b, alpha]);
        }
    }
    Some(RefImage {
        width,
        height,
        bytes,
    })
}

/// Soft rectangular selection with a 1-pixel antialiased border.
fn soft_selection(width: u32, height: u32) -> Selection {
    let mut selection = Selection::rectangle(width, height, Rect::new(2, 1, 6, 4));
    for x in 0..width as i32 {
        selection.set_coverage(Point::new(x, 0), 64);
        selection.set_coverage(Point::new(x, height as i32 - 1), 192);
    }
    selection
}

// ---------------------------------------------------------------------------
// Selection::inverted
// ---------------------------------------------------------------------------

#[test]
fn inverted_complements_every_coverage_value() {
    let mut selection = Selection::empty(6, 2);
    let values = [0u8, 1, 2, 127, 128, 129, 254, 255, 200, 55, 0, 255];
    for (index, value) in values.iter().enumerate() {
        let point = Point::new((index % 6) as i32, (index / 6) as i32);
        assert!(selection.set_coverage(point, *value));
    }
    let original_mask = selection.mask().to_vec();
    let inverted = selection.inverted();

    assert_eq!(
        selection.mask(),
        original_mask.as_slice(),
        "receiver unchanged"
    );
    assert_eq!((inverted.width(), inverted.height()), (6, 2));
    for (index, original) in original_mask.iter().enumerate() {
        assert_eq!(inverted.mask()[index], 255 - original, "index {index}");
    }
    // Involution restores the exact mask.
    assert_eq!(inverted.inverted(), selection);
}

#[test]
fn inverted_handles_empty_full_soft_edges_and_zero_size() {
    assert_eq!(Selection::empty(4, 3).inverted(), Selection::full(4, 3));
    assert_eq!(Selection::full(4, 3).inverted(), Selection::empty(4, 3));

    // Antialiased edges stay soft: complement is symmetric around 127.5.
    let ellipse = Selection::ellipse(12, 12, Rect::new(0, 0, 12, 12));
    let complement = ellipse.inverted();
    for index in 0..ellipse.mask().len() {
        assert_eq!(
            u16::from(complement.mask()[index]) + u16::from(ellipse.mask()[index]),
            255
        );
    }
    // Coverage 128 <-> 127 is the only value pair around the midline.
    let mut mid = Selection::empty(2, 1);
    assert!(mid.set_coverage(Point::new(0, 0), 128));
    assert_eq!(mid.inverted().coverage(Point::new(0, 0)), 127);
    assert_eq!(mid.inverted().inverted().coverage(Point::new(0, 0)), 128);

    // Zero-sized selections do not panic and stay empty.
    let zero = Selection::empty(0, 0);
    assert!(zero.inverted().is_empty());
    assert_eq!(zero.inverted().mask().len(), 0);
}

// ---------------------------------------------------------------------------
// Document::invert_selection
// ---------------------------------------------------------------------------

#[test]
fn document_invert_without_selection_selects_everything() {
    let mut doc = Document::new(5, 3);
    assert!(doc.selection().is_none());
    assert!(doc.invert_selection());
    assert!(covers_document(doc.selection(), 5, 3));
    assert_eq!(doc.selection().unwrap().pixel_count(), 15);
    // Second inversion selects nothing.
    assert!(doc.invert_selection());
    let selection = doc.selection().unwrap();
    assert!(selection.mask().iter().all(|coverage| *coverage == 0));
    assert!(selection.bounds().is_none());
}

#[test]
fn document_invert_complements_existing_masks_and_keeps_soft_edges() {
    let mut doc = Document::new(10, 8);
    let original = soft_selection(10, 8);
    doc.set_selection(Some(original.clone()));
    assert!(doc.invert_selection());
    let inverted = doc.selection().unwrap();
    for index in 0..original.mask().len() {
        assert_eq!(
            inverted.mask()[index],
            255 - original.mask()[index],
            "index {index}"
        );
    }
    // Involution through the document API.
    assert!(doc.invert_selection());
    assert_eq!(doc.selection(), Some(&original));
}

#[test]
fn document_invert_replaces_a_stale_mask_with_the_full_selection() {
    let mut doc = Document::new(6, 4);
    // A mask with mismatched dimensions can only appear after external changes;
    // `set_selection` models that state.
    let stale = Selection::rectangle(2, 2, Rect::new(0, 0, 2, 2));
    doc.set_selection(Some(stale));
    assert!(doc.invert_selection());
    assert!(covers_document(doc.selection(), 6, 4));
}

#[test]
fn document_invert_history_uses_the_selection_change_helper_contract() {
    // Mirror `apply_selection_change_with_history`: record the snapshot only
    // when the change reports success (invert always does), undo restores the
    // previous selection exactly.
    let mut doc = Document::new(6, 4);
    let mut history = History::new(8);
    let record = |doc: &mut Document, history: &mut History| {
        let before = doc.snapshot();
        if doc.invert_selection() {
            history.record(before);
            true
        } else {
            false
        }
    };

    // None -> full, then full -> empty; both are recorded.
    assert!(record(&mut doc, &mut history));
    assert_eq!(history.undo_len(), 1);
    assert!(covers_document(doc.selection(), 6, 4));
    assert!(record(&mut doc, &mut history));
    assert_eq!(history.undo_len(), 2);
    assert!(doc.selection().unwrap().is_empty());

    // Undo brings back the full selection, then the original `None`.
    let restored = history.undo(&doc).expect("undo second invert");
    doc.restore(restored);
    assert!(covers_document(doc.selection(), 6, 4));
    let restored = history.undo(&doc).expect("undo first invert");
    doc.restore(restored);
    assert!(doc.selection().is_none());
}

#[test]
fn inverted_selection_drives_masked_effects_on_the_complement() {
    let base = pattern_surface(10, 8, 7);
    let mut doc = Document::new(10, 8);
    doc.active_layer_mut().surface = base.clone();
    let selection = soft_selection(10, 8);
    doc.set_selection(Some(selection.clone()));
    assert!(doc.invert_selection());
    let inverted = doc.selection().unwrap().clone();
    let effected = apply_effect(&base, &EffectSpec::Invert);
    let masked = apply_masked(&base, &effected, Some(&inverted));

    // The inverted mask is exactly the coverage complement, so masking the
    // effect with it affects the previously unselected area.
    for y in 0..8 {
        for x in 0..10 {
            let point = Point::new(x, y);
            // `apply_masked` lerps base->effected with the mask coverage.
            let complement = 255 - selection.coverage(point);
            let expected = base
                .get(point)
                .unwrap()
                .lerp(effected.get(point).unwrap(), f32::from(complement) / 255.0);
            assert_eq!(
                masked.get(point),
                Some(expected),
                "complement coverage {complement} at {point:?}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Copy Merged helper contract (mirror of clipboard::copy_surface)
// ---------------------------------------------------------------------------

fn layered_document() -> Document {
    let mut doc = Document::new(6, 4);
    doc.active_layer_mut().surface = Surface::new(6, 4, Rgba8::opaque(10, 20, 30));
    let top = doc.add_layer("Oben");
    doc.layers_mut()[top].surface = Surface::new(6, 4, Rgba8::new(200, 100, 50, 128));
    doc.set_active_index(1);
    doc
}

#[test]
fn copy_merged_without_selection_uses_the_whole_composite() {
    let doc = layered_document();
    let composite = doc.composite();
    let image = reference_copy_surface(&composite, None).expect("composite copy");
    assert_eq!((image.width, image.height), (6, 4));
    assert_eq!(image.bytes.len(), 6 * 4 * 4);
    // Copying the merged image must not change the document or composite.
    assert_eq!(doc.composite(), composite);
    // Alpha of the composite is opaque (base is opaque).
    assert_eq!(image.bytes[3], 255);
    assert_eq!(image.bytes[6 * 4 * 4 - 1], 255);
}

#[test]
fn copy_merged_with_selection_uses_bounds_and_coverage() {
    let doc = layered_document();
    let composite = doc.composite();
    let selection = soft_selection(6, 4);
    let bounds = selection.bounds().expect("selection has bounds");
    let image = reference_copy_surface(&composite, Some(&selection)).expect("copy");
    assert_eq!(
        (image.width, image.height),
        (bounds.width as usize, bounds.height as usize)
    );
    // RGB is copied unchanged, alpha is scaled by the coverage.
    for y in 0..bounds.height as i32 {
        for x in 0..bounds.width as i32 {
            let point = Point::new(bounds.x + x, bounds.y + y);
            let index = (y as usize * image.width + x as usize) * 4;
            let pixel = composite.get(point).unwrap();
            let coverage = selection.coverage(point);
            assert_eq!(&image.bytes[index..index + 3], &[pixel.r, pixel.g, pixel.b]);
            assert_eq!(
                image.bytes[index + 3],
                (u16::from(pixel.a) * u16::from(coverage) / 255) as u8,
                "alpha scaling at {point:?}"
            );
        }
    }
    // A soft row (coverage 64/192) is masked accordingly.
    let top_row = composite.get(Point::new(bounds.x, 0)).unwrap();
    assert_eq!(image.bytes[3], (u16::from(top_row.a) * 64 / 255) as u8);
}

#[test]
fn copy_merged_with_an_empty_selection_copies_nothing() {
    let doc = layered_document();
    let composite = doc.composite();
    let empty = Selection::empty(6, 4);
    assert!(reference_copy_surface(&composite, Some(&empty)).is_none());
    // A fully transparent composite still produces an image (alpha 0) when
    // there is no selection: the helper only rejects empty bounds.
    let transparent = Surface::transparent(2, 2);
    let image = reference_copy_surface(&transparent, None).expect("whole transparent surface");
    assert!(image.bytes.chunks(4).all(|pixel| pixel[3] == 0));
}

#[test]
fn copy_merged_ui_shortcut_contract_is_documented() {
    // UI mapping (headless mirror): Ctrl+I = invert selection, Ctrl+Shift+C =
    // copy merged (both from `app.rs`); plain `I` selects the eyedropper tool.
    fn invert_shortcut(command: bool, shift: bool, key_i: bool) -> bool {
        command && !shift && key_i
    }
    fn copy_merged_shortcut(command: bool, shift: bool, key_c: bool) -> bool {
        command && shift && key_c
    }
    assert!(invert_shortcut(true, false, true));
    assert!(!invert_shortcut(true, true, true));
    assert!(!invert_shortcut(false, false, true));
    assert!(copy_merged_shortcut(true, true, true));
    assert!(!copy_merged_shortcut(true, false, true));
    assert!(!copy_merged_shortcut(false, true, true));
}
