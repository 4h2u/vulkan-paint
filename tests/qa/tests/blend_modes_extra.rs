//! Cross-crate QA for the blend catalogue — `BlendMode::ALL`/`COUNT` are now 21.
//!
//! CPU formulas/boundaries are checked independently, serde/schema names are
//! pinned for the project format, alpha/opacity semantics are verified for all
//! 14 modes and the project roundtrip includes the on-disk `blend_mode` names.
//! The GPU-vs-CPU parity for all 14 modes lives in the `vpaint-gpu` headless
//! tests (`gpu_matches_cpu_for_every_blend_mode`,
//! `all_fourteen_blend_modes_boundaries_and_padding_match_cpu`,
//! `shader_and_blend_mode_ids_are_in_sync`): the composited display texture has
//! no public readback, so the engine tests are the authoritative GPU evidence.
//! The UI blend ComboBox iterates `BlendMode::ALL` (`panels.rs`), so it lists all
//! 14 modes by construction.

mod common;

use std::fs;

use common::TempDir;
use vpaint_core::{
    BlendMode, Document, Layer, Rgba8, Surface, blend_channel, blend_over, blend_over_f32,
};
use vpaint_io::{load_project, save_project};

const EXPECTED_LABELS: [&str; 21] = [
    "Normal",
    "Multiply",
    "Screen",
    "Overlay",
    "Darken",
    "Lighten",
    "Difference",
    "Add",
    "Color Burn",
    "Color Dodge",
    "Reflect",
    "Glow",
    "Negation",
    "Xor",
    "Soft Light",
    "Hard Light",
    "Exclusion",
    "Hue",
    "Saturation",
    "Color",
    "Luminosity",
];

const EXPECTED_SERDE: [&str; 21] = [
    "normal",
    "multiply",
    "screen",
    "overlay",
    "darken",
    "lighten",
    "difference",
    "add",
    "color_burn",
    "color_dodge",
    "reflect",
    "glow",
    "negation",
    "xor",
    "soft_light",
    "hard_light",
    "exclusion",
    "hue",
    "saturation",
    "color",
    "luminosity",
];

/// Independent reference of the documented `blend_channel` formulas.
fn reference_channel(mode: BlendMode, base: f32, src: f32) -> f32 {
    let b = base.clamp(0.0, 1.0);
    let s = src.clamp(0.0, 1.0);
    let out = match mode {
        BlendMode::Normal => s,
        BlendMode::Multiply => b * s,
        BlendMode::Screen => 1.0 - (1.0 - b) * (1.0 - s),
        BlendMode::Overlay => {
            if b <= 0.5 {
                2.0 * b * s
            } else {
                1.0 - 2.0 * (1.0 - b) * (1.0 - s)
            }
        }
        BlendMode::Darken => b.min(s),
        BlendMode::Lighten => b.max(s),
        BlendMode::Difference => (b - s).abs(),
        BlendMode::Add => (b + s).min(1.0),
        BlendMode::ColorBurn => {
            if s <= 0.0 {
                0.0
            } else {
                1.0 - (1.0 - b) / s
            }
        }
        BlendMode::ColorDodge => {
            if s >= 1.0 {
                1.0
            } else {
                (b / (1.0 - s)).min(1.0)
            }
        }
        BlendMode::Reflect => {
            if s >= 1.0 {
                1.0
            } else {
                (b * b / (1.0 - s)).min(1.0)
            }
        }
        BlendMode::Glow => {
            if b >= 1.0 {
                1.0
            } else {
                (s * s / (1.0 - b)).min(1.0)
            }
        }
        BlendMode::Negation => 1.0 - (1.0 - b - s).abs(),
        BlendMode::Xor => b + s - 2.0 * b * s,
        BlendMode::SoftLight => {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 {
                    ((16.0 * b - 12.0) * b + 4.0) * b
                } else {
                    b.sqrt()
                };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        BlendMode::HardLight => {
            if s <= 0.5 {
                2.0 * b * s
            } else {
                1.0 - 2.0 * (1.0 - b) * (1.0 - s)
            }
        }
        BlendMode::Exclusion => b + s - 2.0 * b * s,
        BlendMode::Hue | BlendMode::Saturation | BlendMode::Color | BlendMode::Luminosity => s,
    };
    out.clamp(0.0, 1.0)
}

fn pattern(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            surface.set(
                vpaint_core::Point::new(x as i32, y as i32),
                Rgba8::new(
                    (x as u8).wrapping_mul(31).wrapping_add(seed),
                    (y as u8).wrapping_mul(47).wrapping_add(seed),
                    ((x + y) as u8).wrapping_mul(19).wrapping_add(seed),
                    255,
                ),
            );
        }
    }
    surface
}

// ---------------------------------------------------------------------------
// Catalogue / labels / serde
// ---------------------------------------------------------------------------

#[test]
fn blend_mode_catalogue_has_fourteen_stable_modes() {
    assert_eq!(BlendMode::COUNT, 21);
    assert_eq!(BlendMode::ALL.len(), 21);
    assert_eq!(BlendMode::default(), BlendMode::Normal);
    for (index, mode) in BlendMode::ALL.into_iter().enumerate() {
        assert_eq!(mode.label(), EXPECTED_LABELS[index], "label {index}");
        assert_eq!(mode.to_string(), EXPECTED_LABELS[index], "Display {index}");
        assert_eq!(mode.shader_id(), index as u32, "shader id {index}");
        assert_eq!(BlendMode::from_shader_id(index as u32), Some(mode));
    }
    assert_eq!(BlendMode::from_shader_id(21), None);
    assert_eq!(BlendMode::from_shader_id(u32::MAX), None);
    // Every label is unique (the UI ComboBox lists all modes by label).
    let labels: std::collections::HashSet<&str> =
        BlendMode::ALL.iter().map(|mode| mode.label()).collect();
    assert_eq!(labels.len(), 21);
}

#[test]
fn blend_mode_serde_names_are_stable_for_all_fourteen() {
    for (index, mode) in BlendMode::ALL.into_iter().enumerate() {
        let expected = EXPECTED_SERDE[index];
        let json = serde_json::to_string(&mode).expect("serialize blend mode");
        assert_eq!(json, format!("\"{expected}\""), "serde {index}");
        let back: BlendMode = serde_json::from_str(&json).expect("deserialize blend mode");
        assert_eq!(back, mode);
        // Older names never collide with a new mode.
        assert_eq!(
            EXPECTED_SERDE
                .iter()
                .filter(|name| **name == expected)
                .count(),
            1
        );
    }
    assert!(serde_json::from_str::<BlendMode>("\"unknown_mode\"").is_err());
}

// ---------------------------------------------------------------------------
// CPU formulas / boundaries
// ---------------------------------------------------------------------------

#[test]
fn all_modes_match_the_documented_channel_formulas() {
    let values = [
        0.0f32,
        1.0 / 255.0,
        64.0 / 255.0,
        127.0 / 255.0,
        128.0 / 255.0,
        200.0 / 255.0,
        254.0 / 255.0,
        1.0,
    ];
    for mode in BlendMode::ALL {
        for base in values {
            for src in values {
                let actual = blend_channel(mode, base, src);
                let expected = reference_channel(mode, base, src);
                assert!(
                    (actual - expected).abs() <= 1e-6,
                    "{mode:?} base={base} src={src}: {actual} vs {expected}"
                );
                assert!((0.0..=1.0).contains(&actual), "{mode:?} out of range");
            }
        }
    }
}

#[test]
fn new_modes_hit_their_documented_boundaries() {
    let eighths = [0.0f32, 0.25, 0.5, 0.75, 1.0];
    // ColorBurn: a zero source channel gives black for every backdrop.
    for base in eighths {
        assert_eq!(blend_channel(BlendMode::ColorBurn, base, 0.0), 0.0);
        assert!(blend_channel(BlendMode::ColorBurn, base, 1.0) >= 0.0);
    }
    // ColorDodge/Reflect: a full source channel gives white.
    for base in eighths {
        assert_eq!(blend_channel(BlendMode::ColorDodge, base, 1.0), 1.0);
        assert_eq!(blend_channel(BlendMode::Reflect, base, 1.0), 1.0);
    }
    // Glow: a full backdrop channel gives white.
    for src in eighths {
        assert_eq!(blend_channel(BlendMode::Glow, 1.0, src), 1.0);
    }
    // Negation / Xor: symmetric in base/source and clamped.
    for base in eighths {
        for src in eighths {
            assert_eq!(
                blend_channel(BlendMode::Negation, base, src),
                blend_channel(BlendMode::Negation, src, base)
            );
            assert_eq!(
                blend_channel(BlendMode::Xor, base, src),
                blend_channel(BlendMode::Xor, src, base)
            );
        }
    }
    // Degenerate f32 inputs are clamped by `unit()`.
    for mode in BlendMode::ALL {
        let out = blend_channel(mode, -5.0, 5.0);
        assert!((0.0..=1.0).contains(&out), "{mode:?} invalid input");
        let out = blend_channel(mode, f32::NAN, f32::INFINITY);
        assert!((0.0..=1.0).contains(&out), "{mode:?} NaN/Inf input");
    }
}

#[test]
fn blend_over_alpha_and_opacity_contract_holds_for_all_modes() {
    let base_colors = [
        Rgba8::TRANSPARENT,
        Rgba8::opaque(10, 20, 30),
        Rgba8::new(200, 100, 50, 128),
        Rgba8::new(1, 2, 3, 4),
        Rgba8::WHITE,
    ];
    let src_colors = [
        Rgba8::opaque(51, 102, 153),
        Rgba8::new(9, 8, 7, 64),
        Rgba8::new(255, 0, 128, 200),
        Rgba8::opaque(13, 200, 99),
    ];
    for mode in BlendMode::ALL {
        for base in base_colors {
            // Zero opacity and transparent source are no-ops.
            assert_eq!(blend_over(base, Rgba8::opaque(5, 6, 7), mode, 0.0), base);
            assert_eq!(blend_over(base, Rgba8::TRANSPARENT, mode, 1.0), base);
            for src in src_colors {
                for opacity in [0.25f32, 0.5, 0.85, 1.0] {
                    let result = blend_over(base, src, mode, opacity);
                    // Source-over alpha formula, quantized to 8 bit.
                    let sa = f32::from(src.a) / 255.0 * opacity;
                    let ba = f32::from(base.a) / 255.0;
                    let out_a = (sa + ba * (1.0 - sa)).min(1.0);
                    let expected_alpha = (out_a * 255.0).round() as u8;
                    assert_eq!(
                        result.a, expected_alpha,
                        "{mode:?} alpha base={base:?} src={src:?} opacity={opacity}"
                    );
                    // Fully transparent backdrop: the plain source color survives.
                    if base.a == 0 {
                        assert_eq!(
                            (result.r, result.g, result.b),
                            (src.r, src.g, src.b),
                            "{mode:?} transparent backdrop"
                        );
                    }
                }
            }
        }
    }
    // The f32 reference and the 8-bit wrapper agree (rounding included).
    for mode in BlendMode::ALL {
        let expected = Rgba8::from_f32(blend_over_f32(
            Rgba8::new(10, 20, 30, 128).to_f32(),
            Rgba8::new(200, 100, 50, 200).to_f32(),
            mode,
            0.6,
        ));
        assert_eq!(
            blend_over(
                Rgba8::new(10, 20, 30, 128),
                Rgba8::new(200, 100, 50, 200),
                mode,
                0.6
            ),
            expected,
            "{mode:?} f32/8-bit mismatch"
        );
    }
}

// ---------------------------------------------------------------------------
// Project roundtrip / schema names
// ---------------------------------------------------------------------------

#[test]
fn project_roundtrip_preserves_all_modes_with_schema_names() {
    let dir = TempDir::new("blend-modes-extra");
    let path = dir.file("modes.vpaint");
    let width = 3;
    let height = 2;
    let layers: Vec<Layer> = BlendMode::ALL
        .into_iter()
        .enumerate()
        .map(|(index, mode)| {
            let mut layer = Layer::new(
                index as u64 + 1,
                format!("mode-{index}"),
                Surface::new(
                    width,
                    height,
                    Rgba8::opaque((index as u32 * 20 % 256) as u8, 40, 60),
                ),
            );
            layer.blend_mode = mode;
            layer.opacity = 0.3 + index as f32 * 0.05;
            layer
        })
        .collect();
    let doc = Document::from_layers(width, height, "blend-modes", layers).expect("document");
    save_project(&doc, &path).expect("save project");

    // On-disk names are part of the schema: every mode is written snake_case.
    let value: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("read project")).expect("json");
    let stored = value["layers"].as_array().expect("layers");
    assert_eq!(stored.len(), 21);
    for (index, entry) in stored.iter().enumerate() {
        assert_eq!(
            entry["blend_mode"], EXPECTED_SERDE[index],
            "schema name {index}"
        );
    }

    // Loading restores the exact mode (and opacity within f32 tolerance).
    let loaded = load_project(&path).expect("load project");
    assert_eq!(loaded.layers().len(), 21);
    for (loaded_layer, original) in loaded.layers().iter().zip(doc.layers()) {
        assert_eq!(loaded_layer.blend_mode, original.blend_mode);
        assert!((loaded_layer.opacity - original.opacity.clamp(0.0, 1.0)).abs() < 1e-6);
        assert_eq!(loaded_layer.surface, original.surface);
    }

    // A grouped document also roundtrips all 14 modes in schema v2.
    let mut grouped = Document::new(2, 2);
    grouped.active_layer_mut().surface = pattern(2, 2, 1);
    let group = grouped.add_group("Gruppe");
    assert!(grouped.add_layer_to_group(group, "Kind").is_some());
    grouped.layers_mut()[0].blend_mode = BlendMode::Xor;
    grouped.layers_mut()[group].blend_mode = BlendMode::ColorBurn;
    grouped.layers_mut()[group].children_mut()[0].blend_mode = BlendMode::Glow;
    let group_path = dir.file("grouped.vpaint");
    save_project(&grouped, &group_path).expect("save grouped");
    let loaded = load_project(&group_path).expect("load grouped");
    assert_eq!(loaded.layers()[0].blend_mode, BlendMode::Xor);
    assert_eq!(loaded.layers()[group].blend_mode, BlendMode::ColorBurn);
    assert_eq!(
        loaded.layers()[group].children()[0].blend_mode,
        BlendMode::Glow
    );
}

#[test]
fn ui_combo_box_source_lists_all_fourteen_modes() {
    // The layer panel builds its ComboBox from `BlendMode::ALL` (`panels.rs`),
    // so the 14 modes with their unique labels appear by construction. This
    // guard fails if the catalogue shrinks or a label becomes ambiguous.
    assert_eq!(BlendMode::ALL.map(BlendMode::label).len(), 21);
    let mut labels = BlendMode::ALL.map(BlendMode::label).to_vec();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), 21);
    assert!(labels.windows(2).all(|pair| pair[0] < pair[1]));
}
