//! CPU reference tests for `DropShadow` (mode 27, task-214 / 28th effect).
//!
//! Semantics: the source alpha mask is Gaussian-blurred (`gaussian_blur` on an
//! RGB=alpha surface), shifted by `(offset_x, offset_y)` and tinted with
//! `color.rgb`; shadow alpha = `clamp(blurred_alpha * opacity * color.a/255)`.
//! The source is composed **Normal over** the shadow, so opaque source pixels
//! stay untouched and the shadow shows through transparent/semi-transparent
//! pixels. Offsets clamp to ±4096, radius to `[0,64]` (NaN→0), opacity to
//! `[0,1]` (NaN→1). Identity rule: `radius < 0.5 && opacity <= 0`; unlike the
//! classic effects DropShadow **does change the output alpha** (composition).

mod common;

use vpaint_core::{
    BlendMode, DROP_SHADOW_DEFAULT_OFFSET, DROP_SHADOW_DEFAULT_OPACITY, DROP_SHADOW_DEFAULT_RADIUS,
    DROP_SHADOW_MAX_OFFSET, EffectSpec, Point, Rgba8, Surface, apply_effect, blend_over_f32,
    drop_shadow, gaussian_blur, sanitize_drop_shadow_offset, sanitize_drop_shadow_opacity,
    sanitize_gaussian_radius,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn pattern(width: u32, height: u32, seed: u8) -> Vec<Rgba8> {
    let mut pixels = Vec::new();
    for y in 0..height {
        for x in 0..width {
            pixels.push(pixel(
                (x as u8).wrapping_mul(31).wrapping_add(seed),
                (y as u8).wrapping_mul(47).wrapping_add(seed),
                ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                if (x + y) % 3 == 0 {
                    seed
                } else {
                    ((x * 23 + y * 41 + seed as u32) % 256) as u8
                },
            ));
        }
    }
    pixels
}

fn surface_of(width: u32, height: u32, pixels: Vec<Rgba8>) -> Surface {
    assert_eq!(pixels.len(), (width * height) as usize);
    Surface::from_pixels(width, height, pixels).expect("surface")
}

/// Independent reference of the documented drop-shadow pipeline.
fn reference_drop_shadow(
    input: &Surface,
    offset_x: i32,
    offset_y: i32,
    radius: f32,
    opacity: f32,
    color: Rgba8,
) -> Surface {
    let offset_x = i64::from(sanitize_drop_shadow_offset(offset_x));
    let offset_y = i64::from(sanitize_drop_shadow_offset(offset_y));
    let radius = sanitize_gaussian_radius(radius);
    let opacity = sanitize_drop_shadow_opacity(opacity);
    let mut out = input.clone();
    if input.is_empty() || (radius < 0.5 && opacity <= 0.0) {
        return out;
    }
    let (width, height) = (input.width() as i64, input.height() as i64);
    let mut mask = input.clone();
    for pixel in mask.pixels_mut() {
        let alpha = pixel.a;
        *pixel = Rgba8::new(alpha, alpha, alpha, 255);
    }
    let blurred = gaussian_blur(&mask, radius);
    let color_alpha = f32::from(color.a) / 255.0;
    let shadow_rgb = [
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
    ];
    for y in 0..height {
        for x in 0..width {
            let source_x = x - offset_x;
            let source_y = y - offset_y;
            let shadow_alpha =
                if source_x < 0 || source_y < 0 || source_x >= width || source_y >= height {
                    0.0
                } else {
                    let index = source_y as usize * width as usize + source_x as usize;
                    let blurred_alpha = f32::from(blurred.pixels()[index].r) / 255.0;
                    (blurred_alpha * opacity * color_alpha).clamp(0.0, 1.0)
                };
            let index = y as usize * width as usize + x as usize;
            let source = input.pixels()[index];
            if shadow_alpha <= 0.0 {
                out.pixels_mut()[index] = source;
                continue;
            }
            let shadow = [shadow_rgb[0], shadow_rgb[1], shadow_rgb[2], shadow_alpha];
            out.pixels_mut()[index] = Rgba8::from_f32(blend_over_f32(
                shadow,
                source.to_f32(),
                BlendMode::Normal,
                1.0,
            ));
        }
    }
    out
}

fn assert_surfaces_equal(actual: &Surface, expected: &Surface, context: &str) {
    assert_eq!(actual.size(), expected.size(), "{context}: size");
    for (index, (actual, expected)) in actual.pixels().iter().zip(expected.pixels()).enumerate() {
        assert_eq!(
            actual.to_array(),
            expected.to_array(),
            "{context}: pixel {index}"
        );
    }
}

// ---------------------------------------------------------------------------
// Reference pixels / composition
// ---------------------------------------------------------------------------

#[test]
fn drop_shadow_reference_pixels_composition_and_opacity() {
    assert_eq!(DROP_SHADOW_MAX_OFFSET, 4096);
    assert_eq!(DROP_SHADOW_DEFAULT_OFFSET, 4);
    assert_eq!(DROP_SHADOW_DEFAULT_RADIUS, 6.0);
    assert_eq!(DROP_SHADOW_DEFAULT_OPACITY, 0.5);

    // 7x7 transparent canvas, white source pixel at (2,2), sharp shadow (r=0).
    let make = || {
        let mut surface = Surface::transparent(7, 7);
        surface.set(Point::new(2, 2), Rgba8::WHITE);
        surface
    };
    let source = make();
    let out = drop_shadow(&source, 2, 1, 0.0, 1.0, Rgba8::BLACK);
    // The opaque source pixel is unchanged (source over shadow).
    assert_eq!(out.get(Point::new(2, 2)), Some(Rgba8::WHITE));
    // Shadow appears at source + offset.
    assert_eq!(
        out.get(Point::new(4, 3)),
        Some(pixel(0, 0, 0, 255)),
        "shadow must be opaque black"
    );
    // No other pixel gains alpha (sharp radius, single impulse).
    for y in 0..7 {
        for x in 0..7 {
            if (x, y) != (2, 2) && (x, y) != (4, 3) {
                assert_eq!(
                    out.get(Point::new(x, y)).unwrap().a,
                    0,
                    "unexpected alpha at ({x},{y})"
                );
            }
        }
    }
    // opacity 0.5 -> shadow alpha 127/128; color.a 128 * opacity 0.5 -> 63/64.
    let half = drop_shadow(&source, 2, 1, 0.0, 0.5, Rgba8::BLACK);
    let alpha = half.get(Point::new(4, 3)).unwrap().a;
    assert!((127..=128).contains(&alpha), "opacity 0.5 alpha {alpha}");
    let translucent = drop_shadow(&source, 2, 1, 0.0, 0.5, pixel(0, 0, 0, 128));
    let alpha = translucent.get(Point::new(4, 3)).unwrap().a;
    assert!((63..=64).contains(&alpha), "color alpha 128 alpha {alpha}");
    // Tinted shadow keeps the requested RGB.
    let red = drop_shadow(&source, 2, 1, 0.0, 1.0, Rgba8::RED);
    assert_eq!(red.get(Point::new(4, 3)), Some(pixel(255, 0, 0, 255)));

    // Semi-transparent source over semi-transparent shadow: out.a ≈ 192.
    let mut semi = Surface::transparent(3, 3);
    semi.set(Point::new(1, 1), pixel(10, 20, 30, 128));
    let composed = drop_shadow(&semi, 0, 0, 0.0, 1.0, Rgba8::BLACK);
    let centre = composed.get(Point::new(1, 1)).unwrap();
    assert!((191..=192).contains(&centre.a), "composed alpha {centre:?}");
    assert!(
        centre.a > 128,
        "source over shadow must increase alpha: {centre:?}"
    );
}

#[test]
fn drop_shadow_matches_the_independent_pipeline_reference() {
    for (width, height, seed) in [(1u32, 1u32, 0u8), (7, 5, 1), (13, 7, 3), (5, 9, 9)] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for (offset_x, offset_y) in [(0i32, 0i32), (2, 1), (-3, 2), (5, -1), (100, 100)] {
            for radius in [0.0f32, 1.0, 2.5, 6.0, f32::NAN] {
                for opacity in [0.25f32, 0.5, 1.0, f32::NAN] {
                    for color in [Rgba8::BLACK, Rgba8::RED, pixel(10, 20, 30, 128)] {
                        let expected = reference_drop_shadow(
                            &input, offset_x, offset_y, radius, opacity, color,
                        );
                        let actual =
                            drop_shadow(&input, offset_x, offset_y, radius, opacity, color);
                        assert_surfaces_equal(
                            &actual,
                            &expected,
                            &format!(
                                "{width}x{height} offset ({offset_x},{offset_y}) \
                                 radius {radius} opacity {opacity} color {color:?}"
                            ),
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn drop_shadow_flat_and_transparent_inputs_are_unchanged() {
    for (width, height) in [(1u32, 1u32), (7, 5)] {
        // Opaque flat surface: the shadow is fully hidden underneath.
        let opaque = Surface::new(width, height, pixel(120, 130, 140, 255));
        for (radius, opacity) in [(0.0f32, 1.0f32), (6.0, 0.5), (64.0, 1.0)] {
            assert_eq!(
                drop_shadow(&opaque, 3, 2, radius, opacity, Rgba8::BLACK),
                opaque,
                "opaque flat {width}x{height} radius {radius}"
            );
        }
        // Fully transparent surface has no alpha to shadow.
        let transparent = Surface::transparent(width, height);
        assert_eq!(
            drop_shadow(&transparent, 2, 2, 6.0, 1.0, Rgba8::WHITE),
            transparent
        );
    }
    // Empty surfaces stay empty.
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        let out = drop_shadow(&empty, 1, 1, 2.0, 1.0, Rgba8::BLACK);
        assert_eq!((out.width(), out.height()), (width, height));
    }
    // Source pixels outside the shifted mask footprint keep their RGB/alpha.
    let mut single = Surface::transparent(5, 5);
    single.set(Point::new(1, 1), Rgba8::WHITE);
    let out = drop_shadow(&single, 50, 50, 0.0, 1.0, Rgba8::BLACK);
    assert_eq!(out, single, "fully clipped shadow must be a no-op");
}

// ---------------------------------------------------------------------------
// Identity / sanitizers / dispatch / metadata
// ---------------------------------------------------------------------------

#[test]
fn drop_shadow_identity_sanitizers_and_metadata() {
    let mut surface = Surface::transparent(9, 9);
    surface.set(Point::new(4, 4), pixel(200, 100, 50, 128));
    let input = surface.clone();

    // Identity rule: radius < 0.5 AND opacity <= 0 -> byte-exact.
    for (radius, opacity) in [(0.0f32, 0.0f32), (0.4, -1.0), (f32::NAN, 0.0)] {
        assert_eq!(
            drop_shadow(&input, 2, 2, radius, opacity, Rgba8::BLACK),
            input,
            "identity radius {radius} opacity {opacity}"
        );
        let spec = EffectSpec::DropShadow {
            offset_x: 2,
            offset_y: 2,
            radius,
            opacity,
            color: Rgba8::BLACK,
        };
        assert!(spec.is_identity(), "{spec:?} must be an identity");
    }
    // radius >= 0.5 with zero opacity is *not* an identity by rule (although
    // opacity 0 makes the shadow invisible, the output stays source-exact).
    let rule_only = EffectSpec::DropShadow {
        offset_x: 0,
        offset_y: 0,
        radius: 1.0,
        opacity: 0.0,
        color: Rgba8::BLACK,
    };
    assert!(!rule_only.is_identity());
    assert_eq!(
        drop_shadow(&input, 0, 0, 1.0, 0.0, Rgba8::BLACK),
        input,
        "opacity 0 hides the shadow regardless of radius"
    );
    assert!(
        !EffectSpec::DropShadow {
            offset_x: 0,
            offset_y: 0,
            radius: 0.0,
            opacity: 0.01,
            color: Rgba8::BLACK,
        }
        .is_identity()
    );

    // Sanitizers: offsets ±4096, opacity 0…1 NaN→1, radius via Gaussian rule.
    assert_eq!(sanitize_drop_shadow_offset(-99_999), -4096);
    assert_eq!(sanitize_drop_shadow_offset(99_999), 4096);
    assert_eq!(sanitize_drop_shadow_offset(3), 3);
    assert_eq!(sanitize_drop_shadow_opacity(f32::NAN), 1.0);
    assert_eq!(sanitize_drop_shadow_opacity(-1.0), 0.0);
    assert_eq!(sanitize_drop_shadow_opacity(5.0), 1.0);
    assert_eq!(sanitize_gaussian_radius(f32::NAN), 0.0);
    assert_eq!(sanitize_gaussian_radius(1000.0), 64.0);
    // Radius NaN sanitizes to 0 -> sharp shadow like radius 0.
    assert_eq!(
        drop_shadow(&input, 2, 2, f32::NAN, 1.0, Rgba8::BLACK),
        drop_shadow(&input, 2, 2, 0.0, 1.0, Rgba8::BLACK)
    );

    // Metadata: mode 27, label, serde, from_mode_id default, COUNT-based None.
    let default = EffectSpec::DropShadow {
        offset_x: DROP_SHADOW_DEFAULT_OFFSET,
        offset_y: DROP_SHADOW_DEFAULT_OFFSET,
        radius: DROP_SHADOW_DEFAULT_RADIUS,
        opacity: DROP_SHADOW_DEFAULT_OPACITY,
        color: Rgba8::BLACK,
    };
    assert_eq!(default.mode_id(), 27);
    assert_eq!(default.label(), "Drop Shadow");
    assert_eq!(EffectSpec::from_mode_id(27), Some(default));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"drop_shadow\":{\"offset_x\":4,\"offset_y\":4,\"radius\":6.0,\"opacity\":0.5,\
         \"color\":{\"r\":0,\"g\":0,\"b\":0,\"a\":255}}}"
    );
    let back: EffectSpec = serde_json::from_str(&serde_json::to_string(&default).unwrap()).unwrap();
    assert_eq!(back, default);
    // Unlike the classic effects, DropShadow changes the output alpha.
    let shadowed = drop_shadow(&Surface::transparent(7, 7), 0, 0, 0.0, 1.0, Rgba8::BLACK);
    let _ = shadowed; // transparent mask -> no shadow, still documents alpha path
    let mut impulse = Surface::transparent(7, 7);
    impulse.set(Point::new(1, 1), Rgba8::WHITE);
    let out = drop_shadow(&impulse, 2, 0, 0.0, 1.0, Rgba8::BLACK);
    assert_eq!(out.get(Point::new(3, 1)).unwrap().a, 255);
    assert_ne!(out, impulse, "composed shadow changes the output");
}

#[test]
fn drop_shadow_dispatches_and_clips_without_panicking() {
    let input = surface_of(9, 7, pattern(9, 7, 4));
    let before = input.clone();
    for spec in [
        EffectSpec::DropShadow {
            offset_x: 2,
            offset_y: 1,
            radius: 2.0,
            opacity: 0.5,
            color: Rgba8::BLACK,
        },
        EffectSpec::DropShadow {
            offset_x: -3,
            offset_y: -2,
            radius: 6.0,
            opacity: 1.0,
            color: Rgba8::RED,
        },
        EffectSpec::DropShadow {
            offset_x: 4096,
            offset_y: -4096,
            radius: 64.0,
            opacity: 0.25,
            color: pixel(10, 20, 30, 128),
        },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::DropShadow {
                offset_x,
                offset_y,
                radius,
                opacity,
                color,
            } => drop_shadow(&input, offset_x, offset_y, radius, opacity, color),
            _ => unreachable!(),
        };
        assert_eq!(out, direct, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
    }
}
