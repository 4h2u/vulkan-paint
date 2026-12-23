//! Contract tests for the ten still-image glitch effects.

use vpaint_core::{EffectSpec, Rgba8, Surface, apply_effect};

fn solid(width: u32, height: u32, color: Rgba8) -> Surface {
    Surface::new(width, height, color)
}

#[test]
fn glitch_mode_ids_are_85_through_94_and_pixel_sort_is_their_cpu_only_effect() {
    assert_eq!(EffectSpec::COUNT, 96);
    assert_eq!(EffectSpec::from_mode_id(96), None);
    assert_eq!(
        EffectSpec::ALL
            .iter()
            .filter(|spec| spec.runs_on_cpu_only())
            .count(),
        13
    );
    let neonfy = EffectSpec::from_mode_id(84).expect("Neonfy");
    assert_eq!(neonfy.label(), "Neonfy");
    assert!(neonfy.runs_on_cpu_only());
    let expected = [
        (85, "Highlight Streak"),
        (86, "Pixel Sort"),
        (87, "Tracking Tear"),
        (88, "RGB Split"),
        (89, "Chroma Bleed"),
        (90, "Echo Trail"),
        (91, "Edge Displace"),
        (92, "Macroblock Copy"),
        (93, "Bit Crush"),
        (94, "Signal Dropout"),
    ];
    for (id, label) in expected {
        let spec = EffectSpec::from_mode_id(id).expect("mode");
        assert_eq!(spec.mode_id(), id);
        assert_eq!(spec.label(), label);
        assert_eq!(spec.runs_on_cpu_only(), id == 86);
        let encoded = serde_json::to_string(&spec).expect("json");
        let decoded: EffectSpec = serde_json::from_str(&encoded).expect("decode");
        assert_eq!(decoded, spec.sanitized());
    }
    let atkinson = EffectSpec::from_mode_id(95).expect("Atkinson");
    assert_eq!(atkinson.label(), "Atkinson Dither");
    assert!(atkinson.runs_on_cpu_only());
}

#[test]
fn identity_parameters_clone_bytes_and_alpha_stays() {
    let mut input = solid(8, 6, Rgba8::new(12, 34, 56, 90));
    input.pixels_mut()[9] = Rgba8::new(255, 255, 255, 15);
    let identities = [
        EffectSpec::HighlightStreak {
            length: 0,
            threshold: 220,
            decay: 220,
            axis: 2,
        },
        EffectSpec::PixelSort {
            lo: 0,
            hi: 200,
            direction: 1,
            mode: 1,
            amount: 0.0,
        },
        EffectSpec::TrackingTear {
            band: 8,
            chance: 0,
            amount: 24,
            bar: 1,
            skew: 2,
            wrap: 0,
            seed: 1,
        },
        EffectSpec::RgbSplit {
            rx: 0,
            ry: 0,
            gx: 0,
            gy: 0,
            bx: 0,
            by: 0,
        },
        EffectSpec::ChromaBleed {
            radius: 0,
            subsample: 0,
        },
        EffectSpec::EchoTrail {
            dx: 0,
            dy: 3,
            count: 0,
            decay: 180,
        },
        EffectSpec::EdgeDisplace {
            amount: 0,
            threshold: 24,
            max_shift: 8,
            axis: 2,
        },
        EffectSpec::MacroblockCopy {
            cell: 8,
            chance: 0,
            amount: 2,
            seed: 1,
        },
        EffectSpec::BitCrush {
            shift_r: 2,
            shift_g: 1,
            shift_b: 0,
            mask: 15,
            xor_x: 1,
            xor_y: 0,
            amount: 0.0,
        },
        EffectSpec::SignalDropout {
            chance: 0,
            max_bars: 1,
            max_width: 48,
            mode: 3,
            seed: 1,
            axis: 0,
        },
    ];
    for spec in identities {
        let output = apply_effect(&input, &spec);
        assert_eq!(output.pixels(), input.pixels(), "{spec:?}");
    }
}

#[test]
fn defaults_keep_size_alpha_on_a_1280x800_frame() {
    let width = 1280u32;
    let height = 800u32;
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let luma = ((x * 3 + y) % 256) as u8;
            pixels.push(Rgba8::new(luma / 3, luma, 255 - luma / 2, 210));
        }
    }
    let input = Surface::from_pixels(width, height, pixels).expect("frame");
    for spec in EffectSpec::ALL.into_iter().skip(85) {
        let output = apply_effect(&input, &spec);
        assert_eq!((output.width(), output.height()), (width, height));
        assert!(
            output.pixels().iter().all(|pixel| pixel.a == 210),
            "{spec:?}"
        );
    }
}

#[test]
fn signal_dropout_missing_axis_deserializes_as_horizontal() {
    let legacy = serde_json::json!({
        "signal_dropout": {
            "chance": 12,
            "max_bars": 2,
            "max_width": 48,
            "mode": 3,
            "seed": 7
        }
    });
    let spec: EffectSpec = serde_json::from_value(legacy).expect("legacy SignalDropout");
    assert!(matches!(spec, EffectSpec::SignalDropout { axis: 0, .. }));
}

#[test]
#[ignore = "4K timing evidence; not part of the default suite"]
fn defaults_keep_size_on_a_4k_frame() {
    let width = 3840u32;
    let height = 2160u32;
    let mut pixels = Vec::with_capacity((width * height) as usize);
    for index in 0..(width * height) {
        let luma = (index % 256) as u8;
        pixels.push(Rgba8::new(luma, 255 - luma, 80, 180));
    }
    let input = Surface::from_pixels(width, height, pixels).expect("4k");
    let started = std::time::Instant::now();
    for spec in EffectSpec::ALL.into_iter().skip(85) {
        let output = apply_effect(&input, &spec);
        assert_eq!((output.width(), output.height()), (width, height));
        assert!(output.pixels().iter().all(|pixel| pixel.a == 180));
    }
    eprintln!("4K glitch batch: {} ms", started.elapsed().as_millis());
}
