//! Cross-crate tests: separable Gaussian blur (`EffectSpec::GaussianBlur`) and
//! selection mask combination (`Selection::combine` / `SelectionCombineMode`).
//!
//! The blur tests validate the CPU reference against an *independent*
//! re-implementation of the documented algorithm (same formula, own indexing)
//! and against analytic properties (impulse symmetry, edge-repeat, uniform
//! invariance). The combine tests validate the documented 8-bit coverage
//! formulas and the editor flow (existing selection + new mask per mode).

mod common;

use vpaint_core::{
    Document, EffectSpec, History, MAX_GAUSSIAN_RADIUS, Point, Rect, Rgba8, Selection,
    SelectionCombineMode, Surface, apply_effect, apply_effect_pixel, apply_masked, gaussian_blur,
    gaussian_kernel, gaussian_radius, gaussian_sigma, sanitize_gaussian_radius,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

/// Deterministic pattern with RGB/alpha variation, including 0 and 255 edges.
fn pattern_surface(width: u32, height: u32) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x.wrapping_mul(53).wrapping_add(y.wrapping_mul(17))) as u8,
                    (y.wrapping_mul(71).wrapping_add(11)) as u8,
                    (x.wrapping_mul(29).wrapping_add(y.wrapping_mul(97))) as u8,
                    ((x + 3) * (y + 5)) as u8,
                ),
            );
        }
    }
    surface
}

// ---------------------------------------------------------------------------
// Kernel / radius helpers
// ---------------------------------------------------------------------------

#[test]
fn gaussian_kernel_matches_the_documented_formula() {
    for radius in [0.0f32, 0.4, 0.5, 1.0, 2.0, 2.5, 5.0, 12.0, 64.0] {
        let taps = gaussian_kernel(radius);
        let sanitized = sanitize_gaussian_radius(radius);
        let expected_radius = sanitized.round() as usize;
        assert_eq!(
            taps.len(),
            expected_radius + 1,
            "kernel length for radius {radius}"
        );

        // Independent recomputation: w[k] = exp(-k^2 / (2*sigma^2)), normalized.
        let sigma = (sanitized / 2.0).max(0.5);
        let two_sigma_sq = 2.0 * sigma * sigma;
        let mut expected: Vec<f32> = (0..=expected_radius)
            .map(|k| {
                let k = k as f32;
                (-(k * k) / two_sigma_sq).exp()
            })
            .collect();
        let sum = expected[0] + 2.0 * expected[1..].iter().sum::<f32>();
        for weight in &mut expected {
            *weight /= sum;
        }

        let sum_of_taps: f32 = taps[0] + 2.0 * taps[1..].iter().sum::<f32>();
        assert!(
            (sum_of_taps - 1.0).abs() < 1e-5,
            "radius {radius}: kernel sum {sum_of_taps}"
        );
        for (index, (actual, wanted)) in taps.iter().zip(&expected).enumerate() {
            assert!(
                (actual - wanted).abs() < 1e-6,
                "radius {radius}, tap {index}: {actual} != {wanted}"
            );
            assert!(*actual >= 0.0, "negative tap in radius {radius}");
        }
        // Weights are non-increasing (the central tap is the largest).
        for pair in taps.windows(2) {
            assert!(pair[0] >= pair[1], "kernel must be non-increasing");
        }
    }
}

#[test]
fn gaussian_radius_and_sigma_helpers_follow_the_contract() {
    // Integer kernel radius: round(sanitize(radius)), half away from zero.
    let radius_cases = [
        (f32::NAN, 0usize),
        (-3.0, 0),
        (0.0, 0),
        (0.4, 0),
        (0.5, 1),
        (1.49, 1),
        (2.5, 3),
        (12.0, 12),
        (100.0, 64),
        (f32::INFINITY, 64),
    ];
    for (radius, expected) in radius_cases {
        assert_eq!(gaussian_radius(radius), expected, "radius {radius}");
    }

    // sigma = max(sanitize(radius)/2, 0.5)
    let sigma_cases = [
        (f32::NAN, 0.5f32),
        (-3.0, 0.5),
        (0.0, 0.5),
        (1.0, 0.5),
        (2.0, 1.0),
        (12.0, 6.0),
        (f32::INFINITY, MAX_GAUSSIAN_RADIUS / 2.0),
    ];
    for (radius, expected) in sigma_cases {
        assert!(
            (gaussian_sigma(radius) - expected).abs() < 1e-6,
            "sigma for radius {radius}: {} != {expected}",
            gaussian_sigma(radius)
        );
    }

    assert_eq!(sanitize_gaussian_radius(f32::NAN), 0.0);
    assert_eq!(sanitize_gaussian_radius(-9.0), 0.0);
    assert_eq!(sanitize_gaussian_radius(9.0), 9.0);
    assert_eq!(sanitize_gaussian_radius(1000.0), MAX_GAUSSIAN_RADIUS);
}

// ---------------------------------------------------------------------------
// Blur reference implementation
// ---------------------------------------------------------------------------

/// Independent re-implementation of the documented separable blur: horizontal
/// f32 pass, vertical f32 pass, same normalized taps and edge-repeat clamping,
/// then 8-bit rounding with the original alpha. Kept intentionally separate from
/// `vpaint_core` so indexing/edge bugs in the library show up as mismatches.
fn reference_blur(input: &Surface, radius: f32) -> Surface {
    let mut out = input.clone();
    let sanitized = if radius.is_nan() {
        0.0
    } else {
        radius.clamp(0.0, MAX_GAUSSIAN_RADIUS)
    };
    let kernel_radius = sanitized.round() as usize;
    let width = input.width() as usize;
    let height = input.height() as usize;
    if kernel_radius == 0 || width == 0 || height == 0 {
        return out;
    }
    let sigma = (sanitized / 2.0).max(0.5);
    let two_sigma_sq = 2.0 * sigma * sigma;
    let mut weights: Vec<f32> = (0..=kernel_radius)
        .map(|k| {
            let k = k as f32;
            (-(k * k) / two_sigma_sq).exp()
        })
        .collect();
    let normalization = weights[0] + 2.0 * weights[1..].iter().sum::<f32>();
    for weight in &mut weights {
        *weight /= normalization;
    }

    let clamp = |index: i64, len: usize| index.clamp(0, len as i64 - 1) as usize;
    let source = input.pixels();

    let mut horizontal = vec![[0.0f32; 3]; width * height];
    for y in 0..height {
        for x in 0..width {
            let mut accumulator = [0.0f32; 3];
            for (k, &weight) in weights.iter().enumerate() {
                let left = y * width + clamp(x as i64 - k as i64, width);
                let [r, g, b, _] = source[left].to_f32();
                accumulator[0] += r * weight;
                accumulator[1] += g * weight;
                accumulator[2] += b * weight;
                if k > 0 {
                    let right = y * width + clamp(x as i64 + k as i64, width);
                    let [r, g, b, _] = source[right].to_f32();
                    accumulator[0] += r * weight;
                    accumulator[1] += g * weight;
                    accumulator[2] += b * weight;
                }
            }
            horizontal[y * width + x] = accumulator;
        }
    }

    for y in 0..height {
        for x in 0..width {
            let mut accumulator = [0.0f32; 3];
            for (k, &weight) in weights.iter().enumerate() {
                let top = clamp(y as i64 - k as i64, height) * width + x;
                accumulator[0] += horizontal[top][0] * weight;
                accumulator[1] += horizontal[top][1] * weight;
                accumulator[2] += horizontal[top][2] * weight;
                if k > 0 {
                    let bottom = clamp(y as i64 + k as i64, height) * width + x;
                    accumulator[0] += horizontal[bottom][0] * weight;
                    accumulator[1] += horizontal[bottom][1] * weight;
                    accumulator[2] += horizontal[bottom][2] * weight;
                }
            }
            let alpha = source[y * width + x].a;
            out.set(
                Point::new(x as i32, y as i32),
                Rgba8::from_f32([
                    accumulator[0],
                    accumulator[1],
                    accumulator[2],
                    f32::from(alpha) / 255.0,
                ])
                .with_alpha(alpha),
            );
        }
    }
    out
}

#[test]
fn blur_matches_the_independent_reference_implementation() {
    let sizes = [(1u32, 1u32), (3, 2), (13, 7), (8, 6), (70, 5)];
    let radii = [0.0f32, 0.4, 0.5, 1.0, 2.0, 2.5, 3.0, 5.0, 12.0];
    for (width, height) in sizes {
        let input = pattern_surface(width, height);
        let before = input.clone();
        for radius in radii {
            let actual = gaussian_blur(&input, radius);
            let expected = reference_blur(&input, radius);
            assert_eq!(
                actual, expected,
                "{width}x{height} radius {radius}: separable blur differs from the \
                 independent reference implementation"
            );
            assert_eq!(input, before, "blur must not mutate its input");
        }
    }
}

#[test]
fn blur_with_sanitized_zero_radius_is_exact_identity() {
    let input = pattern_surface(9, 7);
    for radius in [0.0f32, -3.0, -0.4, f32::NAN] {
        assert_eq!(
            gaussian_blur(&input, radius),
            input,
            "radius {radius} must be an exact identity copy"
        );
    }
}

#[test]
fn blur_preserves_alpha_exactly_and_dimensions() {
    let input = pattern_surface(11, 5);
    for radius in [0.5f32, 1.0, 3.0, 7.0] {
        let out = gaussian_blur(&input, radius);
        assert_eq!(out.size(), input.size(), "radius {radius} changed the size");
        for (source, result) in input.pixels().iter().zip(out.pixels()) {
            assert_eq!(
                source.a, result.a,
                "radius {radius}: blur must keep alpha byte-identical"
            );
        }
    }
}

#[test]
fn blur_of_a_uniform_surface_stays_uniform() {
    // Edge-repeat clamping means no border darkening: a constant colour stays
    // constant for every radius.
    for color in [
        Rgba8::opaque(37, 101, 203),
        pixel(200, 10, 120, 128),
        Rgba8::BLACK,
    ] {
        let input = Surface::new(12, 9, color);
        for radius in [1.0f32, 2.0, 5.0, 12.0] {
            let out = gaussian_blur(&input, radius);
            for point in [
                Point::new(0, 0),
                Point::new(11, 0),
                Point::new(0, 8),
                Point::new(6, 4),
                Point::new(11, 8),
            ] {
                let result = out.get(point).unwrap();
                assert_eq!(
                    result.a, color.a,
                    "radius {radius}: uniform alpha changed at {point:?}"
                );
                for (actual, expected) in [
                    (result.r, color.r),
                    (result.g, color.g),
                    (result.b, color.b),
                ] {
                    let difference = i32::from(actual).abs_diff(i32::from(expected));
                    assert!(
                        difference <= 1,
                        "radius {radius}: uniform colour changed at {point:?} \
                         ({actual} vs {expected})"
                    );
                }
            }
        }
    }
}

#[test]
fn blur_impulse_is_symmetric_and_repeats_the_edges() {
    let mut input = Surface::new(9, 9, Rgba8::BLACK);
    input.set(Point::new(4, 4), Rgba8::WHITE);
    let out = gaussian_blur(&input, 2.0);
    let center = out.get(Point::new(4, 4)).unwrap();
    assert!(center.r > 0, "centre must receive the impulse energy");
    assert_eq!(center.a, 255);

    // Horizontal and vertical spread are identical (separable kernel).
    for delta in 1..=3 {
        let left = out.get(Point::new(4 - delta, 4)).unwrap();
        let right = out.get(Point::new(4 + delta, 4)).unwrap();
        let top = out.get(Point::new(4, 4 - delta)).unwrap();
        let bottom = out.get(Point::new(4, 4 + delta)).unwrap();
        assert_eq!(left, right, "horizontal symmetry at delta {delta}");
        assert_eq!(top, bottom, "vertical symmetry at delta {delta}");
        assert_eq!(left, top, "separable kernel symmetry at delta {delta}");
    }

    // An impulse in the corner: edge-repeat keeps the corners symmetric.
    let mut corner_input = Surface::new(9, 9, Rgba8::BLACK);
    corner_input.set(Point::new(0, 0), Rgba8::WHITE);
    let corner_out = gaussian_blur(&corner_input, 2.0);
    assert_eq!(
        corner_out.get(Point::new(1, 0)),
        corner_out.get(Point::new(0, 1)),
        "edge repeat must be symmetric"
    );
    assert_eq!(
        corner_out.get(Point::new(2, 0)),
        corner_out.get(Point::new(0, 2)),
        "edge repeat must be symmetric further out"
    );
    // The clamped corner spreads energy into the surface (no all-black result).
    assert!(
        corner_out.pixels().iter().any(|pixel| pixel.r > 0),
        "corner impulse must spread energy"
    );
}

#[test]
fn blur_handles_radii_larger_than_the_surface() {
    let input = pattern_surface(3, 2);
    for radius in [12.0f32, 64.0, 100.0, f32::INFINITY] {
        let actual = gaussian_blur(&input, radius);
        let expected = reference_blur(&input, radius);
        assert_eq!(
            actual, expected,
            "radius {radius} larger than the 3x2 surface must clamp like the reference"
        );
    }
}

#[test]
fn blur_is_dispatched_by_apply_effect_and_pixel_helper_is_unchanged() {
    let input = pattern_surface(10, 6);
    for radius in [0.0f32, 1.0, 4.0] {
        let spec = EffectSpec::GaussianBlur { radius };
        assert_eq!(
            apply_effect(&input, &spec),
            gaussian_blur(&input, radius),
            "apply_effect must dispatch GaussianBlur to the separable blur"
        );
    }
    // GaussianBlur is not pointwise; the pixel helper leaves the pixel untouched.
    let source = pattern_surface(2, 1).get(Point::new(1, 0)).unwrap();
    assert_eq!(
        apply_effect_pixel(source, &EffectSpec::GaussianBlur { radius: 5.0 }),
        source
    );
}

#[test]
fn masked_blur_keeps_outside_pixels_and_blends_the_selection() {
    let base = pattern_surface(12, 10);
    let blurred = gaussian_blur(&base, 3.0);
    let selection = Selection::ellipse(12, 10, Rect::new(1, 1, 10, 8));
    let out = apply_masked(&base, &blurred, Some(&selection));

    assert_eq!(out.size(), base.size());
    // Corners are outside the ellipse: original pixels.
    for point in [Point::new(0, 0), Point::new(11, 9)] {
        assert_eq!(out.get(point), base.get(point), "outside {point:?}");
    }
    // Centre is fully inside the ellipse: blurred pixels.
    assert_eq!(out.get(Point::new(6, 5)), blurred.get(Point::new(6, 5)));
    // Somewhere on the soft edge the result differs from both pure states.
    let mixed = out
        .pixels()
        .iter()
        .zip(base.pixels())
        .zip(blurred.pixels())
        .any(|((result, original), soft)| result != original && result != soft);
    assert!(
        mixed,
        "partial coverage must blend original and blurred pixels"
    );
    // Alpha is preserved by both blur and mask composition (same alpha in both).
    for (source, result) in base.pixels().iter().zip(out.pixels()) {
        assert_eq!(source.a, result.a);
    }
}

#[test]
fn blur_on_a_document_layer_is_undoable() {
    let mut doc = Document::new(9, 9);
    doc.active_layer_mut().surface.fill(Rgba8::BLACK);
    doc.active_layer_mut()
        .surface
        .set(Point::new(4, 4), Rgba8::WHITE);

    let mut history = History::new(4);
    history.record(doc.snapshot());
    let blurred = apply_effect(
        &doc.active_layer().surface,
        &EffectSpec::GaussianBlur { radius: 2.0 },
    );
    doc.active_layer_mut().surface = blurred;

    assert!(
        doc.active_layer().surface.get(Point::new(3, 4)).unwrap().r > 0,
        "blur must spread the impulse to neighbours"
    );
    let previous = history.undo(&doc).expect("undo blur");
    doc.restore(previous);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(3, 4)),
        Some(Rgba8::BLACK),
        "undo must restore the pre-blur pixels"
    );
    assert_eq!(
        doc.active_layer().surface.get(Point::new(4, 4)),
        Some(Rgba8::WHITE)
    );
}

// ---------------------------------------------------------------------------
// Selection combine
// ---------------------------------------------------------------------------

/// Rounded `a * b / 255`, re-implemented independently from the core.
fn coverage_mul(a: u8, b: u8) -> u8 {
    (((u32::from(a) * u32::from(b)) + 127) / 255) as u8
}

/// Documented coverage formula for every combine mode.
fn expected_combine(a: u8, b: u8, mode: SelectionCombineMode) -> u8 {
    match mode {
        SelectionCombineMode::Replace => b,
        SelectionCombineMode::Add => a.max(b),
        SelectionCombineMode::Subtract => coverage_mul(a, 255 - b),
        SelectionCombineMode::Intersect => coverage_mul(a, b),
        SelectionCombineMode::Xor => {
            let product = u16::from(coverage_mul(a, b));
            (u16::from(a) + u16::from(b))
                .saturating_sub(2 * product)
                .min(255) as u8
        }
    }
}

fn selection_with_coverage(coverage: u8) -> Selection {
    let mut selection = Selection::empty(1, 1);
    assert!(selection.set_coverage(Point::new(0, 0), coverage));
    selection
}

#[test]
fn selection_combine_mode_metadata_is_stable() {
    assert_eq!(SelectionCombineMode::COUNT, 5);
    assert_eq!(SelectionCombineMode::ALL.len(), SelectionCombineMode::COUNT);
    assert_eq!(
        SelectionCombineMode::default(),
        SelectionCombineMode::Replace
    );

    let labels: Vec<&str> = SelectionCombineMode::ALL
        .iter()
        .map(|m| m.label())
        .collect();
    assert_eq!(labels, ["Replace", "Add", "Subtract", "Intersect", "Xor"]);

    let json_names = ["replace", "add", "subtract", "intersect", "xor"];
    for (mode, name) in SelectionCombineMode::ALL.into_iter().zip(json_names) {
        assert_eq!(serde_json::to_string(&mode).unwrap(), format!("\"{name}\""));
        let roundtrip: SelectionCombineMode = serde_json::from_str(&format!("\"{name}\"")).unwrap();
        assert_eq!(roundtrip, mode);
        assert_eq!(format!("{mode}"), mode.label());
    }
}

#[test]
fn combine_formulas_match_the_documented_math_for_soft_coverage() {
    let coverages = [0u8, 1, 64, 127, 128, 192, 254, 255];
    for &a in &coverages {
        for &b in &coverages {
            for mode in SelectionCombineMode::ALL {
                let mut base = selection_with_coverage(a);
                base.combine(&selection_with_coverage(b), mode);
                let actual = base.coverage(Point::new(0, 0));
                assert_eq!(
                    actual,
                    expected_combine(a, b, mode),
                    "mode {mode:?} with coverage a={a}, b={b}"
                );
            }
        }
    }
}

#[test]
fn combine_add_and_intersect_respect_coverage_ordering() {
    // Properties that follow directly from the 8-bit formulas.
    let coverages = [0u8, 1, 37, 64, 127, 128, 200, 254, 255];
    for &a in &coverages {
        for &b in &coverages {
            let add = expected_combine(a, b, SelectionCombineMode::Add);
            let intersect = expected_combine(a, b, SelectionCombineMode::Intersect);
            let subtract = expected_combine(a, b, SelectionCombineMode::Subtract);
            assert!(add >= a.max(b), "Add must be the union");
            assert!(intersect <= a.min(b), "Intersect must be bounded by both");
            assert!(subtract <= a, "Subtract must not add coverage");
            // Xor is symmetric.
            assert_eq!(
                expected_combine(a, b, SelectionCombineMode::Xor),
                expected_combine(b, a, SelectionCombineMode::Xor)
            );
        }
    }
}

#[test]
fn combine_shapes_for_rectangular_masks() {
    // base selects the top-left 2x2, other selects the 2x2 square at (1,1).
    let base = Selection::rectangle(4, 4, Rect::new(0, 0, 2, 2));
    let other = Selection::rectangle(4, 4, Rect::new(1, 1, 2, 2));

    type CoverageFn = fn(Point) -> u8;
    let expected_masks: [(SelectionCombineMode, CoverageFn); 5] = [
        (SelectionCombineMode::Replace, |point| {
            if (1..3).contains(&point.x) && (1..3).contains(&point.y) {
                255
            } else {
                0
            }
        }),
        (SelectionCombineMode::Add, |point| {
            let inside_base = (0..2).contains(&point.x) && (0..2).contains(&point.y);
            let inside_other = (1..3).contains(&point.x) && (1..3).contains(&point.y);
            if inside_base || inside_other { 255 } else { 0 }
        }),
        (SelectionCombineMode::Subtract, |point| {
            let inside_base = (0..2).contains(&point.x) && (0..2).contains(&point.y);
            let inside_other = (1..3).contains(&point.x) && (1..3).contains(&point.y);
            if inside_base && !inside_other { 255 } else { 0 }
        }),
        (SelectionCombineMode::Intersect, |point| {
            if (1..2).contains(&point.x) && (1..2).contains(&point.y) {
                255
            } else {
                0
            }
        }),
        (SelectionCombineMode::Xor, |point| {
            let inside_base = (0..2).contains(&point.x) && (0..2).contains(&point.y);
            let inside_other = (1..3).contains(&point.x) && (1..3).contains(&point.y);
            if inside_base != inside_other { 255 } else { 0 }
        }),
    ];

    for (mode, expected) in expected_masks {
        let mut combined = base.clone();
        combined.combine(&other, mode);
        for y in 0..4 {
            for x in 0..4 {
                let point = Point::new(x, y);
                assert_eq!(
                    combined.coverage(point),
                    expected(point),
                    "mode {mode:?} at {point:?}"
                );
            }
        }
    }
}

#[test]
fn combine_with_empty_and_full_masks_behaves_like_set_algebra() {
    let base = Selection::rectangle(6, 6, Rect::new(1, 1, 3, 2));
    let empty = Selection::empty(6, 6);
    let full = Selection::full(6, 6);

    let mut add_empty = base.clone();
    add_empty.combine(&empty, SelectionCombineMode::Add);
    assert_eq!(add_empty, base, "Add with an empty mask is the identity");

    let mut intersect_full = base.clone();
    intersect_full.combine(&full, SelectionCombineMode::Intersect);
    assert_eq!(
        intersect_full, base,
        "Intersect with a full mask is the identity"
    );

    let mut subtract_full = base.clone();
    subtract_full.combine(&full, SelectionCombineMode::Subtract);
    assert!(
        subtract_full.is_empty(),
        "Subtract with full clears everything"
    );

    let mut replace_full = base.clone();
    replace_full.combine(&full, SelectionCombineMode::Replace);
    assert_eq!(replace_full, full, "Replace copies the other mask");

    let mut xor_full = base.clone();
    xor_full.combine(&full, SelectionCombineMode::Xor);
    for point in [Point::new(0, 0), Point::new(2, 2), Point::new(5, 5)] {
        assert_eq!(
            xor_full.coverage(point),
            255 - base.coverage(point),
            "Xor with full inverts the coverage at {point:?}"
        );
    }
}

#[test]
fn combine_keeps_antialiased_edges_of_ellipse_masks() {
    let ellipse = Selection::ellipse(16, 16, Rect::new(0, 0, 16, 16));
    let rect = Selection::rectangle(16, 16, Rect::new(0, 0, 8, 16));

    for mode in [
        SelectionCombineMode::Intersect,
        SelectionCombineMode::Subtract,
    ] {
        let combined = ellipse
            .combined(&rect, mode)
            .unwrap_or_else(|| panic!("same-size combine must succeed for {mode:?}"));
        assert_eq!((combined.width(), combined.height()), (16, 16));
        let mut has_partial = false;
        for y in 0..16 {
            for x in 0..16 {
                let point = Point::new(x, y);
                let expected =
                    expected_combine(ellipse.coverage(point), rect.coverage(point), mode);
                assert_eq!(combined.coverage(point), expected, "{mode:?} at {point:?}");
                if expected > 0 && expected < 255 {
                    has_partial = true;
                }
            }
        }
        assert!(
            has_partial,
            "{mode:?} must keep anti-aliased (partial) coverage values"
        );
    }
}

#[test]
fn combine_rejects_dimension_mismatch_and_leaves_the_selection_untouched() {
    let mut base = Selection::rectangle(4, 4, Rect::new(0, 0, 2, 2));
    let before = base.clone();
    let other = Selection::full(3, 3);

    assert!(!base.try_combine(&other, SelectionCombineMode::Add));
    assert_eq!(base, before, "failed combine must not change the mask");
    base.combine(&other, SelectionCombineMode::Replace);
    assert_eq!(base, before, "combine must be a no-op on mismatch");
    assert!(base.combined(&other, SelectionCombineMode::Xor).is_none());

    // A valid combine still works afterwards.
    let valid = Selection::rectangle(4, 4, Rect::new(2, 2, 2, 2));
    assert!(base.try_combine(&valid, SelectionCombineMode::Add));
    assert_eq!(base.coverage(Point::new(3, 3)), 255);
    assert_eq!(base.coverage(Point::new(0, 0)), 255);
}

#[test]
fn combined_returns_a_new_mask_and_keeps_the_original() {
    let base = Selection::rectangle(5, 5, Rect::new(1, 1, 2, 2));
    let other = Selection::rectangle(5, 5, Rect::new(2, 2, 2, 2));
    let combined = base
        .combined(&other, SelectionCombineMode::Intersect)
        .expect("same-size combine");

    assert_eq!(
        base,
        Selection::rectangle(5, 5, Rect::new(1, 1, 2, 2)),
        "combined() must not mutate the receiver"
    );
    assert_eq!(combined.coverage(Point::new(2, 2)), 255);
    assert_eq!(combined.coverage(Point::new(1, 1)), 0);
}

#[test]
fn editor_flow_combines_new_selection_with_existing_one_and_undoes() {
    // Mirrors the UI path: an existing document selection is combined with a
    // freshly drawn mask according to the active combine mode, and the change is
    // part of the document snapshot/history.
    let mut doc = Document::new(6, 6);
    doc.set_selection(Some(Selection::rectangle(6, 6, Rect::new(0, 0, 3, 3))));
    let mut history = History::new(4);
    history.record(doc.snapshot());

    let existing = doc.selection().cloned().expect("selection");
    let new_mask = Selection::rectangle(6, 6, Rect::new(2, 2, 3, 3));
    let combined = existing
        .combined(&new_mask, SelectionCombineMode::Add)
        .expect("combine");
    doc.set_selection(Some(combined));

    let selection = doc.selection().expect("combined selection");
    assert_eq!(selection.coverage(Point::new(0, 0)), 255, "old area kept");
    assert_eq!(selection.coverage(Point::new(4, 4)), 255, "new area added");
    assert_eq!(
        selection.coverage(Point::new(5, 0)),
        0,
        "gap stays unselected"
    );

    let previous = history.undo(&doc).expect("undo selection combine");
    doc.restore(previous);
    let restored = doc.selection().expect("restored selection");
    assert_eq!(
        restored.coverage(Point::new(4, 4)),
        0,
        "undo removes the added area"
    );
    assert_eq!(restored.coverage(Point::new(0, 0)), 255);
}
