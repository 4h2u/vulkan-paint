//! Cross-crate tests: combined rotate + uniform scale of the active layer
//! (`Document::transform_active_layer`).
//!
//! The transform keeps the document size, rotates clockwise around the layer
//! centre and scales about the same centre with an inverse mapping (bilinear in
//! premultiplied alpha, transparent outside the source). Multiples of 90 with
//! `scale == 1` are exact pixel permutations centred into the canvas. Only the
//! active bitmap (including a bitmap child of a group) is touched; groups return
//! `false`. Identity (`angle == 0 && scale == 1`, after normalizing/clamping)
//! returns `false` and changes nothing.

use vpaint_core::{Document, History, Layer, Point, Rect, Rgba8, Selection, Surface, Tool};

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

// ---------------------------------------------------------------------------
// Independent reference implementation
// ---------------------------------------------------------------------------

fn normalize_degrees(degrees: f32) -> f32 {
    if !degrees.is_finite() {
        return 0.0;
    }
    let mut normalized = degrees % 360.0;
    if normalized < 0.0 {
        normalized += 360.0;
    }
    normalized
}

fn reference_center_into(surface: Surface, width: u32, height: u32) -> Surface {
    if surface.width() == width && surface.height() == height {
        return surface;
    }
    let mut out = Surface::transparent(width, height);
    let offset_x = (i64::from(width) - i64::from(surface.width())).div_euclid(2) as i32;
    let offset_y = (i64::from(height) - i64::from(surface.height())).div_euclid(2) as i32;
    out.copy_from(&surface, Point::new(offset_x, offset_y));
    out
}

fn premultiplied(color: Rgba8) -> [f32; 4] {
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
    let channel = |v: f32| {
        if v.is_finite() {
            ((v / alpha).clamp(0.0, 1.0) * 255.0).round() as u8
        } else {
            0
        }
    };
    let pixel = Rgba8::new(
        channel(value[0]),
        channel(value[1]),
        channel(value[2]),
        (alpha * 255.0).round() as u8,
    );
    if pixel.a == 0 { Rgba8::TRANSPARENT } else { pixel }
}

fn sample_bilinear(source: &Surface, x: f32, y: f32) -> Rgba8 {
    let x0 = x.floor();
    let y0 = y.floor();
    let tx = x - x0;
    let ty = y - y0;
    let x0 = x0 as i64;
    let y0 = y0 as i64;
    let width = i64::from(source.width());
    let height = i64::from(source.height());
    let fetch = |px: i64, py: i64| -> [f32; 4] {
        if px < 0 || py < 0 || px >= width || py >= height {
            [0.0; 4]
        } else {
            premultiplied(source.get(Point::new(px as i32, py as i32)).unwrap())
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

fn reference_transform(source: &Surface, degrees: f32, scale: f32) -> Surface {
    let angle = normalize_degrees(degrees);
    let scale = if scale.is_nan() {
        1.0
    } else {
        scale.clamp(0.01, 16.0)
    };
    let (width, height) = (source.width(), source.height());
    if scale == 1.0 {
        match angle {
            90.0 => return reference_center_into(source.rotated_90_cw(), width, height),
            180.0 => {
                return reference_center_into(
                    source.rotated_90_cw().rotated_90_cw(),
                    width,
                    height,
                );
            }
            270.0 => return reference_center_into(source.rotated_90_ccw(), width, height),
            _ => {}
        }
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    let source_center_x = width as f32 / 2.0;
    let source_center_y = height as f32 / 2.0;
    let target_center_x = width as f32 / 2.0;
    let target_center_y = height as f32 / 2.0;
    let inverse_scale = 1.0 / scale;
    let mut out = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            let u = x as f32 + 0.5 - target_center_x;
            let v = y as f32 + 0.5 - target_center_y;
            let source_u = (cos * u + sin * v) * inverse_scale;
            let source_v = (-sin * u + cos * v) * inverse_scale;
            out.set(
                Point::new(x as i32, y as i32),
                sample_bilinear(
                    source,
                    source_center_x + source_u - 0.5,
                    source_center_y + source_v - 0.5,
                ),
            );
        }
    }
    out
}

fn layer_document(width: u32, height: u32) -> Document {
    let doc = Document::from_layers(
        width,
        height,
        "transform",
        vec![
            Layer::new(1, "base", pattern_surface(width, height, 3)),
            Layer::new(2, "active", pattern_surface(width, height, 9)),
            Layer::new(3, "top", pattern_surface(width, height, 5)),
        ],
    )
    .expect("document");
    let mut doc = doc;
    doc.set_active_index(1);
    doc
}

// ---------------------------------------------------------------------------
// Identity / normalization
// ---------------------------------------------------------------------------

#[test]
fn identity_returns_false_and_changes_nothing() {
    for (angle, scale) in [
        (0.0f32, 1.0f32),
        (360.0, 1.0),
        (-360.0, 1.0),
        (f32::NAN, 1.0),
        (f32::INFINITY, 1.0),
        (0.0, f32::NAN),
    ] {
        let mut doc = layer_document(5, 4);
        let before = doc.snapshot();
        assert!(
            !doc.transform_active_layer(angle, scale),
            "angle {angle}, scale {scale} must be an identity"
        );
        assert_eq!(doc.snapshot().layers, before.layers);
        assert_eq!((doc.width(), doc.height()), (5, 4));
    }
    // Sanitized neutral scale (0.01..16 clamp) and NaN both keep scale 1.
    let mut doc = layer_document(5, 4);
    assert!(!doc.transform_active_layer(0.0, f32::NAN));
    assert!(!doc.transform_active_layer(0.0, 1.0));
}

#[test]
fn angles_are_normalized_and_scales_clamped() {
    // 450 == 90, -270 == 90; NaN/Inf angle behaves like 0.
    let base = layer_document(6, 5);
    let mut plus = base.clone();
    assert!(plus.transform_active_layer(450.0, 1.0));
    let mut min = base.clone();
    assert!(min.transform_active_layer(-270.0, 1.0));
    let mut ninety = base.clone();
    assert!(ninety.transform_active_layer(90.0, 1.0));
    assert_eq!(plus.active_layer().surface, ninety.active_layer().surface);
    assert_eq!(min.active_layer().surface, ninety.active_layer().surface);

    // Scale is clamped to [0.01, 16]; NaN becomes 1.
    let reference = layer_document(6, 5);
    for (scale, expected_scale) in [(0.001f32, 0.01f32), (-5.0, 0.01), (100.0, 16.0)] {
        let mut actual = base.clone();
        assert!(actual.transform_active_layer(0.0, scale));
        let expected = reference_transform(&reference.active_layer().surface, 0.0, expected_scale);
        assert_eq!(
            actual.active_layer().surface,
            expected,
            "scale {scale} should clamp to {expected_scale}"
        );
    }
}

// ---------------------------------------------------------------------------
// Exact quarter turns / free angles
// ---------------------------------------------------------------------------

#[test]
fn quarter_turns_with_scale_one_are_exact_and_centred() {
    for (width, height) in [(6u32, 5u32), (5, 5), (4, 9), (9, 4)] {
        let base = layer_document(width, height);
        for (angle, expected) in [
            (
                90.0f32,
                reference_center_into(base.active_layer().surface.rotated_90_cw(), width, height),
            ),
            (
                180.0,
                reference_center_into(
                    base.active_layer().surface.rotated_90_cw().rotated_90_cw(),
                    width,
                    height,
                ),
            ),
            (
                270.0,
                reference_center_into(base.active_layer().surface.rotated_90_ccw(), width, height),
            ),
        ] {
            let mut doc = base.clone();
            assert!(doc.transform_active_layer(angle, 1.0));
            assert_eq!((doc.width(), doc.height()), (width, height));
            assert_eq!(
                doc.active_layer().surface,
                expected,
                "{width}x{height} {angle}°"
            );
            // The other layers stay untouched.
            for index in [0, 2] {
                assert_eq!(
                    doc.layers()[index].surface,
                    base.layers()[index].surface,
                    "layer {index} must be untouched"
                );
            }
        }
    }
}

#[test]
fn free_angles_match_the_independent_bilinear_reference() {
    for (width, height) in [(5u32, 4u32), (7, 7), (4, 9), (10, 3)] {
        let base = layer_document(width, height);
        for angle in [30.0f32, 45.0, 60.0, 135.0, 200.0, 300.0, -45.0] {
            let expected = reference_transform(&base.active_layer().surface, angle, 1.0);
            let mut doc = base.clone();
            assert!(doc.transform_active_layer(angle, 1.0));
            assert_eq!((doc.width(), doc.height()), (width, height));
            assert_eq!(
                doc.active_layer().surface,
                expected,
                "{width}x{height} free angle {angle}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Scale / combinations
// ---------------------------------------------------------------------------

#[test]
fn scales_zoom_in_and_out_around_the_centre() {
    let base = layer_document(8, 6);
    for scale in [2.0f32, 0.5, 1.25, 0.75, 3.0] {
        let expected = reference_transform(&base.active_layer().surface, 0.0, scale);
        let mut doc = base.clone();
        assert!(doc.transform_active_layer(0.0, scale));
        assert_eq!((doc.width(), doc.height()), (8, 6));
        assert_eq!(doc.active_layer().surface, expected, "scale {scale}");
    }

    // Zoom keeps the document size and the centre pixel remains defined.
    let mut zoomed = base.clone();
    assert!(zoomed.transform_active_layer(0.0, 2.0));
    assert_eq!((zoomed.width(), zoomed.height()), (8, 6));
    assert!(
        zoomed
            .active_layer()
            .surface
            .get(Point::new(4, 3))
            .is_some()
    );
}

#[test]
fn combined_rotation_and_scale_match_the_reference() {
    let base = layer_document(9, 7);
    for angle in [0.0f32, 30.0, 45.0, 90.0, 180.0, -60.0] {
        for scale in [0.5f32, 1.5, 2.0] {
            // Exact quarter turns are only exact with scale 1; every combination
            // goes through the bilinear path.
            let expected = reference_transform(&base.active_layer().surface, angle, scale);
            let mut doc = base.clone();
            assert!(doc.transform_active_layer(angle, scale));
            assert_eq!((doc.width(), doc.height()), (9, 7));
            let actual = &doc.active_layer().surface;
            assert_eq!((actual.width(), actual.height()), (expected.width(), expected.height()));
            for (index, (actual, expected)) in actual.pixels().iter().zip(expected.pixels()).enumerate() {
                if actual.a == 0 && expected.a == 0 { continue; }
                assert!(
                    actual.r.abs_diff(expected.r) <= 1
                        && actual.g.abs_diff(expected.g) <= 1
                        && actual.b.abs_diff(expected.b) <= 1
                        && actual.a.abs_diff(expected.a) <= 1,
                    "angle {angle} scale {scale}, pixel {index}: {actual:?} != {expected:?}"
                );
            }
        }
    }
}

#[test]
fn centre_corners_and_alpha_are_handled() {
    // Square canvas: a centre impulse stays at the centre for 90°.
    let mut doc = Document::new(5, 5);
    doc.active_layer_mut().surface = Surface::transparent(5, 5);
    doc.active_layer_mut()
        .surface
        .set(Point::new(2, 2), Rgba8::RED);
    assert!(doc.transform_active_layer(90.0, 1.0));
    assert_eq!(
        doc.active_layer().surface.get(Point::new(2, 2)),
        Some(Rgba8::RED)
    );

    // A corner impulse rotates clockwise: (0,0) -> (w-1,0) for 90° on a square.
    let mut corner = Document::new(5, 5);
    corner.active_layer_mut().surface = Surface::transparent(5, 5);
    corner
        .active_layer_mut()
        .surface
        .set(Point::new(0, 0), Rgba8::GREEN);
    assert!(corner.transform_active_layer(90.0, 1.0));
    assert_eq!(
        corner.active_layer().surface.get(Point::new(4, 0)),
        Some(Rgba8::GREEN),
        "clockwise 90° moves the top-left corner to the top-right"
    );

    // Alpha is preserved through exact permutations and bilinear sampling; solid
    // red stays red (premultiplied sampling must not darken the edges).
    let mut solid = Document::new(7, 7);
    solid.active_layer_mut().surface = Surface::new(7, 7, Rgba8::RED);
    assert!(solid.transform_active_layer(45.0, 1.0));
    for pixel in solid.active_layer().surface.pixels() {
        if pixel.a > 0 {
            assert_eq!(
                (pixel.r, pixel.g, pixel.b),
                (255, 0, 0),
                "premultiplied sampling must not produce dark fringes: {pixel:?}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Guards / selection / undo / UI contract
// ---------------------------------------------------------------------------

#[test]
fn groups_are_rejected_but_bitmap_children_can_transform() {
    // Top-level group active -> false.
    let mut grouped = Document::from_layers(
        6,
        5,
        "groups",
        vec![
            Layer::new(1, "base", pattern_surface(6, 5, 1)),
            Layer::group(
                2,
                "Gruppe",
                6,
                5,
                vec![Layer::new(10, "Kind", pattern_surface(6, 5, 4))],
            ),
        ],
    )
    .expect("document");
    grouped.set_active_index(1);
    let before = grouped.snapshot();
    assert!(!grouped.transform_active_layer(90.0, 1.0));
    assert!(!grouped.transform_active_layer(0.0, 2.0));
    assert_eq!(grouped.snapshot().layers, before.layers);

    // Bitmap child active -> only the child transforms, the group is untouched.
    let child_before = grouped.layers()[1].children[0].surface.clone();
    assert!(grouped.set_active_path(&[1, 0]));
    assert!(grouped.transform_active_layer(90.0, 1.0));
    assert_eq!(
        grouped.layers()[1].children[0].surface,
        reference_center_into(child_before.rotated_90_cw(), 6, 5)
    );
    assert!(
        grouped.layers()[1]
            .surface
            .pixels()
            .iter()
            .all(|pixel| pixel.a == 0)
    );
}

#[test]
fn selection_is_preserved_and_document_size_never_changes() {
    let mut doc = layer_document(8, 6);
    doc.set_selection(Some(Selection::rectangle(8, 6, Rect::new(1, 1, 3, 3))));
    let selection = doc.selection().cloned();
    for (angle, scale) in [(90.0f32, 1.0f32), (45.0, 2.0), (0.0, 0.5)] {
        assert!(doc.transform_active_layer(angle, scale));
        assert_eq!((doc.width(), doc.height()), (8, 6));
        assert_eq!(doc.selection(), selection.as_ref(), "{angle}/{scale}");
    }
}

#[test]
fn transform_is_undoable_and_skips_empty_steps() {
    let mut doc = layer_document(6, 5);
    let mut history = History::new(4);
    let before = doc.snapshot();
    // Identity must not create a history entry (the editor checks the bool).
    assert!(!doc.transform_active_layer(0.0, 1.0));
    assert_eq!(history.undo_len(), 0);

    history.record(before.clone());
    assert!(doc.transform_active_layer(45.0, 1.5));
    assert_ne!(doc.snapshot().layers, before.layers);
    let restored = history.undo(&doc).expect("undo transform");
    doc.restore(restored);
    assert_eq!(doc.snapshot().layers, before.layers);
}

#[test]
fn empty_layers_and_zero_sized_sources_are_safe() {
    // A zero-sized bitmap document: transform returns false without panic.
    let mut doc = Document::from_surface(Surface::transparent(0, 0), "empty");
    assert!(!doc.transform_active_layer(90.0, 2.0));
    assert_eq!((doc.width(), doc.height()), (0, 0));

    // A 0-sized active surface is rejected too.
    let mut zero_surface = Document::new(4, 4);
    zero_surface.active_layer_mut().surface = Surface::transparent(0, 0);
    assert!(!zero_surface.transform_active_layer(90.0, 1.0));

    // A fully transparent but non-empty layer is a valid target: the documented
    // bool is true even though all pixels stay transparent.
    let mut transparent = Document::new(4, 4);
    transparent.active_layer_mut().surface = Surface::transparent(4, 4);
    assert!(transparent.transform_active_layer(90.0, 1.0));
    assert_eq!(
        transparent.active_layer().surface,
        Surface::transparent(4, 4)
    );
}

#[test]
fn ui_parameter_contract_matches_the_headless_rule() {
    // Headless mirrors of the app helpers: angle ±180 rounded to 0.1° (NaN->0),
    // scale 0.1..4 rounded to 0.01 (non-finite -> 1); no-op when both neutral.
    fn sanitize_angle(angle: f32) -> f32 {
        if angle.is_finite() {
            (angle.clamp(-180.0, 180.0) * 10.0).round() / 10.0
        } else {
            0.0
        }
    }
    fn sanitize_scale(scale: f32) -> f32 {
        if !scale.is_finite() {
            return 1.0;
        }
        (scale.clamp(0.1, 4.0) * 100.0).round() / 100.0
    }
    fn is_noop(angle: f32, scale: f32) -> bool {
        sanitize_angle(angle) == 0.0 && (sanitize_scale(scale) - 1.0).abs() < 1e-6
    }

    for (angle, scale) in [
        (0.0f32, 1.0f32),
        (0.04, 1.0),
        (0.0, 1.004),
        (f32::NAN, 1.0),
        (0.0, f32::NAN),
    ] {
        assert!(
            is_noop(angle, scale),
            "UI should skip angle {angle} scale {scale}"
        );
        // The sanitized parameters are a headless no-op as well.
        let mut doc = layer_document(5, 4);
        assert!(!doc.transform_active_layer(sanitize_angle(angle), sanitize_scale(scale)));
    }
    for (angle, scale) in [(0.1f32, 1.0f32), (0.0, 1.01), (45.0, 1.5), (180.0, 4.0)] {
        assert!(!is_noop(angle, scale));
        let mut doc = layer_document(5, 4);
        assert!(doc.transform_active_layer(sanitize_angle(angle), sanitize_scale(scale)));
    }
    // UI clamps are stricter than the core clamp.
    assert_eq!(sanitize_scale(0.05), 0.1);
    assert_eq!(sanitize_scale(9.0), 4.0);
    assert_eq!(sanitize_angle(250.0), 180.0);
    assert_eq!(sanitize_angle(-250.0), -180.0);
}

#[test]
fn tool_enum_remains_stable_after_transform_work() {
    // The transform is a document action, not a new tool.
    assert_eq!(Tool::ALL.len(), Tool::COUNT);
    assert_eq!(Tool::COUNT, 33);
    assert!(!Tool::Brush.is_shape());
}
