//! Cross-crate tests: layer/canvas operations — Merge Down, Crop,
//! Crop-to-Selection, Rotate 90°, Flip and image Resize (Nearest/Bilinear).
//!
//! The pixel mappings are verified against independent re-implementations of
//! the documented formulas (crop window, 90° rotation, mirror, pixel-center
//! nearest mapping, premultiplied bilinear sampling) instead of just comparing
//! against the same helper twice. Plus: history round trips and the headless
//! equivalents of the UI enable/dialog rules.

use vpaint_core::{
    BlendMode, Document, History, Layer, Point, Rect, ResampleFilter, Rgba8, Surface, blend_over,
};

/// Deterministic surface with unique-ish pixels (including alpha variation).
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

fn layer(id: u64, name: &str, surface: Surface) -> Layer {
    Layer::new(id, name, surface)
}

fn sample_at(surface: &Surface, x: i32, y: i32) -> Rgba8 {
    surface.get(Point::new(x, y)).expect("pixel in bounds")
}

/// Compare two surfaces for *visible* equality: fully transparent pixels may
/// carry arbitrary RGB (the compositor normalizes it), everything else must be
/// byte-identical.
fn assert_visually_equal(actual: &Surface, expected: &Surface, context: &str) {
    assert_eq!(
        (actual.width(), actual.height()),
        (expected.width(), expected.height()),
        "{context}: dimensions"
    );
    for (index, (a, e)) in actual.pixels().iter().zip(expected.pixels()).enumerate() {
        if a.a == 0 && e.a == 0 {
            continue;
        }
        assert_eq!(a, e, "{context}: pixel {index}");
    }
}

// ---------------------------------------------------------------------------
// Independent reference implementations
// ---------------------------------------------------------------------------

fn reference_crop(surface: &Surface, rect: Rect) -> Option<Surface> {
    let clipped = rect.intersect(surface.bounds())?;
    let mut out = Surface::transparent(clipped.width, clipped.height);
    for y in 0..clipped.height {
        for x in 0..clipped.width {
            out.set(
                Point::new(x as i32, y as i32),
                sample_at(surface, clipped.x + x as i32, clipped.y + y as i32),
            );
        }
    }
    Some(out)
}

/// Independent 90° clockwise mapping: old `(x, y)` becomes new
/// `(h - 1 - y, x)` in a `h x w` (swapped) surface.
fn reference_rotate_cw(surface: &Surface) -> Surface {
    let (width, height) = (surface.width(), surface.height());
    let mut out = Surface::transparent(height, width);
    for y in 0..height {
        for x in 0..width {
            out.set(
                Point::new(height as i32 - 1 - y as i32, x as i32),
                sample_at(surface, x as i32, y as i32),
            );
        }
    }
    out
}

/// Independent 90° counter-clockwise mapping: old `(x, y)` becomes new
/// `(y, w - 1 - x)`.
fn reference_rotate_ccw(surface: &Surface) -> Surface {
    let (width, height) = (surface.width(), surface.height());
    let mut out = Surface::transparent(height, width);
    for y in 0..height {
        for x in 0..width {
            out.set(
                Point::new(y as i32, width as i32 - 1 - x as i32),
                sample_at(surface, x as i32, y as i32),
            );
        }
    }
    out
}

fn reference_flip_horizontal(surface: &Surface) -> Surface {
    let (width, height) = (surface.width(), surface.height());
    let mut out = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            out.set(
                Point::new(width as i32 - 1 - x as i32, y as i32),
                sample_at(surface, x as i32, y as i32),
            );
        }
    }
    out
}

fn reference_flip_vertical(surface: &Surface) -> Surface {
    let (width, height) = (surface.width(), surface.height());
    let mut out = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            out.set(
                Point::new(x as i32, height as i32 - 1 - y as i32),
                sample_at(surface, x as i32, y as i32),
            );
        }
    }
    out
}

/// Documented pixel-center nearest mapping:
/// `src = floor((dst + 0.5) * src_len / dst_len)`, clamped.
fn reference_nearest(surface: &Surface, width: u32, height: u32) -> Surface {
    let mut out = Surface::transparent(width, height);
    if width == 0 || height == 0 || surface.is_empty() {
        return out;
    }
    let scale_x = f64::from(surface.width()) / f64::from(width);
    let scale_y = f64::from(surface.height()) / f64::from(height);
    for y in 0..height {
        let source_y = (((f64::from(y) + 0.5) * scale_y).floor() as u32).min(surface.height() - 1);
        for x in 0..width {
            let source_x =
                (((f64::from(x) + 0.5) * scale_x).floor() as u32).min(surface.width() - 1);
            out.set(
                Point::new(x as i32, y as i32),
                sample_at(surface, source_x as i32, source_y as i32),
            );
        }
    }
    out
}

fn unorm(value: f32) -> u8 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

fn to_premultiplied(color: Rgba8) -> [f32; 4] {
    let [r, g, b, a] = color.to_f32();
    [r * a, g * a, b * a, a]
}

fn from_premultiplied(value: [f32; 4]) -> Rgba8 {
    let alpha = if value[3].is_finite() {
        value[3].clamp(0.0, 1.0)
    } else {
        0.0
    };
    if alpha <= 0.0 {
        return Rgba8::TRANSPARENT;
    }
    Rgba8::new(
        unorm(value[0] / alpha),
        unorm(value[1] / alpha),
        unorm(value[2] / alpha),
        unorm(alpha),
    )
}

fn bilinear_weights(position: u32, scale: f64, source_len: u32) -> (u32, u32, f32) {
    let sampled = ((f64::from(position) + 0.5) * scale - 0.5).clamp(0.0, f64::from(source_len - 1));
    let lower = sampled.floor() as u32;
    let upper = (lower + 1).min(source_len - 1);
    (lower, upper, (sampled - f64::from(lower)) as f32)
}

/// Documented bilinear mapping in premultiplied-alpha space.
fn reference_bilinear(surface: &Surface, width: u32, height: u32) -> Surface {
    let mut out = Surface::transparent(width, height);
    if width == 0 || height == 0 || surface.is_empty() {
        return out;
    }
    let scale_x = f64::from(surface.width()) / f64::from(width);
    let scale_y = f64::from(surface.height()) / f64::from(height);
    for y in 0..height {
        let (y0, y1, ty) = bilinear_weights(y, scale_y, surface.height());
        for x in 0..width {
            let (x0, x1, tx) = bilinear_weights(x, scale_x, surface.width());
            let p00 = to_premultiplied(sample_at(surface, x0 as i32, y0 as i32));
            let p10 = to_premultiplied(sample_at(surface, x1 as i32, y0 as i32));
            let p01 = to_premultiplied(sample_at(surface, x0 as i32, y1 as i32));
            let p11 = to_premultiplied(sample_at(surface, x1 as i32, y1 as i32));
            let mut mixed = [0.0f32; 4];
            for (channel, slot) in mixed.iter_mut().enumerate() {
                let top = p00[channel] + (p10[channel] - p00[channel]) * tx;
                let bottom = p01[channel] + (p11[channel] - p01[channel]) * tx;
                *slot = top + (bottom - top) * ty;
            }
            out.set(Point::new(x as i32, y as i32), from_premultiplied(mixed));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Merge Down
// ---------------------------------------------------------------------------

/// 2-layer document: bottom pattern, top pattern with given mode/opacity.
fn merge_document(mode: BlendMode, lower_opacity: f32, upper_opacity: f32) -> Document {
    let bottom = pattern_surface(5, 4, 7);
    let top = pattern_surface(5, 4, 91);
    let mut doc = Document::from_layers(
        5,
        4,
        "merge",
        vec![layer(1, "bottom", bottom), layer(2, "top", top)],
    )
    .expect("document");
    doc.layers_mut()[0].opacity = lower_opacity;
    doc.layers_mut()[1].opacity = upper_opacity;
    doc.layers_mut()[1].blend_mode = mode;
    doc
}

#[test]
fn merge_down_matches_the_composite_for_a_normal_lower_layer() {
    // For a bottom layer with Normal blend, merging down must be WYSIWYG:
    // the merged surface equals the composite of the two layers.
    for mode in BlendMode::ALL {
        for (lower_opacity, upper_opacity) in [(1.0f32, 1.0f32), (0.6, 0.8), (0.35, 0.5)] {
            let mut doc = merge_document(mode, lower_opacity, upper_opacity);
            let composed = doc.composite();
            assert!(doc.merge_down(1), "{mode:?}: merge must succeed");
            assert_eq!(doc.layer_count(), 1);
            assert_visually_equal(
                &doc.layers()[0].surface,
                &composed,
                &format!("{mode:?} lower={lower_opacity} upper={upper_opacity}"),
            );
        }
    }
}

#[test]
fn merge_down_uses_upper_blend_mode_and_opacity_formula() {
    for mode in [BlendMode::Multiply, BlendMode::Screen, BlendMode::Add] {
        let mut doc = merge_document(mode, 1.0, 0.5);
        let lower = doc.layers()[0].surface.clone();
        let upper = doc.layers()[1].surface.clone();
        assert!(doc.merge_down(1));

        for (position, lower_pixel) in lower.pixels().iter().enumerate() {
            let expected = blend_over(
                lower_pixel.scaled_alpha(1.0),
                upper.pixels()[position],
                mode,
                0.5,
            );
            assert_eq!(
                doc.layers()[0].surface.pixels()[position],
                expected,
                "{mode:?}: merge formula mismatch at pixel {position}"
            );
        }
    }
}

#[test]
fn merge_down_bakes_lower_opacity_into_the_alpha() {
    // Transparent upper layer: the merge just bakes the lower layer's opacity
    // into its alpha and resets the layer opacity to 1.
    let mut doc = Document::from_layers(
        2,
        1,
        "opacity",
        vec![layer(1, "lower", pattern_surface(2, 1, 0))],
    )
    .expect("document");
    doc.layers_mut()[0].opacity = 0.5;
    doc.add_layer("transparent upper");
    let lower_before = doc.layers()[0].surface.clone();
    assert!(doc.merge_down(1));

    assert_eq!(doc.layers()[0].opacity, 1.0);
    assert_eq!(doc.layers()[0].blend_mode, BlendMode::Normal);
    for (before, after) in lower_before
        .pixels()
        .iter()
        .zip(doc.layers()[0].surface.pixels())
    {
        let expected_alpha = (before.a as f32 * 0.5).round() as u8;
        assert_eq!(after.a, expected_alpha, "lower opacity must be baked");
        assert_eq!((after.r, after.g, after.b), (before.r, before.g, before.b));
    }
}

#[test]
fn merge_down_rejects_the_bottom_layer_and_out_of_range_indices() {
    let mut doc = merge_document(BlendMode::Normal, 1.0, 1.0);
    let before = doc.snapshot();
    assert!(!doc.merge_down(0), "bottom layer cannot merge down");
    assert!(!doc.merge_down(2), "out-of-range layer cannot merge down");
    assert!(!doc.merge_down(99), "out-of-range layer cannot merge down");
    assert_eq!(doc.snapshot().layers, before.layers);
    assert_eq!((doc.width(), doc.height()), (before.width, before.height));
}

#[test]
fn merge_down_keeps_lower_identity_normalizes_blend_and_follows_active_layer() {
    let mut doc = Document::from_layers(
        3,
        3,
        "identity",
        vec![
            layer(10, "base", pattern_surface(3, 3, 1)),
            layer(11, "middle", pattern_surface(3, 3, 2)),
            layer(12, "top", pattern_surface(3, 3, 3)),
        ],
    )
    .expect("document");
    doc.layers_mut()[1].blend_mode = BlendMode::Screen;
    doc.set_active_index(2);
    assert!(doc.merge_down(2));

    assert_eq!(doc.layer_count(), 2);
    assert_eq!(doc.layers()[1].id, 11);
    assert_eq!(doc.layers()[1].name, "middle");
    assert_eq!(doc.layers()[1].blend_mode, BlendMode::Normal);
    assert_eq!(doc.layers()[1].opacity, 1.0);
    assert_eq!(doc.active_index(), 1, "active index follows merged content");

    // Merging again with active index 1 keeps the index at 0 afterwards.
    assert!(doc.merge_down(1));
    assert_eq!(doc.layer_count(), 1);
    assert_eq!(doc.active_index(), 0);
}

#[test]
fn merge_down_lower_blend_mode_is_not_applied_relative_to_layers_below() {
    // Documented limitation: the lower layer's blend mode only matters relative
    // to layers below it, so merging cannot preserve it. It is reset to Normal.
    let mut doc = Document::from_layers(
        2,
        2,
        "layers",
        vec![
            layer(1, "base", Surface::new(2, 2, Rgba8::BLACK)),
            layer(2, "middle", pattern_surface(2, 2, 5)),
            layer(3, "top", pattern_surface(2, 2, 9)),
        ],
    )
    .expect("document");
    doc.layers_mut()[1].blend_mode = BlendMode::Multiply;
    assert!(doc.merge_down(2));
    assert_eq!(doc.layers()[1].blend_mode, BlendMode::Normal);
    // The surface is the upper composited over the middle; the Multiply against
    // the base layer is intentionally not baked in.
    assert_eq!(doc.layers()[1].surface, {
        let mut expected = pattern_surface(2, 2, 5);
        let upper = pattern_surface(2, 2, 9);
        for (index, slot) in expected.pixels_mut().iter_mut().enumerate() {
            *slot = blend_over(*slot, upper.pixels()[index], BlendMode::Normal, 1.0);
        }
        expected
    });
}

#[test]
fn merge_down_is_undoable() {
    let mut doc = merge_document(BlendMode::Add, 0.8, 0.7);
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());
    assert!(doc.merge_down(1));
    assert_eq!(doc.layer_count(), 1);

    let previous = history.undo(&doc).expect("undo merge");
    doc.restore(previous);
    assert_eq!(doc.layer_count(), 2);
    assert_eq!(doc.snapshot().layers, before.layers);
    assert_eq!(doc.snapshot().active_layer, before.active_layer);
}

#[test]
fn merge_down_rejects_mixed_visibility() {
    // A merged layer has only one visibility flag, so merging layers with
    // different visibility cannot preserve the visible image. The core must
    // reject it and leave the document unchanged (WYSIWYG).
    for (lower_visible, upper_visible) in [(true, false), (false, true)] {
        let mut doc = Document::from_layers(
            2,
            1,
            "mixed",
            vec![
                layer(1, "base", Surface::new(2, 1, Rgba8::BLACK)),
                layer(2, "top", Surface::new(2, 1, Rgba8::RED)),
            ],
        )
        .expect("document");
        doc.layers_mut()[0].visible = lower_visible;
        doc.layers_mut()[1].visible = upper_visible;
        let before = doc.snapshot();
        let composed = doc.composite();

        assert!(
            !doc.merge_down(1),
            "mixed visibility (lower {lower_visible}, upper {upper_visible}) must be rejected"
        );
        assert_eq!(doc.layer_count(), 2);
        assert_eq!(doc.snapshot().layers, before.layers);
        assert_eq!(doc.composite(), composed, "composite must not change");
    }
}

#[test]
fn merge_down_allows_two_hidden_layers_and_keeps_them_hidden() {
    // Both layers invisible: the merge combines the content losslessly and the
    // result stays invisible, so the visible composite is unchanged.
    let mut doc = Document::from_layers(
        2,
        1,
        "hidden",
        vec![
            layer(1, "base", pattern_surface(2, 1, 3)),
            layer(2, "top", pattern_surface(2, 1, 8)),
        ],
    )
    .expect("document");
    doc.layers_mut()[0].visible = false;
    doc.layers_mut()[1].visible = false;
    let before = doc.composite();
    let expected = {
        let lower = doc.layers()[0].surface.clone();
        let upper = doc.layers()[1].surface.clone();
        let mut merged = lower.clone();
        for (index, slot) in merged.pixels_mut().iter_mut().enumerate() {
            *slot = blend_over(*slot, upper.pixels()[index], BlendMode::Normal, 1.0);
        }
        merged
    };

    assert!(doc.merge_down(1), "two hidden layers may be merged");
    assert_eq!(doc.layer_count(), 1);
    assert!(!doc.layers()[0].visible, "merged layer stays hidden");
    assert_eq!(doc.layers()[0].surface, expected);
    assert_eq!(doc.composite(), before, "visible composite must not change");
}

// ---------------------------------------------------------------------------
// Crop / Crop-to-Selection
// ---------------------------------------------------------------------------

fn crop_document() -> Document {
    Document::from_layers(
        5,
        4,
        "crop",
        vec![
            layer(1, "base", pattern_surface(5, 4, 3)),
            layer(2, "paint", pattern_surface(5, 4, 77)),
        ],
    )
    .expect("document")
}

#[test]
fn crop_clips_all_layers_and_updates_dimensions() {
    let mut doc = crop_document();
    doc.set_selection(Some(vpaint_core::Selection::rectangle(
        5,
        4,
        Rect::new(0, 0, 2, 2),
    )));
    let originals: Vec<Surface> = doc.layers().iter().map(|l| l.surface.clone()).collect();
    assert!(doc.crop(Rect::new(1, 1, 3, 2)));

    assert_eq!((doc.width(), doc.height()), (3, 2));
    assert!(doc.selection().is_none(), "crop must clear the selection");
    for (layer, original) in doc.layers().iter().zip(originals) {
        assert_eq!(
            layer.surface,
            reference_crop(&original, Rect::new(1, 1, 3, 2)).unwrap(),
            "layer '{}' must be cropped to the same window",
            layer.name
        );
    }
}

#[test]
fn crop_clips_to_document_bounds_and_rejects_non_intersecting_rects() {
    let mut doc = crop_document();
    let before = doc.snapshot();

    assert!(
        !doc.crop(Rect::new(100, 100, 4, 4)),
        "miss must be rejected"
    );
    assert!(
        !doc.crop(Rect::new(0, 0, 0, 5)),
        "empty rect must be rejected"
    );
    assert_eq!(doc.snapshot().layers, before.layers);
    assert_eq!((doc.width(), doc.height()), (5, 4));

    // A larger-than-document rect is clipped, not rejected.
    assert!(doc.crop(Rect::new(-5, -5, 100, 100)));
    assert_eq!((doc.width(), doc.height()), (5, 4));
}

#[test]
fn crop_to_selection_uses_the_selection_bounds() {
    let mut doc = crop_document();
    assert!(!doc.crop_to_selection(), "no selection means no crop");

    doc.set_selection(Some(vpaint_core::Selection::rectangle(
        5,
        4,
        Rect::new(2, 1, 3, 2),
    )));
    assert!(doc.crop_to_selection());
    assert_eq!((doc.width(), doc.height()), (3, 2));
    assert!(doc.selection().is_none());

    // Empty selection is rejected, the document stays untouched.
    let mut empty = crop_document();
    empty.set_selection(Some(vpaint_core::Selection::empty(5, 4)));
    let before = empty.snapshot();
    assert!(!empty.crop_to_selection());
    assert_eq!(empty.snapshot().layers, before.layers);
    assert_eq!((empty.width(), empty.height()), (5, 4));
}

#[test]
fn crop_and_crop_to_selection_are_undoable() {
    let mut doc = crop_document();
    let mut history = History::new(4);
    let original = doc.snapshot();
    history.record(original.clone());
    doc.set_selection(Some(vpaint_core::Selection::rectangle(
        5,
        4,
        Rect::new(1, 1, 2, 2),
    )));
    assert!(doc.crop_to_selection());

    let previous = history.undo(&doc).expect("undo crop");
    doc.restore(previous);
    assert_eq!((doc.width(), doc.height()), (5, 4));
    assert_eq!(doc.snapshot().layers, original.layers);
}

// ---------------------------------------------------------------------------
// Rotate / Flip
// ---------------------------------------------------------------------------

fn rotation_document() -> Document {
    // 3x2 with two layers of distinct pixels.
    Document::from_layers(
        3,
        2,
        "rotate",
        vec![
            layer(1, "base", pattern_surface(3, 2, 11)),
            layer(2, "paint", pattern_surface(3, 2, 53)),
        ],
    )
    .expect("document")
}

#[test]
fn rotate_90_cw_maps_every_pixel_and_swaps_dimensions() {
    let mut doc = rotation_document();
    doc.set_selection(Some(vpaint_core::Selection::rectangle(
        3,
        2,
        Rect::new(0, 0, 1, 1),
    )));
    let originals: Vec<Surface> = doc.layers().iter().map(|l| l.surface.clone()).collect();
    assert!(doc.rotate_90_cw());

    assert_eq!((doc.width(), doc.height()), (2, 3));
    assert!(
        doc.selection().is_none(),
        "rotation must clear the selection"
    );
    for (layer, original) in doc.layers().iter().zip(originals) {
        assert_eq!(layer.surface, reference_rotate_cw(&original));
    }
}

#[test]
fn rotate_90_ccw_maps_every_pixel_and_is_the_inverse_of_cw() {
    let mut doc = rotation_document();
    let originals: Vec<Surface> = doc.layers().iter().map(|l| l.surface.clone()).collect();
    assert!(doc.rotate_90_ccw());
    assert_eq!((doc.width(), doc.height()), (2, 3));
    for (layer, original) in doc.layers().iter().zip(&originals) {
        assert_eq!(layer.surface, reference_rotate_ccw(original));
    }

    // CW after CCW restores the original document exactly.
    assert!(doc.rotate_90_cw());
    assert_eq!((doc.width(), doc.height()), (3, 2));
    for (layer, original) in doc.layers().iter().zip(&originals) {
        assert_eq!(layer.surface, *original);
    }
}

#[test]
fn four_quarter_rotations_are_the_identity() {
    for clockwise in [true, false] {
        let mut doc = rotation_document();
        let originals: Vec<Surface> = doc.layers().iter().map(|l| l.surface.clone()).collect();
        for _ in 0..4 {
            if clockwise {
                assert!(doc.rotate_90_cw());
            } else {
                assert!(doc.rotate_90_ccw());
            }
        }
        assert_eq!((doc.width(), doc.height()), (3, 2));
        for (layer, original) in doc.layers().iter().zip(&originals) {
            assert_eq!(layer.surface, *original);
        }
    }
}

#[test]
fn flips_mirror_every_pixel_and_are_their_own_inverse() {
    let mut doc = rotation_document();
    let originals: Vec<Surface> = doc.layers().iter().map(|l| l.surface.clone()).collect();

    assert!(doc.flip_horizontal());
    assert_eq!((doc.width(), doc.height()), (3, 2), "flip keeps the size");
    assert!(doc.selection().is_none());
    for (layer, original) in doc.layers().iter().zip(&originals) {
        assert_eq!(layer.surface, reference_flip_horizontal(original));
    }
    assert!(doc.flip_horizontal());
    for (layer, original) in doc.layers().iter().zip(&originals) {
        assert_eq!(layer.surface, *original);
    }

    assert!(doc.flip_vertical());
    for (layer, original) in doc.layers().iter().zip(&originals) {
        assert_eq!(layer.surface, reference_flip_vertical(original));
    }
    assert!(doc.flip_vertical());

    // Horizontal + vertical equals a 180° rotation.
    let mut flipped = rotation_document();
    assert!(flipped.flip_horizontal());
    assert!(flipped.flip_vertical());
    let mut rotated = rotation_document();
    assert!(rotated.rotate_90_cw());
    assert!(rotated.rotate_90_cw());
    for (a, b) in flipped.layers().iter().zip(rotated.layers()) {
        assert_eq!(a.surface, b.surface, "flip both axes == rotate 180");
    }
}

#[test]
fn rotate_and_flip_are_undoable() {
    let mut doc = rotation_document();
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());
    assert!(doc.rotate_90_cw());
    history.record(doc.snapshot());
    assert!(doc.flip_vertical());

    let previous = history.undo(&doc).expect("undo flip");
    doc.restore(previous);
    assert_eq!(
        (doc.width(), doc.height()),
        (2, 3),
        "flip undo keeps rotation"
    );
    let previous = history.undo(&doc).expect("undo rotate");
    doc.restore(previous);
    assert_eq!((doc.width(), doc.height()), (3, 2));
    assert_eq!(doc.snapshot().layers, before.layers);
}

// ---------------------------------------------------------------------------
// Resize (Nearest / Bilinear)
// ---------------------------------------------------------------------------

fn resize_document() -> Document {
    Document::from_layers(
        5,
        4,
        "resize",
        vec![
            layer(1, "base", pattern_surface(5, 4, 13)),
            layer(2, "paint", pattern_surface(5, 4, 201)),
        ],
    )
    .expect("document")
}

#[test]
fn resize_nearest_matches_the_pixel_center_reference() {
    let originals: Vec<Surface> = resize_document()
        .layers()
        .iter()
        .map(|l| l.surface.clone())
        .collect();
    for (width, height) in [(10u32, 8u32), (3, 2), (7, 9), (1, 1)] {
        let mut doc = Document::from_layers(
            5,
            4,
            "nearest",
            originals
                .iter()
                .enumerate()
                .map(|(index, surface)| layer(index as u64 + 1, "layer", surface.clone()))
                .collect(),
        )
        .expect("document");
        assert!(doc.resize_image(width, height, ResampleFilter::Nearest));
        assert_eq!((doc.width(), doc.height()), (width, height));
        for (layer, original) in doc.layers().iter().zip(&originals) {
            assert_eq!(
                layer.surface,
                reference_nearest(original, width, height),
                "nearest {width}x{height}"
            );
        }
    }
}

#[test]
fn resize_bilinear_matches_the_premultiplied_reference() {
    let originals: Vec<Surface> = resize_document()
        .layers()
        .iter()
        .map(|l| l.surface.clone())
        .collect();
    for (width, height) in [(10u32, 8u32), (3, 2), (9, 7), (1, 1), (2, 9)] {
        let mut doc = Document::from_layers(
            5,
            4,
            "bilinear",
            originals
                .iter()
                .enumerate()
                .map(|(index, surface)| layer(index as u64 + 1, "layer", surface.clone()))
                .collect(),
        )
        .expect("document");
        assert!(doc.resize_image(width, height, ResampleFilter::Bilinear));
        for (layer, original) in doc.layers().iter().zip(&originals) {
            assert_eq!(
                layer.surface,
                reference_bilinear(original, width, height),
                "bilinear {width}x{height}"
            );
        }
    }
}

#[test]
fn bilinear_does_not_bleed_dark_fringes() {
    // Transparent black next to opaque white: premultiplied interpolation must
    // keep the RGB white while only the alpha ramps.
    let mut surface = Surface::transparent(2, 1);
    surface.set(Point::new(0, 0), Rgba8::TRANSPARENT);
    surface.set(Point::new(1, 0), Rgba8::WHITE);
    let upscaled = surface.resampled(4, 1, ResampleFilter::Bilinear);
    for x in 0..4 {
        let pixel = upscaled.get(Point::new(x, 0)).unwrap();
        if pixel.a == 0 {
            continue; // fully transparent pixels are invisible by definition
        }
        assert!(
            pixel.r >= 250 && pixel.g >= 250 && pixel.b >= 250,
            "dark fringe at x={x}: {pixel:?}"
        );
    }
    // The middle pixels carry partial alpha (a ramp), not a hard edge.
    let alphas: Vec<u8> = (0..4)
        .map(|x| upscaled.get(Point::new(x, 0)).unwrap().a)
        .collect();
    assert!(
        alphas[1] > 0 && alphas[1] < 255 && alphas[2] > 0 && alphas[2] < 255,
        "expected partial alpha in the middle pixels, got {alphas:?}"
    );
}

#[test]
fn resize_clamps_dimensions_and_rejects_same_size() {
    let mut doc = resize_document();
    assert!(
        !doc.resize_image(5, 4, ResampleFilter::Bilinear),
        "same size is a no-op"
    );
    assert_eq!((doc.width(), doc.height()), (5, 4));

    assert!(doc.resize_image(0, 0, ResampleFilter::Nearest));
    assert_eq!((doc.width(), doc.height()), (1, 1));

    assert!(doc.resize_image(
        vpaint_core::MAX_IMAGE_DIMENSION + 100,
        1,
        ResampleFilter::Nearest
    ));
    assert_eq!(
        (doc.width(), doc.height()),
        (vpaint_core::MAX_IMAGE_DIMENSION, 1)
    );
    // Clamped size equals the current size -> rejected no-op.
    assert!(!doc.resize_image(
        vpaint_core::MAX_IMAGE_DIMENSION + 100,
        1,
        ResampleFilter::Nearest
    ));
}

#[test]
fn resize_clears_selection_and_is_undoable() {
    let mut doc = resize_document();
    doc.set_selection(Some(vpaint_core::Selection::rectangle(
        5,
        4,
        Rect::new(0, 0, 2, 2),
    )));
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());
    assert!(doc.resize_image(8, 6, ResampleFilter::Bilinear));
    assert!(doc.selection().is_none(), "resize must clear the selection");
    assert_eq!(doc.layers()[0].surface.size(), vpaint_core::Size::new(8, 6));

    let previous = history.undo(&doc).expect("undo resize");
    doc.restore(previous);
    assert_eq!((doc.width(), doc.height()), (5, 4));
    assert_eq!(doc.snapshot().layers, before.layers);
}

#[test]
fn resample_filter_metadata_is_stable() {
    assert_eq!(ResampleFilter::COUNT, 2);
    assert_eq!(ResampleFilter::ALL.len(), ResampleFilter::COUNT);
    assert_eq!(ResampleFilter::default(), ResampleFilter::Nearest);
    assert_eq!(ResampleFilter::Nearest.label(), "Nearest Neighbour");
    assert_eq!(ResampleFilter::Bilinear.label(), "Bilinear");
    let names = ["nearest", "bilinear"];
    for (filter, name) in ResampleFilter::ALL.into_iter().zip(names) {
        assert_eq!(
            serde_json::to_string(&filter).unwrap(),
            format!("\"{name}\"")
        );
        assert_eq!(format!("{filter}"), filter.label());
    }
}

// ---------------------------------------------------------------------------
// Headless UI-contract equivalents
// ---------------------------------------------------------------------------

/// Headless mirror of the UI predicate `merge_down_block_reason` from
/// `crates/vpaint-app/src/app.rs`: Merge Down is offered iff the target layer is
/// not the bottom layer / out of range and both layers share the visibility
/// flag (a merged layer has only one).
fn ui_merge_down_allowed(index: usize, visibility: &[bool]) -> bool {
    index > 0 && index < visibility.len() && visibility[index] == visibility[index - 1]
}

#[test]
fn merge_down_core_guards_match_the_ui_enable_rule() {
    // Cross-check the headless UI rule against the core guard for every
    // visibility combination and layer count (including out-of-range indices).
    for layer_count in 1..=3usize {
        for mask in 0..(1u32 << layer_count) {
            let visibility: Vec<bool> = (0..layer_count).map(|i| mask & (1 << i) != 0).collect();
            let layers: Vec<Layer> = visibility
                .iter()
                .enumerate()
                .map(|(index, &visible)| {
                    let mut layer = layer(index as u64 + 1, "l", Surface::new(2, 2, Rgba8::BLACK));
                    layer.visible = visible;
                    layer
                })
                .collect();
            for index in 0..layer_count + 1 {
                let mut doc = Document::from_layers(2, 2, "ui", layers.clone()).expect("document");
                let ui_enabled = ui_merge_down_allowed(index, &visibility);
                let merged = doc.merge_down(index);
                assert_eq!(
                    merged, ui_enabled,
                    "core guard vs UI rule: {layer_count} layers, visibility {visibility:?}, \
                     index {index}"
                );
                if !merged {
                    assert_eq!(
                        doc.layer_count(),
                        layer_count,
                        "rejected merge must not change"
                    );
                }
            }
        }
    }
}

#[test]
fn resize_limits_match_the_ui_dialog_contract() {
    // The UI resize dialog clamps to [1, MAX_IMAGE_DIMENSION] and refuses to
    // submit invalid (0) dimensions; the document API clamps the same way.
    let mut doc = Document::new(10, 10);
    assert!(doc.resize_image(0, 0, ResampleFilter::Bilinear));
    assert_eq!((doc.width(), doc.height()), (1, 1));
    assert!(doc.resize_image(
        vpaint_core::MAX_IMAGE_DIMENSION + 1,
        3,
        ResampleFilter::Nearest
    ));
    assert_eq!(
        (doc.width(), doc.height()),
        (vpaint_core::MAX_IMAGE_DIMENSION, 3)
    );
}
