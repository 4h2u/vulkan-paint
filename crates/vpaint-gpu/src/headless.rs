//! Headless Vulkan tests for the compositor: these run without any window and
//! without a display server, using `pollster` to drive `wgpu`'s futures.
//!
//! If no Vulkan adapter is available (e.g. a container without `/dev/dri`), the
//! tests print the exact `wgpu`/Vulkan error and skip instead of failing; the
//! shader/pipeline creation path is still covered whenever engine creation is
//! possible. In this environment a RADV adapter is available, so the full
//! render-and-read-back assertions run.

use std::sync::Arc;

use vpaint_core::{BlendMode, Document, EffectSpec, Layer, Point, Rect, Rgba8, Surface};

use crate::{GpuEngine, GpuError, PartialUpload};

/// Creates a Vulkan instance/adapter/device and a [`GpuEngine`] on top of it.
///
/// Returns `None` (with the precise reason on stderr) when headless Vulkan is
/// not usable in this environment so the tests can skip instead of failing.
fn headless_engine() -> Option<GpuEngine> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..Default::default()
    });
    let adapter = match pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
    })) {
        Some(adapter) => adapter,
        None => {
            eprintln!(
                "[headless-gpu] SKIP: no Vulkan adapter found \
                 (wgpu instance backends = VULKAN, no compatible surface)"
            );
            return None;
        }
    };

    let info = adapter.get_info();
    eprintln!(
        "[headless-gpu] adapter: {} | backend {:?} | device_type {:?} | driver {} {}",
        info.name, info.backend, info.device_type, info.driver, info.driver_info
    );
    if info.backend != wgpu::Backend::Vulkan {
        eprintln!(
            "[headless-gpu] SKIP: expected the Vulkan backend, got {:?}",
            info.backend
        );
        return None;
    }

    let (device, queue) = match pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("vpaint-gpu headless"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::Performance,
        },
        None,
    )) {
        Ok(device_queue) => device_queue,
        Err(error) => {
            eprintln!("[headless-gpu] SKIP: request_device failed: {error}");
            return None;
        }
    };

    match GpuEngine::new(Arc::new(device), Arc::new(queue)) {
        Ok(engine) => Some(engine),
        Err(error) => {
            eprintln!("[headless-gpu] SKIP: GpuEngine::new failed: {error}");
            None
        }
    }
}

/// Compares the GPU display read-back with the CPU reference compositor.
fn assert_matches_cpu(engine: &GpuEngine, doc: &Document, tolerance: u8, context: &str) {
    let cpu = doc.composite();
    let gpu = engine.read_display_rgba();
    assert_eq!(
        gpu.len(),
        cpu.as_bytes().len(),
        "{context}: unterschiedliche Pixelanzahl (GPU {} vs. CPU {})",
        gpu.len() / 4,
        cpu.as_bytes().len() / 4
    );
    for (index, (gpu_byte, cpu_byte)) in gpu.iter().zip(cpu.as_bytes()).enumerate() {
        let difference = (*gpu_byte as i16 - *cpu_byte as i16).abs();
        assert!(
            difference <= i16::from(tolerance),
            "{context}: byte {index} ({} channel {}) GPU={gpu_byte} CPU={cpu_byte} \
             difference={difference} > tolerance {tolerance}",
            index / 4,
            index % 4
        );
    }
}

fn parity_document(mode: BlendMode) -> Document {
    let mut doc = Document::new(6, 5);

    // Base layer: opaque colours, slightly transparent to exercise alpha math.
    for y in 0..5 {
        for x in 0..6 {
            doc.layers_mut()[0].surface.set(
                Point::new(x, y),
                Rgba8::opaque((x * 40) as u8, (y * 50) as u8, 90),
            );
        }
    }
    doc.layers_mut()[0].opacity = 0.85;

    // Middle layer: the layer that uses the blend mode under test.
    let middle = doc.add_layer("middle");
    for y in 0..5 {
        for x in 0..6 {
            doc.layers_mut()[middle].surface.set(
                Point::new(x, y),
                Rgba8::new(
                    200,
                    (x * 30) as u8,
                    (y * 20) as u8,
                    (100 + x * 20 + y * 10) as u8,
                ),
            );
        }
    }
    doc.layers_mut()[middle].blend_mode = mode;
    doc.layers_mut()[middle].opacity = 0.7;

    // Top layer: mix of fully transparent and semi-transparent pixels.
    let top = doc.add_layer("top");
    for y in 0..5 {
        for x in 0..6 {
            let color = if (x + y) % 2 == 0 {
                Rgba8::TRANSPARENT
            } else {
                Rgba8::new(250, 5, 120, 160)
            };
            doc.layers_mut()[top].surface.set(Point::new(x, y), color);
        }
    }

    doc
}

#[test]
fn shader_and_blend_mode_ids_are_in_sync() {
    let shader = include_str!("../shaders/blend.wgsl");
    assert!(shader.contains("@compute @workgroup_size(8, 8)"));
    assert!(shader.contains("fn main("));
    for (expected, mode) in BlendMode::ALL.iter().enumerate() {
        assert_eq!(
            mode.shader_id(),
            expected as u32,
            "BlendMode::shader_id() must match the WGSL order ({mode:?})"
        );
    }
}

#[test]
fn headless_vulkan_engine_creates_pipeline_and_display_texture() {
    let Some(engine) = headless_engine() else {
        return;
    };
    assert_eq!(engine.display_format(), wgpu::TextureFormat::Rgba8UnormSrgb);
    assert_eq!(engine.size(), (1, 1));

    let info = engine.backend_info();
    eprintln!("[headless-gpu] backend_info = {info}");
    assert!(
        info.to_lowercase().contains("vulkan"),
        "backend_info should name the Vulkan backend, was: {info}"
    );
}

#[test]
fn composites_two_layers_on_vulkan() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    let mut doc = Document::new(4, 4);
    doc.active_layer_mut().surface.fill(Rgba8::WHITE);
    let red = doc.add_layer("Rot");
    doc.layers_mut()[red].surface.fill(Rgba8::opaque(255, 0, 0));

    engine.composite(&doc);
    assert_eq!(engine.size(), (4, 4));
    let view_is_display: *const wgpu::TextureView = engine.composite(&doc);
    assert!(std::ptr::eq(view_is_display, engine.display_view()));

    let pixels = engine.read_display_rgba();
    assert_eq!(pixels.len(), 4 * 4 * 4);
    for pixel in pixels.as_chunks::<4>().0 {
        assert_eq!(*pixel, [255, 0, 0, 255], "topmost visible layer wins");
    }
}

#[test]
fn gpu_matches_cpu_for_every_blend_mode() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    for mode in BlendMode::ALL {
        let doc = parity_document(mode);
        engine.composite(&doc);
        assert_eq!(engine.size(), (6, 5));
        assert_matches_cpu(&engine, &doc, 2, &format!("BlendMode::{mode:?}"));
    }
}

#[test]
fn first_visible_layer_keeps_source_color_over_transparent_backdrop() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    for mode in BlendMode::ALL {
        let mut doc = Document::new(2, 2);
        doc.layers_mut()[0]
            .surface
            .fill(Rgba8::opaque(128, 90, 200));
        doc.layers_mut()[0].blend_mode = mode;
        engine.composite(&doc);
        // With a transparent backdrop the source color must survive for every
        // mode (`(1 - ba) * src` term), and the GPU has to match the CPU.
        assert_matches_cpu(&engine, &doc, 1, &format!("first layer, {mode:?}"));
        assert_eq!(
            doc.composite().get(Point::new(0, 0)),
            Some(Rgba8::opaque(128, 90, 200)),
            "CPU reference: first layer stays unchanged ({mode:?})"
        );
    }
}

#[test]
fn hidden_and_zero_opacity_layers_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    let mut doc = Document::new(3, 3);
    doc.layers_mut()[0].surface.fill(Rgba8::opaque(10, 200, 30));

    let hidden = doc.add_layer("hidden");
    doc.layers_mut()[hidden]
        .surface
        .fill(Rgba8::opaque(255, 0, 0));
    doc.layers_mut()[hidden].visible = false;

    let zero_opacity = doc.add_layer("hidden");
    doc.layers_mut()[zero_opacity]
        .surface
        .fill(Rgba8::opaque(0, 0, 255));
    doc.layers_mut()[zero_opacity].opacity = 0.0;

    let more_than_one = doc.add_layer("opacity > 1");
    doc.layers_mut()[more_than_one]
        .surface
        .fill(Rgba8::opaque(255, 255, 0));
    doc.layers_mut()[more_than_one].opacity = 1.7;

    engine.composite(&doc);
    assert_matches_cpu(&engine, &doc, 2, "Sichtbarkeit/Deckkraft");
}

#[test]
fn all_invisible_layers_produce_transparent_display() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    let mut doc = Document::new(2, 3);
    doc.layers_mut()[0].visible = false;
    let hidden = doc.add_layer("hidden");
    doc.layers_mut()[hidden].visible = false;

    engine.composite(&doc);
    assert_eq!(engine.size(), (2, 3));
    let pixels = engine.read_display_rgba();
    assert_eq!(pixels.len(), 2 * 3 * 4);
    assert!(
        pixels.iter().all(|byte| *byte == 0),
        "with no visible layers the display must be transparent"
    );
}

#[test]
fn resize_recreates_textures_and_keeps_content() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    let mut doc = Document::new(3, 2);
    doc.layers_mut()[0].surface.fill(Rgba8::opaque(255, 0, 0));
    engine.composite(&doc);
    assert_eq!(engine.size(), (3, 2));

    doc.resize_canvas(7, 5, Point::new(0, 0));
    engine.composite(&doc);
    assert_eq!(engine.size(), (7, 5));
    let pixels = engine.read_display_rgba();
    assert_eq!(pixels.len(), 7 * 5 * 4);
    assert_eq!(
        &pixels[..4],
        [255, 0, 0, 255],
        "old content stays at the top left"
    );
    let last = pixels.len() - 4;
    assert_eq!(&pixels[last..], [0, 0, 0, 0], "new area is transparent");
    assert_matches_cpu(&engine, &doc, 0, "resize 7x5");

    // Shrink back below the previous size.
    doc.resize_canvas(1, 1, Point::new(0, 0));
    engine.composite(&doc);
    assert_eq!(engine.size(), (1, 1));
    let pixels = engine.read_display_rgba();
    assert_eq!(pixels, [255, 0, 0, 255]);
}

#[test]
fn invalid_sizes_are_rejected_without_panics() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    let mut doc = Document::new(2, 2);
    doc.active_layer_mut().surface.fill(Rgba8::WHITE);
    engine.composite(&doc);
    assert_eq!(engine.size(), (2, 2));

    // Zero-sized document (Document::new clamps to 1x1, but from_surface does
    // not) must not panic and must leave the last valid frame untouched.
    let zero = Document::from_surface(Surface::new(0, 0, Rgba8::TRANSPARENT), "null");
    engine.composite(&zero);
    assert_eq!(engine.size(), (2, 2), "0x0 must not change the engine");
    assert!(
        engine.read_display_rgba().iter().all(|byte| *byte == 255),
        "the last valid frame stays white"
    );

    // Too large for the texture limit / API contract.
    let huge = Document::from_surface(Surface::new(70_000, 1, Rgba8::WHITE), "riesig");
    engine.composite(&huge);
    assert_eq!(
        engine.size(),
        (2, 2),
        "images that are too large are rejected"
    );

    // A layer whose surface no longer matches the document is skipped.
    let mut mismatched = Document::new(3, 3);
    mismatched.layers_mut()[0].surface = Surface::new(1, 1, Rgba8::BLACK);
    engine.composite(&mismatched);
    assert_eq!(engine.size(), (3, 3));
    assert!(
        engine.read_display_rgba().iter().all(|byte| *byte == 0),
        "mismatched layers are skipped"
    );
}

/// Reference surface for the effect parity tests: deterministic gradient plus
/// deliberately awkward 8-bit edge values and varying alpha.
fn effect_surface_of(width: u32, height: u32) -> Surface {
    let mut surface = Surface::new(width, height, Rgba8::TRANSPARENT);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let r = (x * 31 + y * 7) % 256;
            let g = (y * 41 + x * 3) % 256;
            let b = (x * 17 + y * 23) % 256;
            let a = (x * 29 + y * 37) % 256;
            surface.set(
                Point::new(x, y),
                Rgba8::new(r as u8, g as u8, b as u8, a as u8),
            );
        }
    }
    // Edges that make rounding differences visible.
    for (point, color) in [
        (Point::new(0, 0), Rgba8::new(0, 0, 0, 0)),
        (Point::new(1, 0), Rgba8::new(255, 255, 255, 255)),
        (Point::new(2, 0), Rgba8::new(128, 128, 128, 128)),
        (Point::new(3, 0), Rgba8::new(1, 254, 127, 64)),
    ] {
        if point.x < width as i32 && point.y < height as i32 {
            surface.set(point, color);
        }
    }
    surface
}

fn effect_test_surface() -> Surface {
    effect_surface_of(8, 6)
}

#[test]
fn apply_effect_gpu_matches_cpu_for_all_specs() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let surface = effect_test_surface();
    let specs = [
        EffectSpec::Invert,
        EffectSpec::Grayscale,
        EffectSpec::Sepia,
        EffectSpec::BrightnessContrast {
            brightness: 0.25,
            contrast: -0.5,
        },
        EffectSpec::BrightnessContrast {
            brightness: -1.0,
            contrast: 1.0,
        },
        EffectSpec::BrightnessContrast {
            brightness: 0.0,
            contrast: 0.0,
        },
        // NaN/infinite parameters are sanitized on the CPU side before upload.
        EffectSpec::BrightnessContrast {
            brightness: f32::NAN,
            contrast: f32::INFINITY,
        },
        EffectSpec::BrightnessContrast {
            brightness: -2.5,
            contrast: 3.0,
        },
    ];

    for spec in specs {
        let gpu = engine
            .apply_effect(&surface, &spec)
            .unwrap_or_else(|error| panic!("GPU effect {spec:?} failed: {error}"));
        let cpu = vpaint_core::apply_effect(&surface, &spec);
        assert_eq!(gpu.width(), surface.width(), "{spec:?}: Breite");
        assert_eq!(gpu.height(), surface.height(), "{spec:?}: Hoehe");

        for (index, (gpu_pixel, cpu_pixel)) in gpu.pixels().iter().zip(cpu.pixels()).enumerate() {
            let gpu_channels = gpu_pixel.to_array();
            let cpu_channels = cpu_pixel.to_array();
            for channel in 0..4 {
                let difference =
                    (i16::from(gpu_channels[channel]) - i16::from(cpu_channels[channel])).abs();
                assert!(
                    difference <= 2,
                    "{spec:?}: pixel {index} channel {channel} GPU={gpu_channels:?} \
                     CPU={cpu_channels:?} difference={difference} > tolerance 2"
                );
            }
            assert_eq!(
                gpu_pixel.a, cpu_pixel.a,
                "{spec:?}: alpha must stay byte-identical"
            );
        }
    }
}

#[test]
fn apply_effect_preserves_alpha_and_input() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surface = Surface::new(16, 4, Rgba8::TRANSPARENT);
    for (index, pixel) in surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 17) as u8,
        );
    }
    let original = surface.clone();

    for spec in EffectSpec::ALL {
        let out = engine
            .apply_effect(&surface, &spec)
            .unwrap_or_else(|error| panic!("GPU effect {spec:?} failed: {error}"));
        assert_eq!(
            surface, original,
            "{spec:?}: the input surface must not be changed"
        );
        for (index, (out_pixel, input_pixel)) in
            out.pixels().iter().zip(original.pixels()).enumerate()
        {
            match spec {
                // InvertAlpha is the one effect that deliberately flips alpha
                // while leaving RGB untouched.
                EffectSpec::InvertAlpha => {
                    assert_eq!(
                        out_pixel.a,
                        255 - input_pixel.a,
                        "{spec:?}: alpha of pixel {index} was not inverted"
                    );
                    assert_eq!(
                        (out_pixel.r, out_pixel.g, out_pixel.b),
                        (input_pixel.r, input_pixel.g, input_pixel.b),
                        "{spec:?}: RGB of pixel {index} changed"
                    );
                }
                // Outline composes the outline alpha behind the source, so the
                // alpha only ever grows (source-over).
                EffectSpec::Outline { .. } => {
                    assert!(
                        out_pixel.a >= input_pixel.a,
                        "{spec:?}: alpha of pixel {index} became smaller"
                    );
                }
                // RadialBlur/ZoomBlur average the alpha channel;
                // Bulge/Twist sample the RGBA of the distorted position.
                EffectSpec::RadialBlur { .. }
                | EffectSpec::ZoomBlur { .. }
                | EffectSpec::Bulge { .. }
                | EffectSpec::Twist { .. }
                | EffectSpec::FragmentBlur { .. }
                | EffectSpec::Tile { .. }
                | EffectSpec::Lens { .. }
                | EffectSpec::Dents { .. }
                | EffectSpec::PolarInversion { .. } => {}
                _ => {
                    assert_eq!(
                        out_pixel.a, input_pixel.a,
                        "{spec:?}: alpha of pixel {index} changed"
                    );
                }
            }
        }
    }
}

#[test]
fn apply_effect_handles_one_pixel_surface_and_various_sizes() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    for (width, height) in [(1, 1), (1, 9), (9, 1), (13, 7)] {
        let mut surface = Surface::new(width, height, Rgba8::TRANSPARENT);
        for (index, pixel) in surface.pixels_mut().iter_mut().enumerate() {
            let value = (index * 37) % 256;
            *pixel = Rgba8::new(value as u8, (255 - value) as u8, 128, (value / 2) as u8);
        }
        let gpu = engine
            .apply_effect(&surface, &EffectSpec::Sepia)
            .expect("GPU-Sepia");
        let cpu = vpaint_core::apply_effect(&surface, &EffectSpec::Sepia);
        assert_eq!((gpu.width(), gpu.height()), (width, height));
        for (index, (gpu_pixel, cpu_pixel)) in gpu.pixels().iter().zip(cpu.pixels()).enumerate() {
            for channel in 0..3 {
                let difference = (i16::from(gpu_pixel.to_array()[channel])
                    - i16::from(cpu_pixel.to_array()[channel]))
                .abs();
                assert!(
                    difference <= 2,
                    "{width}x{height}: pixel {index} channel {channel} \
                     GPU={:?} CPU={:?}",
                    gpu_pixel.to_array(),
                    cpu_pixel.to_array()
                );
            }
        }
    }
}

#[test]
fn apply_effect_rejects_invalid_sizes_without_panics() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    let zero = Surface::new(0, 0, Rgba8::TRANSPARENT);
    let error = engine
        .apply_effect(&zero, &EffectSpec::Invert)
        .expect_err("0x0 must be rejected as GpuError");
    match error {
        GpuError::InvalidSize { width, height, .. } => {
            assert_eq!((width, height), (0, 0));
        }
        other => panic!("expected InvalidSize, got {other:?}"),
    }

    let huge = Surface::new(70_000, 1, Rgba8::WHITE);
    let error = engine
        .apply_effect(&huge, &EffectSpec::Sepia)
        .expect_err("surfaces that are too large must be rejected as GpuError");
    match error {
        GpuError::InvalidSize { width, height, .. } => {
            assert_eq!((width, height), (70_000, 1));
        }
        other => panic!("expected InvalidSize, got {other:?}"),
    }

    // The engine must stay usable for compositing after rejected effects.
    let mut doc = Document::new(2, 2);
    doc.active_layer_mut().surface.fill(Rgba8::WHITE);
    engine.composite(&doc);
    assert_eq!(engine.size(), (2, 2));
    let pixels = engine.read_display_rgba();
    assert!(pixels.iter().all(|byte| *byte == 255));
}

/// Deterministic gradient with varying alpha plus bright corner pixels, so both
/// the kernel footprint and the edge-repeat clamp are exercised.
fn blur_test_surface(width: u32, height: u32) -> Surface {
    let mut surface = Surface::new(width, height, Rgba8::TRANSPARENT);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let r = ((x * 47 + y * 13) % 256) as u8;
            let g = ((x * 17 + y * 61) % 256) as u8;
            let b = ((x * 89 + y * 7) % 256) as u8;
            let a = ((x * 31 + y * 43 + 17) % 256) as u8;
            surface.set(Point::new(x, y), Rgba8::new(r, g, b, a));
        }
    }
    if width > 0 && height > 0 {
        surface.set(Point::new(0, 0), Rgba8::new(255, 255, 255, 200));
        surface.set(
            Point::new(width as i32 - 1, height as i32 - 1),
            Rgba8::new(255, 0, 0, 255),
        );
    }
    surface
}

#[track_caller]
fn assert_blur_matches_cpu(engine: &mut GpuEngine, surface: &Surface, spec: &EffectSpec) {
    let gpu = engine
        .apply_effect(surface, spec)
        .unwrap_or_else(|error| panic!("GPU blur {spec:?} failed: {error}"));
    let cpu = vpaint_core::apply_effect(surface, spec);
    assert_eq!(
        (gpu.width(), gpu.height()),
        (surface.width(), surface.height()),
        "{spec:?}: Dimensionen"
    );
    for (index, (gpu_pixel, cpu_pixel)) in gpu.pixels().iter().zip(cpu.pixels()).enumerate() {
        let gpu_channels = gpu_pixel.to_array();
        let cpu_channels = cpu_pixel.to_array();
        for channel in 0..4 {
            let difference =
                (i16::from(gpu_channels[channel]) - i16::from(cpu_channels[channel])).abs();
            assert!(
                difference <= 2,
                "{spec:?} at {}x{}: pixel {index} channel {channel} GPU={gpu_channels:?} \
                 CPU={cpu_channels:?} difference={difference} > tolerance 2",
                surface.width(),
                surface.height()
            );
        }
        assert_eq!(
            gpu_pixel.a, cpu_pixel.a,
            "{spec:?}: alpha must stay byte-identical"
        );
    }
}

#[test]
fn gaussian_blur_gpu_matches_cpu_for_radii_and_sizes() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    // Widths chosen to include 256-byte row padding: 1 px = 4 B -> 256 B,
    // 13 px = 52 B -> 256 B, 70 px = 280 B -> 512 B.
    for (width, height) in [(1, 1), (3, 2), (13, 7), (70, 5)] {
        let surface = blur_test_surface(width, height);
        for radius in [0.0f32, 1.0, 2.0, 5.0, 12.0] {
            let spec = EffectSpec::GaussianBlur { radius };
            assert_blur_matches_cpu(&mut engine, &surface, &spec);
        }
    }
}

#[test]
fn gaussian_blur_handles_sanitized_radii() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let surface = blur_test_surface(9, 9);
    // -3 and NaN sanitize to 0, 100 saturates to 64, fractional radii round.
    for radius in [-3.0f32, f32::NAN, 0.4, 0.5, 2.5, 100.0, 64.0] {
        let spec = EffectSpec::GaussianBlur { radius };
        assert_blur_matches_cpu(&mut engine, &surface, &spec);
    }
}

#[test]
fn gaussian_blur_edge_repeat_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // Black surface with a single white impulse in each corner/edge: outside
    // samples must repeat the border, not wrap or zero-fill.
    let mut surface = Surface::new(15, 11, Rgba8::BLACK);
    for point in [
        Point::new(0, 0),
        Point::new(14, 0),
        Point::new(0, 10),
        Point::new(14, 10),
        Point::new(7, 5),
    ] {
        surface.set(point, Rgba8::new(255, 255, 255, 255));
    }
    for radius in [1.0f32, 3.0, 8.0] {
        let spec = EffectSpec::GaussianBlur { radius };
        assert_blur_matches_cpu(&mut engine, &surface, &spec);
    }
}

#[test]
fn gaussian_blur_rejects_invalid_sizes_without_panics() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    let zero = Surface::new(0, 0, Rgba8::TRANSPARENT);
    let error = engine
        .apply_effect(&zero, &EffectSpec::GaussianBlur { radius: 2.0 })
        .expect_err("0x0 must be rejected as GpuError");
    match error {
        GpuError::InvalidSize { width, height, .. } => assert_eq!((width, height), (0, 0)),
        other => panic!("expected InvalidSize, got {other:?}"),
    }

    let huge = Surface::new(70_000, 1, Rgba8::WHITE);
    let error = engine
        .apply_effect(&huge, &EffectSpec::GaussianBlur { radius: 5.0 })
        .expect_err("surfaces that are too large must be rejected as GpuError");
    match error {
        GpuError::InvalidSize { width, height, .. } => assert_eq!((width, height), (70_000, 1)),
        other => panic!("expected InvalidSize, got {other:?}"),
    }

    // The engine must stay usable for compositing after rejected effects.
    let mut doc = Document::new(2, 2);
    doc.active_layer_mut().surface.fill(Rgba8::WHITE);
    engine.composite(&doc);
    assert_eq!(engine.size(), (2, 2));
}

/// Compares one GPU effect result with `vpaint_core::apply_effect` per channel
/// and asserts byte-identical alpha.
#[track_caller]
fn assert_effect_matches_cpu(
    engine: &mut GpuEngine,
    surface: &Surface,
    spec: &EffectSpec,
    tolerance: u8,
) {
    let gpu = engine
        .apply_effect(surface, spec)
        .unwrap_or_else(|error| panic!("GPU effect {spec:?} failed: {error}"));
    let cpu = vpaint_core::apply_effect(surface, spec);
    assert_eq!(
        (gpu.width(), gpu.height()),
        (surface.width(), surface.height()),
        "{spec:?}: Dimensionen"
    );
    for (index, (gpu_pixel, cpu_pixel)) in gpu.pixels().iter().zip(cpu.pixels()).enumerate() {
        let gpu_channels = gpu_pixel.to_array();
        let cpu_channels = cpu_pixel.to_array();
        for channel in 0..4 {
            let difference =
                (i16::from(gpu_channels[channel]) - i16::from(cpu_channels[channel])).abs();
            assert!(
                difference <= i16::from(tolerance),
                "{spec:?} at {}x{}: pixel {index} channel {channel} GPU={gpu_channels:?} \
                 CPU={cpu_channels:?} difference={difference} > tolerance {tolerance}",
                surface.width(),
                surface.height()
            );
        }
        // RadialBlur/ZoomBlur average the alpha channel (compose exception);
        // every other effect must keep it byte-identical.
        let alpha_allowed = matches!(
            spec,
            EffectSpec::RadialBlur { .. }
                | EffectSpec::ZoomBlur { .. }
                | EffectSpec::FragmentBlur { .. }
                | EffectSpec::Tile { .. }
                | EffectSpec::Lens { .. }
                | EffectSpec::Dents { .. }
                | EffectSpec::PolarInversion { .. }
        );
        let alpha_difference = (i16::from(gpu_pixel.a) - i16::from(cpu_pixel.a)).abs();
        assert!(
            alpha_difference
                <= if alpha_allowed {
                    i16::from(tolerance)
                } else {
                    0
                },
            "{spec:?}: alpha difference {alpha_difference} (GPU {} CPU {})",
            gpu_pixel.a,
            cpu_pixel.a
        );
    }
}

#[test]
fn cpu_only_neonfy_and_pixel_sort_match_the_cpu_reference() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let surface = effect_test_surface();
    let neonfy = EffectSpec::from_mode_id(84).expect("Neonfy");
    let pixel_sort = EffectSpec::from_mode_id(86).expect("PixelSort");
    assert!(neonfy.runs_on_cpu_only());
    assert!(pixel_sort.runs_on_cpu_only());
    assert!(matches!(neonfy, EffectSpec::Neonfy { .. }));
    assert!(matches!(pixel_sort, EffectSpec::PixelSort { .. }));
    assert_effect_matches_cpu(&mut engine, &surface, &neonfy, 0);
    assert_effect_matches_cpu(&mut engine, &surface, &pixel_sort, 0);
}

#[test]
fn all_fifty_one_effect_specs_gpu_match_cpu_on_padding_sizes() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // Widths chosen to include 256-byte row padding: 4 B -> 256 B,
    // 12 B -> 256 B, 52 B -> 256 B, 280 B -> 512 B.
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = effect_surface_of(width, height);
        for spec in EffectSpec::ALL {
            if spec.runs_on_cpu_only() {
                continue;
            }
            // Levels/Posterize/Curves run through the exact CPU LUT, Threshold
            // only switches 0/255, Noise uses the identical integer hash and
            // Glow the exact f32 blur + CPU rounding -> bit-exact. Pixelate/
            // EdgeDetect/Sharpen/Emboss/OilPaint allow one unit of slop.
            let tolerance = match spec {
                EffectSpec::Levels { .. }
                | EffectSpec::Posterize { .. }
                | EffectSpec::Threshold { .. }
                | EffectSpec::Noise { .. }
                | EffectSpec::Curves { .. }
                | EffectSpec::Glow { .. }
                | EffectSpec::MotionBlur { .. }
                | EffectSpec::PencilSketch { .. }
                | EffectSpec::HighlightStreak { .. }
                | EffectSpec::TrackingTear { .. }
                | EffectSpec::RgbSplit { .. }
                | EffectSpec::ChromaBleed { .. }
                | EffectSpec::EchoTrail { .. }
                | EffectSpec::EdgeDisplace { .. }
                | EffectSpec::MacroblockCopy { .. }
                | EffectSpec::BitCrush { .. }
                | EffectSpec::SignalDropout { .. } => 0,
                EffectSpec::HueSaturation { .. } => 1,
                _ => 2,
            };
            assert_effect_matches_cpu(&mut engine, &surface, &spec, tolerance);
        }
    }
}

#[test]
fn levels_and_posterize_extremes_match_cpu_bit_exact() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let surface = effect_surface_of(11, 6);
    let specs = [
        EffectSpec::Levels {
            black: 0.0,
            white: 1.0,
            gamma: 1.0,
        },
        EffectSpec::Levels {
            black: 0.2,
            white: 0.8,
            gamma: 2.2,
        },
        // Reversed points are swapped by `sanitize_levels`.
        EffectSpec::Levels {
            black: 0.8,
            white: 0.2,
            gamma: 0.5,
        },
        // Zero span is widened to the minimum span; NaN gamma defaults to 1.
        EffectSpec::Levels {
            black: 0.5,
            white: 0.5,
            gamma: f32::NAN,
        },
        EffectSpec::Levels {
            black: f32::NAN,
            white: f32::NAN,
            gamma: f32::NAN,
        },
        EffectSpec::Levels {
            black: f32::NEG_INFINITY,
            white: f32::INFINITY,
            gamma: f32::INFINITY,
        },
        // Out-of-range parameters are clamped.
        EffectSpec::Levels {
            black: -3.0,
            white: 7.0,
            gamma: -2.0,
        },
        EffectSpec::Levels {
            black: 0.0,
            white: 1.0,
            gamma: 0.1,
        },
        EffectSpec::Levels {
            black: 0.0,
            white: 1.0,
            gamma: 10.0,
        },
        // Posterize levels are clamped to 2..=32.
        EffectSpec::Posterize { levels: 0 },
        EffectSpec::Posterize { levels: 1 },
        EffectSpec::Posterize { levels: 2 },
        EffectSpec::Posterize { levels: 3 },
        EffectSpec::Posterize { levels: 7 },
        EffectSpec::Posterize { levels: 8 },
        EffectSpec::Posterize { levels: 32 },
        EffectSpec::Posterize { levels: 33 },
        EffectSpec::Posterize { levels: 1000 },
    ];
    for spec in specs {
        assert_effect_matches_cpu(&mut engine, &surface, &spec, 0);
    }
}

#[test]
fn pixelate_edge_threshold_extremes_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // Odd size so the clipped right/bottom pixelate blocks are exercised.
    let surface = effect_surface_of(17, 9);
    let specs = [
        // `size <= 1` canonicalizes to 1 (identity), 2..=64 is the range and
        // everything above clamps to 64.
        EffectSpec::Pixelate { size: 0 },
        EffectSpec::Pixelate { size: 1 },
        EffectSpec::Pixelate { size: 2 },
        EffectSpec::Pixelate { size: 3 },
        EffectSpec::Pixelate { size: 64 },
        EffectSpec::Pixelate { size: 65 },
        EffectSpec::Pixelate { size: 1000 },
        // Strength is clamped to [0, 4]; NaN defaults to 1.
        EffectSpec::EdgeDetect { strength: 0.0 },
        EffectSpec::EdgeDetect { strength: 0.5 },
        EffectSpec::EdgeDetect { strength: f32::NAN },
        EffectSpec::EdgeDetect {
            strength: f32::INFINITY,
        },
        EffectSpec::EdgeDetect {
            strength: f32::NEG_INFINITY,
        },
        EffectSpec::EdgeDetect { strength: -1.0 },
        EffectSpec::EdgeDetect { strength: 4.0 },
        EffectSpec::EdgeDetect { strength: 5.0 },
        // Level is clamped to [0, 1]; NaN defaults to 0.5.
        EffectSpec::Threshold { level: f32::NAN },
        EffectSpec::Threshold {
            level: f32::NEG_INFINITY,
        },
        EffectSpec::Threshold {
            level: f32::INFINITY,
        },
        EffectSpec::Threshold { level: -1.0 },
        EffectSpec::Threshold { level: 0.0 },
        EffectSpec::Threshold { level: 0.25 },
        EffectSpec::Threshold { level: 0.5 },
        EffectSpec::Threshold { level: 0.75 },
        EffectSpec::Threshold { level: 1.0 },
        EffectSpec::Threshold { level: 2.0 },
    ];
    for spec in specs {
        // Pixelate matches the CPU block mean; the only possible delta is one
        // unit when the GPU f32 division crosses a `.5` rounding boundary (the
        // CPU divides with IEEE round-to-nearest). Threshold only switches
        // 0/255 and is bit-exact; EdgeDetect allows the documented sqrt drift.
        let tolerance = match spec {
            EffectSpec::Pixelate { .. } => 1,
            EffectSpec::Threshold { .. } => 0,
            _ => 2,
        };
        assert_effect_matches_cpu(&mut engine, &surface, &spec, tolerance);
    }
}

#[test]
fn noise_sharpen_emboss_extremes_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let surface = effect_surface_of(17, 9);
    let specs = [
        // Noise amount is clamped to [0, 1], NaN defaults to 0. Both the
        // monochrome (one hash value) and the coloured variant are covered.
        EffectSpec::Noise {
            amount: 0.0,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: 0.0,
            monochrome: true,
        },
        EffectSpec::Noise {
            amount: 0.001,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: 0.25,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: 0.25,
            monochrome: true,
        },
        EffectSpec::Noise {
            amount: 1.0,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: 1.0,
            monochrome: true,
        },
        EffectSpec::Noise {
            amount: f32::NAN,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: f32::INFINITY,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: f32::NEG_INFINITY,
            monochrome: true,
        },
        EffectSpec::Noise {
            amount: -1.0,
            monochrome: false,
        },
        EffectSpec::Noise {
            amount: 2.0,
            monochrome: true,
        },
        // Sharpen amount is clamped to [0, 2], NaN defaults to 1.
        EffectSpec::Sharpen { amount: 0.0 },
        EffectSpec::Sharpen { amount: 0.25 },
        EffectSpec::Sharpen { amount: 1.0 },
        EffectSpec::Sharpen { amount: 2.0 },
        EffectSpec::Sharpen { amount: f32::NAN },
        EffectSpec::Sharpen {
            amount: f32::INFINITY,
        },
        EffectSpec::Sharpen {
            amount: f32::NEG_INFINITY,
        },
        EffectSpec::Sharpen { amount: -1.0 },
        EffectSpec::Sharpen { amount: 3.0 },
        // Emboss amount is clamped to [0, 2], NaN defaults to 1.
        EffectSpec::Emboss { amount: 0.0 },
        EffectSpec::Emboss { amount: 0.25 },
        EffectSpec::Emboss { amount: 1.0 },
        EffectSpec::Emboss { amount: 2.0 },
        EffectSpec::Emboss { amount: f32::NAN },
        EffectSpec::Emboss {
            amount: f32::INFINITY,
        },
        EffectSpec::Emboss {
            amount: f32::NEG_INFINITY,
        },
        EffectSpec::Emboss { amount: -1.0 },
        EffectSpec::Emboss { amount: 3.0 },
    ];
    for spec in specs {
        // Noise is bit-exact (integer hash + identical f32 formula); the 3x3
        // kernels allow the documented unorm rounding slack.
        let tolerance = match spec {
            EffectSpec::Noise { .. } => 0,
            _ => 2,
        };
        assert_effect_matches_cpu(&mut engine, &surface, &spec, tolerance);
    }

    // Deterministic: the same surface and spec produce identical GPU pixels.
    let noise = EffectSpec::Noise {
        amount: 0.4,
        monochrome: false,
    };
    let first = engine.apply_effect(&surface, &noise).expect("GPU noise");
    let second = engine.apply_effect(&surface, &noise).expect("GPU noise");
    assert_eq!(
        first.pixels(),
        second.pixels(),
        "noise must be deterministic"
    );
}

/// Composites `doc` on the GPU and compares the display read-back with the CPU
/// reference `Document::composite()` (straight RGBA8, group-aware).
#[track_caller]
fn assert_gpu_document_matches_cpu(
    engine: &mut GpuEngine,
    doc: &Document,
    tolerance: u8,
    context: &str,
) {
    engine.composite(doc);
    assert_eq!(
        engine.size(),
        (doc.width(), doc.height()),
        "{context}: engine size"
    );
    let gpu = engine.read_display_rgba();
    let cpu = doc.composite();
    assert_eq!(
        gpu.len(),
        cpu.as_bytes().len(),
        "{context}: unterschiedliche Pixelanzahl"
    );
    for (index, (gpu_byte, cpu_byte)) in gpu.iter().zip(cpu.as_bytes()).enumerate() {
        let difference = (*gpu_byte as i16 - *cpu_byte as i16).abs();
        assert!(
            difference <= i16::from(tolerance),
            "{context}: pixel {} channel {} GPU={gpu_byte} CPU={cpu_byte} \
             difference={difference} > tolerance {tolerance}",
            index / 4,
            index % 4
        );
    }
}

/// Document with a background layer and a group of two children.
fn grouped_document() -> Document {
    let width = 6;
    let height = 5;
    let background = Layer::new(
        1,
        "Background",
        Surface::new(width, height, Rgba8::opaque(30, 60, 90)),
    );
    let mut red = Layer::new(
        10,
        "Rot",
        Surface::new(width, height, Rgba8::opaque(220, 30, 40)),
    );
    red.opacity = 0.6;
    let mut green = Layer::new(
        11,
        "Gruen",
        Surface::new(width, height, Rgba8::opaque(20, 200, 70)),
    );
    green.opacity = 0.5;
    green.blend_mode = BlendMode::Screen;
    let mut group = Layer::group(2, "Group", width, height, vec![red, green]);
    group.opacity = 0.75;
    group.blend_mode = BlendMode::Multiply;
    Document::from_layers(width, height, "grouped", vec![background, group])
        .expect("valid group document")
}

#[test]
fn layer_group_renders_children_and_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let doc = grouped_document();
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "group with two children");

    // The group must actually contribute pixels; hiding it changes the image.
    let mut hidden = grouped_document();
    hidden.layers_mut()[1].visible = false;
    engine.composite(&hidden);
    let without_group = engine.read_display_rgba();
    engine.composite(&doc);
    let with_group = engine.read_display_rgba();
    assert_ne!(
        without_group, with_group,
        "the visible group must change the image"
    );
}

#[test]
fn layer_group_metadata_opacity_blend_and_visibility_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    let mut opacity = grouped_document();
    opacity.layers_mut()[1].opacity = 0.4;
    assert_gpu_document_matches_cpu(&mut engine, &opacity, 2, "group opacity 0.4");

    let mut hidden = grouped_document();
    hidden.layers_mut()[1].visible = false;
    assert_gpu_document_matches_cpu(&mut engine, &hidden, 2, "group hidden");

    let mut zero_opacity = grouped_document();
    zero_opacity.layers_mut()[1].opacity = 0.0;
    assert_gpu_document_matches_cpu(&mut engine, &zero_opacity, 2, "group opacity 0");

    for mode in [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Add,
    ] {
        let mut blended = grouped_document();
        blended.layers_mut()[1].blend_mode = mode;
        assert_gpu_document_matches_cpu(
            &mut engine,
            &blended,
            2,
            &format!("group BlendMode::{mode:?}"),
        );
    }
}

#[test]
fn empty_group_is_transparent() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let width = 4;
    let height = 3;

    let empty = Layer::group(1, "Empty", width, height, Vec::new());
    let doc = Document::from_layers(width, height, "empty", vec![empty]).expect("empty group");
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "empty group");
    let pixels = engine.read_display_rgba();
    assert!(
        pixels.iter().all(|byte| *byte == 0),
        "an empty group must stay transparent"
    );

    // An empty group above a background leaves the background untouched.
    let background = Layer::new(
        2,
        "Background",
        Surface::new(width, height, Rgba8::opaque(10, 20, 30)),
    );
    let empty = Layer::group(1, "Empty", width, height, Vec::new());
    let doc = Document::from_layers(width, height, "empty over bg", vec![background, empty])
        .expect("empty group over background");
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "empty group over background");
}

#[test]
fn group_child_visibility_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    let mut one_hidden = grouped_document();
    one_hidden.layers_mut()[1].children[1].visible = false;
    assert_gpu_document_matches_cpu(&mut engine, &one_hidden, 2, "one child hidden");

    let mut all_hidden = grouped_document();
    all_hidden.layers_mut()[1].children[0].visible = false;
    all_hidden.layers_mut()[1].children[1].visible = false;
    assert_gpu_document_matches_cpu(&mut engine, &all_hidden, 2, "all children hidden");
}

#[test]
fn flattened_nested_group_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let width = 3;
    let height = 3;
    let inner_child = Layer::new(
        3,
        "inner",
        Surface::new(width, height, Rgba8::opaque(200, 100, 50)),
    );
    let inner = Layer::group(2, "inner group", width, height, vec![inner_child]);
    let outer = Layer::group(1, "outer group", width, height, vec![inner]);
    // `Layer::group` flattens nested groups one level down (v0.4 rule).
    assert_eq!(outer.children.len(), 1, "nested group is flattened");
    assert!(!outer.children[0].is_group());

    let doc = Document::from_layers(width, height, "nested", vec![outer]).expect("nested group");
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "nested group");
}

#[test]
fn group_between_top_level_layers_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let width = 5;
    let height = 4;
    let background = Layer::new(
        1,
        "Background",
        Surface::new(width, height, Rgba8::opaque(40, 40, 40)),
    );
    let child1 = Layer::new(
        3,
        "child1",
        Surface::new(width, height, Rgba8::opaque(200, 0, 0)),
    );
    let child2 = Layer::new(
        4,
        "child2",
        Surface::new(width, height, Rgba8::opaque(0, 200, 0)),
    );
    let mut group = Layer::group(2, "Group", width, height, vec![child1, child2]);
    group.opacity = 0.8;
    group.blend_mode = BlendMode::Overlay;
    let top = Layer::new(
        5,
        "top",
        Surface::new(width, height, Rgba8::new(255, 255, 0, 90)),
    );
    let doc = Document::from_layers(width, height, "order", vec![background, group, top])
        .expect("group between layers");
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "group between layers");
}

#[test]
fn curves_gpu_matches_cpu_bit_exact() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let specs = [
        // Identity mapping.
        EffectSpec::Curves {
            points: [0, 64, 128, 192, 255],
        },
        // S-curve: darker shadows, brighter highlights.
        EffectSpec::Curves {
            points: [0, 32, 128, 224, 255],
        },
        // Inverted ramp.
        EffectSpec::Curves {
            points: [255, 191, 127, 63, 0],
        },
        // All black / all white.
        EffectSpec::Curves {
            points: [0, 0, 0, 0, 0],
        },
        EffectSpec::Curves {
            points: [255, 255, 255, 255, 255],
        },
        // Flattened mid-tones and a non-monotonic curve (control points are
        // interpolated per segment, so no monotonicity is required).
        EffectSpec::Curves {
            points: [0, 64, 64, 192, 255],
        },
        EffectSpec::Curves {
            points: [10, 240, 50, 200, 100],
        },
        // Endpoints are constant outside the first/last knot.
        EffectSpec::Curves {
            points: [100, 100, 128, 192, 200],
        },
    ];
    // Widths include 256-byte row padding (4 B, 12 B, 52 B, 280 B).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = effect_surface_of(width, height);
        for spec in specs {
            assert_effect_matches_cpu(&mut engine, &surface, &spec, 0);
        }
    }

    // Every possible input byte goes through the LUT exactly once.
    let mut ramp = Surface::new(256, 1, Rgba8::TRANSPARENT);
    for (index, pixel) in ramp.pixels_mut().iter_mut().enumerate() {
        let value = index as u8;
        *pixel = Rgba8::new(value, value, value, index as u8);
    }
    for points in [
        [0, 64, 128, 192, 255],
        [0, 32, 128, 224, 255],
        [255, 191, 127, 63, 0],
        [10, 240, 50, 200, 100],
    ] {
        let spec = EffectSpec::Curves { points };
        assert_effect_matches_cpu(&mut engine, &ramp, &spec, 0);
    }
}

#[test]
fn glow_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let specs = [
        // Identity: radius 0 or intensity 0 (both short-circuit on the CPU too).
        EffectSpec::Glow {
            radius: 0.0,
            intensity: 1.0,
        },
        EffectSpec::Glow {
            radius: 8.0,
            intensity: 0.0,
        },
        // Real glow: different radii/intensities.
        EffectSpec::Glow {
            radius: 1.0,
            intensity: 0.5,
        },
        EffectSpec::Glow {
            radius: 3.0,
            intensity: 1.0,
        },
        EffectSpec::Glow {
            radius: 8.0,
            intensity: 2.0,
        },
        EffectSpec::Glow {
            radius: 64.0,
            intensity: 4.0,
        },
        // Sanitizing: NaN radius -> 0 (identity), infinite/negative intensity
        // saturate/clamp, oversized radius clamps to 64.
        EffectSpec::Glow {
            radius: f32::NAN,
            intensity: f32::NAN,
        },
        EffectSpec::Glow {
            radius: 100.0,
            intensity: -2.0,
        },
        EffectSpec::Glow {
            radius: 5.0,
            intensity: f32::INFINITY,
        },
        EffectSpec::Glow {
            radius: 2.0,
            intensity: 0.25,
        },
    ];
    // Widths include 256-byte row padding (4 B, 12 B, 52 B, 280 B).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let surface = effect_surface_of(width, height);
        for spec in specs {
            // Glow is bit-exact: the f32 blur accumulator plus CPU-style
            // rounding reproduces `vpaint_core::effects::glow` exactly.
            assert_effect_matches_cpu(&mut engine, &surface, &spec, 0);
        }
    }

    // Impulse: a single bright pixel must produce a halo equal to the CPU blur.
    let mut impulse = Surface::new(17, 9, Rgba8::BLACK);
    impulse.set(Point::new(8, 4), Rgba8::new(255, 255, 255, 200));
    for radius in [1.0f32, 3.0, 7.0] {
        let spec = EffectSpec::Glow {
            radius,
            intensity: 1.5,
        };
        assert_effect_matches_cpu(&mut engine, &impulse, &spec, 0);
    }
}

#[test]
fn oil_paint_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    // Flat surfaces: every quadrant has luma variance 0 and the same mean, so
    // the Kuwahara output must stay exactly equal to the input.
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let mut flat = Surface::new(width, height, Rgba8::opaque(40, 120, 200));
        for (index, pixel) in flat.pixels_mut().iter_mut().enumerate() {
            pixel.a = (index * 7) as u8;
        }
        for brush_size in [1u32, 2, 3, 8] {
            let spec = EffectSpec::OilPaint { brush_size };
            assert_effect_matches_cpu(&mut engine, &flat, &spec, 0);
        }
    }

    // Vertical edge: dark left, bright right half.
    let width = 17;
    let height = 9;
    let mut edge = Surface::new(width, height, Rgba8::BLACK);
    for y in 0..height {
        for x in (width / 2)..width {
            edge.set(Point::new(x as i32, y as i32), Rgba8::WHITE);
        }
    }
    // Impulse: one bright pixel on a dark background.
    let mut impulse = Surface::new(width, height, Rgba8::opaque(10, 20, 30));
    impulse.set(Point::new(8, 4), Rgba8::new(255, 240, 200, 128));

    let specs = [
        EffectSpec::OilPaint { brush_size: 0 },
        EffectSpec::OilPaint { brush_size: 1 },
        EffectSpec::OilPaint { brush_size: 2 },
        EffectSpec::OilPaint { brush_size: 3 },
        EffectSpec::OilPaint { brush_size: 4 },
        EffectSpec::OilPaint { brush_size: 5 },
        EffectSpec::OilPaint { brush_size: 6 },
        EffectSpec::OilPaint { brush_size: 8 },
        EffectSpec::OilPaint { brush_size: 9 },
        EffectSpec::OilPaint { brush_size: 1000 },
    ];
    for spec in specs {
        // The CPU clamps the variance >= 0 and both sides use the same f32
        // accumulation order + epsilon tie-break; only unorm rounding remains.
        assert_effect_matches_cpu(&mut engine, &edge, &spec, 1);
        assert_effect_matches_cpu(&mut engine, &impulse, &spec, 1);
    }

    // The shader hardcodes the same tie-break epsilon as the CPU reference;
    // fail loudly if core ever changes it.
    assert_eq!(
        vpaint_core::effects::OIL_PAINT_VARIANCE_EPSILON,
        1e-5,
        "neighborhood.wgsl OIL_PAINT_VARIANCE_EPSILON must be kept in sync with core"
    );

    // Brush-size clamp: 0 maps to 1 and 9+ maps to 8, so those results are
    // identical to the clamped specs.
    let edge_brushes = [0u32, 1, 8, 9, 1000];
    for brush_size in edge_brushes {
        let sanitized = vpaint_core::sanitize_oil_brush_size(brush_size);
        assert!(
            (1..=8).contains(&sanitized),
            "brush_size {brush_size} -> {sanitized}"
        );
    }
}

/// Vertical black/white edge on a `width x height` surface.
fn vertical_edge_surface(width: u32, height: u32) -> Surface {
    let mut surface = Surface::new(width, height, Rgba8::BLACK);
    for y in 0..height as i32 {
        for x in (width as i32 / 2)..width as i32 {
            surface.set(Point::new(x, y), Rgba8::WHITE);
        }
    }
    surface
}

#[test]
fn motion_blur_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    surfaces.push(vertical_edge_surface(17, 9));
    let mut impulse = Surface::new(17, 9, Rgba8::opaque(10, 20, 30));
    impulse.set(Point::new(8, 4), Rgba8::new(255, 240, 200, 128));
    surfaces.push(impulse);

    let distances = [
        0.0f32,
        0.4,
        0.5,
        1.0,
        2.0,
        2.5,
        5.0,
        8.0,
        64.0,
        f32::NAN,
        f32::INFINITY,
        -1.0,
        100.0,
    ];
    let angles = [
        0.0f32,
        30.0,
        45.0,
        90.0,
        135.0,
        180.0,
        -45.0,
        360.0,
        f32::NAN,
        f32::INFINITY,
    ];
    for surface in &surfaces {
        for distance in distances {
            for angle in angles {
                let spec = EffectSpec::MotionBlur { distance, angle };
                assert_effect_matches_cpu(&mut engine, surface, &spec, 0);
            }
        }
    }

    // Identity: distance < 0.5 leaves the surface untouched (d = 0).
    let source = effect_surface_of(13, 7);
    for distance in [0.0f32, 0.25, 0.49] {
        let spec = EffectSpec::MotionBlur {
            distance,
            angle: 45.0,
        };
        let out = engine
            .apply_effect(&source, &spec)
            .expect("GPU motion blur");
        assert_eq!(
            out.pixels(),
            source.pixels(),
            "distance {distance} must be the identity"
        );
    }

    // Reference row: 7x1 with a white impulse at x=3, angle 0, distance 2.
    let mut row = Surface::new(7, 1, Rgba8::BLACK);
    row.set(Point::new(3, 0), Rgba8::WHITE);
    let out = engine
        .apply_effect(
            &row,
            &EffectSpec::MotionBlur {
                distance: 2.0,
                angle: 0.0,
            },
        )
        .expect("GPU motion blur row");
    let expected = [0u8, 51, 51, 51, 51, 51, 0];
    for (index, (pixel, expected_byte)) in out.pixels().iter().zip(expected).enumerate() {
        for channel in [pixel.r, pixel.g, pixel.b] {
            assert!(
                (i16::from(channel) - i16::from(expected_byte)).abs() <= 1,
                "reference x={index}: GPU={channel} expected {expected_byte}"
            );
        }
        assert_eq!(pixel.a, 255);
    }

    // Reference diagonal: 5x5 impulse at (2,2), angle 45, distance 2.
    let mut diagonal = Surface::new(5, 5, Rgba8::BLACK);
    diagonal.set(Point::new(2, 2), Rgba8::WHITE);
    let out = engine
        .apply_effect(
            &diagonal,
            &EffectSpec::MotionBlur {
                distance: 2.0,
                angle: 45.0,
            },
        )
        .expect("GPU motion blur diagonal");
    let centre = out.get(Point::new(2, 2)).expect("centre pixel");
    let diagonal_pixel = out.get(Point::new(3, 3)).expect("diagonal pixel");
    for channel in [centre.r, centre.g, centre.b] {
        assert!(
            (i16::from(channel) - 51).abs() <= 1,
            "center 51, was {channel}"
        );
    }
    for channel in [diagonal_pixel.r, diagonal_pixel.g, diagonal_pixel.b] {
        assert!(
            (i16::from(channel) - 102).abs() <= 1,
            "Diagonale 102, war {channel}"
        );
    }
}

#[test]
fn pencil_sketch_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    surfaces.push(vertical_edge_surface(17, 9));
    let mut impulse = Surface::new(17, 9, Rgba8::opaque(10, 20, 30));
    impulse.set(Point::new(8, 4), Rgba8::new(255, 240, 200, 128));
    surfaces.push(impulse);

    for surface in &surfaces {
        for strength in [
            0.0f32,
            0.25,
            0.5,
            1.0,
            2.0,
            4.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            5.0,
        ] {
            let spec = EffectSpec::PencilSketch { strength };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 0);
        }
    }

    // Flat surfaces have zero Sobel magnitude -> pure white paper.
    for (width, height) in [(1u32, 1u32), (9, 4)] {
        let mut flat = Surface::new(width, height, Rgba8::opaque(40, 120, 200));
        for (index, pixel) in flat.pixels_mut().iter_mut().enumerate() {
            pixel.a = (index * 13) as u8;
        }
        let out = engine
            .apply_effect(&flat, &EffectSpec::PencilSketch { strength: 2.0 })
            .expect("GPU pencil sketch");
        for (index, pixel) in out.pixels().iter().enumerate() {
            assert_eq!(
                (pixel.r, pixel.g, pixel.b),
                (255, 255, 255),
                "flat image pixel {index} must be white"
            );
            assert_eq!(pixel.a, flat.pixels()[index].a, "Alpha Pixel {index}");
        }
    }

    // strength 0 is never an identity for PencilSketch, but the edge term is 0
    // so the result is pure white.
    let edge = vertical_edge_surface(8, 4);
    let out = engine
        .apply_effect(&edge, &EffectSpec::PencilSketch { strength: 0.0 })
        .expect("GPU pencil sketch strength 0");
    assert!(
        out.pixels()
            .iter()
            .all(|p| (p.r, p.g, p.b) == (255, 255, 255))
    );
}

#[test]
fn hue_saturation_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    // Padding sizes plus solid primaries/greys.
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    for color in [
        Rgba8::opaque(255, 0, 0),
        Rgba8::opaque(0, 255, 0),
        Rgba8::opaque(0, 0, 255),
        Rgba8::opaque(0, 255, 255),
        Rgba8::opaque(255, 0, 255),
        Rgba8::opaque(255, 255, 0),
        Rgba8::opaque(128, 128, 128),
        Rgba8::opaque(0, 0, 0),
        Rgba8::opaque(255, 255, 255),
        Rgba8::opaque(37, 200, 90),
    ] {
        let mut surface = Surface::new(5, 4, color);
        for (index, pixel) in surface.pixels_mut().iter_mut().enumerate() {
            pixel.a = (index * 29) as u8;
        }
        surfaces.push(surface);
    }

    let hue_values = [
        0.0f32,
        -60.0,
        60.0,
        -120.0,
        120.0,
        180.0,
        -180.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -500.0,
        500.0,
    ];
    let saturation_values = [0.0f32, -1.0, -0.5, 0.5, 1.0, f32::NAN, f32::INFINITY];
    let lightness_values = [0.0f32, -1.0, -0.5, 0.5, 1.0, f32::NAN, f32::NEG_INFINITY];
    let mut specs = Vec::new();
    for hue in hue_values {
        specs.push(EffectSpec::HueSaturation {
            hue,
            saturation: 0.0,
            lightness: 0.0,
        });
    }
    for saturation in saturation_values {
        specs.push(EffectSpec::HueSaturation {
            hue: 0.0,
            saturation,
            lightness: 0.0,
        });
    }
    for lightness in lightness_values {
        specs.push(EffectSpec::HueSaturation {
            hue: 0.0,
            saturation: 0.0,
            lightness,
        });
    }
    for (hue, saturation, lightness) in [
        (120.0f32, 0.5f32, -0.25f32),
        (-120.0, -0.5, 0.25),
        (60.0, 1.0, 1.0),
        (-180.0, 0.0, -1.0),
        (0.0, -1.0, 0.5),
    ] {
        specs.push(EffectSpec::HueSaturation {
            hue,
            saturation,
            lightness,
        });
    }

    for surface in &surfaces {
        for spec in &specs {
            // HSL round-trips are f32; only the final unorm rounding remains.
            assert_effect_matches_cpu(&mut engine, surface, spec, 1);
        }
    }

    // Identity: all three zero (CPU returns a byte-exact clone).
    let identity = effect_surface_of(13, 7);
    let out = engine
        .apply_effect(
            &identity,
            &EffectSpec::HueSaturation {
                hue: 0.0,
                saturation: 0.0,
                lightness: 0.0,
            },
        )
        .expect("GPU hue/saturation identity");
    assert_eq!(
        out.pixels(),
        identity.pixels(),
        "all zeros must be identity"
    );

    // Reference colours from the contract.
    let mut red = Surface::new(1, 1, Rgba8::opaque(255, 0, 0));
    red.set(Point::new(0, 0), Rgba8::new(255, 0, 0, 200));
    let cases: &[(EffectSpec, (u8, u8, u8))] = &[
        (
            EffectSpec::HueSaturation {
                hue: 120.0,
                saturation: 0.0,
                lightness: 0.0,
            },
            (0, 255, 0),
        ),
        // hue is clamped to [-180, 180], so +240 behaves like +180 -> cyan.
        (
            EffectSpec::HueSaturation {
                hue: 240.0,
                saturation: 0.0,
                lightness: 0.0,
            },
            (0, 255, 255),
        ),
        (
            EffectSpec::HueSaturation {
                hue: 0.0,
                saturation: -1.0,
                lightness: 0.0,
            },
            (128, 128, 128),
        ),
        (
            EffectSpec::HueSaturation {
                hue: 0.0,
                saturation: 0.0,
                lightness: 0.5,
            },
            (255, 255, 255),
        ),
    ];
    for (spec, expected) in cases {
        let out = engine.apply_effect(&red, spec).expect("GPU hue/saturation");
        let pixel = out.pixels()[0];
        for (channel, expected_byte) in [
            (pixel.r, expected.0),
            (pixel.g, expected.1),
            (pixel.b, expected.2),
        ] {
            assert!(
                (i16::from(channel) - i16::from(expected_byte)).abs() <= 1,
                "reference {spec:?}: GPU={:?} expected {expected:?}",
                pixel.to_array()
            );
        }
        assert_eq!(pixel.a, 200, "alpha must be preserved");
    }

    // Blue + 120 degrees wraps to red.
    let blue = Surface::new(1, 1, Rgba8::opaque(0, 0, 255));
    let out = engine
        .apply_effect(
            &blue,
            &EffectSpec::HueSaturation {
                hue: 120.0,
                saturation: 0.0,
                lightness: 0.0,
            },
        )
        .expect("GPU hue/saturation wrap");
    let pixel = out.pixels()[0];
    assert!(
        pixel.r >= 254 && pixel.g <= 1 && pixel.b <= 1,
        "Blau+120 -> Rot, war {:?}",
        pixel.to_array()
    );

    // Grey + hue stays grey, grey + saturation gets a red cast (contract formula).
    let grey = Surface::new(1, 1, Rgba8::opaque(128, 128, 128));
    let out = engine
        .apply_effect(
            &grey,
            &EffectSpec::HueSaturation {
                hue: 180.0,
                saturation: 0.0,
                lightness: 0.0,
            },
        )
        .expect("GPU hue on grey");
    let pixel = out.pixels()[0];
    assert!(
        (i16::from(pixel.r) - 128).abs() <= 1
            && (i16::from(pixel.g) - 128).abs() <= 1
            && (i16::from(pixel.b) - 128).abs() <= 1,
        "gray + hue stays gray, was {:?}",
        pixel.to_array()
    );
    let out = engine
        .apply_effect(
            &grey,
            &EffectSpec::HueSaturation {
                hue: 0.0,
                saturation: 0.5,
                lightness: 0.0,
            },
        )
        .expect("GPU saturation on grey");
    let pixel = out.pixels()[0];
    assert!(
        pixel.r > pixel.g && (i16::from(pixel.g) - i16::from(pixel.b)).abs() <= 1,
        "gray + saturation -> red cast, was {:?}",
        pixel.to_array()
    );
}

/// Deterministic multi-colour surface for the layer-cache tests.
fn cached_layer_surface(width: u32, height: u32, seed: u8) -> Surface {
    let mut surface = Surface::new(width, height, Rgba8::TRANSPARENT);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let value = (x * 17 + y * 23 + i32::from(seed) * 41) % 256;
            surface.set(
                Point::new(x, y),
                Rgba8::new(
                    value as u8,
                    (255 - value) as u8,
                    ((x * 7 + y * 11) % 256) as u8,
                    ((x * 13 + y * 19 + 64) % 256) as u8,
                ),
            );
        }
    }
    surface
}

fn cached_document(width: u32, height: u32, layer_count: u8) -> Document {
    let mut doc = Document::new(width, height);
    doc.active_layer_mut().surface = cached_layer_surface(width, height, 1);
    for index in 1..layer_count {
        let layer = doc.add_layer(format!("Layer {index}"));
        doc.layers_mut()[layer].surface = cached_layer_surface(width, height, index + 1);
        doc.layers_mut()[layer].opacity = 0.8;
        doc.layers_mut()[layer].blend_mode = BlendMode::Normal;
    }
    doc
}

#[test]
fn layer_cache_skips_unchanged_uploads() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let doc = cached_document(16, 12, 2);

    engine.composite(&doc);
    assert_eq!(
        engine.last_layer_uploads(),
        2,
        "first Composite loads 2 Layer"
    );
    assert_eq!(engine.cached_layer_count(), 2);
    let first = engine.read_display_rgba();

    engine.composite(&doc);
    assert_eq!(
        engine.last_layer_uploads(),
        0,
        "an identical composite must not upload anything"
    );
    assert_eq!(engine.cached_layer_count(), 2);
    let second = engine.read_display_rgba();
    assert_eq!(first, second, "rendering must stay bit-identical");
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "Cache-Treffer");
}

#[test]
fn layer_cache_uploads_only_changed_layers() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut doc = cached_document(16, 12, 2);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 2);

    // Change exactly one pixel of layer 0 -> one upload.
    assert!(
        doc.layers_mut()[0]
            .surface
            .set(Point::new(3, 4), Rgba8::opaque(255, 0, 255))
    );
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1, "only one layer changed");
    assert_eq!(engine.cached_layer_count(), 2);
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "one layer changed");

    // Change both layers -> two uploads.
    assert!(
        doc.layers_mut()[0]
            .surface
            .set(Point::new(0, 0), Rgba8::opaque(1, 2, 3))
    );
    assert!(
        doc.layers_mut()[1]
            .surface
            .set(Point::new(15, 11), Rgba8::opaque(4, 5, 6))
    );
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 2);
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "both layers changed");
}

#[test]
fn layer_cache_prunes_removed_and_caches_added_layers() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut doc = cached_document(8, 6, 2);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 2);
    assert_eq!(engine.cached_layer_count(), 2);

    // Add a layer -> exactly the new layer is uploaded.
    let added = doc.add_layer("New");
    doc.layers_mut()[added].surface = cached_layer_surface(8, 6, 7);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_eq!(engine.cached_layer_count(), 3);
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "Layer added");

    // Remove a layer -> no upload, the removed id is pruned from the cache.
    assert!(doc.remove_layer(1));
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);
    assert_eq!(engine.cached_layer_count(), 2, "a removed layer is pruned");
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "Layer removed");

    // Hidden layers stay cached, so toggling visibility does not re-upload.
    doc.layers_mut()[0].visible = false;
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);
    assert_eq!(
        engine.cached_layer_count(),
        2,
        "a hidden layer stays in the cache"
    );
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "layer hidden");
    doc.layers_mut()[0].visible = true;
    engine.composite(&doc);
    assert_eq!(
        engine.last_layer_uploads(),
        0,
        "show again without an upload"
    );
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "layer visible again");
}

#[test]
fn layer_cache_clears_on_size_change() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut doc = cached_document(8, 6, 2);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 2);
    assert_eq!(engine.cached_layer_count(), 2);

    doc.resize_canvas(11, 9, Point::new(0, 0));
    engine.composite(&doc);
    assert_eq!(
        engine.last_layer_uploads(),
        2,
        "a size change must clear the cache"
    );
    assert_eq!(engine.cached_layer_count(), 2);
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "size change");

    // Shrink back: cache is cleared again, rendering still correct.
    doc.resize_canvas(4, 3, Point::new(0, 0));
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 2);
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "shrink");
}

#[test]
fn layer_cache_reuses_composited_group_textures() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let doc = grouped_document();
    engine.composite(&doc);
    assert_eq!(
        engine.last_layer_uploads(),
        2,
        "Background + synthetischer Gruppen-Layer"
    );
    assert_eq!(engine.cached_layer_count(), 2, "background + group");

    // `render_layers()` recomposites the group on the CPU each call, but the
    // bytes are unchanged, so the GPU texture is reused.
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);
    assert_eq!(engine.cached_layer_count(), 2);
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "group cache");

    // Changing a child invalidates only the synthetic group layer.
    let mut changed = doc.clone();
    changed.layers_mut()[1].children[0].surface =
        cached_layer_surface(changed.width(), changed.height(), 9);
    engine.composite(&changed);
    assert_eq!(engine.last_layer_uploads(), 1);
}

#[test]
fn layer_cache_performance_evidence() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // (size, layers, frames)
    for (size, layers, frames) in [(128u32, 4u8, 30u32), (512, 3, 10)] {
        let mut doc = cached_document(size, size, layers);
        // Warm up (textures, pipelines, caches).
        engine.composite(&doc);

        let start = std::time::Instant::now();
        for _ in 0..frames {
            engine.composite(&doc);
            assert_eq!(engine.last_layer_uploads(), 0);
        }
        let unchanged = start.elapsed();

        let start = std::time::Instant::now();
        for frame in 0..frames {
            // Touch exactly one pixel per frame -> one forced upload per frame.
            doc.layers_mut()[0].surface.set(
                Point::new((frame % size) as i32, 0),
                Rgba8::opaque((frame * 7) as u8, 1, 2),
            );
            engine.composite(&doc);
            assert_eq!(engine.last_layer_uploads(), 1);
        }
        let changed = start.elapsed();

        let upload_bytes = u64::from(size) * u64::from(size) * 4;
        eprintln!(
            "PERF layer cache: {}x{} {} layers, {} frames: unchanged={:?} ({:.1} us/frame), 1-upload({} MiB/frame)={:?} ({:.1} us/frame)",
            size,
            size,
            layers,
            frames,
            unchanged,
            unchanged.as_secs_f64() * 1e6 / f64::from(frames),
            upload_bytes / (1024 * 1024),
            changed,
            changed.as_secs_f64() * 1e6 / f64::from(frames),
        );
    }
}

#[test]
fn layer_cache_performance_all_layers_changed() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    const SIZE: u32 = 256;
    const LAYERS: u8 = 16;
    const FRAMES: u32 = 15;
    let mut doc = cached_document(SIZE, SIZE, LAYERS);
    engine.composite(&doc);

    let start = std::time::Instant::now();
    for _ in 0..FRAMES {
        engine.composite(&doc);
        assert_eq!(engine.last_layer_uploads(), 0);
    }
    let unchanged = start.elapsed();

    let start = std::time::Instant::now();
    for frame in 0..FRAMES {
        for index in 0..LAYERS as usize {
            doc.layers_mut()[index].surface.set(
                Point::new((frame % SIZE) as i32, index as i32),
                Rgba8::opaque((frame * 7) as u8, index as u8, 3),
            );
        }
        engine.composite(&doc);
        assert_eq!(engine.last_layer_uploads(), LAYERS as usize);
    }
    let all_changed = start.elapsed();

    let bytes_per_frame = u64::from(SIZE) * u64::from(SIZE) * 4 * u64::from(LAYERS);
    eprintln!(
        "PERF layer cache all-changed: {}x{} {} layers, {} frames: unchanged={:?} ({:.1} us/frame, 0 uploads), all-changed={:?} ({:.1} us/frame, {} uploads = {} KiB/frame)",
        SIZE,
        SIZE,
        LAYERS,
        FRAMES,
        unchanged,
        unchanged.as_secs_f64() * 1e6 / f64::from(FRAMES),
        all_changed,
        all_changed.as_secs_f64() * 1e6 / f64::from(FRAMES),
        LAYERS,
        bytes_per_frame / 1024,
    );
}

/// Paints a deterministic colour gradient inside `rect` on `layer_index`.
fn paint_rect(doc: &mut Document, layer_index: usize, rect: Rect, seed: u8) {
    let width = doc.width() as i32;
    let height = doc.height() as i32;
    for y in rect.y..(rect.y + rect.height as i32) {
        for x in rect.x..(rect.x + rect.width as i32) {
            if x < 0 || y < 0 || x >= width || y >= height {
                continue;
            }
            let value = ((x * 13 + y * 29 + i32::from(seed) * 7) % 256) as u8;
            doc.layers_mut()[layer_index].surface.set(
                Point::new(x, y),
                Rgba8::new(value, 255 - value, value / 2, 200),
            );
        }
    }
}

#[test]
fn partial_upload_matches_full_rendering_and_reports_bytes() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let Some(mut reference) = headless_engine() else {
        return;
    };
    let mut doc = cached_document(32, 24, 2);
    let width = doc.width();
    let height = doc.height();
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 2);
    assert_eq!(
        engine.last_upload_bytes(),
        2 * width as usize * height as usize * 4
    );

    // Modify only a rect of layer 0 and upload that rect.
    let rect = Rect::new(4, 3, 10, 8);
    paint_rect(&mut doc, 0, rect, 5);
    let layer_id = doc.layers()[0].id;
    engine.composite_with_partial(&doc, Some(PartialUpload { layer_id, rect }));
    assert_eq!(engine.last_layer_uploads(), 1, "only one layer upload");
    assert_eq!(
        engine.last_upload_bytes(),
        rect.width as usize * rect.height as usize * 4,
        "only the rect bytes"
    );

    // Rendering must be bit-identical to a full upload of the same document.
    reference.composite(&doc);
    let partial_pixels = engine.read_display_rgba();
    assert_eq!(
        partial_pixels,
        reference.read_display_rgba(),
        "partial upload must render bit-identical to a full upload"
    );
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "Partial vs CPU");

    // The cache signature was updated, so the next unchanged frame is free.
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);
    assert_eq!(engine.last_upload_bytes(), 0);
    engine.composite_with_partial(&doc, Some(PartialUpload { layer_id, rect }));
    assert_eq!(
        engine.last_upload_bytes(),
        rect.width as usize * rect.height as usize * 4
    );
}

#[test]
fn partial_upload_handles_every_corner_and_clipping() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut doc = cached_document(32, 24, 2);
    let width = doc.width() as i32;
    let height = doc.height() as i32;
    engine.composite(&doc);
    let layer_id = doc.layers()[0].id;

    let corners = [
        Rect::new(0, 0, 3, 2),
        Rect::new(width - 3, 0, 3, 2),
        Rect::new(0, height - 2, 3, 2),
        Rect::new(width - 3, height - 2, 3, 2),
    ];
    for (index, rect) in corners.into_iter().enumerate() {
        paint_rect(&mut doc, 0, rect, (index + 1) as u8);
        engine.composite_with_partial(&doc, Some(PartialUpload { layer_id, rect }));
        assert_eq!(engine.last_layer_uploads(), 1);
        assert_eq!(
            engine.last_upload_bytes(),
            rect.width as usize * rect.height as usize * 4,
            "corner {index}"
        );
        assert_gpu_document_matches_cpu(
            &mut engine,
            &doc,
            2,
            &format!("corner {index} after partial"),
        );
    }

    // Rect partially outside the surface: clipped to (0,0)-(3,4).
    let out_of_bounds = Rect::new(-5, -3, 9, 8);
    paint_rect(&mut doc, 0, Rect::new(0, 0, 4, 5), 9);
    engine.composite_with_partial(
        &doc,
        Some(PartialUpload {
            layer_id,
            rect: out_of_bounds,
        }),
    );
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_eq!(
        engine.last_upload_bytes(),
        4 * 5 * 4,
        "OOB rect is clipped to (0,0,4,5)"
    );
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "OOB rect clipped");
}

#[test]
fn partial_upload_falls_back_to_full_upload() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut doc = cached_document(16, 12, 2);
    let width = doc.width() as usize;
    let height = doc.height() as usize;
    let full_bytes = 2 * width * height * 4;
    engine.composite(&doc);
    assert_eq!(engine.last_upload_bytes(), full_bytes);
    let layer_id = doc.layers()[0].id;

    // Empty rect -> full upload of the changed layer.
    paint_rect(&mut doc, 0, Rect::new(1, 1, 3, 3), 11);
    engine.composite_with_partial(
        &doc,
        Some(PartialUpload {
            layer_id,
            rect: Rect::new(0, 0, 0, 0),
        }),
    );
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_eq!(engine.last_upload_bytes(), width * height * 4);
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "empty rect -> full");

    // Rect fully outside the surface -> full upload.
    paint_rect(&mut doc, 0, Rect::new(2, 2, 3, 3), 12);
    engine.composite_with_partial(
        &doc,
        Some(PartialUpload {
            layer_id,
            rect: Rect::new(100, 100, 4, 4),
        }),
    );
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_eq!(engine.last_upload_bytes(), width * height * 4);
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "OOB komplett -> Full");

    // Unknown layer id -> full upload.
    paint_rect(&mut doc, 0, Rect::new(0, 0, 2, 2), 13);
    engine.composite_with_partial(
        &doc,
        Some(PartialUpload {
            layer_id: 999_999,
            rect: Rect::new(0, 0, 2, 2),
        }),
    );
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_eq!(engine.last_upload_bytes(), width * height * 4);
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "unknown ID -> full");

    // Group id -> full upload (groups have synthetic textures).
    let mut grouped = grouped_document();
    engine.composite(&grouped);
    let group_id = grouped.layers()[1].id;
    assert!(grouped.layers()[1].is_group());
    let group_surface = cached_layer_surface(grouped.width(), grouped.height(), 21);
    grouped.layers_mut()[1].children[0].surface = group_surface;
    engine.composite_with_partial(
        &grouped,
        Some(PartialUpload {
            layer_id: group_id,
            rect: Rect::new(0, 0, 2, 2),
        }),
    );
    assert_eq!(engine.last_layer_uploads(), 1, "group -> full upload");
    assert_eq!(
        engine.last_upload_bytes(),
        grouped.width() as usize * grouped.height() as usize * 4,
        "group full upload (only the synthetic group changes)"
    );
    assert_gpu_document_matches_cpu(&mut engine, &grouped, 2, "group -> full");
}

#[test]
fn partial_upload_falls_back_after_size_change() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut doc = cached_document(16, 12, 2);
    engine.composite(&doc);
    let layer_id = doc.layers()[0].id;

    doc.resize_canvas(20, 14, Point::new(0, 0));
    let rect = Rect::new(0, 0, 4, 4);
    paint_rect(&mut doc, 0, rect, 7);
    engine.composite_with_partial(&doc, Some(PartialUpload { layer_id, rect }));
    assert_eq!(
        engine.last_layer_uploads(),
        2,
        "size change: cache cleared, both layers new"
    );
    assert_eq!(
        engine.last_upload_bytes(),
        2 * 20 * 14 * 4,
        "size change forces full upload of all layers"
    );
    assert_gpu_document_matches_cpu(&mut engine, &doc, 2, "size change + partial");
}

#[test]
fn partial_upload_byte_savings_evidence() {
    let Some(mut partial_engine) = headless_engine() else {
        return;
    };
    let Some(mut full_engine) = headless_engine() else {
        return;
    };
    const SIZE: u32 = 512;
    const FRAMES: u32 = 10;
    let dirty = Rect::new(100, 80, 8, 8);
    let mut partial_doc = cached_document(SIZE, SIZE, 3);
    let mut full_doc = cached_document(SIZE, SIZE, 3);
    partial_engine.composite(&partial_doc);
    full_engine.composite(&full_doc);
    let layer_id = partial_doc.layers()[0].id;

    let start = std::time::Instant::now();
    for frame in 0..FRAMES {
        // One changed pixel inside the dirty rect + partial upload.
        partial_doc.layers_mut()[0].surface.set(
            Point::new(dirty.x + (frame % dirty.width) as i32, dirty.y),
            Rgba8::opaque((frame * 7) as u8, 3, 4),
        );
        partial_engine.composite_with_partial(
            &partial_doc,
            Some(PartialUpload {
                layer_id,
                rect: dirty,
            }),
        );
        assert_eq!(partial_engine.last_layer_uploads(), 1);
        assert_eq!(
            partial_engine.last_upload_bytes(),
            dirty.width as usize * dirty.height as usize * 4
        );
    }
    let partial_time = start.elapsed();

    let start = std::time::Instant::now();
    for frame in 0..FRAMES {
        full_doc.layers_mut()[0].surface.set(
            Point::new(dirty.x + (frame % dirty.width) as i32, dirty.y),
            Rgba8::opaque((frame * 7) as u8, 3, 4),
        );
        full_engine.composite(&full_doc);
        assert_eq!(full_engine.last_layer_uploads(), 1);
        assert_eq!(
            full_engine.last_upload_bytes(),
            SIZE as usize * SIZE as usize * 4
        );
    }
    let full_time = start.elapsed();

    eprintln!(
        "PERF dirty-rect: {}x{} 3 layers, {} frames: partial {}x{} = {} B/frame ({:?}), full layer = {} B/frame ({:?}) -> {:.1}x fewer upload bytes",
        SIZE,
        SIZE,
        FRAMES,
        dirty.width,
        dirty.height,
        dirty.width as u64 * dirty.height as u64 * 4,
        partial_time,
        SIZE as u64 * SIZE as u64 * 4,
        full_time,
        (SIZE as f64 * SIZE as f64) / (dirty.width as f64 * dirty.height as f64),
    );
}

/// Document with palette edge values (0/1/127/128/200/254/255) in every layer,
/// used to exercise the blend-mode boundaries on arbitrary canvas sizes.
fn boundary_blend_document(width: u32, height: u32, mode: BlendMode) -> Document {
    const PALETTE: [u8; 7] = [0, 1, 127, 128, 200, 254, 255];
    const ALPHA: [u8; 4] = [0, 64, 128, 255];
    let mut doc = Document::new(width, height);
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let index = (x as usize * 3 + y as usize * 5) % PALETTE.len();
            doc.layers_mut()[0].surface.set(
                Point::new(x, y),
                Rgba8::new(
                    PALETTE[index],
                    PALETTE[(index + 2) % PALETTE.len()],
                    PALETTE[(index + 4) % PALETTE.len()],
                    ALPHA[(x as usize + y as usize) % ALPHA.len()],
                ),
            );
        }
    }
    doc.layers_mut()[0].opacity = 0.85;

    let middle = doc.add_layer("Middle");
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let index = (x as usize + y as usize * 2) % PALETTE.len();
            doc.layers_mut()[middle].surface.set(
                Point::new(x, y),
                Rgba8::new(
                    PALETTE[(index + 1) % PALETTE.len()],
                    PALETTE[(index + 3) % PALETTE.len()],
                    PALETTE[(index + 6) % PALETTE.len()],
                    ALPHA[(x as usize * 2 + y as usize + 1) % ALPHA.len()],
                ),
            );
        }
    }
    doc.layers_mut()[middle].blend_mode = mode;
    doc.layers_mut()[middle].opacity = 0.6;

    let top = doc.add_layer("Top");
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            let index = (x as usize * 2 + y as usize) % PALETTE.len();
            doc.layers_mut()[top].surface.set(
                Point::new(x, y),
                Rgba8::new(
                    PALETTE[index],
                    PALETTE[(index + 5) % PALETTE.len()],
                    PALETTE[(index + 2) % PALETTE.len()],
                    ALPHA[(x as usize + y as usize * 3 + 2) % ALPHA.len()],
                ),
            );
        }
    }
    doc.layers_mut()[top].opacity = 0.5;
    doc
}

#[test]
fn all_fourteen_blend_modes_boundaries_and_padding_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // Widths include 256-byte row padding (4 B, 12 B, 52 B, 280 B).
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        for mode in BlendMode::ALL {
            let doc = boundary_blend_document(width, height, mode);
            engine.composite(&doc);
            assert_matches_cpu(&engine, &doc, 2, &format!("{mode:?} {width}x{height}"));
            // Alpha is byte-identical: both sides use the same f32 out.a
            // formula and per-layer unorm rounding.
            let gpu = engine.read_display_rgba();
            let cpu = doc.composite();
            for index in (3..gpu.len()).step_by(4) {
                assert_eq!(
                    gpu[index],
                    cpu.as_bytes()[index],
                    "{mode:?} {width}x{height}: Alpha Pixel {}",
                    index / 4
                );
            }
        }
    }
}

#[test]
fn color_tone_effects_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    // Padding sizes plus an alpha-palette surface.
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    let mut alpha_surface = Surface::new(9, 4, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(alpha_surface);

    let mut specs = Vec::new();
    for amount in [
        -5.0f32,
        -2.5,
        -1.0,
        0.0,
        1.0,
        2.5,
        5.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        10.0,
        -10.0,
    ] {
        specs.push(EffectSpec::Exposure { amount });
    }
    for (temperature, tint) in [
        (1.0f32, 1.0f32),
        (-1.0, -1.0),
        (1.0, -1.0),
        (-0.5, 0.5),
        (f32::NAN, f32::INFINITY),
        (-2.0, 2.0),
        (0.0, 0.0),
        (0.25, -0.75),
    ] {
        specs.push(EffectSpec::TemperatureTint { temperature, tint });
    }
    for amount in [
        0.0f32,
        0.25,
        0.5,
        1.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        2.0,
    ] {
        specs.push(EffectSpec::Desaturate { amount });
    }
    specs.push(EffectSpec::InvertAlpha);

    for surface in &surfaces {
        for spec in &specs {
            let gpu = engine
                .apply_effect(surface, spec)
                .unwrap_or_else(|error| panic!("GPU effect {spec:?} failed: {error}"));
            let cpu = vpaint_core::apply_effect(surface, spec);
            assert_eq!(
                (gpu.width(), gpu.height()),
                (surface.width(), surface.height()),
                "{spec:?}: Dimensionen"
            );
            for (index, (gpu_pixel, cpu_pixel)) in gpu.pixels().iter().zip(cpu.pixels()).enumerate()
            {
                let gpu_channels = gpu_pixel.to_array();
                let cpu_channels = cpu_pixel.to_array();
                for channel in 0..4 {
                    let difference =
                        (i16::from(gpu_channels[channel]) - i16::from(cpu_channels[channel])).abs();
                    assert!(
                        difference <= 2,
                        "{spec:?}: pixel {index} channel {channel} GPU={gpu_channels:?} \
                         CPU={cpu_channels:?} difference={difference}"
                    );
                }
                match spec {
                    EffectSpec::InvertAlpha => assert_eq!(
                        gpu_pixel.a,
                        255 - surface.pixels()[index].a,
                        "InvertAlpha: Alpha Pixel {index}"
                    ),
                    _ => assert_eq!(
                        gpu_pixel.a,
                        surface.pixels()[index].a,
                        "{spec:?}: alpha must stay byte-identical"
                    ),
                }
            }
            if matches!(spec, EffectSpec::InvertAlpha) {
                for (index, (gpu_pixel, input_pixel)) in
                    gpu.pixels().iter().zip(surface.pixels()).enumerate()
                {
                    assert_eq!(
                        (gpu_pixel.r, gpu_pixel.g, gpu_pixel.b),
                        (input_pixel.r, input_pixel.g, input_pixel.b),
                        "InvertAlpha: RGB Pixel {index} veraendert"
                    );
                }
            }
        }
    }

    // Reference values from the contract / core-dev.
    fn reference(engine: &mut GpuEngine, surface: &Surface, spec: &EffectSpec) -> [u8; 4] {
        engine
            .apply_effect(surface, spec)
            .expect("GPU effect")
            .pixels()[0]
            .to_array()
    }
    let base = Surface::new(1, 1, Rgba8::new(100, 200, 50, 77));
    for (amount, expected) in [
        (1.0f32, [200u8, 255, 100, 77]),
        (-1.0, [50, 100, 25, 77]),
        (-5.0, [3, 6, 2, 77]),
    ] {
        let result = reference(&mut engine, &base, &EffectSpec::Exposure { amount });
        for (channel, expected_byte) in result.iter().zip(expected) {
            assert!(
                (i16::from(*channel) - i16::from(expected_byte)).abs() <= 1,
                "Exposure {amount}: GPU={result:?} expected {expected:?}"
            );
        }
    }
    let temperature = Surface::new(1, 1, Rgba8::new(100, 128, 200, 255));
    for (temp, tint, expected) in [
        (1.0f32, 0.0f32, [130u8, 128, 140, 255]),
        (-1.0, 0.0, [70, 128, 255, 255]),
        (0.0, 1.0, [100, 166, 200, 255]),
    ] {
        let result = reference(
            &mut engine,
            &temperature,
            &EffectSpec::TemperatureTint {
                temperature: temp,
                tint,
            },
        );
        for (channel, expected_byte) in result.iter().zip(expected) {
            assert!(
                (i16::from(*channel) - i16::from(expected_byte)).abs() <= 1,
                "TemperatureTint({temp},{tint}): GPU={result:?} expected {expected:?}"
            );
        }
    }
    let desaturate = Surface::new(1, 1, Rgba8::new(200, 100, 50, 255));
    for (amount, expected) in [(0.5f32, [162u8, 112, 87, 255]), (1.0, [124, 124, 124, 255])] {
        let result = reference(&mut engine, &desaturate, &EffectSpec::Desaturate { amount });
        for (channel, expected_byte) in result.iter().zip(expected) {
            assert!(
                (i16::from(*channel) - i16::from(expected_byte)).abs() <= 1,
                "Desaturate {amount}: GPU={result:?} expected {expected:?}"
            );
        }
    }
    let alpha = Surface::new(1, 1, Rgba8::new(10, 20, 30, 128));
    let result = reference(&mut engine, &alpha, &EffectSpec::InvertAlpha);
    assert_eq!(result, [10, 20, 30, 127], "InvertAlpha 128 -> 127");
    let alpha = Surface::new(1, 1, Rgba8::new(10, 20, 30, 0));
    let result = reference(&mut engine, &alpha, &EffectSpec::InvertAlpha);
    assert_eq!(result, [10, 20, 30, 255], "InvertAlpha 0 -> 255");
    let alpha = Surface::new(1, 1, Rgba8::new(10, 20, 30, 255));
    let result = reference(&mut engine, &alpha, &EffectSpec::InvertAlpha);
    assert_eq!(result, [10, 20, 30, 0], "InvertAlpha 255 -> 0");
}

#[test]
fn auto_level_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    // Gradient/padding sizes: every channel has a real span.
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push((
            format!("Gradient {width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    // Flat surface: every channel has span 0 and must stay unchanged.
    surfaces.push((
        "Flat".to_string(),
        Surface::new(9, 4, Rgba8::opaque(128, 128, 128)),
    ));
    // Grey gradient: identical stats in all three channels.
    let mut grey = Surface::new(16, 5, Rgba8::TRANSPARENT);
    for y in 0..5i32 {
        for x in 0..16i32 {
            let value = (x * 16) as u8;
            grey.set(
                Point::new(x, y),
                Rgba8::new(value, value, value, (x * 13) as u8),
            );
        }
    }
    surfaces.push(("Grey gradient".to_string(), grey));
    // One constant channel (R), two varying channels (G, B).
    let mut partial = Surface::new(11, 3, Rgba8::TRANSPARENT);
    for y in 0..3i32 {
        for x in 0..11i32 {
            partial.set(
                Point::new(x, y),
                Rgba8::new(
                    200,
                    (x * 23) as u8,
                    (50 + x * 9) as u8,
                    (x * 31 + y * 7) as u8,
                ),
            );
        }
    }
    surfaces.push(("Constant R".to_string(), partial.clone()));
    // Very low contrast: one channel spans 100..=101, the others are flat.
    let mut low = Surface::new(8, 2, Rgba8::opaque(110, 120, 130));
    for x in 0..8i32 {
        low.set(
            Point::new(x, 0),
            Rgba8::new(if x % 2 == 0 { 100 } else { 101 }, 120, 130, (x * 3) as u8),
        );
    }
    surfaces.push(("Low contrast".to_string(), low));

    for (name, surface) in &surfaces {
        let gpu = engine
            .apply_effect(surface, &EffectSpec::AutoLevel)
            .unwrap_or_else(|error| panic!("GPU AutoLevel {name} failed: {error}"));
        let cpu = vpaint_core::apply_effect(surface, &EffectSpec::AutoLevel);
        assert_eq!(
            (gpu.width(), gpu.height()),
            (surface.width(), surface.height()),
            "{name}: Dimensionen"
        );
        for (index, (gpu_pixel, cpu_pixel)) in gpu.pixels().iter().zip(cpu.pixels()).enumerate() {
            let gpu_channels = gpu_pixel.to_array();
            let cpu_channels = cpu_pixel.to_array();
            for channel in 0..3 {
                let difference =
                    (i16::from(gpu_channels[channel]) - i16::from(cpu_channels[channel])).abs();
                assert!(
                    difference <= 2,
                    "{name}: pixel {index} channel {channel} GPU={gpu_channels:?} \
                     CPU={cpu_channels:?} difference={difference}"
                );
            }
            assert_eq!(
                gpu_pixel.a,
                surface.pixels()[index].a,
                "{name}: Alpha Pixel {index} veraendert"
            );
        }
    }

    // Flat and 1x1 surfaces have no channel span: byte-identical passthrough.
    for surface in [
        Surface::new(9, 4, Rgba8::opaque(128, 128, 128)),
        Surface::new(1, 1, Rgba8::new(17, 99, 201, 42)),
    ] {
        let gpu = engine
            .apply_effect(&surface, &EffectSpec::AutoLevel)
            .expect("GPU AutoLevel passthrough");
        assert_eq!(gpu.pixels(), surface.pixels(), "no span -> unchanged");
    }

    // Full-range stretch: a gradient from 0..=255 per channel maps to itself.
    let mut ramp = Surface::new(256, 1, Rgba8::TRANSPARENT);
    for x in 0..256i32 {
        ramp.set(Point::new(x, 0), Rgba8::new(x as u8, x as u8, x as u8, 77));
    }
    let gpu = engine
        .apply_effect(&ramp, &EffectSpec::AutoLevel)
        .expect("GPU AutoLevel ramp");
    assert_eq!(gpu.pixels(), ramp.pixels(), "0..255 ramp is preserved");

    // Reference values from the contract / core-dev.
    fn auto_level_row(engine: &mut GpuEngine, pixels: &[[u8; 3]]) -> Vec<[u8; 4]> {
        let mut surface = Surface::new(pixels.len() as u32, 1, Rgba8::TRANSPARENT);
        for (x, rgb) in pixels.iter().enumerate() {
            surface.set(
                Point::new(x as i32, 0),
                Rgba8::new(rgb[0], rgb[1], rgb[2], 42),
            );
        }
        engine
            .apply_effect(&surface, &EffectSpec::AutoLevel)
            .expect("GPU AutoLevel reference")
            .pixels()
            .iter()
            .map(|pixel| pixel.to_array())
            .collect()
    }
    let reference = auto_level_row(&mut engine, &[[10, 0, 50], [100, 128, 50], [200, 255, 50]]);
    for (pixel, expected) in
        reference
            .iter()
            .zip([[0u8, 0, 50, 42], [121, 128, 50, 42], [255, 255, 50, 42]])
    {
        for (channel, expected_byte) in pixel.iter().zip(expected) {
            assert!(
                (i16::from(*channel) - i16::from(expected_byte)).abs() <= 1,
                "AutoLevel reference: GPU={pixel:?} expected {expected:?}"
            );
        }
    }
    let grey_ramp = auto_level_row(
        &mut engine,
        &[[100, 100, 100], [150, 150, 150], [200, 200, 200]],
    );
    for (pixel, expected) in grey_ramp.iter().zip([0u8, 128, 255]) {
        for channel in &pixel[..3] {
            assert!(
                (i16::from(*channel) - i16::from(expected)).abs() <= 1,
                "gray ramp: GPU={pixel:?} expected {expected}"
            );
        }
    }
    // A one-step channel (100/101) is stretched, not skipped.
    let one_step = auto_level_row(&mut engine, &[[100, 10, 20], [101, 10, 20]]);
    for (pixel, expected) in one_step.iter().zip([0u8, 255]) {
        assert!(
            (i16::from(pixel[0]) - i16::from(expected)).abs() <= 1,
            "1-step channel: GPU={pixel:?} expected {expected}"
        );
        assert_eq!(pixel[3], 42, "alpha unchanged");
    }

    // Constant R channel is copied unchanged, G/B are stretched.
    let gpu = engine
        .apply_effect(&partial, &EffectSpec::AutoLevel)
        .expect("GPU AutoLevel partial");
    for (index, pixel) in gpu.pixels().iter().enumerate() {
        assert_eq!(pixel.r, partial.pixels()[index].r, "R channel constant");
        assert_eq!(pixel.a, partial.pixels()[index].a, "Alpha Pixel {index}");
    }
}

#[test]
fn vignette_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    // Padding sizes plus a gradient and an alpha palette.
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    let mut alpha_surface = Surface::new(13, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(alpha_surface);

    let mut specs = Vec::new();
    for amount in [
        0.0f32,
        0.25,
        0.5,
        1.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        2.0,
    ] {
        for radius in [
            0.0f32,
            0.25,
            0.5,
            0.75,
            1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            2.0,
        ] {
            specs.push(EffectSpec::Vignette { amount, radius });
        }
    }

    for surface in &surfaces {
        for spec in &specs {
            let gpu = engine
                .apply_effect(surface, spec)
                .unwrap_or_else(|error| panic!("GPU effect {spec:?} failed: {error}"));
            let cpu = vpaint_core::apply_effect(surface, spec);
            assert_eq!(
                (gpu.width(), gpu.height()),
                (surface.width(), surface.height()),
                "{spec:?}: Dimensionen"
            );
            for (index, (gpu_pixel, cpu_pixel)) in gpu.pixels().iter().zip(cpu.pixels()).enumerate()
            {
                let gpu_channels = gpu_pixel.to_array();
                let cpu_channels = cpu_pixel.to_array();
                for channel in 0..3 {
                    let difference =
                        (i16::from(gpu_channels[channel]) - i16::from(cpu_channels[channel])).abs();
                    assert!(
                        difference <= 2,
                        "{spec:?}: pixel {index} channel {channel} GPU={gpu_channels:?} \
                         CPU={cpu_channels:?} difference={difference}"
                    );
                }
                assert_eq!(
                    gpu_pixel.a,
                    surface.pixels()[index].a,
                    "{spec:?}: Alpha Pixel {index} veraendert"
                );
            }
        }
    }

    // amount 0 is the identity; radius 1 never reaches a raster pixel's
    // distance (all centres are strictly inside the ideal corner radius).
    let identity = effect_surface_of(33, 21);
    for spec in [
        EffectSpec::Vignette {
            amount: 0.0,
            radius: 0.25,
        },
        EffectSpec::Vignette {
            amount: 1.0,
            radius: 1.0,
        },
    ] {
        let gpu = engine
            .apply_effect(&identity, &spec)
            .expect("GPU vignette identity");
        assert_eq!(gpu.pixels(), identity.pixels(), "{spec:?} must be identity");
    }
    // 1x1 (pixel centre == image centre) is untouched for any radius.
    let single = Surface::new(1, 1, Rgba8::new(30, 60, 90, 123));
    let gpu = engine
        .apply_effect(
            &single,
            &EffectSpec::Vignette {
                amount: 1.0,
                radius: 0.0,
            },
        )
        .expect("GPU vignette 1x1");
    assert_eq!(gpu.pixels(), single.pixels(), "center stays unchanged");

    // Reference values from the contract (9x9 white canvas): centre, corner and
    // edge midpoint.
    let white9 = Surface::new(9, 9, Rgba8::opaque(255, 255, 255));
    for (amount, radius, centre, corner, edge) in [
        (1.0f32, 0.0f32, 255u8, 9u8, Some(79u8)),
        (1.0, 0.5, 255, 32, Some(213)),
        (0.5, 0.0, 255, 132, None),
    ] {
        let gpu = engine
            .apply_effect(&white9, &EffectSpec::Vignette { amount, radius })
            .expect("GPU vignette reference");
        let centre_pixel = gpu.get(Point::new(4, 4)).expect("centre");
        let corner_pixel = gpu.get(Point::new(0, 0)).expect("corner");
        for channel in [centre_pixel.r, centre_pixel.g, centre_pixel.b] {
            assert!(
                (i16::from(channel) - i16::from(centre)).abs() <= 1,
                "Vignette {amount}/{radius}: center {channel} expected {centre}"
            );
        }
        for channel in [corner_pixel.r, corner_pixel.g, corner_pixel.b] {
            assert!(
                (i16::from(channel) - i16::from(corner)).abs() <= 1,
                "Vignette {amount}/{radius}: corner {channel} expected {corner}"
            );
        }
        if let Some(edge) = edge {
            let edge_pixel = gpu.get(Point::new(4, 0)).expect("edge midpoint");
            for channel in [edge_pixel.r, edge_pixel.g, edge_pixel.b] {
                assert!(
                    (i16::from(channel) - i16::from(edge)).abs() <= 1,
                    "Vignette {amount}/{radius}: edge center {channel} expected {edge}"
                );
            }
        }
        assert_eq!(corner_pixel.a, 255);
    }

    // Full vignette on a white canvas: centre white, corner much darker.
    let white = Surface::new(33, 21, Rgba8::opaque(255, 255, 255));
    let gpu = engine
        .apply_effect(
            &white,
            &EffectSpec::Vignette {
                amount: 1.0,
                radius: 0.0,
            },
        )
        .expect("GPU vignette white");
    let centre = gpu.get(Point::new(16, 10)).expect("centre");
    let corner = gpu.get(Point::new(0, 0)).expect("corner");
    for channel in [centre.r, centre.g, centre.b] {
        assert_eq!(channel, 255, "center must stay white");
    }
    for channel in [corner.r, corner.g, corner.b] {
        assert!(
            channel < 40,
            "corner must be clearly darkened, was {channel}"
        );
    }
    assert_eq!(corner.a, 255);
    assert_eq!(centre.a, 255);
}

#[test]
fn ink_sketch_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    surfaces.push(vertical_edge_surface(17, 9));
    let mut impulse = Surface::new(17, 9, Rgba8::opaque(10, 20, 30));
    impulse.set(Point::new(8, 4), Rgba8::new(255, 240, 200, 128));
    surfaces.push(impulse);

    for surface in &surfaces {
        for strength in [
            0.0f32,
            0.25,
            0.5,
            1.0,
            2.0,
            4.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            5.0,
        ] {
            let spec = EffectSpec::InkSketch { strength };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
    }

    // strength 0 is the byte-exact identity and flat images have no edges.
    let source = effect_surface_of(13, 7);
    let out = engine
        .apply_effect(&source, &EffectSpec::InkSketch { strength: 0.0 })
        .expect("GPU ink sketch identity");
    assert_eq!(out.pixels(), source.pixels(), "strength 0 must be identity");

    let flat = Surface::new(9, 4, Rgba8::opaque(120, 80, 40));
    for strength in [0.5f32, 1.0, 4.0] {
        let out = engine
            .apply_effect(&flat, &EffectSpec::InkSketch { strength })
            .expect("GPU ink sketch flat");
        assert_eq!(
            out.pixels(),
            flat.pixels(),
            "flat image (no edges) must stay unchanged"
        );
    }

    // Reference values (core): 4x2 red/white step. The edge pixels become
    // `c * (1 - edge)` (red channel 75..=77 at strength 1, 164..=168 at 0.5),
    // while the flat sides keep their colour.
    let mut step = Surface::new(4, 2, Rgba8::opaque(255, 0, 0));
    for y in 0..2 {
        step.set(Point::new(2, y), Rgba8::WHITE);
        step.set(Point::new(3, y), Rgba8::WHITE);
    }
    for (strength, expected_range) in [(1.0f32, 75u8..=77u8), (0.5, 164..=168)] {
        let out = engine
            .apply_effect(&step, &EffectSpec::InkSketch { strength })
            .expect("GPU ink sketch step");
        assert_eq!(out.get(Point::new(0, 1)).unwrap(), Rgba8::opaque(255, 0, 0));
        assert_eq!(out.get(Point::new(3, 1)).unwrap(), Rgba8::WHITE);
        for x in [1, 2] {
            let pixel = out.get(Point::new(x, 1)).unwrap();
            assert!(
                expected_range.contains(&pixel.r),
                "edge strength {strength} x={x}: {:?}",
                pixel.to_array()
            );
            if x == 1 {
                // Left edge pixel is red -> only its red channel survives.
                assert_eq!(pixel.g, 0);
            } else {
                // Right edge pixel is white -> stays grey.
                assert_eq!(pixel.g, pixel.r);
            }
            assert_eq!(pixel.a, 255);
        }
    }

    // Strong edges darken the RGB channels but never brighten them.
    let edge = vertical_edge_surface(8, 4);
    let out = engine
        .apply_effect(&edge, &EffectSpec::InkSketch { strength: 4.0 })
        .expect("GPU ink sketch edge");
    for (index, (out_pixel, input_pixel)) in out.pixels().iter().zip(edge.pixels()).enumerate() {
        for (out_channel, input_channel) in [
            (out_pixel.r, input_pixel.r),
            (out_pixel.g, input_pixel.g),
            (out_pixel.b, input_pixel.b),
        ] {
            assert!(
                out_channel <= input_channel,
                "InkSketch must not lighten pixel {index}: {out_channel} > {input_channel}"
            );
        }
        assert_eq!(out_pixel.a, input_pixel.a, "Alpha Pixel {index}");
    }
}

#[test]
fn clouds_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5), (64, 64)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    // Alpha palette: Clouds must ignore the RGB input but preserve alpha.
    let mut alpha_surface = Surface::new(13, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(("alpha".to_string(), alpha_surface));

    let scales = [
        4.0f32,
        8.0,
        16.0,
        32.0,
        64.0,
        100.0,
        256.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        300.0,
    ];
    let seeds = [0u32, 1, 42, 123_456_789, u32::MAX];
    for (name, surface) in &surfaces {
        for scale in scales {
            for seed in seeds {
                let spec = EffectSpec::Clouds { scale, seed };
                assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
                let out = engine.apply_effect(surface, &spec).expect("GPU clouds");
                for (index, pixel) in out.pixels().iter().enumerate() {
                    assert_eq!(
                        (pixel.r, pixel.g, pixel.b),
                        (pixel.r, pixel.r, pixel.r),
                        "{name} scale {scale} seed {seed}: pixel {index} is not gray"
                    );
                    assert_eq!(
                        pixel.a,
                        surface.pixels()[index].a,
                        "{name} scale {scale} seed {seed}: Alpha Pixel {index}"
                    );
                }
            }
        }
    }

    // Deterministic: identical inputs give identical bytes; the RGB input does
    // not matter, only alpha does.
    let doc_surface = effect_surface_of(33, 21);
    let spec = EffectSpec::Clouds {
        scale: 32.0,
        seed: 7,
    };
    let first = engine
        .apply_effect(&doc_surface, &spec)
        .expect("GPU clouds");
    let second = engine
        .apply_effect(&doc_surface, &spec)
        .expect("GPU clouds");
    assert_eq!(
        first.pixels(),
        second.pixels(),
        "clouds must be deterministic"
    );
    let mut recoloured = doc_surface.clone();
    for pixel in recoloured.pixels_mut() {
        *pixel = Rgba8::new(255, 0, 255, pixel.a);
    }
    let third = engine.apply_effect(&recoloured, &spec).expect("GPU clouds");
    assert_eq!(
        first.pixels(),
        third.pixels(),
        "clouds ignores the RGB input"
    );

    // Different seeds produce different noise.
    let a = engine
        .apply_effect(
            &doc_surface,
            &EffectSpec::Clouds {
                scale: 32.0,
                seed: 1,
            },
        )
        .expect("GPU clouds");
    let b = engine
        .apply_effect(
            &doc_surface,
            &EffectSpec::Clouds {
                scale: 32.0,
                seed: 2,
            },
        )
        .expect("GPU clouds");
    assert_ne!(a.pixels(), b.pixels(), "different seeds must vary");
}

#[test]
fn drop_shadow_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    // Padding sizes with various alpha patterns, plus flat opaque/transparent.
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        let mut surface = Surface::new(width, height, Rgba8::TRANSPARENT);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                surface.set(
                    Point::new(x, y),
                    Rgba8::new(
                        ((x * 37 + y * 11) % 256) as u8,
                        ((x * 13 + y * 29) % 256) as u8,
                        ((x * 7 + y * 53) % 256) as u8,
                        ((x * 31 + y * 17) % 256) as u8,
                    ),
                );
            }
        }
        surfaces.push((format!("{width}x{height}"), surface));
    }
    surfaces.push((
        "flat opaque".to_string(),
        Surface::new(11, 6, Rgba8::opaque(90, 140, 200)),
    ));
    surfaces.push((
        "flat transparent".to_string(),
        Surface::new(11, 6, Rgba8::TRANSPARENT),
    ));
    let mut shape = Surface::new(17, 13, Rgba8::TRANSPARENT);
    for y in 3..10i32 {
        for x in 4..13i32 {
            shape.set(Point::new(x, y), Rgba8::new(255, 200, 40, 255));
        }
    }
    surfaces.push(("shape".to_string(), shape.clone()));

    let colors = [
        Rgba8::opaque(0, 0, 0),
        Rgba8::opaque(255, 0, 0),
        Rgba8::new(0, 0, 255, 128),
        Rgba8::new(20, 200, 90, 0),
    ];
    // Curated main sweep.
    for (_name, surface) in &surfaces {
        for (offset_x, offset_y) in [(0, 0), (2, 1), (4, 4), (-3, -2)] {
            for radius in [0.0f32, 1.0, 2.0, 4.0, 8.0] {
                for opacity in [0.5f32, 1.0] {
                    let spec = EffectSpec::DropShadow {
                        offset_x,
                        offset_y,
                        radius,
                        opacity,
                        color: Rgba8::opaque(0, 0, 0),
                    };
                    assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
                }
            }
        }
    }
    // Extremes: clamps, NaN/inf radius/opacity, colors with alpha.
    let sample = effect_surface_of(13, 7);
    for (offset_x, offset_y) in [(4096, 4096), (-4096, 4096), (300, -300)] {
        for radius in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 65.0, 64.0] {
            for opacity in [f32::NAN, f32::INFINITY, -1.0, 2.0, 0.0] {
                let spec = EffectSpec::DropShadow {
                    offset_x,
                    offset_y,
                    radius,
                    opacity,
                    color: Rgba8::opaque(255, 255, 255),
                };
                assert_effect_matches_cpu(&mut engine, &sample, &spec, 2);
            }
        }
    }
    for color in colors {
        let spec = EffectSpec::DropShadow {
            offset_x: 3,
            offset_y: -2,
            radius: 2.5,
            opacity: 0.75,
            color,
        };
        assert_effect_matches_cpu(&mut engine, &sample, &spec, 2);
    }

    // Identity: no shadow at all -> byte-exact clone.
    let identity = shape.clone();
    let out = engine
        .apply_effect(
            &identity,
            &EffectSpec::DropShadow {
                offset_x: 4,
                offset_y: 4,
                radius: 0.4,
                opacity: 0.0,
                color: Rgba8::opaque(0, 0, 0),
            },
        )
        .expect("GPU drop shadow identity");
    assert_eq!(out.pixels(), identity.pixels(), "no shadow -> identity");

    // Reference (core): 7x7 transparent, white pixel at (2,2), offset (2,1),
    // radius 0, opacity 1, black -> source untouched, shadow at (4,3).
    let mut reference = Surface::new(7, 7, Rgba8::TRANSPARENT);
    reference.set(Point::new(2, 2), Rgba8::WHITE);
    let spec = EffectSpec::DropShadow {
        offset_x: 2,
        offset_y: 1,
        radius: 0.0,
        opacity: 1.0,
        color: Rgba8::opaque(0, 0, 0),
    };
    let out = engine
        .apply_effect(&reference, &spec)
        .expect("GPU drop shadow reference");
    assert_eq!(
        out.get(Point::new(2, 2)).unwrap(),
        Rgba8::WHITE,
        "source stays white"
    );
    let shadow = out.get(Point::new(4, 3)).unwrap();
    assert_eq!(
        (shadow.r, shadow.g, shadow.b, shadow.a),
        (0, 0, 0, 255),
        "shadow at (4,3)"
    );
    for y in 0..7 {
        for x in 0..7 {
            if (x, y) == (2, 2) || (x, y) == (4, 3) {
                continue;
            }
            assert_eq!(
                out.get(Point::new(x, y)).unwrap().a,
                0,
                "pixel ({x},{y}) must stay transparent"
            );
        }
    }
    // opacity 0.5 -> shadow alpha 127/128; color alpha 128 + opacity 0.5 -> 63/64.
    for (opacity, color_alpha, expected) in [(0.5f32, 255u8, 127u8..=128u8), (0.5, 128, 63..=64)] {
        let spec = EffectSpec::DropShadow {
            offset_x: 2,
            offset_y: 1,
            radius: 0.0,
            opacity,
            color: Rgba8::new(0, 0, 0, color_alpha),
        };
        let out = engine
            .apply_effect(&reference, &spec)
            .expect("GPU drop shadow alpha");
        let shadow = out.get(Point::new(4, 3)).unwrap();
        assert!(
            expected.contains(&shadow.a),
            "opacity {opacity} color.a {color_alpha}: shadow alpha {shadow:?}"
        );
    }
    // radius 2 spreads the shadow.
    let spec = EffectSpec::DropShadow {
        offset_x: 2,
        offset_y: 1,
        radius: 2.0,
        opacity: 1.0,
        color: Rgba8::opaque(0, 0, 0),
    };
    let out = engine
        .apply_effect(&reference, &spec)
        .expect("GPU drop shadow spread");
    for (x, y) in [(5, 4), (6, 4)] {
        assert!(
            out.get(Point::new(x, y)).unwrap().a > 0,
            "radius 2 must spread the shadow to ({x},{y})"
        );
    }
    // Semi-transparent source over semi-transparent shadow: out.a ~= 192.
    let mut translucent = Surface::new(7, 7, Rgba8::TRANSPARENT);
    // (0,1) casts its shadow onto (2,2) (offset 2,1); both are semi-transparent.
    translucent.set(Point::new(0, 1), Rgba8::new(0, 0, 0, 128));
    translucent.set(Point::new(2, 2), Rgba8::new(255, 255, 255, 128));
    let spec = EffectSpec::DropShadow {
        offset_x: 2,
        offset_y: 1,
        radius: 0.0,
        opacity: 1.0,
        color: Rgba8::opaque(0, 0, 0),
    };
    let out = engine
        .apply_effect(&translucent, &spec)
        .expect("GPU drop shadow compose");
    let alpha = out.get(Point::new(2, 2)).unwrap().a;
    assert!(
        (190..=193).contains(&alpha),
        "Compose-Alpha ~192, war {alpha}"
    );
}

#[test]
fn outline_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };

    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        let mut surface = Surface::new(width, height, Rgba8::TRANSPARENT);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                surface.set(
                    Point::new(x, y),
                    Rgba8::new(
                        ((x * 37 + y * 11) % 256) as u8,
                        ((x * 13 + y * 29) % 256) as u8,
                        ((x * 7 + y * 53) % 256) as u8,
                        ((x * 31 + y * 17) % 256) as u8,
                    ),
                );
            }
        }
        surfaces.push((format!("{width}x{height}"), surface));
    }
    surfaces.push((
        "flat opaque".to_string(),
        Surface::new(11, 6, Rgba8::opaque(90, 140, 200)),
    ));
    surfaces.push((
        "flat transparent".to_string(),
        Surface::new(11, 6, Rgba8::TRANSPARENT),
    ));
    let mut shape = Surface::new(17, 13, Rgba8::TRANSPARENT);
    for y in 3..10i32 {
        for x in 4..13i32 {
            shape.set(Point::new(x, y), Rgba8::new(255, 200, 40, 255));
        }
    }
    surfaces.push(("shape".to_string(), shape));

    let widths = [0u32, 1, 2, 3, 4, 8, 16, 32, 64];
    let colors = [
        Rgba8::opaque(0, 0, 0),
        Rgba8::opaque(255, 0, 0),
        Rgba8::new(0, 0, 255, 128),
        Rgba8::new(255, 255, 255, 64),
        Rgba8::new(20, 200, 90, 0),
    ];
    for (_name, surface) in &surfaces {
        for width in widths {
            for color in colors {
                let spec = EffectSpec::Outline { width, color };
                assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
            }
        }
    }

    // Reference: 7x7 transparent with a single white pixel at (3,3).
    let mut single = Surface::new(7, 7, Rgba8::TRANSPARENT);
    single.set(Point::new(3, 3), Rgba8::WHITE);
    let spec = EffectSpec::Outline {
        width: 1,
        color: Rgba8::opaque(0, 0, 0),
    };
    let out = engine
        .apply_effect(&single, &spec)
        .expect("GPU outline reference");
    assert_eq!(
        out.get(Point::new(3, 3)).unwrap(),
        Rgba8::WHITE,
        "source unchanged"
    );
    for (x, y) in [(2, 3), (4, 3), (3, 2), (3, 4)] {
        let pixel = out.get(Point::new(x, y)).unwrap();
        assert_eq!(
            (pixel.r, pixel.g, pixel.b, pixel.a),
            (0, 0, 0, 255),
            "width 1: outline at ({x},{y})"
        );
    }
    // The diagonal is outside the radius-1 circle.
    assert_eq!(
        out.get(Point::new(2, 2)).unwrap().a,
        0,
        "diagonal at width 1"
    );
    // Width 2 includes the diagonal (2 <= 4).
    let out2 = engine
        .apply_effect(
            &single,
            &EffectSpec::Outline {
                width: 2,
                color: Rgba8::opaque(0, 0, 0),
            },
        )
        .expect("GPU outline width 2");
    assert_eq!(
        out2.get(Point::new(2, 2)).unwrap().a,
        255,
        "width 2: diagonal is outline"
    );
    // Width 3: (5,5) is dx=2, dy=2 (8 <= 9) and therefore part of the circle.
    let out3 = engine
        .apply_effect(
            &single,
            &EffectSpec::Outline {
                width: 3,
                color: Rgba8::opaque(0, 0, 0),
            },
        )
        .expect("GPU outline width 3");
    assert_eq!(
        out3.get(Point::new(5, 5)).unwrap().a,
        255,
        "width 3: (5,5) lies in the circle (2^2+2^2 <= 3^2)"
    );

    // width 0 is clamped to 1, i.e. identical to width 1.
    let clamped = engine
        .apply_effect(
            &single,
            &EffectSpec::Outline {
                width: 0,
                color: Rgba8::opaque(0, 0, 0),
            },
        )
        .expect("GPU outline width 0");
    assert_eq!(clamped.pixels(), out.pixels(), "width 0 == width 1");
    // color.a scales the outline alpha.
    let translucent = engine
        .apply_effect(
            &single,
            &EffectSpec::Outline {
                width: 1,
                color: Rgba8::new(0, 0, 0, 128),
            },
        )
        .expect("GPU outline alpha");
    let outline_alpha = translucent.get(Point::new(2, 3)).unwrap().a;
    assert!(
        (127..=128).contains(&outline_alpha),
        "color.a 128 -> Kontur-Alpha 128, war {outline_alpha}"
    );

    // Flat transparent is unchanged; color alpha 0 copies the source.
    let transparent = Surface::new(9, 4, Rgba8::TRANSPARENT);
    let out = engine
        .apply_effect(
            &transparent,
            &EffectSpec::Outline {
                width: 4,
                color: Rgba8::opaque(255, 0, 0),
            },
        )
        .expect("GPU outline transparent");
    assert_eq!(
        out.pixels(),
        transparent.pixels(),
        "transparent stays transparent"
    );
    let pattern = effect_surface_of(13, 7);
    let out = engine
        .apply_effect(
            &pattern,
            &EffectSpec::Outline {
                width: 4,
                color: Rgba8::new(255, 0, 0, 0),
            },
        )
        .expect("GPU outline no color alpha");
    assert_eq!(
        out.pixels(),
        pattern.pixels(),
        "color.a 0 -> source unchanged"
    );
}

#[test]
fn sharpen_laplacian_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    surfaces.push(vertical_edge_surface(17, 9));
    let mut impulse = Surface::new(17, 9, Rgba8::opaque(10, 20, 30));
    impulse.set(Point::new(8, 4), Rgba8::new(255, 240, 200, 128));
    surfaces.push(impulse);

    for surface in &surfaces {
        for amount in [
            0.0f32,
            0.25,
            0.5,
            1.0,
            2.0,
            5.0,
            10.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            20.0,
        ] {
            let spec = EffectSpec::SharpenLaplacian { amount };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
    }

    // amount 0 is the byte-exact identity and flat images have no Laplacian.
    let source = effect_surface_of(13, 7);
    let out = engine
        .apply_effect(&source, &EffectSpec::SharpenLaplacian { amount: 0.0 })
        .expect("GPU sharpen laplacian identity");
    assert_eq!(out.pixels(), source.pixels(), "amount 0 must be identity");
    let flat = Surface::new(9, 4, Rgba8::opaque(120, 80, 40));
    for amount in [0.5f32, 1.0, 10.0] {
        let out = engine
            .apply_effect(&flat, &EffectSpec::SharpenLaplacian { amount })
            .expect("GPU sharpen laplacian flat");
        assert_eq!(
            out.pixels(),
            flat.pixels(),
            "flat image must stay unchanged"
        );
    }
}

#[test]
fn directional_emboss_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    surfaces.push(vertical_edge_surface(17, 9));
    let mut impulse = Surface::new(17, 9, Rgba8::opaque(10, 20, 30));
    impulse.set(Point::new(8, 4), Rgba8::new(255, 240, 200, 128));
    surfaces.push(impulse);

    let angles = [
        0.0f32,
        30.0,
        45.0,
        60.0,
        90.0,
        135.0,
        180.0,
        270.0,
        360.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -45.0,
        720.0,
    ];
    let strengths = [
        0.0f32,
        0.5,
        1.0,
        2.0,
        5.0,
        10.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        20.0,
    ];
    for surface in &surfaces {
        for angle in angles {
            let spec = EffectSpec::DirectionalEmboss {
                angle,
                strength: 1.0,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for strength in strengths {
            let spec = EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for (angle, strength) in [(30.0f32, 2.5f32), (135.0, 4.0), (270.0, 0.75)] {
            let spec = EffectSpec::DirectionalEmboss { angle, strength };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
    }

    // strength 0 is flat grey 128 (never an identity), for any input.
    for (name, surface) in [
        ("gradient", effect_surface_of(13, 7)),
        ("flat", Surface::new(9, 4, Rgba8::opaque(200, 100, 50))),
    ] {
        let out = engine
            .apply_effect(
                &surface,
                &EffectSpec::DirectionalEmboss {
                    angle: 45.0,
                    strength: 0.0,
                },
            )
            .expect("GPU directional emboss strength 0");
        for (index, pixel) in out.pixels().iter().enumerate() {
            assert_eq!(
                (pixel.r, pixel.g, pixel.b),
                (128, 128, 128),
                "{name}: strength 0 must be gray 128 (pixel {index})"
            );
            assert_eq!(
                pixel.a,
                surface.pixels()[index].a,
                "{name}: Alpha Pixel {index}"
            );
        }
    }
    // A flat image has no luma gradient: grey 128 for any strength.
    let flat = Surface::new(9, 4, Rgba8::opaque(200, 100, 50));
    for strength in [0.5f32, 3.0, 10.0] {
        let out = engine
            .apply_effect(
                &flat,
                &EffectSpec::DirectionalEmboss {
                    angle: 135.0,
                    strength,
                },
            )
            .expect("GPU directional emboss flat");
        assert!(
            out.pixels()
                .iter()
                .all(|pixel| (pixel.r, pixel.g, pixel.b) == (128, 128, 128)),
            "flat image must become gray 128 (strength {strength})"
        );
    }
}

#[test]
fn sharpen_laplacian_reference_values() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // 5x5 grey 128 with a white centre pixel (core reference).
    let mut ramp = Surface::new(5, 5, Rgba8::opaque(128, 128, 128));
    ramp.set(Point::new(2, 2), Rgba8::WHITE);
    let out = engine
        .apply_effect(&ramp, &EffectSpec::SharpenLaplacian { amount: 1.0 })
        .expect("GPU sharpen laplacian reference");
    assert_eq!(
        out.get(Point::new(2, 2)).unwrap(),
        Rgba8::WHITE,
        "center 255"
    );
    for (x, y) in [(2, 1), (1, 2), (3, 2), (2, 3)] {
        let pixel = out.get(Point::new(x, y)).unwrap();
        assert!(
            (pixel.r as i16 - 1).abs() <= 1,
            "Neighbor ({x},{y}) at amount 1: 1, was {}",
            pixel.r
        );
        assert_eq!(pixel.a, 255);
    }
    let out = engine
        .apply_effect(&ramp, &EffectSpec::SharpenLaplacian { amount: 0.5 })
        .expect("GPU sharpen laplacian reference 0.5");
    let neighbour = out.get(Point::new(2, 1)).unwrap();
    assert!(
        (64..=66).contains(&neighbour.r),
        "Neighbor at amount 0.5: 65, was {}",
        neighbour.r
    );
}

#[test]
fn directional_emboss_reference_values() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // Horizontal grey ramp 0/64/128/192/255 (core reference).
    let mut ramp = Surface::new(5, 1, Rgba8::TRANSPARENT);
    for (x, value) in [0u8, 64, 128, 192, 255].into_iter().enumerate() {
        ramp.set(Point::new(x as i32, 0), Rgba8::new(value, value, value, 77));
    }
    for (angle, expected) in [
        (0.0f32, [64u8, 0, 0, 1, 65]),
        (180.0, [192, 255, 255, 255, 191]),
        (90.0, [128, 128, 128, 128, 128]),
    ] {
        let out = engine
            .apply_effect(
                &ramp,
                &EffectSpec::DirectionalEmboss {
                    angle,
                    strength: 1.0,
                },
            )
            .expect("GPU directional emboss ramp");
        for (index, pixel) in out.pixels().iter().enumerate() {
            assert!(
                (i16::from(pixel.r) - i16::from(expected[index])).abs() <= 1,
                "angle {angle}: pixel {index} was {} expected {}",
                pixel.r,
                expected[index]
            );
            assert_eq!(pixel.a, 77, "Alpha Pixel {index}");
        }
    }

    // 3x1 [100,110,120], angle 0: centre pixel depends on strength.
    let mut three = Surface::new(3, 1, Rgba8::TRANSPARENT);
    for (x, value) in [100u8, 110, 120].into_iter().enumerate() {
        three.set(
            Point::new(x as i32, 0),
            Rgba8::new(value, value, value, 200),
        );
    }
    for (strength, expected) in [(1.0f32, 108u8), (0.5, 118), (2.0, 88)] {
        let out = engine
            .apply_effect(
                &three,
                &EffectSpec::DirectionalEmboss {
                    angle: 0.0,
                    strength,
                },
            )
            .expect("GPU directional emboss three");
        let pixel = out.get(Point::new(1, 0)).unwrap();
        assert!(
            (i16::from(pixel.r) - i16::from(expected)).abs() <= 1,
            "3x1 strength {strength}: center {} expected {expected}",
            pixel.r
        );
        assert_eq!(pixel.a, 200);
    }

    // 1x1 -> grey 128 with the source alpha.
    let single = Surface::new(1, 1, Rgba8::new(10, 20, 30, 42));
    let out = engine
        .apply_effect(
            &single,
            &EffectSpec::DirectionalEmboss {
                angle: 45.0,
                strength: 5.0,
            },
        )
        .expect("GPU directional emboss 1x1");
    assert_eq!(out.pixels()[0].to_array(), [128, 128, 128, 42]);
}

#[test]
fn radial_and_zoom_blur_gpu_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    let mut alpha_surface = Surface::new(17, 9, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(("alpha".to_string(), alpha_surface));
    surfaces.push((
        "flat".to_string(),
        Surface::new(11, 6, Rgba8::new(200, 100, 50, 128)),
    ));

    let radial_angles = [
        0.0f32,
        1.0,
        15.0,
        45.0,
        90.0,
        120.0,
        180.0,
        270.0,
        360.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -45.0,
        720.0,
    ];
    let zoom_amounts = [
        0.0f32,
        0.1,
        0.25,
        0.5,
        0.75,
        1.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.0,
        2.0,
    ];
    for (_name, surface) in &surfaces {
        for angle in radial_angles {
            let spec = EffectSpec::RadialBlur {
                angle_degrees: angle,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for amount in zoom_amounts {
            let spec = EffectSpec::ZoomBlur { amount };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
    }

    // angle/amount 0 are byte-exact identities.
    let source = effect_surface_of(13, 7);
    for spec in [
        EffectSpec::RadialBlur { angle_degrees: 0.0 },
        EffectSpec::ZoomBlur { amount: 0.0 },
    ] {
        let out = engine
            .apply_effect(&source, &spec)
            .expect("GPU blur identity");
        assert_eq!(out.pixels(), source.pixels(), "{spec:?} must be identity");
    }
    // Flat surfaces stay byte-exact: every sample has the same RGBA.
    let flat = Surface::new(11, 6, Rgba8::new(200, 100, 50, 128));
    for spec in [
        EffectSpec::RadialBlur {
            angle_degrees: 180.0,
        },
        EffectSpec::ZoomBlur { amount: 1.0 },
    ] {
        let out = engine.apply_effect(&flat, &spec).expect("GPU blur flat");
        assert_eq!(
            out.pixels(),
            flat.pixels(),
            "{spec:?}: flat image unchanged"
        );
    }

    // The exact image centre has a zero radius vector: radial/zoom keep it.
    let mut centre_doc = effect_surface_of(31, 21);
    centre_doc.set(Point::new(15, 10), Rgba8::new(1, 2, 3, 4));
    for spec in [
        EffectSpec::RadialBlur {
            angle_degrees: 200.0,
        },
        EffectSpec::ZoomBlur { amount: 0.9 },
    ] {
        let out = engine
            .apply_effect(&centre_doc, &spec)
            .expect("GPU blur centre");
        assert_eq!(
            out.get(Point::new(15, 10)).unwrap(),
            centre_doc.get(Point::new(15, 10)).unwrap(),
            "{spec:?}: center must stay unchanged"
        );
    }

    // Alpha is averaged too (compose exception): the gradient's alpha changes.
    let out = engine
        .apply_effect(
            &source,
            &EffectSpec::RadialBlur {
                angle_degrees: 90.0,
            },
        )
        .expect("GPU radial blur alpha");
    assert!(
        out.pixels()
            .iter()
            .zip(source.pixels())
            .any(|(out_pixel, input_pixel)| out_pixel.a != input_pixel.a),
        "RadialBlur must average alpha too"
    );

    // Reference-ish: 5x1 grey ramp zoomed by amount 1 moves the ends towards
    // the centre pixel (row 0, centre x = 2).
    let mut ramp = Surface::new(5, 1, Rgba8::TRANSPARENT);
    for (x, value) in [0u8, 64, 128, 192, 255].into_iter().enumerate() {
        ramp.set(
            Point::new(x as i32, 0),
            Rgba8::new(value, value, value, 255),
        );
    }
    let out = engine
        .apply_effect(&ramp, &EffectSpec::ZoomBlur { amount: 1.0 })
        .expect("GPU zoom blur ramp");
    for (x, expected) in [(0usize, 64u8), (4, 192)] {
        let pixel = out.pixels()[x];
        assert!(
            (i16::from(pixel.r) - i16::from(expected)).abs() <= 2,
            "zoom ramp x={x}: {} expected ~{expected}",
            pixel.r
        );
    }
}

#[test]
fn bulge_and_twist_gpu_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    let mut alpha_surface = Surface::new(17, 9, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(("alpha".to_string(), alpha_surface));
    surfaces.push((
        "flat".to_string(),
        Surface::new(11, 6, Rgba8::new(200, 100, 50, 128)),
    ));

    let bulge_amounts = [
        0.0f32,
        -0.25,
        0.25,
        -0.5,
        0.5,
        -0.75,
        0.75,
        -1.0,
        1.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        -2.0,
        2.0,
    ];
    let twist_angles = [
        0.0f32,
        -30.0,
        30.0,
        -90.0,
        90.0,
        -180.0,
        180.0,
        -270.0,
        270.0,
        -360.0,
        360.0,
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        720.0,
        -400.0,
    ];
    for (_name, surface) in &surfaces {
        for amount in bulge_amounts {
            let spec = EffectSpec::Bulge { amount };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for angle_degrees in twist_angles {
            let spec = EffectSpec::Twist { angle_degrees };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
    }

    // amount 0 / angle 0 are byte-exact identities.
    let source = effect_surface_of(13, 7);
    for spec in [
        EffectSpec::Bulge { amount: 0.0 },
        EffectSpec::Twist { angle_degrees: 0.0 },
    ] {
        let out = engine
            .apply_effect(&source, &spec)
            .expect("GPU distortion identity");
        assert_eq!(out.pixels(), source.pixels(), "{spec:?} must be identity");
    }
    // Flat surfaces sample the same RGBA everywhere: unchanged.
    let flat = Surface::new(11, 6, Rgba8::new(200, 100, 50, 128));
    for spec in [
        EffectSpec::Bulge { amount: 0.75 },
        EffectSpec::Bulge { amount: -1.0 },
        EffectSpec::Twist {
            angle_degrees: 180.0,
        },
    ] {
        let out = engine
            .apply_effect(&flat, &spec)
            .expect("GPU distortion flat");
        assert_eq!(
            out.pixels(),
            flat.pixels(),
            "{spec:?}: flat image unchanged"
        );
    }
    // 1x1 surfaces have a zero half-diagonal: byte-exact copy.
    let single = Surface::new(1, 1, Rgba8::new(10, 20, 30, 42));
    for spec in [
        EffectSpec::Bulge { amount: 1.0 },
        EffectSpec::Twist {
            angle_degrees: 90.0,
        },
    ] {
        let out = engine
            .apply_effect(&single, &spec)
            .expect("GPU distortion 1x1");
        assert_eq!(
            out.pixels()[0].to_array(),
            [10, 20, 30, 42],
            "{spec:?}: 1x1"
        );
    }
    // The centre pixel has a zero vector: unchanged for both effects.
    let mut centre_doc = effect_surface_of(31, 21);
    centre_doc.set(Point::new(15, 10), Rgba8::new(1, 2, 3, 4));
    for spec in [
        EffectSpec::Bulge { amount: 0.6 },
        EffectSpec::Twist {
            angle_degrees: 120.0,
        },
    ] {
        let out = engine
            .apply_effect(&centre_doc, &spec)
            .expect("GPU distortion centre");
        assert_eq!(
            out.get(Point::new(15, 10)).unwrap(),
            centre_doc.get(Point::new(15, 10)).unwrap(),
            "{spec:?}: center unchanged"
        );
    }
    // The sampled RGBA includes alpha, so a varying-alpha image changes.
    for spec in [
        EffectSpec::Bulge { amount: 0.5 },
        EffectSpec::Twist {
            angle_degrees: 60.0,
        },
    ] {
        let out = engine
            .apply_effect(&surfaces[4].1, &spec)
            .expect("GPU distortion alpha");
        assert!(
            out.pixels()
                .iter()
                .zip(surfaces[4].1.pixels())
                .any(|(out_pixel, input_pixel)| out_pixel.a != input_pixel.a),
            "{spec:?}: alpha is averaged in"
        );
    }
}

#[test]
fn bulge_twist_reference_values() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // 5x5: centre red, everything else blue.
    let mut surface = Surface::new(5, 5, Rgba8::opaque(0, 0, 255));
    surface.set(Point::new(2, 2), Rgba8::opaque(255, 0, 0));

    // Bulge amount -1: every non-corner pixel samples the centre (red), the
    // corners (r == 1) sample themselves (blue).
    let out = engine
        .apply_effect(&surface, &EffectSpec::Bulge { amount: -1.0 })
        .expect("GPU bulge -1");
    for y in 0..5 {
        for x in 0..5 {
            let pixel = out.get(Point::new(x, y)).unwrap();
            let is_corner = (x == 0 || x == 4) && (y == 0 || y == 4);
            if is_corner {
                assert_eq!(
                    (pixel.r, pixel.g, pixel.b),
                    (0, 0, 255),
                    "corner ({x},{y}) must stay blue"
                );
            } else {
                assert_eq!(
                    (pixel.r, pixel.g, pixel.b),
                    (255, 0, 0),
                    "pixel ({x},{y}) samples the center"
                );
            }
        }
    }

    // Twist 120 degrees leaves the corners (r == 1 -> delta 0) and the centre
    // untouched.
    let out = engine
        .apply_effect(
            &surface,
            &EffectSpec::Twist {
                angle_degrees: 120.0,
            },
        )
        .expect("GPU twist 120");
    for (x, y) in [(0, 0), (0, 4), (4, 0), (4, 4)] {
        let pixel = out.get(Point::new(x, y)).unwrap();
        assert_eq!(
            (pixel.r, pixel.g, pixel.b),
            (0, 0, 255),
            "twist corner ({x},{y})"
        );
    }
    let centre = out.get(Point::new(2, 2)).unwrap();
    assert_eq!((centre.r, centre.g, centre.b), (255, 0, 0), "Twist-Zentrum");

    // Bulge +0.5 and Twist 30 sample the RGBA including alpha.
    let mut alpha_surface = Surface::new(9, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 11) as u8,
            (index * 23) as u8,
            (index * 7) as u8,
            (index * 17) as u8,
        );
    }
    for spec in [
        EffectSpec::Bulge { amount: 0.5 },
        EffectSpec::Twist {
            angle_degrees: 30.0,
        },
    ] {
        let out = engine
            .apply_effect(&alpha_surface, &spec)
            .expect("GPU distortion alpha");
        assert!(
            out.pixels()
                .iter()
                .zip(alpha_surface.pixels())
                .any(|(out_pixel, input_pixel)| out_pixel.a != input_pixel.a),
            "{spec:?}: alpha is averaged in"
        );
    }
}

#[test]
fn black_and_white_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    let mut alpha_surface = Surface::new(13, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(alpha_surface);

    let weights = [
        (0.299f32, 0.587f32, 0.114f32),
        (1.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, 0.0, 1.0),
        (2.0, 1.0, 1.0),
        (0.0, 0.0, 0.0),
        (f32::NAN, f32::NAN, f32::NAN),
        (f32::INFINITY, f32::NEG_INFINITY, f32::NAN),
        (2.0, 2.0, 2.0),
        (-1.0, 3.0, 0.5),
        (0.5, 0.5, 0.5),
    ];
    for surface in &surfaces {
        for (red, green, blue) in weights {
            let spec = EffectSpec::BlackAndWhite { red, green, blue };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
    }

    // Reference values (core) on a (200,100,50) pixel with alpha 77.
    let reference = Surface::new(1, 1, Rgba8::new(200, 100, 50, 77));
    for (red, green, blue, expected) in [
        (0.299f32, 0.587f32, 0.114f32, 124u8),
        (1.0, 0.0, 0.0, 200),
        (2.0, 1.0, 1.0, 138),
        (0.0, 0.0, 0.0, 124),
    ] {
        let out = engine
            .apply_effect(&reference, &EffectSpec::BlackAndWhite { red, green, blue })
            .expect("GPU black and white reference");
        let pixel = out.pixels()[0];
        assert!(
            (i16::from(pixel.r) - i16::from(expected)).abs() <= 1,
            "weights ({red},{green},{blue}): {} expected {expected}",
            pixel.r
        );
        assert_eq!(pixel.r, pixel.g, "RGB must be gray");
        assert_eq!(pixel.r, pixel.b, "RGB must be gray");
        assert_eq!(pixel.a, 77, "alpha unchanged");
    }
    // Grey 128 stays 128 with the default Rec.601 weights.
    let grey = Surface::new(3, 2, Rgba8::opaque(128, 128, 128));
    let out = engine
        .apply_effect(
            &grey,
            &EffectSpec::BlackAndWhite {
                red: 0.299,
                green: 0.587,
                blue: 0.114,
            },
        )
        .expect("GPU black and white grey");
    assert!(out.pixels().iter().all(|pixel| pixel.r == 128));
}

#[test]
fn median_blur_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    let mut alpha_surface = Surface::new(13, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(alpha_surface);

    for surface in &surfaces {
        for radius in [0u32, 1, 2, 3, 4, 5, 9, 100] {
            let spec = EffectSpec::MedianBlur { radius };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
    }

    // Radius clamps: 0 == 1 and 100 == 5.
    let source = effect_surface_of(13, 7);
    let clamp_pairs = [(0u32, 1u32), (100, 5)];
    for (low, high) in clamp_pairs {
        let low_out = engine
            .apply_effect(&source, &EffectSpec::MedianBlur { radius: low })
            .expect("GPU median blur clamp low");
        let high_out = engine
            .apply_effect(&source, &EffectSpec::MedianBlur { radius: high })
            .expect("GPU median blur clamp high");
        assert_eq!(
            low_out.pixels(),
            high_out.pixels(),
            "radius {low} must match {high}"
        );
    }

    // Flat images are byte-exact; 1x1 is unchanged.
    let flat = Surface::new(9, 4, Rgba8::new(200, 100, 50, 128));
    let out = engine
        .apply_effect(&flat, &EffectSpec::MedianBlur { radius: 3 })
        .expect("GPU median blur flat");
    assert_eq!(out.pixels(), flat.pixels(), "flat image byte-exact");
    let single = Surface::new(1, 1, Rgba8::new(10, 20, 30, 42));
    let out = engine
        .apply_effect(&single, &EffectSpec::MedianBlur { radius: 5 })
        .expect("GPU median blur 1x1");
    assert_eq!(out.pixels()[0].to_array(), [10, 20, 30, 42]);

    // A single white impulse on black disappears for radius 1..3.
    let mut impulse = Surface::new(5, 5, Rgba8::BLACK);
    impulse.set(Point::new(2, 2), Rgba8::WHITE);
    for radius in [1u32, 2, 3] {
        let out = engine
            .apply_effect(&impulse, &EffectSpec::MedianBlur { radius })
            .expect("GPU median blur impulse");
        assert!(
            out.pixels()
                .iter()
                .all(|pixel| (pixel.r, pixel.g, pixel.b) == (0, 0, 0)),
            "radius {radius}: impulse must disappear"
        );
    }

    // 3x1 reference: R=[0,255,0], G=[255,0,0], B=[10,20,30], radius 1.
    let mut three = Surface::new(3, 1, Rgba8::TRANSPARENT);
    three.set(Point::new(0, 0), Rgba8::new(0, 255, 10, 11));
    three.set(Point::new(1, 0), Rgba8::new(255, 0, 20, 22));
    three.set(Point::new(2, 0), Rgba8::new(0, 0, 30, 33));
    let out = engine
        .apply_effect(&three, &EffectSpec::MedianBlur { radius: 1 })
        .expect("GPU median blur three");
    let left = out.get(Point::new(0, 0)).unwrap();
    let centre = out.get(Point::new(1, 0)).unwrap();
    assert_eq!((left.r, left.g, left.b), (0, 255, 10), "left (0,255,10)");
    assert_eq!(
        (centre.r, centre.g, centre.b),
        (0, 0, 20),
        "center (0,0,20)"
    );
    assert_eq!(left.a, 11);
    assert_eq!(centre.a, 22);
}

#[test]
fn surface_blur_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    surfaces.push(("edge".to_string(), vertical_edge_surface(17, 9)));
    let mut impulse = Surface::new(17, 9, Rgba8::BLACK);
    impulse.set(Point::new(8, 4), Rgba8::WHITE);
    surfaces.push(("impulse".to_string(), impulse));
    let mut alpha_surface = Surface::new(13, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(("alpha".to_string(), alpha_surface));

    for (_name, surface) in &surfaces {
        for radius in [0u32, 1, 2, 3, 5, 9] {
            for threshold in [0u8, 1, 16, 128, 255] {
                let spec = EffectSpec::SurfaceBlur { radius, threshold };
                assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
            }
        }
        // Radius clamp 0 == 1.
        let zero = engine
            .apply_effect(
                surface,
                &EffectSpec::SurfaceBlur {
                    radius: 0,
                    threshold: 16,
                },
            )
            .expect("GPU surface blur radius 0");
        let one = engine
            .apply_effect(
                surface,
                &EffectSpec::SurfaceBlur {
                    radius: 1,
                    threshold: 16,
                },
            )
            .expect("GPU surface blur radius 1");
        assert_eq!(zero.pixels(), one.pixels(), "Radius 0 == Radius 1");
    }

    // threshold 0 leaves a black image with a single white pixel untouched
    // (every neighbour's luma differs by more than 0 from the centre's).
    let mut flat_impulse = Surface::new(5, 5, Rgba8::BLACK);
    flat_impulse.set(Point::new(2, 2), Rgba8::WHITE);
    let out = engine
        .apply_effect(
            &flat_impulse,
            &EffectSpec::SurfaceBlur {
                radius: 1,
                threshold: 0,
            },
        )
        .expect("GPU surface blur threshold 0");
    assert_eq!(
        out.pixels(),
        flat_impulse.pixels(),
        "threshold 0 -> unchanged"
    );

    // threshold 255 averages the whole window, so the impulse is smoothed.
    let out = engine
        .apply_effect(
            &flat_impulse,
            &EffectSpec::SurfaceBlur {
                radius: 1,
                threshold: 255,
            },
        )
        .expect("GPU surface blur threshold 255");
    let centre = out.get(Point::new(2, 2)).unwrap();
    assert!(
        centre.r > 0 && centre.r < 255,
        "impulse must be smoothed, was {}",
        centre.r
    );
    assert_eq!(centre.a, 255);
}

#[test]
fn red_eye_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push(effect_surface_of(width, height));
    }
    let mut reds = Surface::new(9, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in reds.pixels_mut().iter_mut().enumerate() {
        let green = (index * 11) as u8;
        let blue = (index * 7) as u8;
        let red = green
            .saturating_add(blue)
            .saturating_add((index * 23) as u8);
        let alpha = (index * 17) as u8;
        // Ensure some pixels are strongly red, some not.
        *pixel = Rgba8::new(red, green, blue, alpha);
    }
    surfaces.push(reds);

    for surface in &surfaces {
        for amount in [
            0.0f32,
            0.25,
            0.5,
            0.75,
            1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            2.0,
        ] {
            let spec = EffectSpec::RedEyeRemoval { amount };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
            let out = engine.apply_effect(surface, &spec).expect("GPU red eye");
            for (index, (out_pixel, input_pixel)) in
                out.pixels().iter().zip(surface.pixels()).enumerate()
            {
                assert_eq!(out_pixel.g, input_pixel.g, "G Pixel {index} veraendert");
                assert_eq!(out_pixel.b, input_pixel.b, "B Pixel {index} veraendert");
                assert_eq!(out_pixel.a, input_pixel.a, "Alpha Pixel {index} veraendert");
            }
        }
    }

    // amount 0 is the byte-exact identity.
    let source = effect_surface_of(13, 7);
    let out = engine
        .apply_effect(&source, &EffectSpec::RedEyeRemoval { amount: 0.0 })
        .expect("GPU red eye identity");
    assert_eq!(out.pixels(), source.pixels(), "amount 0 -> Identity");

    // Reference values (core).
    let pure_red = Surface::new(1, 1, Rgba8::opaque(255, 0, 0));
    for (amount, expected) in [(1.0f32, 0u8), (0.5, 128)] {
        let out = engine
            .apply_effect(&pure_red, &EffectSpec::RedEyeRemoval { amount })
            .expect("GPU red eye pure red");
        let pixel = out.pixels()[0];
        assert!(
            (i16::from(pixel.r) - i16::from(expected)).abs() <= 1,
            "pure red amount {amount}: {} expected {expected}",
            pixel.r
        );
        assert_eq!((pixel.g, pixel.b, pixel.a), (0, 0, 255));
    }
    // (200,100,50) amount 1 -> ~164; non-red pixel stays untouched.
    let mixed = Surface::new(1, 1, Rgba8::opaque(200, 100, 50));
    let out = engine
        .apply_effect(&mixed, &EffectSpec::RedEyeRemoval { amount: 1.0 })
        .expect("GPU red eye mixed");
    assert!(
        (160..=168).contains(&out.pixels()[0].r),
        "(200,100,50): R {} expected ~164",
        out.pixels()[0].r
    );
    let not_red = Surface::new(1, 1, Rgba8::new(100, 200, 50, 77));
    let out = engine
        .apply_effect(&not_red, &EffectSpec::RedEyeRemoval { amount: 1.0 })
        .expect("GPU red eye not red");
    assert_eq!(out.pixels()[0].to_array(), [100, 200, 50, 77]);
}

#[test]
fn surface_blur_reference_values() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // 5x5 black with a white impulse at the centre.
    let mut impulse = Surface::new(5, 5, Rgba8::BLACK);
    impulse.set(Point::new(2, 2), Rgba8::WHITE);
    for (radius, expected) in [(1u32, 28u8), (2, 10)] {
        let out = engine
            .apply_effect(
                &impulse,
                &EffectSpec::SurfaceBlur {
                    radius,
                    threshold: 255,
                },
            )
            .expect("GPU surface blur impulse");
        let centre = out.get(Point::new(2, 2)).unwrap();
        assert!(
            (i16::from(centre.r) - i16::from(expected)).abs() <= 1,
            "radius {radius}: center {} expected {expected}",
            centre.r
        );
        assert_eq!(centre.r, centre.g);
        assert_eq!(centre.r, centre.b);
    }
    // threshold 0 leaves the hard impulse unchanged.
    let out = engine
        .apply_effect(
            &impulse,
            &EffectSpec::SurfaceBlur {
                radius: 2,
                threshold: 0,
            },
        )
        .expect("GPU surface blur threshold 0");
    assert_eq!(out.pixels(), impulse.pixels(), "threshold 0 -> unchanged");

    // Flat image is byte-exact.
    let flat = Surface::new(9, 4, Rgba8::new(200, 100, 50, 128));
    let out = engine
        .apply_effect(
            &flat,
            &EffectSpec::SurfaceBlur {
                radius: 2,
                threshold: 32,
            },
        )
        .expect("GPU surface blur flat");
    assert_eq!(out.pixels(), flat.pixels(), "flat image byte-exact");

    // 2x1 [grey100, grey110]: a luma difference of exactly 10 is included with
    // threshold 10 and excluded with threshold 9.
    let mut two = Surface::new(2, 1, Rgba8::TRANSPARENT);
    two.set(Point::new(0, 0), Rgba8::new(100, 100, 100, 200));
    two.set(Point::new(1, 0), Rgba8::new(110, 110, 110, 200));
    let include = engine
        .apply_effect(
            &two,
            &EffectSpec::SurfaceBlur {
                radius: 1,
                threshold: 10,
            },
        )
        .expect("GPU surface blur threshold 10");
    let exclude = engine
        .apply_effect(
            &two,
            &EffectSpec::SurfaceBlur {
                radius: 1,
                threshold: 9,
            },
        )
        .expect("GPU surface blur threshold 9");
    // Pixel 0 window: grey100 appears 6x, grey110 3x.
    assert!(
        (include.pixels()[0].r as i16 - 103).abs() <= 1,
        "threshold 10: {} expected 103",
        include.pixels()[0].r
    );
    assert_eq!(exclude.pixels()[0].r, 100, "threshold 9: only equal luma");
    assert_eq!(include.pixels()[0].a, 200);
    assert_eq!(exclude.pixels()[0].a, 200);
}

#[test]
fn red_eye_reference_values() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    for (rgb, amount, expected_red) in [
        ([200u8, 50, 50], 1.0f32, 123u8),
        ([200, 50, 50], 0.5, 161),
        ([200, 100, 50], 1.0, 164),
        ([145, 100, 100], 1.0, 144),
    ] {
        let surface = Surface::new(1, 1, Rgba8::new(rgb[0], rgb[1], rgb[2], 42));
        let out = engine
            .apply_effect(&surface, &EffectSpec::RedEyeRemoval { amount })
            .expect("GPU red eye reference");
        let pixel = out.pixels()[0];
        assert!(
            (i16::from(pixel.r) - i16::from(expected_red)).abs() <= 1,
            "{rgb:?} amount {amount}: R {} expected {expected_red}",
            pixel.r
        );
        assert_eq!((pixel.g, pixel.b, pixel.a), (rgb[1], rgb[2], 42));
    }
    // redness 0.149 (38/255) is not touched.
    let not_red = Surface::new(1, 1, Rgba8::new(138, 100, 100, 77));
    let out = engine
        .apply_effect(&not_red, &EffectSpec::RedEyeRemoval { amount: 1.0 })
        .expect("GPU red eye threshold");
    assert_eq!(out.pixels()[0].to_array(), [138, 100, 100, 77]);
}

#[test]
fn fragment_blur_and_tile_gpu_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    let mut alpha_surface = Surface::new(17, 9, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(("alpha".to_string(), alpha_surface));
    surfaces.push((
        "flat".to_string(),
        Surface::new(11, 6, Rgba8::new(200, 100, 50, 128)),
    ));

    // FragmentBlur parameter sweeps.
    for (_name, surface) in &surfaces {
        for fragments in [0u32, 2, 3, 5, 10, 50] {
            let spec = EffectSpec::FragmentBlur {
                fragments,
                distance: 8.0,
                rotation_degrees: 45.0,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for distance in [
            0.0f32,
            1.0,
            2.5,
            8.0,
            100.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            200.0,
        ] {
            let spec = EffectSpec::FragmentBlur {
                fragments: 5,
                distance,
                rotation_degrees: 45.0,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for rotation_degrees in [
            0.0f32,
            45.0,
            90.0,
            180.0,
            360.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -45.0,
            720.0,
        ] {
            let spec = EffectSpec::FragmentBlur {
                fragments: 5,
                distance: 8.0,
                rotation_degrees,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for (fragments, distance, rotation_degrees) in
            [(2u32, 3.0f32, 30.0f32), (50, 100.0, 300.0), (7, 2.5, -20.0)]
        {
            let spec = EffectSpec::FragmentBlur {
                fragments,
                distance,
                rotation_degrees,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }

        // Tile parameter sweeps.
        for tile_size in [0u32, 2, 3, 5, 20, 100, 200, 500] {
            let spec = EffectSpec::Tile {
                tile_size,
                intensity: 8.0,
                rotation_degrees: 30.0,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for intensity in [
            0.0f32,
            5.0,
            -5.0,
            8.0,
            -8.0,
            20.0,
            -20.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            40.0,
        ] {
            let spec = EffectSpec::Tile {
                tile_size: 20,
                intensity,
                rotation_degrees: 30.0,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for rotation_degrees in [
            0.0f32,
            30.0,
            -30.0,
            45.0,
            -45.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            90.0,
        ] {
            let spec = EffectSpec::Tile {
                tile_size: 20,
                intensity: 8.0,
                rotation_degrees,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
    }

    // Identities: distance 0 and intensity 0 are byte-exact.
    let source = effect_surface_of(13, 7);
    for spec in [
        EffectSpec::FragmentBlur {
            fragments: 5,
            distance: 0.0,
            rotation_degrees: 45.0,
        },
        EffectSpec::Tile {
            tile_size: 20,
            intensity: 0.0,
            rotation_degrees: 30.0,
        },
    ] {
        let out = engine
            .apply_effect(&source, &spec)
            .expect("GPU sampling identity");
        assert_eq!(out.pixels(), source.pixels(), "{spec:?} must be identity");
    }

    // Alpha is averaged/sampled for both effects: a varying-alpha image changes.
    for spec in [
        EffectSpec::FragmentBlur {
            fragments: 8,
            distance: 5.0,
            rotation_degrees: 45.0,
        },
        EffectSpec::Tile {
            tile_size: 5,
            intensity: 8.0,
            rotation_degrees: 30.0,
        },
    ] {
        let alpha_surface = &surfaces[4].1;
        let out = engine
            .apply_effect(alpha_surface, &spec)
            .expect("GPU sampling alpha");
        assert!(
            out.pixels()
                .iter()
                .zip(alpha_surface.pixels())
                .any(|(out_pixel, input_pixel)| out_pixel.a != input_pixel.a),
            "{spec:?}: Alpha aendert sich"
        );
    }
}

#[test]
fn fragment_blur_tile_reference_values() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // 9x9 black with a red centre: FragmentBlur averages the original plus the
    // (black) copies, so the centre becomes 255/(fragments+1).
    let mut surface = Surface::new(9, 9, Rgba8::BLACK);
    surface.set(Point::new(4, 4), Rgba8::opaque(255, 0, 0));
    for (fragments, expected) in [(2u32, 85u8), (4, 51)] {
        let out = engine
            .apply_effect(
                &surface,
                &EffectSpec::FragmentBlur {
                    fragments,
                    distance: 2.0,
                    rotation_degrees: 0.0,
                },
            )
            .expect("GPU fragment blur reference");
        let centre = out.get(Point::new(4, 4)).unwrap();
        assert!(
            (i16::from(centre.r) - i16::from(expected)).abs() <= 1,
            "fragments {fragments}: R {} expected {expected}",
            centre.r
        );
        assert_eq!((centre.g, centre.b), (0, 0));
        assert_eq!(centre.a, 255);
    }

    // Tile: tile_size 0 is clamped to the default 40; +8 and -8 displace in
    // opposite directions; intensity 0 is the identity (checked above).
    let pattern = effect_surface_of(17, 9);
    let zero_size = engine
        .apply_effect(
            &pattern,
            &EffectSpec::Tile {
                tile_size: 0,
                intensity: 8.0,
                rotation_degrees: 30.0,
            },
        )
        .expect("GPU tile size 0");
    let default_size = engine
        .apply_effect(
            &pattern,
            &EffectSpec::Tile {
                tile_size: 40,
                intensity: 8.0,
                rotation_degrees: 30.0,
            },
        )
        .expect("GPU tile size 40");
    assert_eq!(
        zero_size.pixels(),
        default_size.pixels(),
        "tile_size 0 == 40"
    );
    let positive = engine
        .apply_effect(
            &pattern,
            &EffectSpec::Tile {
                tile_size: 10,
                intensity: 8.0,
                rotation_degrees: 0.0,
            },
        )
        .expect("GPU tile positive");
    let negative = engine
        .apply_effect(
            &pattern,
            &EffectSpec::Tile {
                tile_size: 10,
                intensity: -8.0,
                rotation_degrees: 0.0,
            },
        )
        .expect("GPU tile negative");
    assert_ne!(
        positive.pixels(),
        negative.pixels(),
        "+8 and -8 must shift in opposite directions"
    );
}

#[test]
fn color_balance_and_highlights_shadows_gpu_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (70, 5)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    let mut alpha_surface = Surface::new(13, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(("alpha".to_string(), alpha_surface));
    surfaces.push((
        "flat".to_string(),
        Surface::new(9, 4, Rgba8::new(200, 100, 50, 128)),
    ));

    let balance_weights = [
        (0.0f32, 0.0f32, 0.0f32),
        (1.0, 0.0, 0.0),
        (0.0, 1.0, 0.0),
        (0.0, 0.0, 1.0),
        (0.5, -0.5, 0.5),
        (1.0, 1.0, 1.0),
        (-1.0, -1.0, -1.0),
        (f32::NAN, f32::NAN, f32::NAN),
        (f32::INFINITY, f32::NEG_INFINITY, f32::NAN),
        (2.0, -2.0, 0.25),
    ];
    let tonal_values = [
        (0.0f32, 0.0f32),
        (1.0, 0.0),
        (0.0, 1.0),
        (-1.0, 0.0),
        (0.0, -1.0),
        (0.5, 0.5),
        (-0.5, -0.5),
        (1.0, 1.0),
        (-1.0, -1.0),
        (f32::NAN, f32::NAN),
        (f32::INFINITY, f32::NEG_INFINITY),
        (2.0, -2.0),
    ];
    for (_name, surface) in &surfaces {
        for (cyan_red, magenta_green, yellow_blue) in balance_weights {
            let spec = EffectSpec::ColorBalance {
                cyan_red,
                magenta_green,
                yellow_blue,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for (highlights, shadows) in tonal_values {
            let spec = EffectSpec::HighlightsShadows {
                highlights,
                shadows,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
    }

    // Identities are byte-exact.
    let source = effect_surface_of(13, 7);
    for spec in [
        EffectSpec::ColorBalance {
            cyan_red: 0.0,
            magenta_green: 0.0,
            yellow_blue: 0.0,
        },
        EffectSpec::HighlightsShadows {
            highlights: 0.0,
            shadows: 0.0,
        },
    ] {
        let out = engine
            .apply_effect(&source, &spec)
            .expect("GPU tonal identity");
        assert_eq!(out.pixels(), source.pixels(), "{spec:?} must be identity");
    }

    // ColorBalance reference: grey 128 with cyan_red 1 -> 128 + 51 = 179.
    let grey = Surface::new(1, 1, Rgba8::new(128, 128, 128, 77));
    let out = engine
        .apply_effect(
            &grey,
            &EffectSpec::ColorBalance {
                cyan_red: 1.0,
                magenta_green: 0.0,
                yellow_blue: -1.0,
            },
        )
        .expect("GPU color balance reference");
    let pixel = out.pixels()[0];
    assert!((178..=180).contains(&pixel.r), "R {} expected 179", pixel.r);
    assert_eq!(pixel.g, 128);
    assert!((76..=78).contains(&pixel.b), "B {} expected 77", pixel.b);
    assert_eq!(pixel.a, 77);

    // Mix on (100,150,200): r += 0.2 -> ~151, g -= 0.2 -> ~99, b += 0.1 -> ~226.
    let mix = Surface::new(1, 1, Rgba8::opaque(100, 150, 200));
    let out = engine
        .apply_effect(
            &mix,
            &EffectSpec::ColorBalance {
                cyan_red: 1.0,
                magenta_green: -1.0,
                yellow_blue: 0.5,
            },
        )
        .expect("GPU color balance mix");
    let pixel = out.pixels()[0];
    assert!((150..=152).contains(&pixel.r), "R {} expected 151", pixel.r);
    assert!((98..=100).contains(&pixel.g), "G {} expected 99", pixel.g);
    assert!((225..=227).contains(&pixel.b), "B {} expected 226", pixel.b);

    // ColorBalance: black + cyan_red 1 -> (51,0,0); white stays white; black -1 stays black.
    let black_balance = Surface::new(1, 1, Rgba8::opaque(0, 0, 0));
    let out = engine
        .apply_effect(
            &black_balance,
            &EffectSpec::ColorBalance {
                cyan_red: 1.0,
                magenta_green: 0.0,
                yellow_blue: 0.0,
            },
        )
        .expect("GPU color balance black");
    let pixel = out.pixels()[0];
    assert!(
        (50..=52).contains(&pixel.r),
        "black+R: {} expected 51",
        pixel.r
    );
    assert_eq!((pixel.g, pixel.b), (0, 0));
    let white_balance = Surface::new(1, 1, Rgba8::WHITE);
    for (cyan_red, magenta_green, yellow_blue) in [(1.0f32, 0.0f32, 0.0f32), (0.0, 1.0, 1.0)] {
        let out = engine
            .apply_effect(
                &white_balance,
                &EffectSpec::ColorBalance {
                    cyan_red,
                    magenta_green,
                    yellow_blue,
                },
            )
            .expect("GPU color balance white");
        assert_eq!(out.pixels()[0].to_array(), [255, 255, 255, 255]);
    }
    let out = engine
        .apply_effect(
            &black_balance,
            &EffectSpec::ColorBalance {
                cyan_red: -1.0,
                magenta_green: -1.0,
                yellow_blue: -1.0,
            },
        )
        .expect("GPU color balance black negative");
    assert_eq!(out.pixels()[0].to_array(), [0, 0, 0, 255]);

    // HighlightsShadows references: grey 128 shadows 1 -> ~160; highlights 1 -> ~96;
    // black highlights 1 and white shadows 1 stay untouched.
    let grey128 = Surface::new(1, 1, Rgba8::new(128, 128, 128, 42));
    for (highlights, shadows, expected) in [(0.0f32, 1.0f32, 160u8), (1.0, 0.0, 96)] {
        let out = engine
            .apply_effect(
                &grey128,
                &EffectSpec::HighlightsShadows {
                    highlights,
                    shadows,
                },
            )
            .expect("GPU tonal grey reference");
        let pixel = out.pixels()[0];
        assert!(
            (i16::from(pixel.r) - i16::from(expected)).abs() <= 2,
            "gray 128 h={highlights} s={shadows}: {} expected {expected}",
            pixel.r
        );
        assert_eq!((pixel.g, pixel.b), (pixel.r, pixel.r));
        assert_eq!(pixel.a, 42);
    }
    for (surface, highlights, shadows) in [
        (Rgba8::opaque(0, 0, 0), 1.0f32, 0.0f32),
        (Rgba8::opaque(255, 255, 255), 0.0, 1.0),
    ] {
        let one = Surface::new(1, 1, surface);
        let out = engine
            .apply_effect(
                &one,
                &EffectSpec::HighlightsShadows {
                    highlights,
                    shadows,
                },
            )
            .expect("GPU tonal endpoint");
        assert_eq!(out.pixels()[0].to_array(), surface.to_array());
    }

    // HighlightsShadows: black + shadows 1 -> grey 128; white + highlights 1 -> 128.
    let black = Surface::new(1, 1, Rgba8::new(0, 0, 0, 55));
    let out = engine
        .apply_effect(
            &black,
            &EffectSpec::HighlightsShadows {
                highlights: 0.0,
                shadows: 1.0,
            },
        )
        .expect("GPU shadows reference");
    let pixel = out.pixels()[0];
    assert!((127..=128).contains(&pixel.r), "black+shadow: {}", pixel.r);
    assert_eq!(pixel.r, pixel.g);
    assert_eq!(pixel.r, pixel.b);
    assert_eq!(pixel.a, 55);
    let white = Surface::new(1, 1, Rgba8::opaque(255, 255, 255));
    let out = engine
        .apply_effect(
            &white,
            &EffectSpec::HighlightsShadows {
                highlights: 1.0,
                shadows: 0.0,
            },
        )
        .expect("GPU highlights reference");
    let pixel = out.pixels()[0];
    assert!((127..=128).contains(&pixel.r), "Weiss+Lichter: {}", pixel.r);
    assert_eq!(pixel.r, pixel.g);
    assert_eq!(pixel.r, pixel.b);
    assert_eq!(pixel.a, 255);
}

#[test]
fn julia_and_mandelbrot_gpu_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    let mut alpha_surface = Surface::new(13, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(("alpha".to_string(), alpha_surface));

    for (_name, surface) in &surfaces {
        // Zoom/angle sweep at a fixed iteration count.
        for zoom in [
            0.1f32,
            0.5,
            1.0,
            2.0,
            8.0,
            f32::NAN,
            f32::INFINITY,
            -1.0,
            100.0,
        ] {
            for angle_degrees in [0.0f32, 45.0, 90.0, 180.0, 360.0, f32::NAN, -45.0, 720.0] {
                let spec = EffectSpec::JuliaFractal {
                    zoom,
                    angle_degrees,
                    iterations: 64,
                };
                assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
            }
        }
        // Iteration sweep.
        for iterations in [0u32, 1, 16, 32, 64, 128, 256, 300] {
            let spec = EffectSpec::JuliaFractal {
                zoom: 1.0,
                angle_degrees: 45.0,
                iterations,
            };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
            let gpu = engine.apply_effect(surface, &spec).expect("GPU julia");
            for (index, pixel) in gpu.pixels().iter().enumerate() {
                assert_eq!(
                    (pixel.r, pixel.g, pixel.b),
                    (pixel.r, pixel.r, pixel.r),
                    "Julia pixel {index} is not gray"
                );
                assert_eq!(pixel.a, surface.pixels()[index].a, "Alpha Pixel {index}");
            }
        }
        // Mandelbrot: zoom/centre sweep (fixed 128 iterations).
        for zoom in [
            0.1f32,
            0.5,
            1.0,
            2.0,
            8.0,
            f32::NAN,
            f32::INFINITY,
            -1.0,
            100.0,
        ] {
            for (center_x, center_y) in [
                (0.0f32, 0.0f32),
                (-0.5, 0.0),
                (-1.0, 0.0),
                (1.5, -1.0),
                (2.5, 2.5),
                (f32::NAN, f32::NAN),
                (f32::INFINITY, f32::NEG_INFINITY),
                (5.0, -5.0),
            ] {
                let spec = EffectSpec::Mandelbrot {
                    zoom,
                    center_x,
                    center_y,
                };
                assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
            }
        }
    }

    // Reference: Mandelbrot with centre 0 and zoom 1 keeps the centre bounded
    // -> grey 255; a centre far outside escapes -> all pixels much darker.
    let canvas = Surface::new(5, 5, Rgba8::TRANSPARENT);
    let out = engine
        .apply_effect(
            &canvas,
            &EffectSpec::Mandelbrot {
                zoom: 1.0,
                center_x: 0.0,
                center_y: 0.0,
            },
        )
        .expect("GPU mandelbrot reference");
    let centre = out.get(Point::new(2, 2)).unwrap();
    assert_eq!(centre.r, 255, "Mandelbrot center stays bounded");
    assert_eq!((centre.g, centre.b), (255, 255));
    let far = engine
        .apply_effect(
            &canvas,
            &EffectSpec::Mandelbrot {
                zoom: 1.0,
                center_x: 2.5,
                center_y: 2.5,
            },
        )
        .expect("GPU mandelbrot far");
    assert!(
        far.pixels().iter().all(|pixel| pixel.r < 255),
        "far outside must escape earlier"
    );

    // 1x1 Julia reference (zoom 1, angle 45, 64 iterations) -> grey 16.
    let single = Surface::new(1, 1, Rgba8::new(0, 0, 0, 0));
    let out = engine
        .apply_effect(
            &single,
            &EffectSpec::JuliaFractal {
                zoom: 1.0,
                angle_degrees: 45.0,
                iterations: 64,
            },
        )
        .expect("GPU julia 1x1");
    assert!(
        (i16::from(out.pixels()[0].r) - 16).abs() <= 1,
        "1x1 Julia: {} expected 16",
        out.pixels()[0].r
    );
}

#[test]
fn debug_mandelbrot_patterns() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let cases = [
        (33u32, 21u32, 0.5f32, -1.0f32, 0.0f32),
        (33u32, 21u32, 1.0, 0.0, 0.0),
        (13u32, 7u32, 2.0, -0.5, 0.0),
        (13u32, 7u32, 1.0, -1.0, 0.0),
    ];
    fn fma(a: f32, b: f32, c: f32) -> f32 {
        a.mul_add(b, c)
    }
    let mut gpus = Vec::new();
    for (w, h, zoom, cx, cy) in cases {
        let surface = effect_surface_of(w, h);
        let spec = EffectSpec::Mandelbrot {
            zoom,
            center_x: cx,
            center_y: cy,
        };
        gpus.push(engine.apply_effect(&surface, &spec).unwrap());
    }
    let mut results: Vec<(usize, u32, u32, u32)> = Vec::new();
    for r in 0..14u32 {
        for i in 0..5u32 {
            for e in 0..4u32 {
                let mut mismatches = 0usize;
                for (ci, (w, h, zoom, cx, cy)) in cases.iter().enumerate() {
                    let (w, h, zoom, cx, cy) = (*w, *h, *zoom, *cx, *cy);
                    let gpu = &gpus[ci];
                    let centre_x = (w as f32 - 1.0) / 2.0;
                    let centre_y = (h as f32 - 1.0) / 2.0;
                    let scale = w.min(h) as f32 / 2.0;
                    for y in 0..h {
                        for x in 0..w {
                            let cr = cx + (x as f32 - centre_x) / scale / zoom;
                            let ci2 = cy + (y as f32 - centre_y) / scale / zoom;
                            let (mut zr, mut zi) = (0.0f32, 0.0f32);
                            let mut escape = 128u32;
                            for step in 0..128u32 {
                                let zr2 = zr * zr;
                                let zi2 = zi * zi;
                                let nr = match r {
                                    0 => fma(zr, zr, -zi2) + cr,
                                    1 => zr2 - zi2 + cr,
                                    2 => fma(-zi, zi, zr2) + cr,
                                    3 => fma(zr, zr, cr - zi2),
                                    4 => fma(-zi, zi, zr2 + cr),
                                    5 => fma(-zi, zi, cr + zr2),
                                    6 => fma(zr, zr, cr) - zi2,
                                    7 => zr2 + cr - zi2,
                                    8 => fma(zr, zr, -zi2 + cr),
                                    9 => fma(zr, zr, cr + -zi2),
                                    10 => fma(-zi, zi, fma(zr, zr, cr)),
                                    11 => fma(-zi, zi, 0.0) + fma(zr, zr, cr),
                                    12 => fma(zr, zr, fma(-zi, zi, cr)),
                                    _ => fma(-zi, zi, fma(zr, zr, 0.0) + cr),
                                };
                                let ni = match i {
                                    0 => fma(2.0 * zr, zi, ci2),
                                    1 => 2.0 * zr * zi + ci2,
                                    2 => fma(2.0 * zr, zi, 0.0) + ci2,
                                    3 => 2.0 * fma(zr, zi, 0.0) + ci2,
                                    _ => fma(2.0 * zr, zi, ci2),
                                };
                                zr = nr;
                                zi = ni;
                                let mag = match e {
                                    0 => fma(zr, zr, zi * zi),
                                    1 => zr * zr + zi * zi,
                                    2 => fma(zi, zi, zr * zr),
                                    _ => fma(zr, zr, fma(zi, zi, 0.0)),
                                };
                                if mag > 4.0 {
                                    escape = step + 1;
                                    break;
                                }
                            }
                            let grey = ((escape as f32 / 128.0) * 255.0).round() as u8;
                            if gpu.pixels()[(y * w + x) as usize].r != grey {
                                mismatches += 1;
                            }
                        }
                    }
                }
                results.push((mismatches, r, i, e));
            }
        }
    }
    results.sort();
    for (m, r, i, e) in results.iter().take(6) {
        eprintln!("mandel r={r} i={i} e={e} mismatches={m}");
    }
}

#[test]
fn lens_and_dents_gpu_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    let mut alpha_surface = Surface::new(13, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(("alpha".to_string(), alpha_surface));
    surfaces.push((
        "flat".to_string(),
        Surface::new(11, 6, Rgba8::new(200, 100, 50, 128)),
    ));

    for (_name, surface) in &surfaces {
        for amount in [
            0.0f32,
            0.25,
            -0.25,
            0.5,
            -0.5,
            0.75,
            -0.75,
            1.0,
            -1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            2.0,
            -2.0,
        ] {
            let spec = EffectSpec::Lens { amount };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for scale in [0.0f32, 4.0, 8.0, 32.0, 64.0, 256.0, 1000.0, f32::NAN, -1.0] {
            for depth in [
                0.0f32,
                1.0,
                4.0,
                8.0,
                32.0,
                100.0,
                -5.0,
                f32::NAN,
                f32::INFINITY,
            ] {
                let spec = EffectSpec::Dents { scale, depth };
                assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
            }
        }
    }

    // Identities are byte-exact: Lens amount 0 and Dents depth 0.
    let source = effect_surface_of(13, 7);
    for spec in [
        EffectSpec::Lens { amount: 0.0 },
        EffectSpec::Dents {
            scale: 32.0,
            depth: 0.0,
        },
    ] {
        let out = engine
            .apply_effect(&source, &spec)
            .expect("GPU distortion identity");
        assert_eq!(out.pixels(), source.pixels(), "{spec:?} must be identity");
    }
    // Flat surfaces sample the same RGBA everywhere.
    let flat = Surface::new(11, 6, Rgba8::new(200, 100, 50, 128));
    for spec in [
        EffectSpec::Lens { amount: 1.0 },
        EffectSpec::Dents {
            scale: 8.0,
            depth: 16.0,
        },
    ] {
        let out = engine
            .apply_effect(&flat, &spec)
            .expect("GPU distortion flat");
        assert_eq!(
            out.pixels(),
            flat.pixels(),
            "{spec:?}: flat image byte-exact"
        );
    }
    // 1x1 is a clone.
    let single = Surface::new(1, 1, Rgba8::new(10, 20, 30, 42));
    for spec in [
        EffectSpec::Lens { amount: -1.0 },
        EffectSpec::Dents {
            scale: 8.0,
            depth: 4.0,
        },
    ] {
        let out = engine
            .apply_effect(&single, &spec)
            .expect("GPU distortion 1x1");
        assert_eq!(out.pixels()[0].to_array(), [10, 20, 30, 42]);
    }
    // Lens keeps centre and corners fixed for various strengths.
    let mut canvas = effect_surface_of(31, 21);
    for y in 0..21 {
        for x in 0..31 {
            canvas.set(
                Point::new(x, y),
                Rgba8::new(
                    ((x * 37 + y * 11) % 256) as u8,
                    ((x * 13 + y * 29) % 256) as u8,
                    ((x * 7 + y * 53) % 256) as u8,
                    ((x * 31 + y * 17) % 256) as u8,
                ),
            );
        }
    }
    for amount in [-1.0f32, 0.5, 1.0] {
        let out = engine
            .apply_effect(&canvas, &EffectSpec::Lens { amount })
            .expect("GPU lens stability");
        for point in [(15, 10), (0, 0), (30, 0), (0, 20), (30, 20)] {
            assert_eq!(
                out.get(Point::new(point.0, point.1)).unwrap(),
                canvas.get(Point::new(point.0, point.1)).unwrap(),
                "lens amount {amount}: {point:?} must stay fixed"
            );
        }
    }
    // Dents is deterministic and depends on scale/depth.
    let dents = EffectSpec::Dents {
        scale: 8.0,
        depth: 8.0,
    };
    let first = engine.apply_effect(&canvas, &dents).expect("GPU dents");
    let second = engine.apply_effect(&canvas, &dents).expect("GPU dents");
    assert_eq!(first.pixels(), second.pixels(), "Dents deterministisch");
    let other_depth = engine
        .apply_effect(
            &canvas,
            &EffectSpec::Dents {
                scale: 8.0,
                depth: 4.0,
            },
        )
        .expect("GPU dents other depth");
    assert_ne!(
        first.pixels(),
        other_depth.pixels(),
        "depth must have an effect"
    );
    let other_scale = engine
        .apply_effect(
            &canvas,
            &EffectSpec::Dents {
                scale: 64.0,
                depth: 8.0,
            },
        )
        .expect("GPU dents other scale");
    assert_ne!(
        first.pixels(),
        other_scale.pixels(),
        "scale must have an effect"
    );
}

#[test]
fn bevel_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    // Opaque halftone step: left opaque, right transparent (alpha edge).
    let mut step = Surface::new(17, 9, Rgba8::new(128, 128, 128, 0));
    for y in 0..9 {
        for x in 0..17 {
            let alpha = if x < 8 { 255 } else { 0 };
            step.set(Point::new(x, y), Rgba8::new(128, 128, 128, alpha));
        }
    }
    surfaces.push(("alpha step".to_string(), step));
    surfaces.push((
        "full alpha".to_string(),
        Surface::new(11, 6, Rgba8::opaque(200, 100, 50)),
    ));
    surfaces.push((
        "transparent".to_string(),
        Surface::new(11, 6, Rgba8::new(200, 100, 50, 0)),
    ));

    for (_name, surface) in &surfaces {
        for angle_degrees in [
            0.0f32,
            45.0,
            90.0,
            135.0,
            180.0,
            225.0,
            270.0,
            360.0,
            f32::NAN,
            f32::INFINITY,
            -45.0,
            720.0,
        ] {
            for strength in [
                0.0f32,
                0.1,
                0.5,
                1.0,
                2.0,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                -1.0,
                3.0,
            ] {
                let spec = EffectSpec::Bevel {
                    angle_degrees,
                    strength,
                };
                assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
            }
        }
    }

    // strength 0 is the byte-exact identity.
    let source = effect_surface_of(13, 7);
    let out = engine
        .apply_effect(
            &source,
            &EffectSpec::Bevel {
                angle_degrees: 45.0,
                strength: 0.0,
            },
        )
        .expect("GPU bevel identity");
    assert_eq!(out.pixels(), source.pixels(), "strength 0 -> Identity");

    // Flat/full or fully transparent alpha has no gradient -> unchanged.
    for spec in [
        EffectSpec::Bevel {
            angle_degrees: 45.0,
            strength: 1.0,
        },
        EffectSpec::Bevel {
            angle_degrees: 200.0,
            strength: 2.0,
        },
    ] {
        let full = Surface::new(11, 6, Rgba8::opaque(200, 100, 50));
        let out = engine
            .apply_effect(&full, &spec)
            .expect("GPU bevel full alpha");
        assert_eq!(
            out.pixels(),
            full.pixels(),
            "{spec:?}: volle alpha unchanged"
        );
        let transparent = Surface::new(11, 6, Rgba8::new(200, 100, 50, 0));
        let out = engine
            .apply_effect(&transparent, &spec)
            .expect("GPU bevel transparent");
        assert_eq!(
            out.pixels(),
            transparent.pixels(),
            "{spec:?}: transparent unchanged"
        );
    }
    // 1x1 has no neighbours -> unchanged.
    let single = Surface::new(1, 1, Rgba8::new(10, 20, 30, 42));
    let out = engine
        .apply_effect(
            &single,
            &EffectSpec::Bevel {
                angle_degrees: 45.0,
                strength: 1.0,
            },
        )
        .expect("GPU bevel 1x1");
    assert_eq!(out.pixels()[0].to_array(), [10, 20, 30, 42]);

    // Direction: angle 0 brightens the alpha edge, angle 180 darkens it.
    let step = surfaces[5].1.clone();
    let bright = engine
        .apply_effect(
            &step,
            &EffectSpec::Bevel {
                angle_degrees: 0.0,
                strength: 1.0,
            },
        )
        .expect("GPU bevel direction 0");
    let dark = engine
        .apply_effect(
            &step,
            &EffectSpec::Bevel {
                angle_degrees: 180.0,
                strength: 1.0,
            },
        )
        .expect("GPU bevel direction 180");
    for x in [7, 8] {
        let input_pixel = step.get(Point::new(x, 4)).unwrap();
        let bright_pixel = bright.get(Point::new(x, 4)).unwrap();
        let dark_pixel = dark.get(Point::new(x, 4)).unwrap();
        assert!(
            bright_pixel.r > input_pixel.r,
            "angle 0 must lighten the edge ({x}): {} vs {}",
            bright_pixel.r,
            input_pixel.r
        );
        assert!(
            dark_pixel.r < input_pixel.r,
            "angle 180 must darken the edge ({x}): {} vs {}",
            dark_pixel.r,
            input_pixel.r
        );
        assert_eq!(bright_pixel.a, input_pixel.a, "Alpha at {x}");
        assert_eq!(dark_pixel.a, input_pixel.a, "Alpha at {x}");
    }
}

#[test]
fn bevel_reference_values() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // 6x4, RGB 100, alpha left 255 / right 0.
    let mut surface = Surface::new(6, 4, Rgba8::new(100, 100, 100, 0));
    for y in 0..4 {
        for x in 0..3 {
            surface.set(Point::new(x, y), Rgba8::new(100, 100, 100, 255));
        }
    }
    let out = engine
        .apply_effect(
            &surface,
            &EffectSpec::Bevel {
                angle_degrees: 0.0,
                strength: 1.0,
            },
        )
        .expect("GPU bevel reference 0");
    for y in 0..4 {
        for x in [0, 1] {
            let pixel = out.get(Point::new(x, y)).unwrap();
            assert_eq!(
                (pixel.r, pixel.g, pixel.b, pixel.a),
                (100, 100, 100, 255),
                "left unchanged ({x},{y})"
            );
        }
        for x in [2, 3] {
            let pixel = out.get(Point::new(x, y)).unwrap();
            let input = surface.get(Point::new(x, y)).unwrap();
            assert_eq!(
                (pixel.r, pixel.g, pixel.b),
                (255, 255, 255),
                "bright transition ({x},{y})"
            );
            assert_eq!(pixel.a, input.a, "Alpha ({x},{y})");
        }
        for x in [4, 5] {
            let pixel = out.get(Point::new(x, y)).unwrap();
            assert_eq!(
                (pixel.r, pixel.g, pixel.b, pixel.a),
                (100, 100, 100, 0),
                "right unchanged ({x},{y})"
            );
        }
    }
    // angle 180 darkens the transition to black; angle 90 (vertical edge with
    // horizontal light) leaves it unchanged.
    for (angle, expected) in [(180.0f32, 0u8), (90.0, 100)] {
        let out = engine
            .apply_effect(
                &surface,
                &EffectSpec::Bevel {
                    angle_degrees: angle,
                    strength: 1.0,
                },
            )
            .expect("GPU bevel reference angle");
        for x in [2, 3] {
            let pixel = out.get(Point::new(x, 1)).unwrap();
            assert!(
                (i16::from(pixel.r) - i16::from(expected)).abs() <= 1,
                "angle {angle} x={x}: {} expected {expected}",
                pixel.r
            );
        }
    }
    // Reversed alpha step: angle 0 darkens.
    // Reversed orientation: transparent left, opaque right.
    let mut reversed = Surface::new(6, 4, Rgba8::new(100, 100, 100, 0));
    for y in 0..4 {
        for x in 3..6 {
            reversed.set(Point::new(x, y), Rgba8::new(100, 100, 100, 255));
        }
    }
    let out = engine
        .apply_effect(
            &reversed,
            &EffectSpec::Bevel {
                angle_degrees: 0.0,
                strength: 1.0,
            },
        )
        .expect("GPU bevel reversed");
    for x in [2, 3] {
        assert!(
            out.get(Point::new(x, 1)).unwrap().r <= 1,
            "the reversed step must darken (x={x})"
        );
    }
    // Weak step alpha 255 <-> 128, base RGB 0: strength 1 -> 127, strength 2 -> 254.
    let mut weak = Surface::new(6, 4, Rgba8::new(0, 0, 0, 128));
    for y in 0..4 {
        for x in 0..3 {
            weak.set(Point::new(x, y), Rgba8::new(0, 0, 0, 255));
        }
    }
    for (strength, expected) in [(1.0f32, 127u8), (2.0, 254)] {
        let out = engine
            .apply_effect(
                &weak,
                &EffectSpec::Bevel {
                    angle_degrees: 0.0,
                    strength,
                },
            )
            .expect("GPU bevel weak step");
        let pixel = out.get(Point::new(2, 1)).unwrap();
        assert!(
            (i16::from(pixel.r) - i16::from(expected)).abs() <= 2,
            "weak step strength {strength}: {} expected {expected}",
            pixel.r
        );
    }
    // NaN/clamps: NaN angle == 45, NaN strength == 0.5, angle 1000 == 360,
    // strength 100 == 2, strength -1 == 0 (identity).
    let gradient = effect_surface_of(9, 5);
    let pairs = [
        (
            EffectSpec::Bevel {
                angle_degrees: f32::NAN,
                strength: 1.0,
            },
            EffectSpec::Bevel {
                angle_degrees: 45.0,
                strength: 1.0,
            },
        ),
        (
            EffectSpec::Bevel {
                angle_degrees: 0.0,
                strength: f32::NAN,
            },
            EffectSpec::Bevel {
                angle_degrees: 0.0,
                strength: 0.5,
            },
        ),
        (
            EffectSpec::Bevel {
                angle_degrees: 1000.0,
                strength: 1.0,
            },
            EffectSpec::Bevel {
                angle_degrees: 360.0,
                strength: 1.0,
            },
        ),
        (
            EffectSpec::Bevel {
                angle_degrees: 0.0,
                strength: 100.0,
            },
            EffectSpec::Bevel {
                angle_degrees: 0.0,
                strength: 2.0,
            },
        ),
    ];
    for (a, b) in pairs {
        let first = engine
            .apply_effect(&gradient, &a)
            .expect("GPU bevel clamp a");
        let second = engine
            .apply_effect(&gradient, &b)
            .expect("GPU bevel clamp b");
        assert_eq!(first.pixels(), second.pixels(), "{a:?} == {b:?}");
    }
    let out = engine
        .apply_effect(
            &gradient,
            &EffectSpec::Bevel {
                angle_degrees: 0.0,
                strength: -1.0,
            },
        )
        .expect("GPU bevel negative strength");
    assert_eq!(out.pixels(), gradient.pixels(), "strength -1 -> Identity");
}

#[test]
fn polar_inversion_and_soften_gpu_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    let mut alpha_surface = Surface::new(13, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(("alpha".to_string(), alpha_surface));
    surfaces.push((
        "flat".to_string(),
        Surface::new(11, 6, Rgba8::new(200, 100, 50, 128)),
    ));

    for (_name, surface) in &surfaces {
        for amount in [
            0.0f32,
            0.25,
            -0.25,
            0.5,
            -0.5,
            1.0,
            -1.0,
            2.0,
            -2.0,
            4.0,
            -4.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            5.0,
            -5.0,
        ] {
            let spec = EffectSpec::PolarInversion { amount };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
        for amount in [
            0.0f32,
            0.01,
            0.0625,
            0.1,
            0.25,
            0.5,
            0.75,
            1.0,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            -1.0,
            2.0,
        ] {
            let spec = EffectSpec::Soften { amount };
            assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
        }
    }

    // Identities are byte-exact.
    let source = effect_surface_of(13, 7);
    for spec in [
        EffectSpec::PolarInversion { amount: 0.0 },
        EffectSpec::Soften { amount: 0.0 },
    ] {
        let out = engine
            .apply_effect(&source, &spec)
            .expect("GPU soften identity");
        assert_eq!(out.pixels(), source.pixels(), "{spec:?} must be identity");
    }
    // Flat surfaces stay unchanged for both effects.
    let flat = Surface::new(11, 6, Rgba8::new(200, 100, 50, 128));
    for spec in [
        EffectSpec::PolarInversion { amount: 1.0 },
        EffectSpec::Soften { amount: 1.0 },
    ] {
        let out = engine.apply_effect(&flat, &spec).expect("GPU soften flat");
        assert_eq!(
            out.pixels(),
            flat.pixels(),
            "{spec:?}: flat image unchanged"
        );
    }
    // 1x1 is unchanged.
    let single = Surface::new(1, 1, Rgba8::new(10, 20, 30, 42));
    for spec in [
        EffectSpec::PolarInversion { amount: 2.0 },
        EffectSpec::Soften { amount: 0.5 },
    ] {
        let out = engine.apply_effect(&single, &spec).expect("GPU soften 1x1");
        assert_eq!(out.pixels()[0].to_array(), [10, 20, 30, 42]);
    }
    // Polar inversion: centre and corners are fixed points.
    let canvas = effect_surface_of(31, 21);
    for amount in [-1.0f32, 0.5, 2.0, 4.0] {
        let out = engine
            .apply_effect(&canvas, &EffectSpec::PolarInversion { amount })
            .expect("GPU polar inversion stability");
        for point in [(15, 10), (0, 0), (30, 0), (0, 20), (30, 20)] {
            assert_eq!(
                out.get(Point::new(point.0, point.1)).unwrap(),
                canvas.get(Point::new(point.0, point.1)).unwrap(),
                "polar inversion amount {amount}: {point:?} must stay fixed"
            );
        }
    }
    // Soften is a blur: a sharp impulse spreads.
    let mut impulse = Surface::new(9, 9, Rgba8::BLACK);
    impulse.set(Point::new(4, 4), Rgba8::WHITE);
    let out = engine
        .apply_effect(&impulse, &EffectSpec::Soften { amount: 1.0 })
        .expect("GPU soften impulse");
    let centre = out.get(Point::new(4, 4)).unwrap();
    assert!(centre.r < 255, "impulse must blur, was {}", centre.r);
    assert_eq!(centre.a, 255);
    assert!(
        out.get(Point::new(3, 4)).unwrap().r > 0,
        "Nachbar aufgehellt"
    );
}

#[test]
fn polar_soften_reference_values() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let source = effect_surface_of(13, 7);
    // PolarInversion clamps: 100 == 4, -100 == -4, NaN == 0 (identity).
    let pairs = [
        (
            EffectSpec::PolarInversion { amount: 100.0 },
            EffectSpec::PolarInversion { amount: 4.0 },
        ),
        (
            EffectSpec::PolarInversion { amount: -100.0 },
            EffectSpec::PolarInversion { amount: -4.0 },
        ),
    ];
    for (a, b) in pairs {
        let first = engine.apply_effect(&source, &a).expect("GPU polar clamp a");
        let second = engine.apply_effect(&source, &b).expect("GPU polar clamp b");
        assert_eq!(first.pixels(), second.pixels(), "{a:?} == {b:?}");
    }
    let identity = engine
        .apply_effect(&source, &EffectSpec::PolarInversion { amount: f32::NAN })
        .expect("GPU polar NaN");
    assert_eq!(
        identity.pixels(),
        source.pixels(),
        "NaN -> amount 0 -> Identity"
    );
    let positive = engine
        .apply_effect(&source, &EffectSpec::PolarInversion { amount: 1.0 })
        .expect("GPU polar +1");
    let negative = engine
        .apply_effect(&source, &EffectSpec::PolarInversion { amount: -1.0 })
        .expect("GPU polar -1");
    assert_ne!(positive.pixels(), negative.pixels(), "+1 and -1 differ");

    // Soften(amount) == GaussianBlur(amount*8).
    for (amount, radius) in [(1.0f32, 8.0f32), (0.5, 4.0), (0.25, 2.0), (0.125, 1.0)] {
        let softened = engine
            .apply_effect(&source, &EffectSpec::Soften { amount })
            .expect("GPU soften");
        let blurred = engine
            .apply_effect(&source, &EffectSpec::GaussianBlur { radius })
            .expect("GPU gaussian");
        assert_eq!(
            softened.pixels(),
            blurred.pixels(),
            "Soften {amount} == GaussianBlur {radius}"
        );
    }
    let clamped = engine
        .apply_effect(&source, &EffectSpec::Soften { amount: 100.0 })
        .expect("GPU soften clamp");
    let full = engine
        .apply_effect(&source, &EffectSpec::Soften { amount: 1.0 })
        .expect("GPU soften full");
    assert_eq!(clamped.pixels(), full.pixels(), "amount 100 == 1");
    let nan = engine
        .apply_effect(&source, &EffectSpec::Soften { amount: f32::NAN })
        .expect("GPU soften NaN");
    assert_eq!(nan.pixels(), source.pixels(), "NaN -> 0 -> Identity");
}

#[test]
fn reduce_noise_gpu_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surfaces = Vec::new();
    for (width, height) in [(1u32, 1u32), (3, 2), (13, 7), (33, 21), (70, 5)] {
        surfaces.push((
            format!("{width}x{height}"),
            effect_surface_of(width, height),
        ));
    }
    let mut alpha_surface = Surface::new(13, 5, Rgba8::TRANSPARENT);
    for (index, pixel) in alpha_surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 7) as u8,
            (index * 13) as u8,
            (index * 29) as u8,
            (index * 37) as u8,
        );
    }
    surfaces.push(("alpha".to_string(), alpha_surface));
    surfaces.push((
        "flat".to_string(),
        Surface::new(11, 6, Rgba8::new(200, 100, 50, 128)),
    ));
    // High-frequency checkerboard: strong noise reduction must flatten it.
    let mut noisy = Surface::new(21, 13, Rgba8::BLACK);
    for y in 0..13 {
        for x in 0..21 {
            let value = if (x + y) % 2 == 0 { 30 } else { 220 };
            noisy.set(Point::new(x, y), Rgba8::new(value, value, value, 255));
        }
    }
    surfaces.push(("noisy".to_string(), noisy.clone()));

    for (_name, surface) in &surfaces {
        for radius in [0u32, 1, 2, 3, 4, 5, 6, 100] {
            for strength in [
                0.0f32,
                0.1,
                0.25,
                0.5,
                0.75,
                1.0,
                f32::NAN,
                f32::INFINITY,
                f32::NEG_INFINITY,
                -1.0,
                2.0,
            ] {
                let spec = EffectSpec::ReduceNoise { radius, strength };
                assert_effect_matches_cpu(&mut engine, surface, &spec, 2);
            }
        }
    }

    // strength <= 0 is the byte-exact identity.
    let source = effect_surface_of(13, 7);
    for strength in [0.0f32, -1.0, f32::NEG_INFINITY] {
        let out = engine
            .apply_effect(
                &source,
                &EffectSpec::ReduceNoise {
                    radius: 2,
                    strength,
                },
            )
            .expect("GPU reduce noise identity");
        assert_eq!(
            out.pixels(),
            source.pixels(),
            "strength {strength} -> Identity"
        );
    }
    // 1x1 is unchanged.
    let single = Surface::new(1, 1, Rgba8::new(10, 20, 30, 42));
    let out = engine
        .apply_effect(
            &single,
            &EffectSpec::ReduceNoise {
                radius: 3,
                strength: 1.0,
            },
        )
        .expect("GPU reduce noise 1x1");
    assert_eq!(out.pixels()[0].to_array(), [10, 20, 30, 42]);
    // Alpha stays byte-identical on arbitrary alpha.
    let reference = effect_surface_of(9, 9);
    let out = engine
        .apply_effect(
            &reference,
            &EffectSpec::ReduceNoise {
                radius: 2,
                strength: 1.0,
            },
        )
        .expect("GPU reduce noise alpha");
    for (input_pixel, output_pixel) in reference.pixels().iter().zip(out.pixels()) {
        assert_eq!(input_pixel.a, output_pixel.a, "alpha byte-identical");
    }
    // Noise reduction lowers the checkerboard spread; radius and strength act.
    let mut spread_before = 0i32;
    for pixel in noisy.pixels() {
        spread_before += (i32::from(pixel.r) - 125).abs();
    }
    let flat = engine
        .apply_effect(
            &noisy,
            &EffectSpec::ReduceNoise {
                radius: 2,
                strength: 1.0,
            },
        )
        .expect("GPU reduce noise checkerboard");
    let mut spread_after = 0i32;
    for pixel in flat.pixels() {
        spread_after += (i32::from(pixel.r) - 125).abs();
    }
    assert!(
        spread_after < spread_before,
        "noise must be reduced: {spread_after} < {spread_before}"
    );
    let weak = engine
        .apply_effect(
            &noisy,
            &EffectSpec::ReduceNoise {
                radius: 2,
                strength: 0.1,
            },
        )
        .expect("GPU reduce noise weak");
    let small = engine
        .apply_effect(
            &noisy,
            &EffectSpec::ReduceNoise {
                radius: 1,
                strength: 1.0,
            },
        )
        .expect("GPU reduce noise small radius");
    let large = engine
        .apply_effect(
            &noisy,
            &EffectSpec::ReduceNoise {
                radius: 5,
                strength: 1.0,
            },
        )
        .expect("GPU reduce noise large radius");
    assert_ne!(flat.pixels(), weak.pixels(), "strength must have an effect");
    assert_ne!(flat.pixels(), small.pixels(), "radius must have an effect");
    assert_ne!(small.pixels(), large.pixels(), "radius 1 vs 5");
}

#[test]
fn reduce_noise_reference_values() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    // 9x9 background RGB 100 with a bright centre pixel 200.
    let mut surface = Surface::new(9, 9, Rgba8::new(100, 100, 100, 255));
    surface.set(Point::new(4, 4), Rgba8::new(200, 200, 200, 255));
    let centre = |out: &Surface| out.get(Point::new(4, 4)).unwrap().r;
    for (radius, strength, expected) in [(1u32, 1.0f32, 117u8), (1, 0.5, 113), (2, 1.0, 106)] {
        let out = engine
            .apply_effect(&surface, &EffectSpec::ReduceNoise { radius, strength })
            .expect("GPU reduce noise reference");
        let value = centre(&out);
        assert!(
            (i16::from(value) - i16::from(expected)).abs() <= 2,
            "radius {radius} strength {strength}: {value} expected {expected}"
        );
    }
    // Clamps: radius 0 == 1, radius 100 == 5, strength NaN == 0.5, 100 == 1.
    let pairs = [
        (
            EffectSpec::ReduceNoise {
                radius: 0,
                strength: 1.0,
            },
            EffectSpec::ReduceNoise {
                radius: 1,
                strength: 1.0,
            },
        ),
        (
            EffectSpec::ReduceNoise {
                radius: 100,
                strength: 1.0,
            },
            EffectSpec::ReduceNoise {
                radius: 5,
                strength: 1.0,
            },
        ),
        (
            EffectSpec::ReduceNoise {
                radius: 2,
                strength: f32::NAN,
            },
            EffectSpec::ReduceNoise {
                radius: 2,
                strength: 0.5,
            },
        ),
        (
            EffectSpec::ReduceNoise {
                radius: 2,
                strength: 100.0,
            },
            EffectSpec::ReduceNoise {
                radius: 2,
                strength: 1.0,
            },
        ),
    ];
    for (a, b) in pairs {
        let first = engine
            .apply_effect(&surface, &a)
            .expect("GPU reduce noise clamp a");
        let second = engine
            .apply_effect(&surface, &b)
            .expect("GPU reduce noise clamp b");
        assert_eq!(first.pixels(), second.pixels(), "{a:?} == {b:?}");
    }
    let identity = engine
        .apply_effect(
            &surface,
            &EffectSpec::ReduceNoise {
                radius: 2,
                strength: -1.0,
            },
        )
        .expect("GPU reduce noise negative");
    assert_eq!(
        identity.pixels(),
        surface.pixels(),
        "strength -1 -> Identity"
    );
    // Edge preservation: left black / right white; strength 1 keeps the white
    // side at 255, strength 0.5 mixes it (~204).
    let mut edge = Surface::new(9, 9, Rgba8::BLACK);
    for y in 0..9 {
        for x in 5..9 {
            edge.set(Point::new(x, y), Rgba8::WHITE);
        }
    }
    let strong = engine
        .apply_effect(
            &edge,
            &EffectSpec::ReduceNoise {
                radius: 1,
                strength: 1.0,
            },
        )
        .expect("GPU reduce noise edge strong");
    assert_eq!(
        strong.get(Point::new(5, 4)).unwrap().r,
        255,
        "the edge is preserved at strength 1"
    );
    let mixed = engine
        .apply_effect(
            &edge,
            &EffectSpec::ReduceNoise {
                radius: 1,
                strength: 0.5,
            },
        )
        .expect("GPU reduce noise edge mixed");
    let value = mixed.get(Point::new(5, 4)).unwrap().r;
    assert!(
        (i16::from(value) - 204).abs() <= 2,
        "strength 0.5 edge: {value} expected ~204"
    );
    // Flat surface is byte-exact.
    let flat = Surface::new(11, 6, Rgba8::new(200, 100, 50, 128));
    let out = engine
        .apply_effect(
            &flat,
            &EffectSpec::ReduceNoise {
                radius: 5,
                strength: 1.0,
            },
        )
        .expect("GPU reduce noise flat");
    assert_eq!(out.pixels(), flat.pixels(), "flat image byte-exact");
}

fn adjustment_document() -> Document {
    let mut doc = Document::new(6, 5);
    for y in 0..5 {
        for x in 0..6 {
            doc.active_layer_mut().surface.set(
                Point::new(x, y),
                Rgba8::new((x * 35) as u8, (y * 45) as u8, (30 + x * 17) as u8, 255),
            );
        }
    }
    doc
}

fn add_adjustment(doc: &mut Document, spec: EffectSpec, opacity: f32) -> usize {
    let index = doc.add_layer(spec.label());
    doc.layers_mut()[index].adjustment = Some(spec);
    doc.layers_mut()[index].opacity = opacity;
    index
}

#[test]
fn every_adjustment_type_matches_cpu_on_gpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    for spec in [
        EffectSpec::BrightnessContrast {
            brightness: 0.2,
            contrast: -0.1,
        },
        EffectSpec::Levels {
            black: 0.1,
            white: 0.9,
            gamma: 1.3,
        },
        EffectSpec::Threshold { level: 0.45 },
        EffectSpec::HueSaturation {
            hue: 45.0,
            saturation: 0.2,
            lightness: -0.1,
        },
        EffectSpec::Exposure { amount: 0.7 },
        EffectSpec::Curves {
            points: [0, 32, 140, 220, 255],
        },
    ] {
        let mut doc = adjustment_document();
        add_adjustment(&mut doc, spec, 1.0);
        engine.composite(&doc);
        assert_matches_cpu(&engine, &doc, 1, spec.label());
        assert_eq!(engine.last_adjustment_passes(), 1);
    }
}

#[test]
fn stacked_grouped_masked_and_opacity_adjustments_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut stacked = adjustment_document();
    add_adjustment(&mut stacked, EffectSpec::Exposure { amount: 0.5 }, 0.6);
    add_adjustment(
        &mut stacked,
        EffectSpec::Curves {
            points: [0, 20, 128, 235, 255],
        },
        1.0,
    );
    engine.composite(&stacked);
    assert_matches_cpu(&engine, &stacked, 1, "stacked adjustments");
    assert_eq!(engine.last_adjustment_passes(), 2);

    let mut grouped = adjustment_document();
    let group = grouped.add_group("Group");
    let child = grouped
        .add_layer_to_group(group, "Adjusted child")
        .expect("child");
    for y in 0..5 {
        for x in 0..6 {
            grouped.layers_mut()[group].children_mut()[child]
                .surface
                .set(
                    Point::new(x, y),
                    Rgba8::new((20 + x * 20) as u8, (30 + y * 25) as u8, 180, 220),
                );
        }
    }
    grouped.layers_mut()[group].children_mut()[child].adjustment =
        Some(EffectSpec::Exposure { amount: 0.8 });
    grouped.layers_mut()[group].opacity = 0.75;
    grouped.layers_mut()[group].blend_mode = BlendMode::Overlay;
    engine.composite(&grouped);
    assert_matches_cpu(&engine, &grouped, 1, "adjustment inside group");

    let mut masked = adjustment_document();
    let mut selection = vpaint_core::Selection::empty(6, 5);
    for y in 0..5 {
        selection.set_coverage(Point::new(1, y), 200);
    }
    masked.active_layer_mut().mask = Some(vpaint_core::LayerMask::from_selection(&selection));
    add_adjustment(&mut masked, EffectSpec::Threshold { level: 0.4 }, 1.0);
    engine.composite(&masked);
    assert_matches_cpu(&engine, &masked, 1, "masked layer below adjustment");
}

#[test]
fn hidden_disabled_zero_opacity_and_empty_adjustments_match_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut doc = adjustment_document();
    let hidden = add_adjustment(&mut doc, EffectSpec::Exposure { amount: 3.0 }, 1.0);
    doc.layers_mut()[hidden].visible = false;
    let disabled = add_adjustment(&mut doc, EffectSpec::Threshold { level: 0.5 }, 1.0);
    doc.layers_mut()[disabled].adjustment_enabled = false;
    let zero = add_adjustment(&mut doc, EffectSpec::Exposure { amount: 2.0 }, 0.0);
    doc.layers_mut()[zero].opacity = 0.0;
    engine.composite(&doc);
    assert_matches_cpu(&engine, &doc, 0, "hidden/disabled/zero opacity");
    assert_eq!(engine.last_adjustment_passes(), 0);

    doc.active_layer_mut().surface.clear();
    engine.composite(&doc);
    assert_matches_cpu(&engine, &doc, 0, "transparent adjustment canvas");

    let normal = parity_document(BlendMode::Normal);
    doc.layers_mut()[hidden].visible = true;
    engine.composite(&doc);
    assert_eq!(
        engine.last_adjustment_passes(),
        1,
        "sanity: active path ran"
    );
    engine.composite(&normal);
    assert_eq!(
        engine.last_adjustment_passes(),
        0,
        "no-adjustment fast path"
    );
    assert_matches_cpu(&engine, &normal, 0, "normal compositor unchanged");
}

#[test]
fn revision_cache_tracks_undo_redo_masks_transforms_and_reload() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut doc = parity_document(BlendMode::Overlay);
    let mut history = vpaint_core::History::default();
    history.record_labeled(doc.snapshot(), "before");
    engine.composite(&doc);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0);

    doc.layers_mut()[0].surface.set(Point::ZERO, Rgba8::BLUE);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_matches_cpu(&engine, &doc, 0, "mutated revision");

    doc.restore(history.undo(&doc).expect("undo"));
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_matches_cpu(&engine, &doc, 0, "undo revision");
    doc.restore(history.redo(&doc).expect("redo"));
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_matches_cpu(&engine, &doc, 0, "redo revision");

    doc.layers_mut()[0].mask = Some(vpaint_core::LayerMask::from_selection(
        &vpaint_core::Selection::full(6, 5),
    ));
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 0, "unchanged mask revision");
    doc.layers_mut()[0]
        .mask
        .as_mut()
        .unwrap()
        .surface
        .pixels_mut()[0]
        .a = 0;
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_matches_cpu(&engine, &doc, 0, "mask mutation");

    assert!(doc.flip_active_layer_horizontal());
    engine.composite(&doc);
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_matches_cpu(&engine, &doc, 0, "transform replacement");

    let reloaded = Document::from_layers(
        6,
        5,
        "reload",
        vec![Layer::new(
            0,
            "replacement",
            Surface::new(6, 5, Rgba8::GREEN),
        )],
    )
    .expect("reload");
    engine.composite(&reloaded);
    assert_eq!(engine.last_layer_uploads(), 1);
    assert_matches_cpu(&engine, &reloaded, 0, "new surface identity");
    engine.composite(&reloaded);
    assert_eq!(engine.last_layer_uploads(), 0);
}

#[test]
fn bit_crush_edges_and_vertical_dropout_are_bit_exact_on_odd_sizes() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surface = Surface::transparent(7, 5);
    for (index, pixel) in surface.pixels_mut().iter_mut().enumerate() {
        *pixel = Rgba8::new(
            (index * 37) as u8,
            (index * 61) as u8,
            (index * 97) as u8,
            (index * 19) as u8,
        );
    }
    let mut specs = vec![
        EffectSpec::BitCrush {
            shift_r: 0,
            shift_g: 6,
            shift_b: 0,
            mask: 0,
            xor_x: 3,
            xor_y: 5,
            amount: 1.0,
        },
        EffectSpec::BitCrush {
            shift_r: 6,
            shift_g: 6,
            shift_b: 6,
            mask: 255,
            xor_x: 3,
            xor_y: 5,
            amount: 0.5,
        },
        EffectSpec::BitCrush {
            shift_r: 0,
            shift_g: 0,
            shift_b: 0,
            mask: 0,
            xor_x: 0,
            xor_y: 0,
            amount: 0.0,
        },
    ];
    for axis in 0..=1 {
        for mode in 0..=3 {
            specs.push(EffectSpec::SignalDropout {
                chance: 255,
                max_bars: 2,
                max_width: 3,
                mode,
                seed: 7,
                axis,
            });
        }
    }
    for spec in specs {
        assert_effect_matches_cpu(&mut engine, &surface, &spec, 0);
    }
}

#[test]
fn ai_upscale_gpu_matches_cpu_on_odd_sizes_and_preserves_alpha() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surface = Surface::transparent(3, 5);
    for y in 0..5 {
        for x in 0..3 {
            let alpha = if x == 0 { 0 } else { 200 };
            surface.set(
                Point::new(x, y),
                Rgba8::new((x * 80) as u8, (y * 40) as u8, 30, alpha),
            );
        }
    }
    surface.set(Point::new(1, 2), Rgba8::new(0, 0, 0, 255));
    surface.set(Point::new(2, 2), Rgba8::new(255, 255, 255, 255));
    for factor in [2u32, 4] {
        let cpu = vpaint_core::upscale_surface(&surface, factor).expect("cpu upscale");
        let gpu = engine
            .apply_ai_upscale(&surface, factor)
            .unwrap_or_else(|err| panic!("GPU AI upscale {factor}× failed: {err}"));
        assert_eq!(
            (gpu.width(), gpu.height()),
            (cpu.width(), cpu.height()),
            "{factor}× size"
        );
        let mut worst = 0u8;
        for (got, expected) in gpu.pixels().iter().zip(cpu.pixels()) {
            assert_eq!(got.a, expected.a, "{factor}× alpha");
            worst = worst
                .max(got.r.abs_diff(expected.r))
                .max(got.g.abs_diff(expected.g))
                .max(got.b.abs_diff(expected.b));
        }
        assert!(
            worst <= 1,
            "GPU/CPU AI upscale {factor}× differed by {worst}/255"
        );
        let alpha = vpaint_core::ai_upscale::resampled_alpha(&surface, factor).expect("alpha");
        assert!(gpu.pixels().iter().zip(alpha).all(|(px, a)| px.a == a));
    }
    let err = engine.apply_ai_upscale(&surface, 3).unwrap_err();
    assert!(err.to_string().contains("2 or 4"), "{err}");
}

#[test]
fn ai_upscale_gpu_flat_field_has_no_grid_and_neutral_lines_stay_gray() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let white = Surface::new(20, 16, Rgba8::WHITE);
    for factor in [2u32, 4] {
        let gpu = engine
            .apply_ai_upscale(&white, factor)
            .unwrap_or_else(|err| panic!("{factor}× white: {err}"));
        assert!(
            gpu.pixels()
                .iter()
                .all(|px| px.r == 255 && px.g == 255 && px.b == 255 && px.a == 255),
            "{factor}× white developed a grid"
        );
    }
    let mut line = Surface::new(16, 12, Rgba8::new(240, 240, 240, 255));
    for y in 0..12 {
        line.set(Point::new(8, y), Rgba8::BLACK);
    }
    let gpu = engine.apply_ai_upscale(&line, 2).expect("line");
    let max_chroma = gpu
        .pixels()
        .iter()
        .map(|px| px.r.max(px.g).max(px.b) - px.r.min(px.g).min(px.b))
        .max()
        .unwrap();
    assert!(max_chroma <= 2, "neutral line chroma {max_chroma}");
    assert!(gpu.pixels().iter().any(|px| px.r < 40));
}

#[test]
fn ai_upscale_tiles_under_a_forced_binding_limit_and_matches_cpu() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut surface = Surface::transparent(65, 41);
    for y in 0..41 {
        for x in 0..65 {
            let alpha = if x % 17 == 0 { 0 } else { 220 };
            surface.set(
                Point::new(x, y),
                Rgba8::new(
                    if x == 32 { 0 } else { (x * 4) as u8 },
                    if y == 20 { 0 } else { (y * 6) as u8 },
                    30,
                    alpha,
                ),
            );
        }
    }
    for factor in [2u32, 4] {
        // Under the full-frame map, above a halo-expanded 1 px tile.
        let limit = if factor == 4 { 600_000 } else { 160_000 };
        engine.set_ai_binding_limit_override(Some(limit));
        let cpu = vpaint_core::upscale_surface(&surface, factor).expect("cpu");
        let gpu = engine
            .apply_ai_upscale(&surface, factor)
            .unwrap_or_else(|err| panic!("{factor}× tiled GPU failed: {err}"));
        assert!(
            engine.last_ai_tile_count() > 1,
            "{factor}× used {} tiles",
            engine.last_ai_tile_count()
        );
        assert!(
            engine.last_ai_peak_binding_bytes() <= limit,
            "peak {} exceeds forced limit {limit}",
            engine.last_ai_peak_binding_bytes()
        );
        assert_eq!((gpu.width(), gpu.height()), (cpu.width(), cpu.height()));
        let mut worst = 0u8;
        for (got, expected) in gpu.pixels().iter().zip(cpu.pixels()) {
            worst = worst
                .max(got.r.abs_diff(expected.r))
                .max(got.g.abs_diff(expected.g))
                .max(got.b.abs_diff(expected.b))
                .max(got.a.abs_diff(expected.a));
        }
        assert!(worst <= 1, "{factor}× tiled GPU differed by {worst}/255");
    }
    let stats = engine.ai_resource_stats();
    assert!(
        stats.checkout_hits > 0 || stats.recycled > 0,
        "tile buffers were not reused: {stats:?}"
    );
}

#[test]
fn ai_upscale_2900x4096_uses_the_gpu_under_the_device_binding_limit() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let surface = Surface::new(2900, 4096, Rgba8::new(240, 240, 240, 255));
    let started = std::time::Instant::now();
    let gpu = engine
        .apply_ai_upscale(&surface, 2)
        .unwrap_or_else(|err| panic!("2900×4096 GPU upscale failed: {err}"));
    let elapsed = started.elapsed();
    assert_eq!((gpu.width(), gpu.height()), (5800, 8192));
    assert!(engine.last_ai_tile_count() > 1);
    assert!(engine.last_ai_peak_binding_bytes() <= 134_217_728);
    assert!(gpu.pixels().iter().all(|px| px.a == 255));
    eprintln!(
        "2900×4096 2× tiles={} peak={} bytes elapsed={elapsed:?}",
        engine.last_ai_tile_count(),
        engine.last_ai_peak_binding_bytes()
    );
}

#[test]
fn ai_restore_gpu_matches_cpu_and_keeps_alpha() {
    let Some(mut engine) = headless_engine() else {
        return;
    };
    let mut source = Surface::new(5, 4, Rgba8::new(20, 40, 60, 255));
    source.set(Point::new(2, 1), Rgba8::new(200, 10, 10, 40));
    source.set(Point::new(0, 0), Rgba8::new(21, 41, 61, 0));
    for (kind, strength) in [
        (vpaint_core::AiRestoreKind::Denoise, 0.7),
        (vpaint_core::AiRestoreKind::Sharpen, 1.0),
    ] {
        let cpu = vpaint_core::ai_restore(&source, kind, strength);
        let gpu = engine
            .apply_ai_restore(&source, kind, strength)
            .unwrap_or_else(|err| panic!("{kind:?} GPU: {err}"));
        assert_eq!((gpu.width(), gpu.height()), (5, 4));
        for (got, expected) in gpu.pixels().iter().zip(cpu.pixels()) {
            assert_eq!(got.a, expected.a);
            assert!(got.r.abs_diff(expected.r) <= 1);
            assert!(got.g.abs_diff(expected.g) <= 1);
            assert!(got.b.abs_diff(expected.b) <= 1);
        }
    }
}
