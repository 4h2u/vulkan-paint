//! AI Upscale (Anime4K Mode A, CNN-S): spec, dimensions, alpha, selection,
//! and the headless Vulkan path when an adapter is present.

use std::sync::Arc;

use vpaint_core::{
    ANIME4K_ATTRIBUTION, AiUpscaleScope, AiUpscaleSpec, Document, History, Point, Rect, Rgba8,
    Selection, Surface, ai_upscale::plan_tiles, ai_upscale_output_size, upscale_surface,
};

fn line_surface() -> Surface {
    let mut surface = Surface::transparent(3, 5);
    for y in 0..5 {
        for x in 0..3 {
            let alpha = if x == 0 { 0 } else { 180 };
            surface.set(
                Point::new(x, y),
                Rgba8::new(255 - x as u8 * 40, y as u8 * 30, 20, alpha),
            );
        }
    }
    surface.set(Point::new(1, 2), Rgba8::new(0, 0, 0, 255));
    surface
}

#[test]
fn flat_fields_have_no_grid_and_neutral_edges_stay_gray() {
    let white = upscale_surface(&Surface::new(20, 14, Rgba8::WHITE), 4).unwrap();
    assert!(white.pixels().iter().all(|px| *px == Rgba8::WHITE));
    let mut line = Surface::new(16, 10, Rgba8::new(240, 240, 240, 255));
    for y in 0..10 {
        line.set(Point::new(7, y), Rgba8::BLACK);
    }
    let out = upscale_surface(&line, 2).unwrap();
    let max_chroma = out
        .pixels()
        .iter()
        .map(|px| px.r.max(px.g).max(px.b) - px.r.min(px.g).min(px.b))
        .max()
        .unwrap();
    assert!(max_chroma <= 2, "chroma {max_chroma}");
    assert!(out.pixels().iter().any(|px| px.r < 40));
}

#[test]
fn a_2900x4096_frame_is_tiled_under_the_128_mib_binding_limit() {
    let limit = 134_217_728u64;
    let full = 2900u64 * 4096 * 16;
    assert!(
        full > limit,
        "the reported failure was a {full} byte input map"
    );
    for factor in [2u32, 4] {
        let plan = plan_tiles(2900, 4096, factor, limit).expect("plan");
        assert!(plan.tiles.len() > 1, "{factor}× tiles {}", plan.tiles.len());
        assert!(
            plan.max_binding_bytes < limit,
            "{factor}× planned map {} bytes",
            plan.max_binding_bytes
        );
    }
}

#[test]
fn shader_spec_attribution_and_factor_contract() {
    assert!(ANIME4K_ATTRIBUTION.contains("bloc97"));
    assert!(ANIME4K_ATTRIBUTION.contains("MIT"));
    assert_eq!(vpaint_core::ai_upscale::RESTORE_PASSES.len(), 4);
    assert_eq!(vpaint_core::ai_upscale::UPSCALE_PASSES.len(), 4);
    assert!(vpaint_core::ai_upscale::RESTORE_PASSES[3].add_source);
    assert_eq!(ai_upscale_output_size(3, 5, 2).unwrap(), (6, 10));
    assert_eq!(ai_upscale_output_size(3, 5, 4).unwrap(), (12, 20));
    assert!(ai_upscale_output_size(3, 5, 1).is_err());
    assert!(ai_upscale_output_size(9000, 9000, 2).is_err());
}

#[test]
fn odd_size_alpha_matches_the_bilinear_plane_and_is_deterministic() {
    let source = line_surface();
    let once = upscale_surface(&source, 2).unwrap();
    let twice = upscale_surface(&source, 2).unwrap();
    assert_eq!(once, twice);
    assert_eq!((once.width(), once.height()), (6, 10));
    let alpha = vpaint_core::ai_upscale::resampled_alpha(&source, 2).unwrap();
    assert!(once.pixels().iter().zip(&alpha).all(|(px, a)| px.a == *a));
    assert!(once.pixels().iter().any(|px| px.a == 0));
    assert!(once.pixels().iter().any(|px| px.a > 200));
    let x4 = upscale_surface(&source, 4).unwrap();
    assert_eq!((x4.width(), x4.height()), (12, 20));
    let alpha4 = vpaint_core::ai_upscale::resampled_alpha(&source, 4).unwrap();
    assert!(x4.pixels().iter().zip(&alpha4).all(|(px, a)| px.a == *a));
}

#[test]
fn selection_region_is_cnn_and_the_rest_stays_bilinear_and_undoes() {
    let mut doc = Document::new(3, 5);
    doc.layers_mut()[0].surface = line_surface();
    doc.set_selection(Some(Selection::rectangle(3, 5, Rect::new(1, 1, 2, 2))));
    let before = doc.snapshot();
    let report = doc
        .ai_upscale(AiUpscaleSpec {
            factor: 2,
            scope: AiUpscaleScope::ActiveLayer,
        })
        .unwrap();
    assert_eq!(report.selection_bounds, Some(Rect::new(1, 1, 2, 2)));
    assert_eq!((doc.width(), doc.height()), (6, 10));
    let crop = line_surface().cropped(Rect::new(1, 1, 2, 2)).unwrap();
    let anime = upscale_surface(&crop, 2).unwrap();
    let bilinear = line_surface().resampled(6, 10, vpaint_core::ResampleFilter::Bilinear);
    for y in 0..10 {
        for x in 0..6 {
            let got = doc.layers()[0].surface.get(Point::new(x, y)).unwrap();
            let in_sel = (2..6).contains(&x) && (2..6).contains(&y);
            let expected = if in_sel {
                anime.get(Point::new(x - 2, y - 2)).unwrap()
            } else {
                bilinear.get(Point::new(x, y)).unwrap()
            };
            assert_eq!(got, expected, "{x},{y}");
        }
    }
    let mut history = History::new(4);
    history.begin_transition_labeled(before, "AI Upscale 2×");
    doc.restore(history.undo(&doc).unwrap());
    assert_eq!((doc.width(), doc.height()), (3, 5));
    assert_eq!(doc.layers()[0].surface, line_surface());
}

#[test]
fn gpu_path_matches_cpu_when_vulkan_is_available() {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..Default::default()
    });
    let Some(adapter) =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        }))
    else {
        eprintln!("[qa ai-upscale] SKIP: no Vulkan adapter");
        return;
    };
    let Ok((device, queue)) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("qa ai upscale"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::Performance,
        },
        None,
    )) else {
        eprintln!("[qa ai-upscale] SKIP: request_device failed");
        return;
    };
    let mut engine = match vpaint_gpu::GpuEngine::new(Arc::new(device), Arc::new(queue)) {
        Ok(engine) => engine,
        Err(err) => {
            eprintln!("[qa ai-upscale] SKIP: {err}");
            return;
        }
    };
    let source = line_surface();
    let cpu = upscale_surface(&source, 2).unwrap();
    let gpu = engine.apply_ai_upscale(&source, 2).expect("GPU AI upscale");
    assert_eq!((gpu.width(), gpu.height()), (6, 10));
    for (got, expected) in gpu.pixels().iter().zip(cpu.pixels()) {
        assert_eq!(got.a, expected.a);
        assert!(got.r.abs_diff(expected.r) <= 1);
        assert!(got.g.abs_diff(expected.g) <= 1);
        assert!(got.b.abs_diff(expected.b) <= 1);
    }
}
