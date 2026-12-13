//! Cross-crate tests: anchored canvas resize (`CanvasAnchor`) and free rotation.
//!
//! The nine anchors are verified against an independent offset formula for
//! growing, shrinking and odd deltas; the free rotation is verified against an
//! independent inverse-bilinear reference (premultiplied alpha, transparent
//! outside), plus exact 90/180/270 permutation, limits and Undo. Headless
//! mirrors of the UI no-op rules are included where they are pure logic.

mod common;

use vpaint_core::{
    CanvasAnchor, Document, History, Layer, MAX_IMAGE_DIMENSION, Point, Rgba8, Selection, Surface,
    rotated_canvas_size,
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

fn pattern_document(width: u32, height: u32, layers: u64) -> Document {
    let layers: Vec<Layer> = (0..layers)
        .map(|index| {
            Layer::new(
                index + 1,
                format!("layer-{index}"),
                pattern_surface(width, height, index as u8),
            )
        })
        .collect();
    Document::from_layers(width, height, "canvas", layers).expect("document")
}

fn sample_at(surface: &Surface, x: i32, y: i32) -> Rgba8 {
    surface.get(Point::new(x, y)).expect("in bounds")
}

// ---------------------------------------------------------------------------
// Independent references
// ---------------------------------------------------------------------------

/// Documented anchor offset: `0` for top/left, `dx.div_euclid(2)` for the
/// middle band and `dx` for bottom/right; analogous for the vertical axis.
fn reference_offset(
    anchor: CanvasAnchor,
    old_width: u32,
    old_height: u32,
    new_width: u32,
    new_height: u32,
) -> Point {
    let dx = i64::from(new_width) - i64::from(old_width);
    let dy = i64::from(new_height) - i64::from(old_height);
    let horizontal = match anchor {
        CanvasAnchor::TopLeft | CanvasAnchor::Left | CanvasAnchor::BottomLeft => 0,
        CanvasAnchor::Top | CanvasAnchor::Center | CanvasAnchor::Bottom => dx.div_euclid(2),
        CanvasAnchor::TopRight | CanvasAnchor::Right | CanvasAnchor::BottomRight => dx,
    };
    let vertical = match anchor {
        CanvasAnchor::TopLeft | CanvasAnchor::Top | CanvasAnchor::TopRight => 0,
        CanvasAnchor::Left | CanvasAnchor::Center | CanvasAnchor::Right => dy.div_euclid(2),
        CanvasAnchor::BottomLeft | CanvasAnchor::Bottom | CanvasAnchor::BottomRight => dy,
    };
    Point::new(horizontal as i32, vertical as i32)
}

/// Independent anchored canvas resize: copy each overlapping pixel, everything
/// else transparent.
fn reference_resize_canvas(
    surface: &Surface,
    new_width: u32,
    new_height: u32,
    anchor: CanvasAnchor,
) -> Surface {
    let offset = reference_offset(
        anchor,
        surface.width(),
        surface.height(),
        new_width,
        new_height,
    );
    let mut out = Surface::transparent(new_width, new_height);
    for y in 0..new_height {
        for x in 0..new_width {
            let source_x = x as i32 - offset.x;
            let source_y = y as i32 - offset.y;
            if let Some(pixel) = surface.get(Point::new(source_x, source_y)) {
                out.set(Point::new(x as i32, y as i32), pixel);
            }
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

/// Premultiplied bilinear sample with transparent outside (documented free
/// rotation sampling in `rotate_surface_bilinear`).
fn sample_bilinear_transparent(surface: &Surface, x: f32, y: f32) -> Rgba8 {
    let x0 = x.floor();
    let y0 = y.floor();
    let tx = x - x0;
    let ty = y - y0;
    let x0 = x0 as i64;
    let y0 = y0 as i64;
    let fetch = |px: i64, py: i64| -> [f32; 4] {
        if px < 0 || py < 0 || px >= i64::from(surface.width()) || py >= i64::from(surface.height())
        {
            [0.0; 4]
        } else {
            to_premultiplied(sample_at(surface, px as i32, py as i32))
        }
    };
    let p00 = fetch(x0, y0);
    let p10 = fetch(x0 + 1, y0);
    let p01 = fetch(x0, y0 + 1);
    let p11 = fetch(x0 + 1, y0 + 1);
    let mut mixed = [0.0f32; 4];
    for (channel, slot) in mixed.iter_mut().enumerate() {
        let top = p00[channel] + (p10[channel] - p00[channel]) * tx;
        let bottom = p01[channel] + (p11[channel] - p01[channel]) * tx;
        *slot = top + (bottom - top) * ty;
    }
    from_premultiplied(mixed)
}

/// Independent inverse-bilinear free rotation (clockwise, around the canvas
/// centre, expanding to the rotated bounding box).
fn reference_rotate(surface: &Surface, degrees: f32, out_width: u32, out_height: u32) -> Surface {
    let mut out = Surface::transparent(out_width, out_height);
    let (sin, cos) = degrees.to_radians().sin_cos();
    let source_center_x = surface.width() as f32 / 2.0;
    let source_center_y = surface.height() as f32 / 2.0;
    let target_center_x = out_width as f32 / 2.0;
    let target_center_y = out_height as f32 / 2.0;
    for y in 0..out_height {
        for x in 0..out_width {
            let u = x as f32 + 0.5 - target_center_x;
            let v = y as f32 + 0.5 - target_center_y;
            let source_u = cos * u + sin * v;
            let source_v = -sin * u + cos * v;
            let sample_x = source_u + source_center_x - 0.5;
            let sample_y = source_v + source_center_y - 0.5;
            out.set(
                Point::new(x as i32, y as i32),
                sample_bilinear_transparent(surface, sample_x, sample_y),
            );
        }
    }
    out
}

// ---------------------------------------------------------------------------
// CanvasAnchor metadata
// ---------------------------------------------------------------------------

#[test]
fn canvas_anchor_metadata_is_stable() {
    assert_eq!(CanvasAnchor::COUNT, 9);
    assert_eq!(CanvasAnchor::ALL.len(), CanvasAnchor::COUNT);
    assert_eq!(CanvasAnchor::default(), CanvasAnchor::Center);
    // Row-major order: top row, middle row, bottom row.
    assert_eq!(
        CanvasAnchor::ALL,
        [
            CanvasAnchor::TopLeft,
            CanvasAnchor::Top,
            CanvasAnchor::TopRight,
            CanvasAnchor::Left,
            CanvasAnchor::Center,
            CanvasAnchor::Right,
            CanvasAnchor::BottomLeft,
            CanvasAnchor::Bottom,
            CanvasAnchor::BottomRight,
        ]
    );
    let cases = [
        (CanvasAnchor::TopLeft, "Top Left", "top_left"),
        (CanvasAnchor::Top, "Top", "top"),
        (CanvasAnchor::TopRight, "Top Right", "top_right"),
        (CanvasAnchor::Left, "Left", "left"),
        (CanvasAnchor::Center, "Center", "center"),
        (CanvasAnchor::Right, "Right", "right"),
        (CanvasAnchor::BottomLeft, "Bottom Left", "bottom_left"),
        (CanvasAnchor::Bottom, "Bottom", "bottom"),
        (CanvasAnchor::BottomRight, "Bottom Right", "bottom_right"),
    ];
    for (anchor, label, json_name) in cases {
        assert_eq!(anchor.label(), label);
        assert_eq!(format!("{anchor}"), label);
        assert_eq!(
            serde_json::to_string(&anchor).unwrap(),
            format!("\"{json_name}\"")
        );
        let roundtrip: CanvasAnchor = serde_json::from_str(&format!("\"{json_name}\"")).unwrap();
        assert_eq!(roundtrip, anchor);
    }
}

#[test]
fn canvas_anchor_offsets_match_the_documented_rule() {
    // (old_w, old_h, new_w, new_h): grow, shrink and odd deltas.
    let sizes = [
        (5u32, 3u32, 8u32, 6u32),
        (5, 3, 2, 2),
        (5, 3, 8, 2),
        (5, 3, 4, 4), // odd dx = -1, odd dy = +1
        (5, 3, 6, 2), // odd dx = +1
        (5, 3, 5, 3), // no delta
    ];
    for (old_width, old_height, new_width, new_height) in sizes {
        for anchor in CanvasAnchor::ALL {
            assert_eq!(
                anchor.offset(old_width, old_height, new_width, new_height),
                reference_offset(anchor, old_width, old_height, new_width, new_height),
                "{anchor:?} for {old_width}x{old_height} -> {new_width}x{new_height}"
            );
        }
    }
    // Concrete spot checks from the docs: centre of an odd delta keeps floor.
    assert_eq!(
        CanvasAnchor::Center.offset(4, 4, 5, 5),
        Point::new(0, 0),
        "positive odd delta keeps floor on the top/left side"
    );
    assert_eq!(
        CanvasAnchor::Center.offset(5, 5, 4, 4),
        Point::new(-1, -1),
        "negative odd delta crops with floor on the top/left side"
    );
}

// ---------------------------------------------------------------------------
// Anchored canvas resize
// ---------------------------------------------------------------------------

#[test]
fn resize_canvas_anchored_places_content_at_every_anchor() {
    for (old_width, old_height, new_width, new_height) in [
        (4u32, 3u32, 7u32, 6u32), // grow
        (4, 3, 2, 2),             // shrink
        (4, 3, 5, 4),             // odd deltas
        (4, 3, 6, 2),             // mixed
    ] {
        for anchor in CanvasAnchor::ALL {
            let originals: Vec<Surface> = pattern_document(old_width, old_height, 2)
                .layers()
                .iter()
                .map(|layer| layer.surface.clone())
                .collect();
            let mut doc = pattern_document(old_width, old_height, 2);
            doc.set_selection(Some(Selection::rectangle(
                old_width,
                old_height,
                vpaint_core::Rect::new(0, 0, 1, 1),
            )));
            assert!(doc.resize_canvas_anchored(new_width, new_height, anchor));

            assert_eq!((doc.width(), doc.height()), (new_width, new_height));
            assert!(
                doc.selection().is_none(),
                "canvas resize must clear the selection ({anchor:?})"
            );
            for (layer, original) in doc.layers().iter().zip(&originals) {
                assert_eq!(
                    layer.surface,
                    reference_resize_canvas(original, new_width, new_height, anchor),
                    "{anchor:?}: {old_width}x{old_height} -> {new_width}x{new_height}"
                );
            }
        }
    }
}

#[test]
fn resize_canvas_anchored_growing_pads_with_transparency() {
    let mut doc = pattern_document(2, 2, 1);
    doc.layers_mut()[0].surface.fill(Rgba8::WHITE);
    assert!(doc.resize_canvas_anchored(4, 4, CanvasAnchor::Center));
    // Old 2x2 white block sits at the centre (offset 1,1).
    assert_eq!(
        doc.layers()[0].surface.get(Point::new(1, 1)),
        Some(Rgba8::WHITE)
    );
    assert_eq!(
        doc.layers()[0].surface.get(Point::new(2, 2)),
        Some(Rgba8::WHITE)
    );
    assert_eq!(
        doc.layers()[0].surface.get(Point::new(0, 0)),
        Some(Rgba8::TRANSPARENT)
    );
    assert_eq!(
        doc.layers()[0].surface.get(Point::new(3, 3)),
        Some(Rgba8::TRANSPARENT)
    );
}

#[test]
fn resize_canvas_anchored_keeps_layer_metadata() {
    let mut doc = pattern_document(3, 3, 2);
    doc.layers_mut()[1].name = "Paint".into();
    doc.layers_mut()[1].opacity = 0.5;
    doc.layers_mut()[1].blend_mode = vpaint_core::BlendMode::Multiply;
    doc.layers_mut()[1].visible = false;
    let ids: Vec<u64> = doc.layers().iter().map(|layer| layer.id).collect();
    assert!(doc.resize_canvas_anchored(5, 5, CanvasAnchor::TopLeft));
    assert_eq!(doc.layers()[1].name, "Paint");
    assert_eq!(doc.layers()[1].opacity, 0.5);
    assert_eq!(doc.layers()[1].blend_mode, vpaint_core::BlendMode::Multiply);
    assert!(!doc.layers()[1].visible);
    assert_eq!(
        doc.layers()
            .iter()
            .map(|layer| layer.id)
            .collect::<Vec<_>>(),
        ids
    );
}

#[test]
fn resize_canvas_anchored_noop_clamps_and_undo() {
    let mut doc = pattern_document(4, 3, 2);
    let before = doc.snapshot();
    assert!(!doc.resize_canvas_anchored(4, 3, CanvasAnchor::Center));
    assert_eq!(doc.snapshot().layers, before.layers);

    // Clamps: 0 -> 1, oversized -> MAX_IMAGE_DIMENSION.
    assert!(doc.resize_canvas_anchored(0, 0, CanvasAnchor::TopLeft));
    assert_eq!((doc.width(), doc.height()), (1, 1));
    assert!(doc.resize_canvas_anchored(MAX_IMAGE_DIMENSION + 100, 2, CanvasAnchor::TopLeft));
    assert_eq!((doc.width(), doc.height()), (MAX_IMAGE_DIMENSION, 2));
    // Values clamping to the current size are a rejected no-op.
    assert!(!doc.resize_canvas_anchored(MAX_IMAGE_DIMENSION + 100, 2, CanvasAnchor::TopLeft));

    // Undo restores the previous canvas and pixels exactly.
    let mut doc = pattern_document(4, 3, 2);
    let mut history = History::new(4);
    let original = doc.snapshot();
    history.record(original.clone());
    assert!(doc.resize_canvas_anchored(7, 5, CanvasAnchor::BottomRight));
    let previous = history.undo(&doc).expect("undo canvas resize");
    doc.restore(previous);
    assert_eq!((doc.width(), doc.height()), (4, 3));
    assert_eq!(doc.snapshot().layers, original.layers);
}

#[test]
fn resize_canvas_anchored_ui_noop_rule_matches_core() {
    // Headless mirror of the UI rule: the dialog may only apply when the
    // clamped target size differs from the current size.
    for (request_width, request_height) in [
        (4u32, 3u32),
        (0, 0),
        (1, 1),
        (MAX_IMAGE_DIMENSION + 1, 3),
        (5, 3),
    ] {
        let mut doc = pattern_document(4, 3, 1);
        let clamped_width = request_width.clamp(1, MAX_IMAGE_DIMENSION);
        let clamped_height = request_height.clamp(1, MAX_IMAGE_DIMENSION);
        let ui_may_apply = clamped_width != doc.width() || clamped_height != doc.height();
        assert_eq!(
            doc.resize_canvas_anchored(request_width, request_height, CanvasAnchor::Center),
            ui_may_apply,
            "request {request_width}x{request_height}"
        );
    }
}

// ---------------------------------------------------------------------------
// Free rotation: canvas size helper
// ---------------------------------------------------------------------------

#[test]
fn rotated_canvas_size_matches_the_documented_formula() {
    let cases = [
        ((4u32, 3u32, 0.0f32), (4u32, 3u32)),
        ((4, 3, 90.0), (3, 4)),
        ((4, 3, 180.0), (4, 3)),
        ((4, 3, 270.0), (3, 4)),
        ((4, 3, -90.0), (3, 4)),
        ((4, 3, 360.0), (4, 3)),
        ((4, 3, 450.0), (3, 4)),
        ((4, 3, f32::NAN), (4, 3)),
        ((4, 3, f32::INFINITY), (4, 3)),
        ((4, 3, f32::NEG_INFINITY), (4, 3)),
        ((1, 1, 45.0), (2, 2)),
        ((4, 3, 45.0), (5, 5)),
        ((10, 4, 30.0), (11, 9)),
        ((10, 10, 30.0), (14, 14)),
    ];
    for ((width, height, degrees), expected) in cases {
        assert_eq!(
            rotated_canvas_size(width, height, degrees),
            expected,
            "rotated_canvas_size({width}, {height}, {degrees})"
        );
    }
    // Dimensions are clamped to [1, MAX_IMAGE_DIMENSION].
    assert_eq!(rotated_canvas_size(0, 0, 0.0), (1, 1));
    let (width, height) = rotated_canvas_size(MAX_IMAGE_DIMENSION + 100, 1, 0.0);
    assert_eq!((width, height), (MAX_IMAGE_DIMENSION, 1));
}

// ---------------------------------------------------------------------------
// Free rotation: exact quarter turns
// ---------------------------------------------------------------------------

#[test]
fn rotate_quarter_turns_are_exact_permutations() {
    for (degrees, clockwise) in [
        (90.0f32, true),
        (270.0, false),
        (-90.0, false),
        (450.0, true),
    ] {
        let mut expected = pattern_document(3, 2, 2);
        if clockwise {
            assert!(expected.rotate_90_cw());
        } else {
            assert!(expected.rotate_90_ccw());
        }
        let mut actual = pattern_document(3, 2, 2);
        assert!(actual.rotate(degrees));
        assert_eq!(
            (actual.width(), actual.height()),
            (expected.width(), expected.height())
        );
        for (a, e) in actual.layers().iter().zip(expected.layers()) {
            assert_eq!(
                a.surface, e.surface,
                "{degrees}° must equal the exact quarter turn"
            );
        }
    }

    let mut expected = pattern_document(3, 2, 2);
    expected.rotate_90_cw();
    expected.rotate_90_cw();
    let mut actual = pattern_document(3, 2, 2);
    assert!(actual.rotate(180.0));
    for (a, e) in actual.layers().iter().zip(expected.layers()) {
        assert_eq!(a.surface, e.surface, "180° must equal two quarter turns");
    }
}

#[test]
fn rotate_zero_and_non_finite_angles_are_noops() {
    for degrees in [
        0.0f32,
        360.0,
        -360.0,
        720.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
    ] {
        let mut doc = pattern_document(4, 3, 2);
        let before = doc.snapshot();
        assert!(!doc.rotate(degrees), "rotate({degrees}) must be a no-op");
        assert_eq!(doc.snapshot().layers, before.layers);
        assert_eq!((doc.width(), doc.height()), (4, 3));
    }
}

// ---------------------------------------------------------------------------
// Free rotation: arbitrary angles
// ---------------------------------------------------------------------------

#[test]
fn rotate_free_matches_the_independent_bilinear_reference() {
    let originals: Vec<Surface> = pattern_document(5, 3, 2)
        .layers()
        .iter()
        .map(|layer| layer.surface.clone())
        .collect();
    for degrees in [10.0f32, 30.0, 45.0, 135.0, 200.0, 300.0] {
        let (out_width, out_height) = rotated_canvas_size(5, 3, degrees);
        let mut doc = pattern_document(5, 3, 2);
        assert!(doc.rotate(degrees));
        assert_eq!((doc.width(), doc.height()), (out_width, out_height));
        for (layer, original) in doc.layers().iter().zip(&originals) {
            assert_eq!(
                layer.surface,
                reference_rotate(original, degrees, out_width, out_height),
                "rotate({degrees}) differs from the independent bilinear reference"
            );
        }
    }
}

#[test]
fn rotate_45_keeps_center_and_transparent_corners() {
    // Uniform grey square: the centre must survive, corners become transparent
    // and no dark fringe may appear (premultiplied sampling).
    let mut doc = Document::new(8, 8);
    doc.active_layer_mut()
        .surface
        .fill(Rgba8::opaque(120, 140, 160));
    assert!(doc.rotate(45.0));
    assert_eq!((doc.width(), doc.height()), rotated_canvas_size(8, 8, 45.0));

    let surface = &doc.layers()[0].surface;
    let center = surface.get(Point::new(6, 6)).expect("centre pixel");
    assert_eq!(center.a, 255, "centre must stay opaque");
    for channel in [center.r, center.g, center.b] {
        assert!(
            (channel as i32 - 120).abs() <= 3
                || (channel as i32 - 140).abs() <= 3
                || (channel as i32 - 160).abs() <= 3
        );
    }

    for corner in [
        Point::new(0, 0),
        Point::new(surface.width() as i32 - 1, 0),
        Point::new(0, surface.height() as i32 - 1),
        Point::new(surface.width() as i32 - 1, surface.height() as i32 - 1),
    ] {
        assert_eq!(
            surface.get(corner).expect("corner pixel").a,
            0,
            "corner {corner:?} must be transparent after 45°"
        );
    }
    // Anti-aliased edges exist and every visible pixel keeps the source hue
    // (no darkening from premultiplied interpolation).
    assert!(
        surface
            .pixels()
            .iter()
            .any(|pixel| pixel.a > 0 && pixel.a < 255),
        "45° rotation must produce anti-aliased edge pixels"
    );
    for pixel in surface.pixels() {
        if pixel.a == 0 {
            continue;
        }
        assert!(pixel.r >= 100 && pixel.r <= 125, "red fringe: {pixel:?}");
        assert!(pixel.g >= 125 && pixel.g <= 145, "green fringe: {pixel:?}");
        assert!(pixel.b >= 150 && pixel.b <= 165, "blue fringe: {pixel:?}");
    }
}

#[test]
fn rotate_free_applies_to_all_layers_expands_and_clears_selection() {
    let mut doc = pattern_document(5, 3, 3);
    doc.set_selection(Some(Selection::rectangle(
        5,
        3,
        vpaint_core::Rect::new(0, 0, 2, 2),
    )));
    let (out_width, out_height) = rotated_canvas_size(5, 3, 30.0);
    assert!(doc.rotate(30.0));
    assert_eq!((doc.width(), doc.height()), (out_width, out_height));
    assert!(
        doc.selection().is_none(),
        "rotation must clear the selection"
    );
    for layer in doc.layers() {
        assert_eq!(
            layer.surface.size(),
            vpaint_core::Size::new(out_width, out_height)
        );
    }
}

#[test]
fn rotate_free_is_undoable() {
    let mut doc = pattern_document(4, 3, 2);
    let mut history = History::new(4);
    let before = doc.snapshot();
    history.record(before.clone());
    assert!(doc.rotate(45.0));
    let previous = history.undo(&doc).expect("undo rotation");
    doc.restore(previous);
    assert_eq!((doc.width(), doc.height()), (4, 3));
    assert_eq!(doc.snapshot().layers, before.layers);
}

#[test]
fn rotate_45_twice_effectively_rotates_90_but_canvas_grows() {
    // Documented behaviour: each free rotation expands to the rotated bounding
    // box, so two 45° rotations are visually 90° but keep the enlarged canvas.
    // Uniform opaque content so the interior stays fully opaque through both
    // resampling passes (a pattern with varying alpha would mix below 255).
    let mut doc = Document::new(6, 4);
    doc.active_layer_mut().surface.fill(Rgba8::WHITE);
    assert!(doc.rotate(45.0));
    let (first_width, first_height) = (doc.width(), doc.height());
    assert!(doc.rotate(45.0));
    let (second_width, second_height) = (doc.width(), doc.height());
    assert!(second_width >= first_width && second_height >= first_height);
    assert!(
        second_width > 6 || second_height > 4,
        "canvas grew through the double rotation"
    );
    // The centre content is still opaque (not cropped away).
    assert!(
        doc.layers()[0]
            .surface
            .pixels()
            .iter()
            .any(|pixel| pixel.a == 255)
    );
}
