//! QA for `Selection::transformed` (`task-328/329`).
//!
//! Independent inverse-mapping reference: centre `(w/2, h/2)`,
//! `p_src = R(−angle)·((p_dst−centre)/scale) + centre`, nearest with
//! `round()` (half away from zero), outside → 0, otherwise exact coverage
//! copy. Dimensions stay unchanged; scales clamp 0.05…20 (NaN→1), angle is
//! normalized modulo 360 (non-finite→0).

mod common;

use vpaint_core::{
    Point, SELECTION_TRANSFORM_DEFAULT_SCALE, SELECTION_TRANSFORM_MAX_SCALE,
    SELECTION_TRANSFORM_MIN_SCALE, Selection, sanitize_selection_transform_scale,
};

fn sanitize_scale(scale: f32) -> f32 {
    if scale.is_nan() {
        SELECTION_TRANSFORM_DEFAULT_SCALE
    } else {
        scale.clamp(SELECTION_TRANSFORM_MIN_SCALE, SELECTION_TRANSFORM_MAX_SCALE)
    }
}

fn reference_transformed(
    source: &Selection,
    scale_x: f32,
    scale_y: f32,
    angle_degrees: f32,
) -> Selection {
    let scale_x = sanitize_scale(scale_x);
    let scale_y = sanitize_scale(scale_y);
    let width = source.width();
    let height = source.height();
    let mut out = Selection::empty(width, height);
    if width == 0 || height == 0 {
        return out;
    }
    let width_f = width as f32;
    let height_f = height as f32;
    let centre_x = width_f / 2.0;
    let centre_y = height_f / 2.0;
    let angle = if angle_degrees.is_finite() {
        angle_degrees.rem_euclid(360.0)
    } else {
        0.0
    };
    let (sin, cos) = angle.to_radians().sin_cos();
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let offset_x = (x as f32 - centre_x) / scale_x;
            let offset_y = (y as f32 - centre_y) / scale_y;
            let source_x = (offset_x * cos + offset_y * sin + centre_x).round();
            let source_y = (-offset_x * sin + offset_y * cos + centre_y).round();
            if source_x < 0.0 || source_y < 0.0 || source_x >= width_f || source_y >= height_f {
                continue;
            }
            let coverage = source.coverage(Point::new(source_x as i32, source_y as i32));
            out.set_coverage(Point::new(x, y), coverage);
        }
    }
    out
}

fn selections_equal(actual: &Selection, expected: &Selection, context: &str) {
    assert_eq!(
        (actual.width(), actual.height()),
        (expected.width(), expected.height()),
        "{context}: size"
    );
    for y in 0..actual.height() as i32 {
        for x in 0..actual.width() as i32 {
            assert_eq!(
                actual.coverage(Point::new(x, y)),
                expected.coverage(Point::new(x, y)),
                "{context}: ({x},{y})"
            );
        }
    }
}

fn soft_selection(width: u32, height: u32) -> Selection {
    let mut selection = Selection::empty(width, height);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let value = ((x * 53 + y * 97 + 11) % 256) as u8;
            assert!(selection.set_coverage(Point::new(x, y), value));
        }
    }
    selection
}

fn single_pixel(width: u32, height: u32, x: i32, y: i32, coverage: u8) -> Selection {
    let mut selection = Selection::empty(width, height);
    assert!(selection.set_coverage(Point::new(x, y), coverage));
    selection
}

fn nonzero(selection: &Selection) -> Vec<(i32, i32)> {
    let mut pixels = Vec::new();
    for y in 0..selection.height() as i32 {
        for x in 0..selection.width() as i32 {
            if selection.coverage(Point::new(x, y)) > 0 {
                pixels.push((x, y));
            }
        }
    }
    pixels
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn identity_and_angle_normalization_preserve_soft_masks() {
    assert_eq!(SELECTION_TRANSFORM_MIN_SCALE, 0.05);
    assert_eq!(SELECTION_TRANSFORM_MAX_SCALE, 20.0);
    assert_eq!(SELECTION_TRANSFORM_DEFAULT_SCALE, 1.0);
    assert_eq!(sanitize_selection_transform_scale(f32::NAN), 1.0);
    assert_eq!(sanitize_selection_transform_scale(0.0), 0.05);
    assert_eq!(sanitize_selection_transform_scale(1000.0), 20.0);
    let soft = soft_selection(7, 5);
    for angle in [0.0f32, 360.0, -360.0, 720.0, -720.0] {
        let transformed = soft.transformed(1.0, 1.0, angle);
        selections_equal(&transformed, &soft, &format!("identity angle {angle}"));
    }
    // 90 == 450, -90 == 270 (both directions).
    let quarter = soft.transformed(1.0, 1.0, 90.0);
    selections_equal(&quarter, &soft.transformed(1.0, 1.0, 450.0), "90 == 450");
    selections_equal(
        &soft.transformed(1.0, 1.0, -90.0),
        &soft.transformed(1.0, 1.0, 270.0),
        "-90 == 270",
    );
    // NaN/non-finite angle and NaN scale behave as identity.
    for transformed in [
        soft.transformed(1.0, 1.0, f32::NAN),
        soft.transformed(1.0, 1.0, f32::INFINITY),
        soft.transformed(1.0, 1.0, f32::NEG_INFINITY),
        soft.transformed(f32::NAN, f32::NAN, 0.0),
    ] {
        selections_equal(&transformed, &soft, "non-finite identity");
    }
    // Dimensions never change.
    let resized_dims = soft.transformed(2.0, 0.5, 33.0);
    assert_eq!(
        (resized_dims.width(), resized_dims.height()),
        (soft.width(), soft.height())
    );
}

#[test]
fn single_pixel_scaling_and_centre_fixpoint() {
    // 4x4, pixel (2,2): scale 2 maps it onto the 2x2 block (1..=2, 1..=2).
    let source = single_pixel(4, 4, 2, 2, 255);
    let scaled = source.transformed(2.0, 2.0, 0.0);
    assert_eq!(nonzero(&scaled), vec![(1, 1), (2, 1), (1, 2), (2, 2)]);
    // scale 0.5 keeps only the centre pixel (2,2) (the centre is a fixpoint).
    assert_eq!(nonzero(&source.transformed(0.5, 0.5, 0.0)), vec![(2, 2)]);
    // Non-uniform scale (2,1): only the horizontal 1x2 neighbours.
    assert_eq!(
        nonzero(&source.transformed(2.0, 1.0, 0.0)),
        vec![(1, 2), (2, 2)]
    );
    // The centre pixel is a fixpoint for every scale and rotation.
    for (scale, angle) in [
        (2.0f32, 0.0f32),
        (0.5, 0.0),
        (3.0, 90.0),
        (1.5, 180.0),
        (0.25, 270.0),
        (20.0, 45.0),
        (0.05, -45.0),
    ] {
        assert_eq!(
            source
                .transformed(scale, scale, angle)
                .coverage(Point::new(2, 2)),
            255,
            "centre fixpoint scale {scale} angle {angle}"
        );
    }
    // Transparent pixels map to nothing.
    let empty = Selection::empty(4, 4);
    assert!(nonzero(&empty.transformed(3.0, 3.0, 30.0)).is_empty());
    // 1x1 rotation can move the only pixel out of the mask -> empty (0).
    let one = single_pixel(1, 1, 0, 0, 255);
    let rotated = one.transformed(1.0, 1.0, 45.0);
    assert_eq!(
        (rotated.width(), rotated.height()),
        (one.width(), one.height())
    );
    assert_eq!(rotated.coverage(Point::new(0, 0)), 0);
}

#[test]
fn soft_pixels_rotate_without_interpolation_and_blocks_match() {
    // 5x5 soft pixel (3,2)=128: angle 90 -> (3,3), angle 180 -> (2,3).
    let source = single_pixel(5, 5, 3, 2, 128);
    let rotated_90 = source.transformed(1.0, 1.0, 90.0);
    assert_eq!(nonzero(&rotated_90), vec![(3, 3)]);
    assert_eq!(
        rotated_90.coverage(Point::new(3, 3)),
        128,
        "coverage copied"
    );
    let rotated_180 = source.transformed(1.0, 1.0, 180.0);
    assert_eq!(nonzero(&rotated_180), vec![(2, 3)]);
    assert_eq!(rotated_180.coverage(Point::new(2, 3)), 128);
    // Two 90-degree rotations of an inner block equal one 180-degree rotation.
    let mut block = Selection::empty(6, 6);
    for y in 1..=3 {
        for x in 2..=4 {
            assert!(block.set_coverage(Point::new(x, y), 200));
        }
    }
    let twice = block
        .transformed(1.0, 1.0, 90.0)
        .transformed(1.0, 1.0, 90.0);
    let once = block.transformed(1.0, 1.0, 180.0);
    selections_equal(&twice, &once, "two 90s == 180");
    // Full mask 6x4: scale 2 stays full; scale 0.5 keeps the centre but leaves
    // the corners unselected (bounds still present).
    let full = Selection::rectangle(6, 4, vpaint_core::Rect::new(0, 0, 6, 4));
    let doubled = full.transformed(2.0, 2.0, 0.0);
    selections_equal(&doubled, &full, "full scale 2");
    let halved = full.transformed(0.5, 0.5, 0.0);
    assert_eq!(halved.coverage(Point::new(0, 0)), 0);
    assert_eq!(halved.coverage(Point::new(5, 3)), 0);
    assert!(
        halved.coverage(Point::new(3, 2)) > 0,
        "centre stays selected"
    );
    assert!(!nonzero(&halved).is_empty());
}

#[test]
fn matches_the_independent_inverse_mapping_reference() {
    for (width, height) in [(1u32, 1u32), (2, 2), (4, 4), (7, 5), (9, 9), (13, 6)] {
        let source = soft_selection(width, height);
        for (scale_x, scale_y) in [
            (0.05f32, 0.05f32),
            (0.5, 0.5),
            (1.0, 1.0),
            (2.0, 1.0),
            (1.0, 3.0),
            (20.0, 20.0),
            (1000.0, -5.0),
            (0.0, 0.0),
            (f32::NAN, f32::NAN),
            (f32::INFINITY, f32::NEG_INFINITY),
        ] {
            for angle in [
                0.0f32,
                30.0,
                45.0,
                90.0,
                135.0,
                180.0,
                270.0,
                -90.0,
                450.0,
                f32::NAN,
                f32::INFINITY,
            ] {
                let actual = source.transformed(scale_x, scale_y, angle);
                let expected = reference_transformed(&source, scale_x, scale_y, angle);
                selections_equal(
                    &actual,
                    &expected,
                    &format!("{width}x{height} scale ({scale_x},{scale_y}) angle {angle}"),
                );
                assert_eq!(
                    (actual.width(), actual.height()),
                    (source.width(), source.height())
                );
                // Output only contains coverage values copied from the source.
                let source_values: std::collections::BTreeSet<u8> =
                    source.mask().iter().copied().collect();
                for &coverage in actual.mask() {
                    assert!(
                        coverage == 0 || source_values.contains(&coverage),
                        "invented coverage {coverage} for {width}x{height}"
                    );
                }
            }
        }
    }
    // Scale clamps: (0,0) == (0.05,0.05); (1000,-5) == (20,0.05).
    let source = soft_selection(7, 5);
    selections_equal(
        &source.transformed(0.0, 0.0, 0.0),
        &source.transformed(0.05, 0.05, 0.0),
        "scale clamp min",
    );
    selections_equal(
        &source.transformed(1000.0, -5.0, 0.0),
        &source.transformed(20.0, 0.05, 0.0),
        "scale clamp max/min",
    );
    // Zero-sized masks stay empty with unchanged dimensions.
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Selection::empty(width, height);
        let out = empty.transformed(2.0, 2.0, 90.0);
        assert_eq!((out.width(), out.height()), (empty.width(), empty.height()));
        assert!(out.mask().is_empty());
    }
}
