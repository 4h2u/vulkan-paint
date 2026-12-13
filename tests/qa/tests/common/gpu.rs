//! Shared headless-Vulkan helper for the QA GPU parity tests.
//!
//! Creates a real Vulkan device without any display and provides the
//! GPU-vs-CPU surface comparison used by `effects_gpu.rs` and `blur_gpu.rs`.
//! If no usable Vulkan adapter is available the helper prints the exact reason
//! and the caller skips (returns early) instead of reporting a false negative.

use std::sync::Arc;

use vpaint_core::Surface;
use vpaint_gpu::GpuEngine;

/// Creates a headless Vulkan device and a [`GpuEngine`] on top of it.
///
/// Returns `None` (with the reason on stderr) when headless Vulkan is not usable.
pub fn headless_engine(tag: &str) -> Option<GpuEngine> {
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
                "[qa-gpu] SKIP ({tag}): kein Vulkan-Adapter gefunden \
                 (Instance-Backends = VULKAN, kein Surface)"
            );
            return None;
        }
    };

    let info = adapter.get_info();
    eprintln!(
        "[qa-gpu] adapter ({tag}): {} | backend {:?} | device_type {:?} | driver {} {}",
        info.name, info.backend, info.device_type, info.driver, info.driver_info
    );
    if info.backend != wgpu::Backend::Vulkan {
        eprintln!(
            "[qa-gpu] SKIP ({tag}): Vulkan erwartet, erhalten {:?}",
            info.backend
        );
        return None;
    }

    let (device, queue) = match pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("vpaint-qa headless"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::Performance,
        },
        None,
    )) {
        Ok(device_queue) => device_queue,
        Err(error) => {
            eprintln!("[qa-gpu] SKIP ({tag}): request_device fehlgeschlagen: {error}");
            return None;
        }
    };

    match GpuEngine::new(Arc::new(device), Arc::new(queue)) {
        Ok(engine) => Some(engine),
        Err(error) => {
            eprintln!("[qa-gpu] SKIP ({tag}): GpuEngine::new fehlgeschlagen: {error}");
            None
        }
    }
}

/// Asserts that the GPU surface matches the CPU reference.
///
/// `tolerance` is in 8-bit units per RGB channel (normalized unorm rounding);
/// alpha must match exactly because effects never touch it.
pub fn assert_effect_parity(gpu: &Surface, cpu: &Surface, tolerance: i16, context: &str) {
    assert_eq!(
        (gpu.width(), gpu.height()),
        (cpu.width(), cpu.height()),
        "{context}: dimensions differ"
    );
    for (index, (gpu_pixel, cpu_pixel)) in gpu.pixels().iter().zip(cpu.pixels()).enumerate() {
        assert_eq!(
            gpu_pixel.a, cpu_pixel.a,
            "{context}: pixel {index} alpha differs (GPU {:?}, CPU {:?})",
            gpu_pixel, cpu_pixel
        );
        for channel in 0..3 {
            let gpu_channel = gpu_pixel.to_array()[channel];
            let cpu_channel = cpu_pixel.to_array()[channel];
            let difference = i16::from(gpu_channel) - i16::from(cpu_channel);
            assert!(
                difference.abs() <= tolerance,
                "{context}: pixel {index} channel {channel} GPU={gpu_channel} \
                 CPU={cpu_channel} difference={} > tolerance {tolerance}",
                difference.abs()
            );
        }
    }
}

/// Deterministic gradient with awkward 8-bit values (0, 1, 127, 128, 254, 255)
/// and every alpha pattern, so rounding differences become visible. Used by the
/// GPU effect/blur parity tests.
pub fn gradient_surface(width: u32, height: u32) -> Surface {
    let mut surface = Surface::transparent(width, height);
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as u8;
            surface.set(
                vpaint_core::Point::new(x as i32, y as i32),
                vpaint_core::Rgba8::new(
                    (x.wrapping_mul(31).wrapping_add(y.wrapping_mul(7))) as u8,
                    (y.wrapping_mul(41).wrapping_add(x.wrapping_mul(3))) as u8,
                    (x.wrapping_mul(17).wrapping_add(y.wrapping_mul(23))) as u8,
                    index.wrapping_mul(37),
                ),
            );
        }
    }
    // Pin the rounding-sensitive edge values.
    for (point, color) in [
        (
            vpaint_core::Point::new(0, 0),
            vpaint_core::Rgba8::new(0, 0, 0, 0),
        ),
        (
            vpaint_core::Point::new(1, 0),
            vpaint_core::Rgba8::new(255, 255, 255, 255),
        ),
        (
            vpaint_core::Point::new(2, 0),
            vpaint_core::Rgba8::new(128, 128, 128, 128),
        ),
        (
            vpaint_core::Point::new(3, 0),
            vpaint_core::Rgba8::new(1, 254, 127, 64),
        ),
    ] {
        if point.x < width as i32 && point.y < height as i32 {
            surface.set(point, color);
        }
    }
    surface
}
