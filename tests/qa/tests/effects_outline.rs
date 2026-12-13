//! CPU reference tests for `Outline` (mode 28, the 29th effect — task-219).
//!
//! The source alpha mask is dilated with a **circular maximum filter**
//! (`dx² + dy² <= width²`, edge-repeat), tinted with `color.rgb` and its alpha
//! set to `clamp(dilated_alpha * color.a/255)`. The source is composed
//! **Normal over** the outline, so opaque source pixels/interiors stay
//! untouched and the outline only appears around the alpha silhouette.
//! `width` clamps to `[1, 64]` (0 → 1); never a parameter-level identity, and
//! unlike the classic effects Outline **does change the output alpha**.

mod common;

use vpaint_core::{
    BlendMode, EffectSpec, OUTLINE_DEFAULT_WIDTH, OUTLINE_MAX_WIDTH, OUTLINE_MIN_WIDTH, Point,
    Rgba8, Surface, apply_effect, blend_over_f32, outline, sanitize_outline_width,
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

/// Independent reference: circular max-dilation of the alpha mask + compose.
fn reference_outline(input: &Surface, width: u32, color: Rgba8) -> Surface {
    let width = sanitize_outline_width(width);
    let mut out = input.clone();
    if input.is_empty() {
        return out;
    }
    let (surface_width, surface_height) = (input.width() as i64, input.height() as i64);
    let radius = i64::from(width);
    let color_alpha = f32::from(color.a) / 255.0;
    let color_rgb = [
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
    ];
    let alpha_at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, surface_width - 1) as usize;
        let y = y.clamp(0, surface_height - 1) as usize;
        f32::from(input.pixels()[y * surface_width as usize + x].a) / 255.0
    };
    for y in 0..surface_height {
        for x in 0..surface_width {
            let mut dilated = 0.0f32;
            for dy in -radius..=radius {
                let remaining = radius * radius - dy * dy;
                let limit = (remaining as f64).sqrt() as i64;
                for dx in -limit..=limit {
                    dilated = dilated.max(alpha_at(x + dx, y + dy));
                }
            }
            let outline_alpha = (dilated * color_alpha).clamp(0.0, 1.0);
            let index = y as usize * surface_width as usize + x as usize;
            let source = input.pixels()[index];
            if outline_alpha <= 0.0 {
                out.pixels_mut()[index] = source;
                continue;
            }
            let outline_color = [color_rgb[0], color_rgb[1], color_rgb[2], outline_alpha];
            out.pixels_mut()[index] = Rgba8::from_f32(blend_over_f32(
                outline_color,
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
// Reference pixels / circle shape / compose
// ---------------------------------------------------------------------------

#[test]
fn outline_circle_shape_and_reference_pixels() {
    assert_eq!(OUTLINE_MIN_WIDTH, 1);
    assert_eq!(OUTLINE_MAX_WIDTH, 64);
    assert_eq!(OUTLINE_DEFAULT_WIDTH, 3);

    // 7x7 transparent, single white pixel at (3,3), width 1 red outline.
    let mut source = Surface::transparent(7, 7);
    source.set(Point::new(3, 3), Rgba8::WHITE);
    let out = outline(&source, 1, Rgba8::RED);
    // Centre is the opaque source pixel (source over outline).
    assert_eq!(out.get(Point::new(3, 3)), Some(Rgba8::WHITE));
    // 4-neighbours (distance 1) get the red outline, alpha 255.
    for point in [(3, 2), (2, 3), (4, 3), (3, 4)] {
        assert_eq!(
            out.get(Point::new(point.0, point.1)),
            Some(pixel(255, 0, 0, 255)),
            "neighbour {point:?}"
        );
    }
    // Circle (not square): diagonals at distance sqrt(2) > 1 stay empty.
    for point in [(2, 2), (4, 4), (2, 4), (4, 2)] {
        assert_eq!(
            out.get(Point::new(point.0, point.1)).unwrap().a,
            0,
            "diagonal {point:?} must stay transparent"
        );
    }

    // width 3: pixels within distance 3 of the source get the outline,
    // (5,5) is d²=8 <= 9 (in), (6,4) is d²=10 > 9 (out).
    let out = outline(&source, 3, Rgba8::RED);
    assert_eq!(out.get(Point::new(5, 5)), Some(pixel(255, 0, 0, 255)));
    assert_eq!(out.get(Point::new(0, 3)), Some(pixel(255, 0, 0, 255)));
    assert_eq!(out.get(Point::new(6, 4)).unwrap().a, 0, "outside circle");
    assert_eq!(out.get(Point::new(6, 6)).unwrap().a, 0);
    // Alpha tint: color.a 128 yields an outline alpha of 127/128.
    let out = outline(&source, 1, pixel(0, 0, 0, 128));
    let alpha = out.get(Point::new(3, 2)).unwrap().a;
    assert!((127..=128).contains(&alpha), "outline alpha {alpha}");
}

#[test]
fn outline_composition_with_semi_transparent_source() {
    // Semi-transparent white centre a=128, width 1 red outline.
    let mut source = Surface::transparent(7, 7);
    source.set(Point::new(3, 3), pixel(255, 255, 255, 128));
    let out = outline(&source, 1, Rgba8::RED);
    let centre = out.get(Point::new(3, 3)).unwrap();
    // Source (a=0.502) over outline (red, a≈0.502): alpha ≈ 192, red dominant.
    assert!((191..=192).contains(&centre.a), "composed alpha {centre:?}");
    assert_eq!(centre.r, 255, "red channel {centre:?}");
    assert!(
        (160..=180).contains(&centre.g) && (160..=180).contains(&centre.b),
        "white-fraction channels {centre:?}"
    );
    // Neighbour is pure red with outline alpha (no source above it).
    let neighbour = out.get(Point::new(3, 2)).unwrap();
    assert_eq!(neighbour, pixel(255, 0, 0, 128));
}

#[test]
fn outline_matches_the_independent_dilation_reference() {
    for (width, height, seed) in [(1u32, 1u32, 0u8), (7, 5, 1), (13, 7, 3), (9, 9, 9)] {
        let input = surface_of(width, height, pattern(width, height, seed));
        for outline_width in [0u32, 1, 2, 3, 5, 64] {
            for color in [
                Rgba8::BLACK,
                Rgba8::RED,
                pixel(10, 20, 30, 128),
                Rgba8::TRANSPARENT,
            ] {
                let expected = reference_outline(&input, outline_width, color);
                let actual = outline(&input, outline_width, color);
                assert_surfaces_equal(
                    &actual,
                    &expected,
                    &format!("{width}x{height} width {outline_width} color {color:?}"),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Flat / transparent / 1x1 / sanitizing / dispatch
// ---------------------------------------------------------------------------

#[test]
fn outline_flat_transparent_and_one_pixel_inputs() {
    for (width, height) in [(1u32, 1u32), (7, 5)] {
        // Opaque flat surface: the outline is fully hidden underneath.
        let opaque = Surface::new(width, height, pixel(120, 130, 140, 255));
        for outline_width in [1u32, 3, 64] {
            assert_eq!(
                outline(&opaque, outline_width, Rgba8::BLACK),
                opaque,
                "opaque flat {width}x{height} width {outline_width}"
            );
        }
        // Fully transparent surface has no alpha silhouette to dilate.
        let transparent = Surface::transparent(width, height);
        assert_eq!(outline(&transparent, 3, Rgba8::WHITE), transparent);
    }
    // 1x1 opaque stays unchanged.
    let single = Surface::new(1, 1, pixel(10, 20, 30, 255));
    assert_eq!(outline(&single, 3, Rgba8::RED), single);
    // Empty surfaces stay empty.
    for (width, height) in [(0u32, 0u32), (0, 4), (4, 0)] {
        let empty = Surface::transparent(width, height);
        let out = outline(&empty, 3, Rgba8::BLACK);
        assert_eq!((out.width(), out.height()), (width, height));
    }
    // Alpha=0 source pixel is unchanged (outline_alpha <= 0 branch).
    let mut transparent_source = Surface::transparent(3, 3);
    transparent_source.set(Point::new(1, 1), pixel(9, 8, 7, 0));
    assert_eq!(
        outline(&transparent_source, 1, Rgba8::BLACK),
        transparent_source
    );
}

#[test]
fn outline_sanitizers_identity_and_metadata() {
    // Width clamps to [1, 64]; 0 -> 1.
    assert_eq!(sanitize_outline_width(0), 1);
    assert_eq!(sanitize_outline_width(1), 1);
    assert_eq!(sanitize_outline_width(64), 64);
    assert_eq!(sanitize_outline_width(1000), 64);
    // Never a parameter-level identity, even at width 0 / transparent color.
    for width in [0u32, 1, 3, 64] {
        assert!(
            !EffectSpec::Outline {
                width,
                color: Rgba8::BLACK
            }
            .is_identity(),
            "outline width {width} must not be an identity"
        );
    }
    assert!(
        !EffectSpec::Outline {
            width: 1,
            color: Rgba8::TRANSPARENT
        }
        .is_identity()
    );
    // width 0 sanitizes to 1: it has a visible outline for an isolated pixel.
    let mut source = Surface::transparent(5, 5);
    source.set(Point::new(2, 2), Rgba8::WHITE);
    assert_eq!(
        outline(&source, 0, Rgba8::RED),
        outline(&source, 1, Rgba8::RED)
    );
    // Transparent color produces no visible outline (source byte-exact).
    assert_eq!(outline(&source, 3, Rgba8::TRANSPARENT), source);

    // Metadata: mode 28, label, serde, from_mode_id default.
    let default = EffectSpec::Outline {
        width: OUTLINE_DEFAULT_WIDTH,
        color: Rgba8::BLACK,
    };
    assert_eq!(default.mode_id(), 28);
    assert_eq!(default.label(), "Outline");
    assert_eq!(EffectSpec::from_mode_id(28), Some(default));
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    assert_eq!(
        serde_json::to_string(&default).unwrap(),
        "{\"outline\":{\"width\":3,\"color\":{\"r\":0,\"g\":0,\"b\":0,\"a\":255}}}"
    );
    let back: EffectSpec = serde_json::from_str(&serde_json::to_string(&default).unwrap()).unwrap();
    assert_eq!(back, default);

    // Dispatch through apply_effect equals the direct function.
    let input = surface_of(6, 5, pattern(6, 5, 2));
    let before = input.clone();
    for spec in [
        EffectSpec::Outline {
            width: 1,
            color: Rgba8::RED,
        },
        EffectSpec::Outline {
            width: 4,
            color: pixel(10, 20, 30, 128),
        },
        EffectSpec::Outline {
            width: 64,
            color: Rgba8::BLACK,
        },
    ] {
        let out = apply_effect(&input, &spec);
        let direct = match spec {
            EffectSpec::Outline { width, color } => outline(&input, width, color),
            _ => unreachable!(),
        };
        assert_eq!(out, direct, "{spec:?}");
        assert_eq!(out.size(), input.size());
        assert_eq!(input, before, "{spec:?} mutated the input");
    }
}
