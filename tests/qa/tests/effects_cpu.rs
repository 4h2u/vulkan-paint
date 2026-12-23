//! Cross-crate tests: pointwise effects (CPU reference) and masked composition.
//!
//! These pin the public effects contract from `docs/API-CONTRACT.md`:
//! the four `EffectSpec` variants, the documented formulas (sRGB-encoded
//! channels, alpha preserved), parameter sanitizing (clamp/NaN/infinity) and
//! the selection-masked composition used by the editor when applying an effect
//! to the active layer.

mod common;

use common::TempDir;
use vpaint_core::{
    EffectSpec, History, Point, Rect, Rgba8, Selection, Surface, apply_effect, apply_effect_pixel,
    apply_masked, clamp_unit_signed,
};

fn pixel(r: u8, g: u8, b: u8, a: u8) -> Rgba8 {
    Rgba8::new(r, g, b, a)
}

fn surface_of(pixels: &[Rgba8]) -> Surface {
    Surface::from_pixels(pixels.len() as u32, 1, pixels.to_vec()).expect("valid surface")
}

fn channel_close(actual: u8, expected: f32, tolerance: f32, context: &str) {
    let difference = (f32::from(actual) - expected).abs();
    assert!(
        difference <= tolerance,
        "{context}: expected ~{expected:.2} +/- {tolerance}, got {actual}"
    );
}

// ---------------------------------------------------------------------------
// EffectSpec metadata / on-disk schema
// ---------------------------------------------------------------------------

#[test]
fn effect_spec_identity_and_metadata_are_stable() {
    // Keep this pin additively safe: the enum invariants are checked against
    // ALL/COUNT, and every variant is listed explicitly by label below.
    assert_eq!(EffectSpec::COUNT, 99);
    assert_eq!(EffectSpec::ALL.len(), EffectSpec::COUNT);

    let labels: Vec<&str> = EffectSpec::ALL.iter().map(EffectSpec::label).collect();
    assert_eq!(
        labels,
        [
            "Invert",
            "Grayscale",
            "Brightness/Contrast",
            "Sepia",
            "Gaussian Blur",
            "Levels",
            "Posterize",
            "Pixelate",
            "Edge Detect",
            "Threshold",
            "Noise",
            "Sharpen",
            "Emboss",
            "Curves",
            "Glow",
            "Oil Paint",
            "Motion Blur",
            "Pencil Sketch",
            "Hue/Saturation",
            "Exposure",
            "Temperature/Tint",
            "Desaturate",
            "Invert Alpha",
            "Auto Level",
            "Vignette",
            "Ink Sketch",
            "Clouds",
            "Drop Shadow",
            "Outline",
            "Sharpen (Laplacian)",
            "Emboss (Directional)",
            "Radial Blur",
            "Zoom Blur",
            "Bulge",
            "Twist",
            "Black & White",
            "Median Blur",
            "Surface Blur",
            "Red Eye Removal",
            "Fragment Blur",
            "Tile",
            "Color Balance",
            "Highlights & Shadows",
            "Julia Fractal",
            "Mandelbrot",
            "Lens",
            "Dents",
            "Bevel",
            "Polar Inversion",
            "Soften",
            "Reduce Noise",
            "Solarize",
            "Vibrance",
            "Colorize",
            "Scanlines",
            "Chromatic Aberration",
            "Frosted Glass",
            "Wave",
            "Kaleidoscope",
            "Halftone",
            "Duotone",
            "Slice",
            "Thermal",
            "Mirror",
            "Offset",
            "Shear",
            "Ripple",
            "Bayer",
            "Block Shift",
            "Split Tone",
            "Bleach Bypass",
            "Cyanotype",
            "Night Vision",
            "XDoG Ink",
            "Sobel Lines",
            "Hatching",
            "Contour",
            "Gradient Map",
            "OkLCh Tint",
            "Palette Map",
            "Color Transfer",
            "Histogram Match",
            "3D LUT (.cube)",
            "Selective Hue/Chroma",
            "Neonfy",
            "Highlight Streak",
            "Pixel Sort",
            "Tracking Tear",
            "RGB Split",
            "Chroma Bleed",
            "Echo Trail",
            "Edge Displace",
            "Macroblock Copy",
            "Bit Crush",
            "Signal Dropout",
            "Atkinson Dither",
            "Floyd–Steinberg",
            "Palette Dither",
            "Blue-Noise Dither",
        ]
    );
    assert_eq!(labels.len(), EffectSpec::COUNT);

    // Shader mode ids are part of the GPU contract (effect.wgsl / blur.wgsl /
    // neighborhood.wgsl / glow.wgsl / oil_paint.wgsl).
    for (expected_id, spec) in EffectSpec::ALL.into_iter().enumerate() {
        assert_eq!(spec.mode_id(), expected_id as u32);
        assert_eq!(EffectSpec::from_mode_id(expected_id as u32), Some(spec));
    }
    assert_eq!(EffectSpec::from_mode_id(EffectSpec::COUNT as u32), None);
    for (spec, expected_id) in [
        (
            EffectSpec::BrightnessContrast {
                brightness: 0.4,
                contrast: -0.2,
            },
            2,
        ),
        (EffectSpec::GaussianBlur { radius: 12.0 }, 4),
        (
            EffectSpec::Levels {
                black: 0.2,
                white: 0.8,
                gamma: 2.0,
            },
            5,
        ),
        (EffectSpec::Posterize { levels: 4 }, 6),
        (EffectSpec::Pixelate { size: 5 }, 7),
        (EffectSpec::EdgeDetect { strength: 2.5 }, 8),
        (EffectSpec::Threshold { level: 0.25 }, 9),
        (
            EffectSpec::Noise {
                amount: 0.5,
                monochrome: true,
            },
            10,
        ),
        (EffectSpec::Sharpen { amount: 1.5 }, 11),
        (EffectSpec::Emboss { amount: 0.7 }, 12),
        (
            EffectSpec::Curves {
                points: [0, 32, 128, 224, 255],
            },
            13,
        ),
        (
            EffectSpec::Glow {
                radius: 5.0,
                intensity: 2.0,
            },
            14,
        ),
        (EffectSpec::OilPaint { brush_size: 4 }, 15),
        (
            EffectSpec::MotionBlur {
                distance: 3.0,
                angle: 45.0,
            },
            16,
        ),
        (EffectSpec::PencilSketch { strength: 2.0 }, 17),
        (
            EffectSpec::HueSaturation {
                hue: 30.0,
                saturation: 0.5,
                lightness: -0.25,
            },
            18,
        ),
        (EffectSpec::Exposure { amount: 1.5 }, 19),
        (
            EffectSpec::TemperatureTint {
                temperature: 0.5,
                tint: -0.25,
            },
            20,
        ),
        (EffectSpec::Desaturate { amount: 0.75 }, 21),
        (EffectSpec::InvertAlpha, 22),
        (EffectSpec::AutoLevel, 23),
        (
            EffectSpec::Vignette {
                amount: 0.5,
                radius: 0.25,
            },
            24,
        ),
        (EffectSpec::InkSketch { strength: 1.0 }, 25),
        (
            EffectSpec::Clouds {
                scale: 64.0,
                seed: 0,
            },
            26,
        ),
        (
            EffectSpec::DropShadow {
                offset_x: 2,
                offset_y: -3,
                radius: 2.0,
                opacity: 0.5,
                color: Rgba8::BLACK,
            },
            27,
        ),
        (
            EffectSpec::Outline {
                width: 5,
                color: Rgba8::RED,
            },
            28,
        ),
        (EffectSpec::SharpenLaplacian { amount: 2.5 }, 29),
        (
            EffectSpec::DirectionalEmboss {
                angle: 120.0,
                strength: 2.0,
            },
            30,
        ),
        (
            EffectSpec::RadialBlur {
                angle_degrees: 45.0,
            },
            31,
        ),
        (EffectSpec::ZoomBlur { amount: 0.25 }, 32),
    ] {
        assert_eq!(spec.mode_id(), expected_id, "parameterized {spec:?}");
    }

    // Neutral default must be an identity edit (the UI skips no-op history).
    assert!(EffectSpec::default().is_identity());
    assert!(
        EffectSpec::BrightnessContrast {
            brightness: 0.0,
            contrast: 0.0
        }
        .is_identity()
    );
    assert!(!EffectSpec::Invert.is_identity());
    assert!(!EffectSpec::Grayscale.is_identity());
    assert!(!EffectSpec::Sepia.is_identity());
    assert!(
        !EffectSpec::BrightnessContrast {
            brightness: 0.1,
            contrast: 0.0
        }
        .is_identity()
    );
    // Blur with radius <= 0 (and NaN, which sanitizes to 0) is an identity edit.
    assert!(EffectSpec::GaussianBlur { radius: 0.0 }.is_identity());
    assert!(EffectSpec::GaussianBlur { radius: -3.0 }.is_identity());
    assert!(EffectSpec::GaussianBlur { radius: f32::NAN }.is_identity());
    assert!(!EffectSpec::GaussianBlur { radius: 0.5 }.is_identity());
    assert!(!EffectSpec::GaussianBlur { radius: 2.0 }.is_identity());
    // Levels is an identity only for the neutral curve; non-neutral params are not.
    assert!(
        EffectSpec::Levels {
            black: 0.0,
            white: 1.0,
            gamma: 1.0
        }
        .is_identity()
    );
    for spec in [
        EffectSpec::Levels {
            black: 0.1,
            white: 1.0,
            gamma: 1.0,
        },
        EffectSpec::Levels {
            black: 0.0,
            white: 0.9,
            gamma: 1.0,
        },
        EffectSpec::Levels {
            black: 0.0,
            white: 1.0,
            gamma: 1.5,
        },
    ] {
        assert!(!spec.is_identity(), "{spec:?} must not be an identity");
    }
    // Posterize always quantizes (levels are clamped to 2..=32).
    assert!(!EffectSpec::Posterize { levels: 2 }.is_identity());
    assert!(!EffectSpec::Posterize { levels: 8 }.is_identity());
    assert!(!EffectSpec::Posterize { levels: 32 }.is_identity());
    // Pixelate size 0/1 canonicalizes to 1 = identity; 2+ always averages.
    assert!(EffectSpec::Pixelate { size: 0 }.is_identity());
    assert!(EffectSpec::Pixelate { size: 1 }.is_identity());
    assert!(!EffectSpec::Pixelate { size: 2 }.is_identity());
    assert!(!EffectSpec::Pixelate { size: 8 }.is_identity());
    // EdgeDetect strength 0 yields black (not the input); Threshold always
    // rewrites to black/white - neither is ever an identity.
    assert!(!EffectSpec::EdgeDetect { strength: 0.0 }.is_identity());
    assert!(!EffectSpec::EdgeDetect { strength: 1.0 }.is_identity());
    assert!(!EffectSpec::Threshold { level: 0.0 }.is_identity());
    assert!(!EffectSpec::Threshold { level: 0.5 }.is_identity());
    // Noise/Sharpen/Emboss are identities exactly at amount 0 (NaN noise -> 0).
    assert!(
        EffectSpec::Noise {
            amount: 0.0,
            monochrome: false
        }
        .is_identity()
    );
    assert!(
        EffectSpec::Noise {
            amount: f32::NAN,
            monochrome: true
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Noise {
            amount: 0.001,
            monochrome: true
        }
        .is_identity()
    );
    assert!(EffectSpec::Sharpen { amount: 0.0 }.is_identity());
    assert!(!EffectSpec::Sharpen { amount: 0.001 }.is_identity());
    assert!(EffectSpec::Emboss { amount: 0.0 }.is_identity());
    assert!(!EffectSpec::Emboss { amount: 0.001 }.is_identity());
    // Curves is an identity exactly for the neutral control points.
    assert!(
        EffectSpec::Curves {
            points: vpaint_core::CURVES_IDENTITY
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Curves {
            points: [0, 32, 128, 224, 255]
        }
        .is_identity()
    );
    // Glow is an identity for radius <= 0 OR intensity <= 0 (NaN radius -> 0).
    assert!(
        EffectSpec::Glow {
            radius: 0.0,
            intensity: 1.0
        }
        .is_identity()
    );
    assert!(
        EffectSpec::Glow {
            radius: vpaint_core::GLOW_RADIUS_DEFAULT,
            intensity: 0.0
        }
        .is_identity()
    );
    assert!(
        EffectSpec::Glow {
            radius: f32::NAN,
            intensity: 1.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Glow {
            radius: 1.0,
            intensity: 0.001
        }
        .is_identity()
    );
    // Oil Paint (Kuwahara) is never an identity: even brush size 1 can change
    // local contrast, and the smallest brush size sanitizes to 1.
    for brush_size in [0u32, 1, 3, 8, 100] {
        assert!(
            !EffectSpec::OilPaint { brush_size }.is_identity(),
            "brush_size {brush_size} must not be an identity"
        );
    }
    // Motion Blur is an identity exactly when the rounded distance is 0, i.e.
    // distance < 0.5 (NaN and negatives sanitize to 0).
    for distance in [0.0f32, 0.49, -1.0, f32::NAN, f32::NEG_INFINITY] {
        assert!(
            EffectSpec::MotionBlur {
                distance,
                angle: 0.0,
            }
            .is_identity(),
            "distance {distance} must be an identity"
        );
    }
    for distance in [0.5f32, 1.0, 8.0, 64.0] {
        assert!(
            !EffectSpec::MotionBlur {
                distance,
                angle: 0.0,
            }
            .is_identity(),
            "distance {distance} must not be an identity"
        );
    }
    // Pencil Sketch is never an identity (strength 0 still rewrites to white).
    for strength in [0.0f32, 0.5, 1.0, 4.0, f32::NAN] {
        assert!(
            !EffectSpec::PencilSketch { strength }.is_identity(),
            "strength {strength} must not be an identity"
        );
    }
    // Hue/Saturation is an identity exactly for the raw zero triple.
    assert!(
        EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness: 0.0,
        }
        .is_identity()
    );
    for (hue, saturation, lightness) in [
        (1.0f32, 0.0f32, 0.0f32),
        (0.0, 0.01, 0.0),
        (0.0, 0.0, -0.01),
    ] {
        assert!(
            !EffectSpec::HueSaturation {
                hue,
                saturation,
                lightness
            }
            .is_identity(),
            "hue {hue} sat {saturation} light {lightness} must not be an identity"
        );
    }
    // `is_identity` is evaluated on the sanitized spec: NaN/out-of-range map to
    // neutral, so those specs count as identities too.
    assert!(
        EffectSpec::HueSaturation {
            hue: f32::NAN,
            saturation: f32::NAN,
            lightness: f32::NAN,
        }
        .sanitized()
        .is_identity()
    );
    // Exposure/Temperature-Tint/Desaturate are identities exactly at neutral
    // (all) parameters; InvertAlpha intentionally changes alpha and is never one.
    assert!(EffectSpec::Exposure { amount: 0.0 }.is_identity());
    assert!(EffectSpec::Exposure { amount: f32::NAN }.is_identity());
    assert!(!EffectSpec::Exposure { amount: 0.01 }.is_identity());
    assert!(
        EffectSpec::TemperatureTint {
            temperature: 0.0,
            tint: 0.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::TemperatureTint {
            temperature: 0.01,
            tint: 0.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::TemperatureTint {
            temperature: 0.0,
            tint: -0.01
        }
        .is_identity()
    );
    assert!(EffectSpec::Desaturate { amount: 0.0 }.is_identity());
    assert!(EffectSpec::Desaturate { amount: f32::NAN }.is_identity());
    assert!(!EffectSpec::Desaturate { amount: 0.01 }.is_identity());
    assert!(!EffectSpec::InvertAlpha.is_identity());
    // Auto Level is data-dependent (flat images are a no-op) and has no
    // parameters, so it is never a parameter-level identity.
    assert!(!EffectSpec::AutoLevel.is_identity());
    // InkSketch is an identity for strength <= 0 (sanitized: only 0); Clouds
    // never is (it always generates a pattern).
    assert!(EffectSpec::InkSketch { strength: 0.0 }.is_identity());
    assert!(EffectSpec::InkSketch { strength: -3.0 }.is_identity());
    assert!(!EffectSpec::InkSketch { strength: 0.01 }.is_identity());
    assert!(
        !EffectSpec::InkSketch { strength: f32::NAN }.is_identity(),
        "NaN strength sanitizes to the non-identity default 1.0"
    );
    for scale in [4.0f32, 64.0, 256.0, f32::NAN] {
        assert!(
            !EffectSpec::Clouds { scale, seed: 0 }.is_identity(),
            "clouds scale {scale} must not be an identity"
        );
    }
    // DropShadow is an identity exactly for radius < 0.5 AND opacity <= 0;
    // it intentionally changes alpha (composed shadow), so it is not in the
    // byte-identical alpha list.
    assert!(
        EffectSpec::DropShadow {
            offset_x: 4,
            offset_y: 4,
            radius: 0.0,
            opacity: 0.0,
            color: Rgba8::BLACK,
        }
        .is_identity()
    );
    assert!(
        EffectSpec::DropShadow {
            offset_x: 0,
            offset_y: 0,
            radius: f32::NAN,
            opacity: -1.0,
            color: Rgba8::WHITE,
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::DropShadow {
            offset_x: 1,
            offset_y: 1,
            radius: 1.0,
            opacity: 0.0,
            color: Rgba8::BLACK,
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::DropShadow {
            offset_x: 1,
            offset_y: 1,
            radius: 0.0,
            opacity: 0.01,
            color: Rgba8::BLACK,
        }
        .is_identity()
    );
    // ReduceNoise is an identity exactly at strength <= 0; NaN-strength
    // sanitizes to 0.5, so the raw NaN spec is not an identity. Radius 0
    // sanitizes to 1.
    assert!(
        EffectSpec::ReduceNoise {
            radius: 2,
            strength: 0.0
        }
        .is_identity()
    );
    assert!(
        EffectSpec::ReduceNoise {
            radius: 2,
            strength: -1.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::ReduceNoise {
            radius: 2,
            strength: 0.01
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::ReduceNoise {
            radius: 2,
            strength: f32::NAN
        }
        .is_identity()
    );
    // PolarInversion and Soften are identities exactly at amount 0 (NaN
    // sanitizes to 0 internally; the raw identity check compares 0.0).
    assert!(EffectSpec::PolarInversion { amount: 0.0 }.is_identity());
    assert!(!EffectSpec::PolarInversion { amount: 0.01 }.is_identity());
    assert!(EffectSpec::Soften { amount: 0.0 }.is_identity());
    assert!(!EffectSpec::Soften { amount: 0.01 }.is_identity());
    assert!(EffectSpec::Soften { amount: f32::NAN }.is_identity());
    // Bevel is an identity exactly at strength 0 (NaN-strength sanitizes to 0.5,
    // so the raw NaN is not an identity). Alpha stays byte-identical.
    assert!(
        EffectSpec::Bevel {
            angle_degrees: 45.0,
            strength: 0.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Bevel {
            angle_degrees: 45.0,
            strength: 0.01
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Bevel {
            angle_degrees: 45.0,
            strength: f32::NAN
        }
        .is_identity()
    );
    // Lens is an identity exactly at amount 0 (NaN sanitizes to 0 internally but
    // the raw identity check compares 0.0); Dents exactly at depth 0 (NaN-depth
    // sanitizes to 4, so a raw NaN is not an identity). Both sample RGBA
    // (alpha included), so they are not alpha-byte-identical.
    assert!(EffectSpec::Lens { amount: 0.0 }.is_identity());
    assert!(!EffectSpec::Lens { amount: 0.01 }.is_identity());
    assert!(
        EffectSpec::Dents {
            scale: 32.0,
            depth: 0.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Dents {
            scale: 32.0,
            depth: 0.01
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Dents {
            scale: 32.0,
            depth: f32::NAN
        }
        .is_identity()
    );
    // The fractal renders always rewrite RGB (grey levels), so they are never
    // parameter-level identities; alpha stays byte-identical.
    assert!(
        !EffectSpec::JuliaFractal {
            zoom: 1.0,
            angle_degrees: 45.0,
            iterations: 64
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::JuliaFractal {
            zoom: 0.1,
            angle_degrees: 0.0,
            iterations: 16
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Mandelbrot {
            zoom: 1.0,
            center_x: -0.5,
            center_y: 0.0
        }
        .is_identity()
    );
    // ColorBalance/HighlightsShadows are identities when all components are 0
    // (their effects also treat NaN as 0 via the signed clamp, but the raw
    // parameter-level identity check compares exact 0.0 values). Both preserve
    // alpha byte-identically.
    assert!(
        EffectSpec::ColorBalance {
            cyan_red: 0.0,
            magenta_green: 0.0,
            yellow_blue: 0.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::ColorBalance {
            cyan_red: 0.01,
            magenta_green: 0.0,
            yellow_blue: 0.0
        }
        .is_identity()
    );
    assert!(
        EffectSpec::HighlightsShadows {
            highlights: 0.0,
            shadows: 0.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::HighlightsShadows {
            highlights: 0.0,
            shadows: -0.01
        }
        .is_identity()
    );
    // FragmentBlur is an identity exactly at distance <= 0; Tile exactly at
    // intensity 0 (NaN sanitizes to 8, which is not an identity). Both sample
    // or average RGBA (compose exception), so they are not alpha-byte-identical.
    assert!(
        EffectSpec::FragmentBlur {
            fragments: 8,
            distance: 0.0,
            rotation_degrees: 0.0
        }
        .is_identity()
    );
    assert!(
        EffectSpec::FragmentBlur {
            fragments: 8,
            distance: -1.0,
            rotation_degrees: 0.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::FragmentBlur {
            fragments: 8,
            distance: 0.01,
            rotation_degrees: 0.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::FragmentBlur {
            fragments: 8,
            distance: f32::NAN,
            rotation_degrees: 0.0
        }
        .is_identity()
    );
    assert!(
        EffectSpec::Tile {
            tile_size: 40,
            intensity: 0.0,
            rotation_degrees: 30.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Tile {
            tile_size: 40,
            intensity: 0.01,
            rotation_degrees: 30.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Tile {
            tile_size: 40,
            intensity: f32::NAN,
            rotation_degrees: 30.0
        }
        .is_identity()
    );
    // SurfaceBlur is never an identity; RedEyeRemoval is one for amount <= 0
    // (NaN sanitizes to 1, which is not an identity).
    assert!(
        !EffectSpec::SurfaceBlur {
            radius: 1,
            threshold: 0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::SurfaceBlur {
            radius: 5,
            threshold: 255
        }
        .is_identity()
    );
    assert!(EffectSpec::RedEyeRemoval { amount: 0.0 }.is_identity());
    assert!(EffectSpec::RedEyeRemoval { amount: -1.0 }.is_identity());
    assert!(!EffectSpec::RedEyeRemoval { amount: 0.01 }.is_identity());
    assert!(!EffectSpec::RedEyeRemoval { amount: f32::NAN }.is_identity());
    // BlackAndWhite and MedianBlur are never parameter-level identities (both
    // are data-dependent; even a grey image is rewritten by B&W). Both preserve
    // alpha byte-identically.
    assert!(
        !EffectSpec::BlackAndWhite {
            red: 0.299,
            green: 0.587,
            blue: 0.114,
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::BlackAndWhite {
            red: 0.0,
            green: 0.0,
            blue: 0.0,
        }
        .is_identity()
    );
    assert!(!EffectSpec::MedianBlur { radius: 1 }.is_identity());
    assert!(!EffectSpec::MedianBlur { radius: 2 }.is_identity());
    // Bulge is an identity exactly at amount 0 (NaN sanitizes to 0); Twist
    // exactly at angle 0 (NaN sanitizes to 30, not an identity). Both sample
    // RGBA (compose exception), so they are not alpha-byte-identical.
    assert!(EffectSpec::Bulge { amount: 0.0 }.is_identity());
    assert!(EffectSpec::Bulge { amount: f32::NAN }.is_identity());
    assert!(!EffectSpec::Bulge { amount: 0.01 }.is_identity());
    assert!(EffectSpec::Twist { angle_degrees: 0.0 }.is_identity());
    assert!(
        !EffectSpec::Twist {
            angle_degrees: f32::NAN
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Twist {
            angle_degrees: 0.01
        }
        .is_identity()
    );
    // RadialBlur/ZoomBlur are identities exactly at angle/amount <= 0; both
    // average alpha (compose exception) and are therefore not in the
    // byte-identical alpha list.
    assert!(EffectSpec::RadialBlur { angle_degrees: 0.0 }.is_identity());
    assert!(
        EffectSpec::RadialBlur {
            angle_degrees: -1.0
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::RadialBlur {
            angle_degrees: 0.01
        }
        .is_identity()
    );
    assert!(EffectSpec::ZoomBlur { amount: 0.0 }.is_identity());
    assert!(EffectSpec::ZoomBlur { amount: -1.0 }.is_identity());
    assert!(!EffectSpec::ZoomBlur { amount: 0.01 }.is_identity());
    // SharpenLaplacian is an identity for amount <= 0; DirectionalEmboss is
    // never a parameter-level identity (angle/strength are data dependent).
    assert!(EffectSpec::SharpenLaplacian { amount: 0.0 }.is_identity());
    assert!(
        EffectSpec::SharpenLaplacian { amount: f32::NAN }.is_identity(),
        "NaN amount sanitizes to 0"
    );
    assert!(!EffectSpec::SharpenLaplacian { amount: 0.01 }.is_identity());
    assert!(
        !EffectSpec::DirectionalEmboss {
            angle: 45.0,
            strength: 0.0,
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::DirectionalEmboss {
            angle: 0.0,
            strength: 1.0,
        }
        .is_identity()
    );
    // Outline is never a parameter-level identity (width 0 sanitizes to 1) and
    // it changes the output alpha by composing the outline behind the source.
    assert!(
        !EffectSpec::Outline {
            width: 3,
            color: Rgba8::BLACK
        }
        .is_identity()
    );
    assert!(
        !EffectSpec::Outline {
            width: 0,
            color: Rgba8::TRANSPARENT
        }
        .is_identity()
    );
    // Vignette is an identity exactly at amount 0 (radius is irrelevant then).
    for radius in [0.0f32, 0.5, 1.0, f32::NAN] {
        assert!(
            EffectSpec::Vignette {
                amount: 0.0,
                radius
            }
            .is_identity(),
            "vignette amount 0/radius {radius} must be an identity"
        );
    }
    assert!(
        !EffectSpec::Vignette {
            amount: 0.01,
            radius: 1.0
        }
        .is_identity()
    );
    // NaN amount sanitizes to 0, so the sanitized spec is an identity.
    assert!(
        EffectSpec::Vignette {
            amount: f32::NAN,
            radius: 0.5
        }
        .sanitized()
        .is_identity()
    );
}

#[test]
fn effect_spec_serialisation_schema_is_stable() {
    let cases = [
        (EffectSpec::Invert, "\"invert\""),
        (EffectSpec::Grayscale, "\"grayscale\""),
        (EffectSpec::Sepia, "\"sepia\""),
        (
            EffectSpec::BrightnessContrast {
                brightness: 0.5,
                contrast: -0.5,
            },
            "{\"brightness_contrast\":{\"brightness\":0.5,\"contrast\":-0.5}}",
        ),
        (
            EffectSpec::GaussianBlur { radius: 2.5 },
            "{\"gaussian_blur\":{\"radius\":2.5}}",
        ),
        (
            EffectSpec::Levels {
                black: 0.2,
                white: 0.8,
                gamma: 2.0,
            },
            "{\"levels\":{\"black\":0.2,\"white\":0.8,\"gamma\":2.0}}",
        ),
        (
            EffectSpec::Posterize { levels: 6 },
            "{\"posterize\":{\"levels\":6}}",
        ),
        (
            EffectSpec::Pixelate { size: 8 },
            "{\"pixelate\":{\"size\":8}}",
        ),
        (
            EffectSpec::EdgeDetect { strength: 1.5 },
            "{\"edge_detect\":{\"strength\":1.5}}",
        ),
        (
            EffectSpec::Threshold { level: 0.25 },
            "{\"threshold\":{\"level\":0.25}}",
        ),
        (
            EffectSpec::Noise {
                amount: 0.25,
                monochrome: false,
            },
            "{\"noise\":{\"amount\":0.25,\"monochrome\":false}}",
        ),
        (
            EffectSpec::Sharpen { amount: 1.0 },
            "{\"sharpen\":{\"amount\":1.0}}",
        ),
        (
            EffectSpec::Emboss { amount: 1.5 },
            "{\"emboss\":{\"amount\":1.5}}",
        ),
        (
            EffectSpec::Curves {
                points: [0, 64, 128, 192, 255],
            },
            "{\"curves\":{\"points\":[0,64,128,192,255]}}",
        ),
        (
            EffectSpec::Glow {
                radius: 5.0,
                intensity: 2.0,
            },
            "{\"glow\":{\"radius\":5.0,\"intensity\":2.0}}",
        ),
        (
            EffectSpec::OilPaint { brush_size: 3 },
            "{\"oil_paint\":{\"brush_size\":3}}",
        ),
        (
            EffectSpec::MotionBlur {
                distance: 8.0,
                angle: 45.0,
            },
            "{\"motion_blur\":{\"distance\":8.0,\"angle\":45.0}}",
        ),
        (
            EffectSpec::PencilSketch { strength: 1.5 },
            "{\"pencil_sketch\":{\"strength\":1.5}}",
        ),
        (
            EffectSpec::HueSaturation {
                hue: 30.0,
                saturation: -0.5,
                lightness: 0.25,
            },
            "{\"hue_saturation\":{\"hue\":30.0,\"saturation\":-0.5,\"lightness\":0.25}}",
        ),
        (
            EffectSpec::Exposure { amount: -1.5 },
            "{\"exposure\":{\"amount\":-1.5}}",
        ),
        (
            EffectSpec::TemperatureTint {
                temperature: 0.5,
                tint: -0.25,
            },
            "{\"temperature_tint\":{\"temperature\":0.5,\"tint\":-0.25}}",
        ),
        (
            EffectSpec::Desaturate { amount: 0.75 },
            "{\"desaturate\":{\"amount\":0.75}}",
        ),
        (EffectSpec::InvertAlpha, "\"invert_alpha\""),
        (EffectSpec::AutoLevel, "\"auto_level\""),
        (
            EffectSpec::Vignette {
                amount: 0.5,
                radius: 0.25,
            },
            "{\"vignette\":{\"amount\":0.5,\"radius\":0.25}}",
        ),
        (
            EffectSpec::InkSketch { strength: 2.0 },
            "{\"ink_sketch\":{\"strength\":2.0}}",
        ),
        (
            EffectSpec::Clouds {
                scale: 32.0,
                seed: 7,
            },
            "{\"clouds\":{\"scale\":32.0,\"seed\":7}}",
        ),
        (
            EffectSpec::DropShadow {
                offset_x: 4,
                offset_y: 4,
                radius: 6.0,
                opacity: 0.5,
                color: Rgba8::BLACK,
            },
            "{\"drop_shadow\":{\"offset_x\":4,\"offset_y\":4,\"radius\":6.0,\"opacity\":0.5,\"color\":{\"r\":0,\"g\":0,\"b\":0,\"a\":255}}}",
        ),
        (
            EffectSpec::Outline {
                width: 3,
                color: Rgba8::BLACK,
            },
            "{\"outline\":{\"width\":3,\"color\":{\"r\":0,\"g\":0,\"b\":0,\"a\":255}}}",
        ),
        (
            EffectSpec::SharpenLaplacian { amount: 2.0 },
            "{\"sharpen_laplacian\":{\"amount\":2.0}}",
        ),
        (
            EffectSpec::DirectionalEmboss {
                angle: 120.0,
                strength: 2.0,
            },
            "{\"directional_emboss\":{\"angle\":120.0,\"strength\":2.0}}",
        ),
        (
            EffectSpec::RadialBlur {
                angle_degrees: 45.0,
            },
            "{\"radial_blur\":{\"angle_degrees\":45.0}}",
        ),
        (
            EffectSpec::ZoomBlur { amount: 0.25 },
            "{\"zoom_blur\":{\"amount\":0.25}}",
        ),
        (
            EffectSpec::Bulge { amount: 0.5 },
            "{\"bulge\":{\"amount\":0.5}}",
        ),
        (
            EffectSpec::Twist {
                angle_degrees: 120.0,
            },
            "{\"twist\":{\"angle_degrees\":120.0}}",
        ),
        (
            EffectSpec::BlackAndWhite {
                red: 0.299,
                green: 0.587,
                blue: 0.114,
            },
            "{\"black_and_white\":{\"red\":0.299,\"green\":0.587,\"blue\":0.114}}",
        ),
        (
            EffectSpec::MedianBlur { radius: 2 },
            "{\"median_blur\":{\"radius\":2}}",
        ),
        (
            EffectSpec::SurfaceBlur {
                radius: 2,
                threshold: 32,
            },
            "{\"surface_blur\":{\"radius\":2,\"threshold\":32}}",
        ),
        (
            EffectSpec::RedEyeRemoval { amount: 1.0 },
            "{\"red_eye_removal\":{\"amount\":1.0}}",
        ),
        (
            EffectSpec::FragmentBlur {
                fragments: 8,
                distance: 8.0,
                rotation_degrees: 0.0,
            },
            "{\"fragment_blur\":{\"fragments\":8,\"distance\":8.0,\"rotation_degrees\":0.0}}",
        ),
        (
            EffectSpec::Tile {
                tile_size: 40,
                intensity: 8.0,
                rotation_degrees: 30.0,
            },
            "{\"tile\":{\"tile_size\":40,\"intensity\":8.0,\"rotation_degrees\":30.0}}",
        ),
        (
            EffectSpec::ColorBalance {
                cyan_red: 0.5,
                magenta_green: -0.5,
                yellow_blue: 1.0,
            },
            "{\"color_balance\":{\"cyan_red\":0.5,\"magenta_green\":-0.5,\"yellow_blue\":1.0}}",
        ),
        (
            EffectSpec::HighlightsShadows {
                highlights: -0.5,
                shadows: 0.5,
            },
            "{\"highlights_shadows\":{\"highlights\":-0.5,\"shadows\":0.5}}",
        ),
        (
            EffectSpec::JuliaFractal {
                zoom: 1.0,
                angle_degrees: 45.0,
                iterations: 64,
            },
            "{\"julia_fractal\":{\"zoom\":1.0,\"angle_degrees\":45.0,\"iterations\":64}}",
        ),
        (
            EffectSpec::Mandelbrot {
                zoom: 1.0,
                center_x: -0.5,
                center_y: 0.0,
            },
            "{\"mandelbrot\":{\"zoom\":1.0,\"center_x\":-0.5,\"center_y\":0.0}}",
        ),
        (
            EffectSpec::Lens { amount: 0.5 },
            "{\"lens\":{\"amount\":0.5}}",
        ),
        (
            EffectSpec::Dents {
                scale: 64.0,
                depth: 8.0,
            },
            "{\"dents\":{\"scale\":64.0,\"depth\":8.0}}",
        ),
        (
            EffectSpec::Bevel {
                angle_degrees: 120.0,
                strength: 1.5,
            },
            "{\"bevel\":{\"angle_degrees\":120.0,\"strength\":1.5}}",
        ),
        (
            EffectSpec::PolarInversion { amount: 1.5 },
            "{\"polar_inversion\":{\"amount\":1.5}}",
        ),
        (
            EffectSpec::Soften { amount: 0.5 },
            "{\"soften\":{\"amount\":0.5}}",
        ),
        (
            EffectSpec::ReduceNoise {
                radius: 3,
                strength: 0.75,
            },
            "{\"reduce_noise\":{\"radius\":3,\"strength\":0.75}}",
        ),
    ];
    for (spec, expected) in cases {
        assert_eq!(serde_json::to_string(&spec).unwrap(), expected);
        let roundtrip: EffectSpec = serde_json::from_str(expected).unwrap();
        assert_eq!(roundtrip, spec);
    }
}

#[test]
fn effect_spec_sanitizing_clamps_and_neutralizes_non_finite_values() {
    let cases = [
        ((5.0, 0.0), (1.0, 0.0)),
        ((-7.0, 12.0), (-1.0, 1.0)),
        ((f32::NAN, f32::NAN), (0.0, 0.0)),
        ((f32::INFINITY, f32::NEG_INFINITY), (1.0, -1.0)),
    ];
    for ((brightness, contrast), (expected_brightness, expected_contrast)) in cases {
        let sanitized = EffectSpec::BrightnessContrast {
            brightness,
            contrast,
        }
        .sanitized();
        assert_eq!(
            sanitized,
            EffectSpec::BrightnessContrast {
                brightness: expected_brightness,
                contrast: expected_contrast
            }
        );
    }
    // The standalone helper follows the same rules.
    assert_eq!(clamp_unit_signed(2.5), 1.0);
    assert_eq!(clamp_unit_signed(-2.5), -1.0);
    assert_eq!(clamp_unit_signed(f32::NAN), 0.0);

    // Gaussian blur radius sanitizing: clamp to [0, MAX_GAUSSIAN_RADIUS],
    // NaN -> 0, infinities saturate.
    let blur_cases = [
        (f32::NAN, 0.0),
        (-3.0, 0.0),
        (0.4, 0.4),
        (0.5, 0.5),
        (2.5, 2.5),
        (100.0, vpaint_core::MAX_GAUSSIAN_RADIUS),
        (f32::INFINITY, vpaint_core::MAX_GAUSSIAN_RADIUS),
        (f32::NEG_INFINITY, 0.0),
    ];
    for (radius, expected) in blur_cases {
        assert_eq!(
            EffectSpec::GaussianBlur { radius }.sanitized(),
            EffectSpec::GaussianBlur { radius: expected },
            "sanitizing blur radius {radius}"
        );
    }

    // Levels: black/white clamped to [0,1] (NaN -> 0/1), reversed points
    // swapped, a minimal positive span forced, gamma clamped to [0.1, 10]
    // (NaN -> 1).
    let levels_cases = [
        ((0.2f32, 0.8f32, 2.0f32), (0.2f32, 0.8f32, 2.0f32)),
        ((0.9, 0.1, 1.0), (0.1, 0.9, 1.0)),
        ((f32::NAN, f32::NAN, f32::NAN), (0.0, 1.0, 1.0)),
        ((-2.0, 5.0, 0.0), (0.0, 1.0, vpaint_core::LEVELS_GAMMA_MIN)),
        (
            (2.0, -1.0, 100.0),
            (0.0, 1.0, vpaint_core::LEVELS_GAMMA_MAX),
        ),
    ];
    for ((black, white, gamma), (expected_black, expected_white, expected_gamma)) in levels_cases {
        let sanitized = EffectSpec::Levels {
            black,
            white,
            gamma,
        }
        .sanitized();
        let (got_black, got_white, got_gamma) = match sanitized {
            EffectSpec::Levels {
                black,
                white,
                gamma,
            } => (black, white, gamma),
            other => panic!("expected Levels, got {other:?}"),
        };
        assert!(
            (got_black - expected_black).abs() < 1e-6,
            "black {got_black}"
        );
        assert!(
            (got_white - expected_white).abs() < 1e-6,
            "white {got_white}"
        );
        assert!(
            (got_gamma - expected_gamma).abs() < 1e-6,
            "gamma {got_gamma}"
        );
        assert!(got_black < got_white, "span must stay positive");
    }

    // Posterize: levels clamped to [2, 32].
    for (levels, expected) in [
        (0u32, 2u32),
        (1, 2),
        (2, 2),
        (8, 8),
        (32, 32),
        (33, 32),
        (1000, 32),
    ] {
        assert_eq!(
            EffectSpec::Posterize { levels }.sanitized(),
            EffectSpec::Posterize { levels: expected },
            "sanitizing posterize levels {levels}"
        );
    }

    // Pixelate: 0/1 -> 1 (identity), >= 2 clamped to [2, 64].
    for (size, expected) in [
        (0u32, 1u32),
        (1, 1),
        (2, 2),
        (8, 8),
        (64, 64),
        (65, 64),
        (1000, 64),
    ] {
        assert_eq!(
            EffectSpec::Pixelate { size }.sanitized(),
            EffectSpec::Pixelate { size: expected },
            "sanitizing pixelate size {size}"
        );
    }

    // EdgeDetect: strength clamped to [0, 4], NaN -> 1, infinities saturate.
    for (strength, expected) in [
        (f32::NAN, 1.0f32),
        (-1.0, 0.0),
        (0.0, 0.0),
        (0.5, 0.5),
        (4.0, 4.0),
        (5.0, 4.0),
        (f32::INFINITY, 4.0),
        (f32::NEG_INFINITY, 0.0),
    ] {
        assert_eq!(
            EffectSpec::EdgeDetect { strength }.sanitized(),
            EffectSpec::EdgeDetect { strength: expected },
            "sanitizing edge strength {strength}"
        );
    }

    // Threshold: level clamped to [0, 1], NaN -> 0.5.
    for (level, expected) in [
        (f32::NAN, 0.5f32),
        (-1.0, 0.0),
        (0.0, 0.0),
        (0.25, 0.25),
        (1.0, 1.0),
        (2.0, 1.0),
        (f32::INFINITY, 1.0),
        (f32::NEG_INFINITY, 0.0),
    ] {
        assert_eq!(
            EffectSpec::Threshold { level }.sanitized(),
            EffectSpec::Threshold { level: expected },
            "sanitizing threshold level {level}"
        );
    }

    // Noise: amount clamped to [0, 1], NaN -> 0; monochrome is preserved.
    for (amount, expected) in [
        (f32::NAN, 0.0f32),
        (-1.0, 0.0),
        (0.0, 0.0),
        (0.25, 0.25),
        (1.0, 1.0),
        (2.0, 1.0),
        (f32::INFINITY, 1.0),
    ] {
        for monochrome in [true, false] {
            assert_eq!(
                EffectSpec::Noise { amount, monochrome }.sanitized(),
                EffectSpec::Noise {
                    amount: expected,
                    monochrome
                },
                "sanitizing noise amount {amount} mono={monochrome}"
            );
        }
    }

    // Sharpen/Emboss: amount clamped to [0, 2], NaN -> 1, infinities saturate.
    for (amount, expected) in [
        (f32::NAN, 1.0f32),
        (-1.0, 0.0),
        (0.5, 0.5),
        (2.0, 2.0),
        (3.0, 2.0),
        (f32::INFINITY, 2.0),
        (f32::NEG_INFINITY, 0.0),
    ] {
        assert_eq!(
            EffectSpec::Sharpen { amount }.sanitized(),
            EffectSpec::Sharpen { amount: expected },
            "sanitizing sharpen amount {amount}"
        );
        assert_eq!(
            EffectSpec::Emboss { amount }.sanitized(),
            EffectSpec::Emboss { amount: expected },
            "sanitizing emboss amount {amount}"
        );
    }

    // Glow: radius via the Gaussian clamp [0, 64] (NaN -> 0), intensity clamped
    // to [0, 4] with NaN -> 1.
    for (radius, intensity, expected_radius, expected_intensity) in [
        (f32::NAN, f32::NAN, 0.0f32, 1.0f32),
        (-3.0, -1.0, 0.0, 0.0),
        (0.0, 0.5, 0.0, 0.5),
        (5.0, 2.0, 5.0, 2.0),
        (100.0, 100.0, 64.0, 4.0),
        (f32::INFINITY, f32::INFINITY, 64.0, 4.0),
        (1.0, f32::NEG_INFINITY, 1.0, 0.0),
    ] {
        assert_eq!(
            EffectSpec::Glow { radius, intensity }.sanitized(),
            EffectSpec::Glow {
                radius: expected_radius,
                intensity: expected_intensity
            },
            "sanitizing glow radius {radius} intensity {intensity}"
        );
    }

    // Oil Paint: brush size clamps to [1, 8].
    for (brush_size, expected) in [(0u32, 1u32), (1, 1), (3, 3), (8, 8), (9, 8), (u32::MAX, 8)] {
        assert_eq!(
            EffectSpec::OilPaint { brush_size }.sanitized(),
            EffectSpec::OilPaint {
                brush_size: expected
            },
            "sanitizing oil paint brush size {brush_size}"
        );
    }

    // Motion Blur: distance clamps to [0, 64] (NaN -> 0), angle NaN/Inf -> 0,
    // finite angles pass through unchanged.
    for (distance, angle, expected_distance, expected_angle) in [
        (f32::NAN, f32::NAN, 0.0f32, 0.0f32),
        (-5.0, 45.0, 0.0, 45.0),
        (0.0, f32::INFINITY, 0.0, 0.0),
        (8.0, -30.0, 8.0, -30.0),
        (100.0, 450.0, 64.0, 450.0),
        (f32::INFINITY, f32::NEG_INFINITY, 64.0, 0.0),
    ] {
        assert_eq!(
            EffectSpec::MotionBlur { distance, angle }.sanitized(),
            EffectSpec::MotionBlur {
                distance: expected_distance,
                angle: expected_angle,
            },
            "sanitizing motion blur distance {distance} angle {angle}"
        );
    }

    // Pencil Sketch: strength clamps to [0, 4], NaN -> 1.
    for (strength, expected) in [
        (f32::NAN, 1.0f32),
        (-2.0, 0.0),
        (0.0, 0.0),
        (1.5, 1.5),
        (4.0, 4.0),
        (5.0, 4.0),
        (f32::INFINITY, 4.0),
        (f32::NEG_INFINITY, 0.0),
    ] {
        assert_eq!(
            EffectSpec::PencilSketch { strength }.sanitized(),
            EffectSpec::PencilSketch { strength: expected },
            "sanitizing pencil sketch strength {strength}"
        );
    }
}

// ---------------------------------------------------------------------------
// Per-effect reference math
// ---------------------------------------------------------------------------

#[test]
fn invert_flips_rgb_and_preserves_alpha_exactly() {
    assert_eq!(
        apply_effect_pixel(pixel(10, 20, 30, 255), &EffectSpec::Invert),
        pixel(245, 235, 225, 255)
    );
    for alpha in [0u8, 1, 77, 128, 200, 255] {
        let out = apply_effect_pixel(pixel(0, 64, 255, alpha), &EffectSpec::Invert);
        assert_eq!(out.a, alpha, "invert must not change alpha");
        assert_eq!((out.r, out.g, out.b), (255, 191, 0));
    }
    // Fully transparent pixels keep their alpha (invisible) but the hidden RGB
    // is inverted too, which the project format preserves.
    let transparent = apply_effect_pixel(Rgba8::TRANSPARENT, &EffectSpec::Invert);
    assert_eq!(transparent.a, 0);
    assert_eq!(
        (transparent.r, transparent.g, transparent.b),
        (255, 255, 255)
    );
}

#[test]
fn invert_is_its_own_inverse_within_one_lsb() {
    for value in [0u8, 1, 63, 128, 200, 254, 255] {
        let source = pixel(value, 255 - value, value / 2, 217);
        let twice = apply_effect_pixel(
            apply_effect_pixel(source, &EffectSpec::Invert),
            &EffectSpec::Invert,
        );
        let difference = |a: u8, b: u8| i32::from(a).abs_diff(i32::from(b));
        assert!(difference(twice.r, source.r) <= 1);
        assert!(difference(twice.g, source.g) <= 1);
        assert!(difference(twice.b, source.b) <= 1);
        assert_eq!(twice.a, source.a);
    }
}

#[test]
fn grayscale_uses_rec601_luma_coefficients() {
    // Pure primaries, expected luma = coefficient * 255.
    for ((r, g, b), coefficient) in [
        ((255u8, 0u8, 0u8), 0.299f32),
        ((0, 255, 0), 0.587),
        ((0, 0, 255), 0.114),
    ] {
        let out = apply_effect_pixel(pixel(r, g, b, 200), &EffectSpec::Grayscale);
        let expected = coefficient * 255.0;
        channel_close(out.r, expected, 1.0, "grayscale luma");
        assert_eq!(out.r, out.g, "grayscale must be neutral");
        assert_eq!(out.g, out.b);
        assert_eq!(out.a, 200, "grayscale must not change alpha");
    }
    // White/black are fixed points, neutral grey stays neutral.
    assert_eq!(
        apply_effect_pixel(Rgba8::WHITE, &EffectSpec::Grayscale),
        Rgba8::WHITE
    );
    assert_eq!(
        apply_effect_pixel(Rgba8::BLACK, &EffectSpec::Grayscale),
        Rgba8::BLACK
    );
    let grey = apply_effect_pixel(pixel(128, 128, 128, 33), &EffectSpec::Grayscale);
    assert!((127..=128).contains(&grey.r));
    assert_eq!(grey.a, 33);
}

#[test]
fn sepia_matches_the_documented_reference_matrix() {
    assert_eq!(
        apply_effect_pixel(Rgba8::BLACK, &EffectSpec::Sepia),
        Rgba8::BLACK
    );
    let white = apply_effect_pixel(Rgba8::WHITE, &EffectSpec::Sepia);
    assert_eq!((white.r, white.g, white.b), (255, 255, 239));
    assert_eq!(white.a, 255);

    // Independent recomputation of the matrix for a mixed colour.
    let source = pixel(200, 100, 50, 128);
    let [r, g, b, _] = source.to_f32();
    let expected = [
        0.393 * r + 0.769 * g + 0.189 * b,
        0.349 * r + 0.686 * g + 0.168 * b,
        0.272 * r + 0.534 * g + 0.131 * b,
    ];
    let out = apply_effect_pixel(source, &EffectSpec::Sepia);
    channel_close(out.r, expected[0] * 255.0, 1.0, "sepia red");
    channel_close(out.g, expected[1] * 255.0, 1.0, "sepia green");
    channel_close(out.b, expected[2] * 255.0, 1.0, "sepia blue");
    assert_eq!(out.a, 128, "sepia must not change alpha");
}

#[test]
fn brightness_contrast_matches_the_documented_formula() {
    let mid = pixel(128, 128, 128, 255);

    // Brightness shifts, contrast scales around mid-grey.
    let brighter = apply_effect_pixel(
        mid,
        &EffectSpec::BrightnessContrast {
            brightness: 0.25,
            contrast: 0.0,
        },
    );
    channel_close(brighter.r, 192.0, 1.0, "brightness +0.25");

    let darker = apply_effect_pixel(
        mid,
        &EffectSpec::BrightnessContrast {
            brightness: -0.25,
            contrast: 0.0,
        },
    );
    channel_close(darker.r, 64.0, 1.0, "brightness -0.25");

    let hard_contrast = EffectSpec::BrightnessContrast {
        brightness: 0.0,
        contrast: 1.0,
    };
    assert!(apply_effect_pixel(pixel(64, 64, 64, 255), &hard_contrast).r < 64);
    assert!(apply_effect_pixel(pixel(192, 192, 192, 255), &hard_contrast).r > 192);
    let mid_fixed = apply_effect_pixel(mid, &hard_contrast).r;
    assert!((128..=129).contains(&mid_fixed), "got {mid_fixed}");

    // contrast = -1 collapses every channel to 0.5 + brightness.
    let flat = EffectSpec::BrightnessContrast {
        brightness: 0.0,
        contrast: -1.0,
    };
    for color in [pixel(0, 255, 30, 255), pixel(10, 20, 30, 255)] {
        let out = apply_effect_pixel(color, &flat);
        for channel in [out.r, out.g, out.b] {
            assert!((127..=128).contains(&channel), "flat contrast got {out:?}");
        }
    }

    // Full brightness saturates to white, full negative brightness to black.
    assert_eq!(
        apply_effect_pixel(
            mid,
            &EffectSpec::BrightnessContrast {
                brightness: 1.0,
                contrast: 0.0
            }
        ),
        Rgba8::WHITE
    );
    assert_eq!(
        apply_effect_pixel(
            mid,
            &EffectSpec::BrightnessContrast {
                brightness: -1.0,
                contrast: 0.0
            }
        ),
        Rgba8::BLACK
    );

    // Out-of-range parameters are sanitized before the math.
    let out_of_range = EffectSpec::BrightnessContrast {
        brightness: 5.0,
        contrast: -9.0,
    };
    assert_eq!(
        out_of_range.sanitized(),
        EffectSpec::BrightnessContrast {
            brightness: 1.0,
            contrast: -1.0
        }
    );
    assert_eq!(
        apply_effect_pixel(pixel(0, 0, 0, 255), &out_of_range),
        Rgba8::WHITE,
        "clamped brightness 1 saturates after the flat contrast pass"
    );

    // NaN parameters must not poison pixels (sanitized to the identity).
    let nan = EffectSpec::BrightnessContrast {
        brightness: f32::NAN,
        contrast: f32::NAN,
    };
    let source = pixel(10, 20, 30, 200);
    let out = apply_effect_pixel(source, &nan);
    assert_eq!((out.r, out.g, out.b, out.a), (10, 20, 30, 200));
}

#[test]
fn apply_effect_preserves_dimensions_alpha_and_input() {
    let input = surface_of(&[
        pixel(1, 2, 3, 0),
        pixel(4, 5, 6, 1),
        pixel(7, 8, 9, 128),
        pixel(10, 11, 12, 255),
    ]);
    let before = input.clone();

    let specs = [
        EffectSpec::Invert,
        EffectSpec::Grayscale,
        EffectSpec::Sepia,
        EffectSpec::BrightnessContrast {
            brightness: 0.2,
            contrast: -0.3,
        },
    ];
    for spec in specs {
        let out = apply_effect(&input, &spec);
        assert_eq!(out.size(), input.size(), "{spec:?} changed the size");
        for (source, result) in input.pixels().iter().zip(out.pixels()) {
            assert_eq!(source.a, result.a, "{spec:?} changed alpha");
        }
    }
    assert_eq!(input, before, "apply_effect must not mutate its input");
}

#[test]
fn apply_effect_handles_empty_surfaces() {
    for (width, height) in [(0u32, 0u32), (0, 5), (5, 0)] {
        let empty = Surface::transparent(width, height);
        let out = apply_effect(&empty, &EffectSpec::Invert);
        assert_eq!(out.size(), empty.size());
        assert!(out.pixels().is_empty());
    }
}

// ---------------------------------------------------------------------------
// Masked composition (selection-aware effect application)
// ---------------------------------------------------------------------------

#[test]
fn masked_without_selection_replaces_every_pixel() {
    let base = surface_of(&[pixel(1, 2, 3, 255), pixel(4, 5, 6, 255)]);
    let effected = surface_of(&[pixel(10, 20, 30, 255), pixel(40, 50, 60, 255)]);
    assert_eq!(apply_masked(&base, &effected, None), effected);
}

#[test]
fn masked_full_selection_takes_effect_and_empty_selection_keeps_base() {
    let base = Surface::new(4, 4, Rgba8::BLACK);
    let effected = Surface::new(4, 4, Rgba8::WHITE);

    let full = Selection::full(4, 4);
    assert_eq!(
        apply_masked(&base, &effected, Some(&full)),
        effected,
        "full selection must take the fully effected result"
    );

    let empty = Selection::empty(4, 4);
    assert_eq!(
        apply_masked(&base, &effected, Some(&empty)),
        base,
        "empty selection must keep the original"
    );
}

#[test]
fn masked_rectangle_selection_has_hard_edges() {
    let base = Surface::new(4, 1, Rgba8::BLACK);
    let effected = Surface::new(4, 1, Rgba8::WHITE);
    let selection = Selection::rectangle(4, 1, Rect::new(1, 0, 2, 1));
    let out = apply_masked(&base, &effected, Some(&selection));
    assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::BLACK));
    assert_eq!(out.get(Point::new(1, 0)), Some(Rgba8::WHITE));
    assert_eq!(out.get(Point::new(2, 0)), Some(Rgba8::WHITE));
    assert_eq!(out.get(Point::new(3, 0)), Some(Rgba8::BLACK));
}

#[test]
fn masked_partial_coverage_blends_linearly() {
    let base = Surface::new(1, 1, Rgba8::BLACK);
    let effected = Surface::new(1, 1, Rgba8::WHITE);
    let mut selection = Selection::empty(1, 1);

    for (coverage, expected) in [(64u8, 64u8), (128, 128), (192, 192)] {
        assert!(selection.set_coverage(Point::new(0, 0), coverage));
        let out = apply_masked(&base, &effected, Some(&selection));
        let channel = out.get(Point::new(0, 0)).unwrap().r;
        let difference = i32::from(channel).abs_diff(i32::from(expected));
        assert!(
            difference <= 1,
            "coverage {coverage}: expected ~{expected}, got {channel}"
        );
        assert_eq!(out.get(Point::new(0, 0)).unwrap().a, 255);
    }
}

#[test]
fn masked_blend_lerps_alpha_for_straight_alpha_colors() {
    // A public-API sanity check: apply_masked lerps RGBA channels, so a
    // partially selected fully transparent "effect" halves the alpha.
    let base = Surface::new(1, 1, pixel(255, 0, 0, 255));
    let effected = Surface::new(1, 1, Rgba8::TRANSPARENT);
    let mut selection = Selection::empty(1, 1);
    assert!(selection.set_coverage(Point::new(0, 0), 128));

    let out = apply_masked(&base, &effected, Some(&selection));
    let result = out.get(Point::new(0, 0)).unwrap();
    assert!((126..=128).contains(&result.a), "got alpha {}", result.a);
    assert!((126..=128).contains(&result.r), "got red {}", result.r);
    assert_eq!((result.g, result.b), (0, 0));
}

#[test]
fn masked_ellipse_has_soft_edges_and_keeps_corners() {
    let base = Surface::new(16, 16, Rgba8::BLACK);
    let effected = Surface::new(16, 16, Rgba8::WHITE);
    let selection = Selection::ellipse(16, 16, Rect::new(0, 0, 16, 16));
    let out = apply_masked(&base, &effected, Some(&selection));

    assert_eq!(out.get(Point::new(8, 8)), Some(Rgba8::WHITE));
    assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::BLACK));
    assert_eq!(out.get(Point::new(15, 15)), Some(Rgba8::BLACK));
    assert!(
        out.pixels()
            .iter()
            .any(|pixel| pixel.r > 0 && pixel.r < 255),
        "ellipse edge must produce partial coverage"
    );
}

#[test]
fn masked_keeps_base_pixels_missing_from_the_effected_surface() {
    let base = Surface::new(2, 2, Rgba8::BLACK);
    let effected = Surface::new(1, 1, Rgba8::WHITE);
    let out = apply_masked(&base, &effected, None);
    assert_eq!(out.size(), base.size());
    assert_eq!(out.get(Point::new(0, 0)), Some(Rgba8::WHITE));
    assert_eq!(out.get(Point::new(1, 1)), Some(Rgba8::BLACK));
}

// ---------------------------------------------------------------------------
// Document / editor-level integration
// ---------------------------------------------------------------------------

#[test]
fn effect_on_document_layer_respects_selection_and_is_undoable() {
    let mut doc = vpaint_core::Document::new(6, 6);
    doc.active_layer_mut().surface.fill(pixel(10, 20, 30, 255));
    doc.set_selection(Some(Selection::rectangle(6, 6, Rect::new(1, 1, 2, 2))));

    let mut history = History::new(4);
    history.record(doc.snapshot());

    // This mirrors the editor's apply path: effect on the layer, then mask.
    let base = doc.active_layer().surface.clone();
    let effected = apply_effect(&base, &EffectSpec::Invert);
    let selection = doc.selection().cloned();
    let result = apply_masked(&base, &effected, selection.as_ref());
    doc.active_layer_mut().surface = result;

    let inside = doc.active_layer().surface.get(Point::new(1, 1)).unwrap();
    let outside = doc.active_layer().surface.get(Point::new(0, 0)).unwrap();
    assert_eq!((inside.r, inside.g, inside.b), (245, 235, 225));
    assert_eq!((outside.r, outside.g, outside.b), (10, 20, 30));

    let previous = history.undo(&doc).expect("undo effect");
    doc.restore(previous);
    assert_eq!(
        doc.active_layer().surface.get(Point::new(1, 1)),
        Some(pixel(10, 20, 30, 255)),
        "undo must restore the pre-effect pixels"
    );
}

#[test]
fn effected_layer_survives_a_project_roundtrip() {
    use vpaint_io::{load_project, save_project};

    let dir = TempDir::new("effect-project");
    let path = dir.file("inverted.vpaint");

    let mut doc = vpaint_core::Document::new(4, 3);
    doc.active_layer_mut().surface.fill(pixel(10, 20, 30, 255));
    let effected = apply_effect(&doc.active_layer().surface, &EffectSpec::Invert);
    doc.active_layer_mut().surface = effected.clone();

    save_project(&doc, &path).expect("save project");
    let loaded = load_project(&path).expect("load project");
    assert_eq!(
        loaded.layers()[0].surface,
        effected,
        "effects are baked into the layer, so the project round trip must keep them"
    );
}

// ---------------------------------------------------------------------------
// Levels / Posterize (CPU reference + LUTs used bit-exactly by the GPU)
// ---------------------------------------------------------------------------

#[test]
fn levels_lut_matches_the_documented_curve() {
    let parameter_sets = [
        (0.0f32, 1.0f32, 1.0f32),
        (0.2, 0.8, 1.0),
        (0.1, 0.9, 2.0),
        (0.3, 0.7, 0.5),
        (0.9, 0.1, 3.0), // reversed points are swapped
        (0.5, 0.5, 1.0), // zero span gets the documented minimal span
        (f32::NAN, f32::NAN, f32::NAN),
    ];
    for (black, white, gamma) in parameter_sets {
        let (sanitized_black, sanitized_white, sanitized_gamma) =
            vpaint_core::sanitize_levels(black, white, gamma);
        let lut = vpaint_core::levels_lut(black, white, gamma);
        for (value, &output) in lut.iter().enumerate() {
            let c = value as f32 / 255.0;
            let t = ((c - sanitized_black) / (sanitized_white - sanitized_black)).clamp(0.0, 1.0);
            let expected = (t.powf(1.0 / sanitized_gamma).clamp(0.0, 1.0) * 255.0).round() as u8;
            assert_eq!(
                output, expected,
                "levels({black}, {white}, {gamma}) input {value}"
            );
        }

        // apply_effect applies the LUT per RGB channel and preserves alpha.
        let input = surface_of(&[
            pixel(0, 128, 255, 200),
            pixel(37, 191, 64, 0),
            pixel(255, 255, 255, 255),
        ]);
        let out = apply_effect(
            &input,
            &EffectSpec::Levels {
                black,
                white,
                gamma,
            },
        );
        for (source, result) in input.pixels().iter().zip(out.pixels()) {
            assert_eq!((result.r, result.g, result.b).0, lut[source.r as usize]);
            assert_eq!((result.r, result.g, result.b).1, lut[source.g as usize]);
            assert_eq!((result.r, result.g, result.b).2, lut[source.b as usize]);
            assert_eq!(result.a, source.a, "levels must keep alpha");
        }
    }

    // Neutral levels are a byte-exact identity.
    assert_eq!(
        apply_effect(&surface_of(&[pixel(1, 77, 254, 128)]), &EffectSpec::ALL[5]),
        surface_of(&[pixel(1, 77, 254, 128)])
    );
}

#[test]
fn posterize_lut_quantizes_to_the_documented_bands() {
    for levels in [0u32, 1, 2, 3, 4, 7, 8, 16, 32, 33, 1000] {
        let bands = vpaint_core::sanitize_posterize_levels(levels);
        let lut = vpaint_core::posterize_lut(levels);
        for (value, &output) in lut.iter().enumerate() {
            let c = value as f32 / 255.0;
            let q = (c * bands as f32).floor().min(bands as f32 - 1.0);
            let expected = ((q / (bands as f32 - 1.0)).clamp(0.0, 1.0) * 255.0).round() as u8;
            assert_eq!(output, expected, "posterize({levels}) input {value}");
        }
        // At most `bands` distinct output values; band count within [2, 32].
        let mut distinct: Vec<u8> = lut.to_vec();
        distinct.sort_unstable();
        distinct.dedup();
        assert!(
            distinct.len() <= bands as usize,
            "posterize({levels}) produced {} distinct values",
            distinct.len()
        );
    }

    // 2 bands is a hard black/white threshold, 4 bands yields 0/85/170/255.
    let two = vpaint_core::posterize_lut(2);
    assert_eq!(two[0], 0);
    assert_eq!(two[255], 255);
    let four = vpaint_core::posterize_lut(4);
    assert_eq!(four[0], 0);
    assert_eq!(four[255], 255);
    assert_eq!(four[64], 85);
    assert_eq!(four[128], 170);

    // apply_effect uses the LUT and keeps alpha.
    let input = surface_of(&[pixel(0, 64, 255, 200), pixel(128, 191, 32, 7)]);
    let out = apply_effect(&input, &EffectSpec::Posterize { levels: 4 });
    for (source, result) in input.pixels().iter().zip(out.pixels()) {
        assert_eq!(result.r, four[source.r as usize]);
        assert_eq!(result.g, four[source.g as usize]);
        assert_eq!(result.b, four[source.b as usize]);
        assert_eq!(result.a, source.a, "posterize must keep alpha");
    }
}
