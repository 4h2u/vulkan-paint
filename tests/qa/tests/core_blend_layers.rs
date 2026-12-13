//! Cross-crate tests: layer model and CPU blend reference.
//!
//! These tests pin the *documented* composite semantics from
//! `docs/API-CONTRACT.md` and serve as the CPU reference the GPU compositor has
//! to match. Expected values are computed from the math in
//! `crates/vpaint-core/src/blend.rs` (straight-alpha source-over, channels
//! blended in 8-bit sRGB space) with an explicit +/-1 tolerance for rounding.

mod common;

use common::assert_close;
use vpaint_core::blend::blend_over;
use vpaint_core::{BlendMode, Document, Layer, Point, Rect, Rgba8, Surface};

fn opaque(r: u8, g: u8, b: u8) -> Rgba8 {
    Rgba8::opaque(r, g, b)
}

// ---------------------------------------------------------------------------
// blend_over: CPU reference for the GPU shader
// ---------------------------------------------------------------------------

#[test]
fn blend_normal_opaque_source_wins() {
    let base = opaque(10, 20, 30);
    let src = opaque(200, 100, 50);
    assert_eq!(blend_over(base, src, BlendMode::Normal, 1.0), src);
}

#[test]
fn blend_transparent_source_is_identity_for_all_modes() {
    let base = opaque(13, 200, 77);
    for mode in BlendMode::ALL {
        assert_eq!(
            blend_over(base, Rgba8::TRANSPARENT, mode, 1.0),
            base,
            "mode {mode:?} changed the base for a transparent source"
        );
    }
}

#[test]
fn blend_per_mode_reference_values() {
    // Base (200,100,50) over source (100,200,250); all opaque, full opacity.
    let base = opaque(200, 100, 50);
    let src = opaque(100, 200, 250);

    let cases: &[(BlendMode, [f32; 3])] = &[
        // base * src
        (BlendMode::Multiply, [78.43, 78.43, 49.02]),
        // 1 - (1 - base) * (1 - src)
        (BlendMode::Screen, [221.55, 221.55, 250.98]),
        // min(base, src)
        (BlendMode::Darken, [100.0, 100.0, 50.0]),
        // max(base, src)
        (BlendMode::Lighten, [200.0, 200.0, 250.0]),
        // |base - src|
        (BlendMode::Difference, [100.0, 100.0, 200.0]),
        // clamp(base + src)
        (BlendMode::Add, [255.0, 255.0, 255.0]),
        // base < 0.5 -> 2*base*src, else 1 - 2*(1-base)*(1-src)
        (BlendMode::Overlay, [188.13, 156.88, 98.03]),
    ];

    for (mode, expected) in cases {
        let out = blend_over(base, src, *mode, 1.0);
        assert_eq!(out.a, 255, "mode {mode:?} must stay opaque");
        assert_close(out.r, expected[0], 1.0, &format!("{mode:?} red"));
        assert_close(out.g, expected[1], 1.0, &format!("{mode:?} green"));
        assert_close(out.b, expected[2], 1.0, &format!("{mode:?} blue"));
    }
}

#[test]
fn blend_identity_extremes() {
    let base = opaque(123, 45, 200);
    // White is identity for multiply, screen-white saturates, etc.
    assert_eq!(
        blend_over(base, Rgba8::WHITE, BlendMode::Multiply, 1.0),
        base
    );
    assert_eq!(blend_over(base, Rgba8::BLACK, BlendMode::Screen, 1.0), base);
    assert_eq!(
        blend_over(base, Rgba8::BLACK, BlendMode::Darken, 1.0),
        Rgba8::BLACK
    );
    assert_eq!(
        blend_over(base, Rgba8::WHITE, BlendMode::Lighten, 1.0),
        Rgba8::WHITE
    );
    assert_eq!(
        blend_over(base, Rgba8::BLACK, BlendMode::Difference, 1.0),
        base
    );
    assert_eq!(blend_over(base, Rgba8::BLACK, BlendMode::Add, 1.0), base);
    // White source saturates Screen/Add, black source zeros Multiply.
    assert_eq!(
        blend_over(base, Rgba8::WHITE, BlendMode::Screen, 1.0),
        Rgba8::WHITE
    );
    assert_eq!(
        blend_over(base, Rgba8::WHITE, BlendMode::Add, 1.0),
        Rgba8::WHITE
    );
    assert_eq!(
        blend_over(base, Rgba8::BLACK, BlendMode::Multiply, 1.0),
        Rgba8::BLACK
    );
}

#[test]
fn blend_opacity_moves_result_towards_base() {
    // 50% white over opaque black -> ~mid grey, alpha stays opaque.
    let out = blend_over(Rgba8::BLACK, Rgba8::WHITE, BlendMode::Normal, 0.5);
    assert_eq!(out.a, 255);
    assert_close(out.r, 127.5, 1.0, "50% white over black red");
    assert_close(out.g, 127.5, 1.0, "50% white over black green");
    assert_close(out.b, 127.5, 1.0, "50% white over black blue");

    // Zero opacity source leaves the base untouched for every mode.
    for mode in BlendMode::ALL {
        assert_eq!(
            blend_over(Rgba8::BLACK, Rgba8::WHITE, mode, 0.0),
            Rgba8::BLACK,
            "mode {mode:?} at opacity 0"
        );
    }
}

#[test]
fn blend_over_a_transparent_backdrop_keeps_the_source_color() {
    // GPU-matching invariant: where the backdrop has no alpha there is nothing
    // to blend against, so every blend mode must produce the plain source color
    // and only accumulate alpha (see `blend_over_f32` docs).
    let src = opaque(200, 120, 40);
    for mode in BlendMode::ALL {
        assert_eq!(
            blend_over(Rgba8::TRANSPARENT, src, mode, 1.0),
            src,
            "mode {mode:?} altered the source over a transparent backdrop"
        );
    }
}

#[test]
fn blend_straight_alpha_compositing_over_transparent() {
    // Transparent base + 50%-alpha red: straight alpha keeps the RGB and
    // accumulates alpha only.
    let out = blend_over(
        Rgba8::TRANSPARENT,
        opaque(255, 0, 0),
        BlendMode::Normal,
        0.5,
    );
    assert_eq!(out, Rgba8::new(255, 0, 0, 128));
}

// ---------------------------------------------------------------------------
// Surface pixel primitives
// ---------------------------------------------------------------------------

#[test]
fn surface_pixel_addressing_is_bounds_checked() {
    let mut s = Surface::transparent(3, 2);
    assert!(s.set(Point::new(0, 0), Rgba8::WHITE));
    assert!(s.set(Point::new(2, 1), Rgba8::BLACK));
    assert!(!s.set(Point::new(-1, 0), Rgba8::WHITE));
    assert!(!s.set(Point::new(3, 0), Rgba8::WHITE));
    assert!(!s.set(Point::new(0, 2), Rgba8::WHITE));
    assert_eq!(s.get(Point::new(2, 1)), Some(Rgba8::BLACK));
    assert_eq!(s.get(Point::new(3, 0)), None);
    assert_eq!(s.as_bytes().len(), 3 * 2 * 4);
}

#[test]
fn surface_from_pixels_validates_length() {
    assert!(Surface::from_pixels(2, 2, vec![Rgba8::WHITE; 4]).is_some());
    assert!(Surface::from_pixels(2, 2, vec![Rgba8::WHITE; 3]).is_none());
}

// ---------------------------------------------------------------------------
// Document / layer operations
// ---------------------------------------------------------------------------

#[test]
fn new_document_has_white_background_layer() {
    let doc = Document::new(4, 3);
    assert_eq!(doc.width(), 4);
    assert_eq!(doc.height(), 3);
    assert_eq!(doc.layers().len(), 1);
    assert_eq!(doc.active_layer().name, "Background");
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::WHITE)
    );
    assert!(doc.selection().is_none());
}

#[test]
fn add_layer_appends_transparent_layer_and_activates_it() {
    let mut doc = Document::new(4, 4);
    let idx = doc.add_layer("Paint");
    assert_eq!(idx, 1);
    assert_eq!(doc.layers().len(), 2);
    assert_eq!(doc.active_index(), 1);
    assert_eq!(doc.active_layer().name, "Paint");
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::TRANSPARENT)
    );

    let idx2 = doc.add_layer("More");
    assert_eq!(idx2, 2);
    let ids: Vec<_> = doc.layers().iter().map(|l| l.id).collect();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), ids.len(), "layer ids must be unique");
}

#[test]
fn duplicate_layer_copies_pixels_and_metadata_but_not_identity() {
    let mut doc = Document::new(2, 2);
    doc.add_layer("Source");
    doc.active_layer_mut().surface.fill(opaque(10, 20, 30));
    doc.active_layer_mut().opacity = 0.5;
    doc.active_layer_mut().blend_mode = BlendMode::Multiply;
    doc.active_layer_mut().visible = false;

    let original_id = doc.layers()[1].id;
    let idx = doc.duplicate_layer(1).expect("duplicate layer");
    assert_eq!(idx, 2);
    assert_eq!(doc.layers().len(), 3);
    let dup = &doc.layers()[2];
    assert_ne!(dup.id, original_id, "duplicate must get a fresh layer id");
    assert_eq!(dup.surface, doc.layers()[1].surface);
    assert_eq!(dup.opacity, 0.5);
    assert_eq!(dup.blend_mode, BlendMode::Multiply);
    assert!(!dup.visible);
    assert!(dup.name.ends_with("copy"));

    // Copy is independent: editing the duplicate must not touch the source.
    doc.layers_mut()[2].surface.fill(Rgba8::BLACK);
    assert_eq!(
        doc.layers()[1].surface.get(Point::new(0, 0)),
        Some(opaque(10, 20, 30))
    );
}

#[test]
fn remove_and_move_layer_guard_the_last_layer() {
    let mut doc = Document::new(2, 2);
    assert!(
        !doc.remove_layer(0),
        "the last remaining layer cannot be removed"
    );
    assert!(!doc.remove_layer(5), "out-of-range remove must fail");

    doc.add_layer("A");
    doc.add_layer("B");
    assert_eq!(doc.layers().len(), 3);
    assert!(doc.remove_layer(1));
    assert_eq!(doc.layers().len(), 2);
    assert!(matches!(doc.layers()[1].name.as_str(), "B"));
    assert!(
        doc.active_index() < doc.layers().len(),
        "active index must stay in range"
    );

    // Move: [Background, B] -> move B before Background.
    assert!(doc.move_layer(1, 0));
    assert_eq!(doc.layers()[0].name, "B");
    assert_eq!(doc.layers()[1].name, "Background");
    assert_eq!(doc.active_index(), 0);
    assert!(!doc.move_layer(0, 0), "no-op move must be rejected");
    assert!(!doc.move_layer(7, 0), "out-of-range move must be rejected");
}

#[test]
fn from_layers_validates_dimensions_and_preserves_content() {
    assert!(Document::from_layers(4, 4, "x", vec![]).is_none());
    assert!(
        Document::from_layers(
            0,
            4,
            "x",
            vec![Layer::new(1, "a", Surface::new(0, 4, Rgba8::WHITE))]
        )
        .is_none()
    );

    let a = Layer::new(7, "bottom", Surface::new(3, 2, opaque(1, 2, 3)));
    let b = Layer::new(9, "top", Surface::transparent(3, 2));
    let doc = Document::from_layers(3, 2, "Imported", vec![a, b]).expect("valid layers");
    assert_eq!(doc.name, "Imported");
    assert_eq!(doc.layers().len(), 2);
    assert_eq!(doc.layers()[0].id, 7);
    assert_eq!(
        doc.layers()[0].surface.get(Point::new(0, 0)),
        Some(opaque(1, 2, 3))
    );
    // Adding a layer after construction must not collide with existing ids.
    let mut doc = doc;
    doc.add_layer("new");
    let ids: Vec<u64> = doc.layers().iter().map(|l| l.id).collect();
    assert!(!ids[..2].contains(&doc.layers()[2].id));

    // Mismatching surface size must be rejected.
    let bad = vec![Layer::new(1, "a", Surface::transparent(2, 2))];
    assert!(Document::from_layers(3, 2, "bad", bad).is_none());
}

#[test]
fn from_surface_keeps_pixels_and_name() {
    let mut s = Surface::transparent(2, 3);
    s.fill(opaque(9, 8, 7));
    let doc = Document::from_surface(s, "photo.png");
    assert_eq!(doc.name, "photo.png");
    assert_eq!(doc.width(), 2);
    assert_eq!(doc.height(), 3);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(1, 2)),
        Some(opaque(9, 8, 7))
    );
}

#[test]
fn composite_uses_order_visibility_opacity_and_blend_mode() {
    // bottom: opaque grey, top: opaque colour -> top wins with Normal.
    let mut doc = Document::new(2, 2);
    doc.active_layer_mut().surface.fill(opaque(200, 100, 50));
    doc.add_layer("top");
    doc.active_layer_mut().surface.fill(opaque(100, 200, 250));
    assert_eq!(
        doc.composite().get(Point::new(0, 0)),
        Some(opaque(100, 200, 250))
    );

    // Multiply through the document model (layer blend_mode + full opacity).
    doc.set_blend_mode(1, BlendMode::Multiply);
    let out = doc.composite().get(Point::new(0, 0)).unwrap();
    assert_close(out.r, 78.43, 1.0, "doc multiply red");
    assert_close(out.g, 78.43, 1.0, "doc multiply green");
    assert_close(out.b, 49.02, 1.0, "doc multiply blue");

    // Hidden layer is ignored entirely.
    doc.layers_mut()[1].visible = false;
    assert_eq!(
        doc.composite().get(Point::new(0, 0)),
        Some(opaque(200, 100, 50))
    );

    // Zero opacity is ignored as well.
    doc.layers_mut()[1].visible = true;
    doc.layers_mut()[1].opacity = 0.0;
    assert_eq!(
        doc.composite().get(Point::new(0, 0)),
        Some(opaque(200, 100, 50))
    );

    // 50% opacity white over black -> mid grey (tolerance for float rounding).
    let mut doc = Document::new(1, 1);
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    doc.add_layer("half white");
    doc.active_layer_mut().surface.fill(Rgba8::WHITE);
    doc.active_layer_mut().opacity = 0.5;
    let out = doc.composite().get(Point::new(0, 0)).unwrap();
    assert_eq!(out.a, 255);
    assert_close(out.r, 127.5, 1.0, "doc 50% white red");
}

#[test]
fn flatten_collapses_to_composite() {
    let mut doc = Document::new(3, 3);
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    doc.add_layer("red");
    doc.active_layer_mut().surface.fill(opaque(255, 0, 0));
    let expected = doc.composite();

    doc.flatten();
    assert_eq!(doc.layers().len(), 1);
    assert_eq!(doc.active_index(), 0);
    assert_eq!(doc.layers()[0].surface, expected);
    assert_eq!(doc.layers()[0].name, "Background");

    // The id counter must continue after flatten without collision.
    doc.add_layer("after-flatten");
    let ids: Vec<u64> = doc.layers().iter().map(|l| l.id).collect();
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn snapshot_is_a_deep_copy() {
    let mut doc = Document::new(2, 2);
    doc.add_layer("paint");
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    let snap = doc.snapshot();

    doc.active_layer_mut().surface.fill(Rgba8::WHITE);
    doc.set_selection(Some(vpaint_core::Selection::rectangle(
        2,
        2,
        Rect::new(0, 0, 1, 1),
    )));
    doc.remove_layer(1);

    assert_eq!(
        snap.layers[1].surface.get(Point::new(0, 0)),
        Some(Rgba8::BLACK),
        "snapshot must not alias live layer pixels"
    );
    assert_eq!(snap.layers.len(), 2);
    assert!(snap.selection.is_none());
}

#[test]
fn resize_canvas_preserves_content_at_anchor() {
    let mut doc = Document::new(2, 2);
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    doc.active_layer_mut()
        .surface
        .set(Point::new(0, 0), Rgba8::WHITE);
    doc.resize_canvas(3, 3, Point::new(1, 1));
    assert_eq!(doc.width(), 3);
    assert_eq!(doc.height(), 3);
    // Anchor (1,1): old (0,0) lands at (1,1).
    assert_eq!(
        doc.active_layer().surface.get(Point::new(1, 1)),
        Some(Rgba8::WHITE)
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(0, 0)),
        Some(Rgba8::TRANSPARENT)
    );
}

#[test]
fn blend_mode_serialisation_roundtrip() {
    // BlendMode is serialised into the .vpaint project format; the snake_case
    // names are part of the on-disk schema and must stay stable.
    use vpaint_core::BlendMode as M;
    let cases = [
        (M::Normal, "\"normal\""),
        (M::Multiply, "\"multiply\""),
        (M::Screen, "\"screen\""),
        (M::Overlay, "\"overlay\""),
        (M::Darken, "\"darken\""),
        (M::Lighten, "\"lighten\""),
        (M::Difference, "\"difference\""),
        (M::Add, "\"add\""),
    ];
    for (mode, expected) in cases {
        assert_eq!(serde_json::to_string(&mode).unwrap(), expected);
    }
}
