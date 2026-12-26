//! AI performance harness.
//!
//! ```text
//! cargo run -p vpaint-ai-bench --release -- --quick --out target/ai-bench
//! cargo run -p vpaint-ai-bench --release -- --full --out target/ai-bench
//! ```
//!
//! Quote only `--release` numbers. Median/p95 are descriptive. There is no
//! pass/fail threshold. `cpu_fallback=true` means the GPU dispatch was refused
//! or no Vulkan adapter exists. 2900×4096 is included so a future tiled path
//! can be compared; this binary does not tile. Wall time includes upload,
//! dispatch and `poll`/readback. Pass-level GPU timestamps are not injected
//! into the production upscale path. If the bench device advertises
//! `TIMESTAMP_QUERY`, that is recorded in the note and is not a separate
//! kernel time.
//!
//! Interpret a warm row that is much faster than cold as pipeline/pool reuse,
//! not as a better algorithm. A parity delta above 1 on a small image is a
//! bug; large images may skip full parity and say so.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Instant;

use vpaint_core::ai_bench::{
    BenchRow, csv_report, markdown_report, median, percentile, run_framework_benches,
    upscale_bench_cases,
};
use vpaint_core::{Rgba8, Surface, upscale_surface};
use vpaint_gpu::GpuEngine;

fn main() -> ExitCode {
    let mut quick = true;
    let mut out = PathBuf::from("target/ai-bench");
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--quick" => quick = true,
            "--full" => quick = false,
            "--out" => {
                let Some(path) = args.next() else {
                    eprintln!("--out needs a directory");
                    return ExitCode::from(2);
                };
                out = PathBuf::from(path);
            }
            "--help" | "-h" => {
                eprintln!(
                    "vpaint-ai-bench [--quick|--full] [--out DIR]\n\
                     default is --quick. Release builds only for numbers you quote.\n\
                     Writes ai-bench.csv and ai-bench.md. Exit 0 even if the GPU falls back."
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument {other}");
                return ExitCode::from(2);
            }
        }
    }

    let mut rows = run_framework_benches(quick);
    rows.extend(run_gpu_cases(!quick));
    if let Err(err) = fs::create_dir_all(&out) {
        eprintln!("cannot create {}: {err}", out.display());
        return ExitCode::from(1);
    }
    let csv = csv_report(&rows);
    let md = markdown_report(&rows, "vpaint AI bench");
    if let Err(err) = fs::write(out.join("ai-bench.csv"), &csv) {
        eprintln!("csv: {err}");
        return ExitCode::from(1);
    }
    if let Err(err) = fs::write(out.join("ai-bench.md"), &md) {
        eprintln!("markdown: {err}");
        return ExitCode::from(1);
    }
    println!("{md}");
    println!("wrote {}", out.display());
    ExitCode::SUCCESS
}

fn run_gpu_cases(full: bool) -> Vec<BenchRow> {
    let cases = upscale_bench_cases(full);
    let mut engine = headless_engine();
    let mut rows = Vec::new();
    for case in cases {
        let variants = if full {
            ["flat", "line", "photo", "alpha", "selection"].as_slice()
        } else {
            ["flat"].as_slice()
        };
        for variant in variants {
            rows.extend(measure_case(
                engine.as_mut(),
                case.width,
                case.height,
                case.factor,
                variant,
                full,
            ));
        }
    }
    if engine.is_none() {
        rows.push(BenchRow {
            suite: "gpu".into(),
            case_name: "adapter".into(),
            width: 0,
            height: 0,
            factor: 0,
            variant: "n/a".into(),
            phase: "skipped".into(),
            samples: 0,
            median_us: 0,
            p95_us: 0,
            cpu_fallback: true,
            parity_max_delta: None,
            cache_hits: 0,
            cache_misses: 0,
            cache_evictions: 0,
            cache_invalidations: 0,
            pool_hits: 0,
            pool_misses: 0,
            pool_live_bytes: 0,
            max_binding_bytes: 0,
            note: "no Vulkan adapter; GPU rows above are CPU fallback or skipped honestly".into(),
        });
    }
    rows
}

struct EngineProbe {
    engine: GpuEngine,
    timestamp_query: bool,
    max_binding_bytes: u64,
    adapter: String,
}

fn headless_engine() -> Option<EngineProbe> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..Default::default()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
    }))?;
    let info = adapter.get_info();
    if info.backend != wgpu::Backend::Vulkan {
        eprintln!("bench: adapter is {:?}, not Vulkan", info.backend);
        return None;
    }
    let timestamp_query = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    let limits = adapter.limits();
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("vpaint-ai-bench"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(limits.clone()),
            memory_hints: wgpu::MemoryHints::Performance,
        },
        None,
    ))
    .ok()?;
    let engine = GpuEngine::new(Arc::new(device), Arc::new(queue)).ok()?;
    Some(EngineProbe {
        engine,
        timestamp_query,
        max_binding_bytes: u64::from(limits.max_storage_buffer_binding_size),
        adapter: format!("{} {}", info.name, info.driver),
    })
}

fn measure_case(
    engine: Option<&mut EngineProbe>,
    width: u32,
    height: u32,
    factor: u32,
    variant: &str,
    full: bool,
) -> Vec<BenchRow> {
    let surface = fixture(width, height, variant);
    let repeats = if width >= 1450 {
        1
    } else if full {
        3
    } else {
        2
    };
    let Some(probe) = engine else {
        let started = Instant::now();
        let cpu = upscale_surface(&surface, factor);
        let us = started.elapsed().as_micros();
        return vec![row(
            width,
            height,
            factor,
            variant,
            "cpu-fallback",
            &[us],
            true,
            None,
            0,
            0,
            0,
            0,
            &format!(
                "no GPU; CPU reference {}; tiling not applied",
                cpu.map(|_| "ok").unwrap_or("refused")
            ),
        )];
    };
    let binding = probe.max_binding_bytes;
    let needed = u64::from(width) * u64::from(height) * u64::from(factor) * u64::from(factor) * 16;
    let cold_started = Instant::now();
    let gpu = probe.engine.apply_ai_upscale(&surface, factor);
    let cold_us = cold_started.elapsed().as_micros();
    match gpu {
        Err(err) => {
            let cpu_started = Instant::now();
            let _cpu = upscale_surface(&surface, factor);
            let cpu_us = cpu_started.elapsed().as_micros();
            return vec![row(
                width,
                height,
                factor,
                variant,
                "cpu-fallback",
                &[cpu_us],
                true,
                None,
                probe.engine.ai_resource_stats().checkout_hits,
                probe.engine.ai_resource_stats().checkout_misses,
                probe.engine.ai_resource_stats().live_bytes,
                binding,
                &format!(
                    "GPU refused ({err}); CPU reference ran once in {cpu_us} µs after a {cold_us} µs GPU attempt. \
                     needed about {needed} feature bytes, binding limit {binding}. tiling not in this harness. \
                     TIMESTAMP_QUERY advertised={}",
                    probe.timestamp_query
                ),
            )];
        }
        Ok(first) => {
            let mut samples = Vec::new();
            for _ in 0..repeats {
                let started = Instant::now();
                let again = probe.engine.apply_ai_upscale(&surface, factor);
                samples.push(started.elapsed().as_micros());
                if again.is_err() {
                    return vec![row(
                        width,
                        height,
                        factor,
                        variant,
                        "warm",
                        &samples,
                        true,
                        None,
                        probe.engine.ai_resource_stats().checkout_hits,
                        probe.engine.ai_resource_stats().checkout_misses,
                        probe.engine.ai_resource_stats().live_bytes,
                        binding,
                        "warm GPU call failed after a cold success",
                    )];
                }
            }
            let parity = if width <= 512 {
                upscale_surface(&surface, factor)
                    .ok()
                    .map(|cpu| max_delta(&first, &cpu))
            } else {
                None
            };
            let stats = probe.engine.ai_resource_stats();
            let note = format!(
                "wall time includes upload, dispatch and poll/readback. \
                 TIMESTAMP_QUERY advertised={} but not injected into production passes. adapter {}",
                probe.timestamp_query, probe.adapter
            );
            vec![
                row(
                    width,
                    height,
                    factor,
                    variant,
                    "cold",
                    &[cold_us],
                    false,
                    parity,
                    stats.checkout_hits,
                    stats.checkout_misses,
                    stats.live_bytes,
                    binding,
                    &format!("cold includes pipeline create. {note}"),
                ),
                row(
                    width,
                    height,
                    factor,
                    variant,
                    "warm",
                    &samples,
                    false,
                    parity,
                    stats.checkout_hits,
                    stats.checkout_misses,
                    stats.live_bytes,
                    binding,
                    &note,
                ),
            ]
        }
    }
}

fn row(
    width: u32,
    height: u32,
    factor: u32,
    variant: &str,
    phase: &str,
    samples: &[u128],
    cpu_fallback: bool,
    parity: Option<u8>,
    pool_hits: u64,
    pool_misses: u64,
    live: u64,
    binding: u64,
    note: &str,
) -> BenchRow {
    BenchRow {
        suite: "upscale".into(),
        case_name: format!("{width}x{height}-{factor}x-{variant}-{phase}"),
        width,
        height,
        factor,
        variant: variant.into(),
        phase: phase.into(),
        samples: samples.len() as u32,
        median_us: median(samples),
        p95_us: percentile(samples, 95),
        cpu_fallback,
        parity_max_delta: parity,
        cache_hits: 0,
        cache_misses: 0,
        cache_evictions: 0,
        cache_invalidations: 0,
        pool_hits,
        pool_misses,
        pool_live_bytes: live,
        max_binding_bytes: binding,
        note: note.into(),
    }
}

fn fixture(width: u32, height: u32, variant: &str) -> Surface {
    let mut surface = Surface::transparent(width, height);
    match variant {
        "line" => {
            for y in 0..height {
                for x in 0..width {
                    let on = x % 8 == 0;
                    surface.set(
                        vpaint_core::Point::new(x as i32, y as i32),
                        if on {
                            Rgba8::new(10, 10, 10, 255)
                        } else {
                            Rgba8::WHITE
                        },
                    );
                }
            }
        }
        "photo" => {
            for y in 0..height {
                for x in 0..width {
                    let r = ((x * 13 + y * 7) % 256) as u8;
                    let g = ((x * 3 + y * 11) % 256) as u8;
                    let b = ((x.wrapping_mul(y) + 40) % 256) as u8;
                    surface.set(
                        vpaint_core::Point::new(x as i32, y as i32),
                        Rgba8::new(r, g, b, 255),
                    );
                }
            }
        }
        "alpha" => {
            for y in 0..height {
                for x in 0..width {
                    let a = if x == 0 { 0 } else { (40 + (x % 200)) as u8 };
                    surface.set(
                        vpaint_core::Point::new(x as i32, y as i32),
                        Rgba8::new(20, 80, 140, a),
                    );
                }
            }
        }
        "selection" => {
            // CNN cost of a tight selection is the cropped ROI, not a second shader.
            let crop_w = (width / 4).max(1);
            let crop_h = (height / 4).max(1);
            return fixture(crop_w, crop_h, "line");
        }
        _ => {
            surface = Surface::new(width, height, Rgba8::new(180, 180, 180, 255));
        }
    }
    surface
}

fn max_delta(gpu: &Surface, cpu: &Surface) -> u8 {
    gpu.pixels()
        .iter()
        .zip(cpu.pixels())
        .map(|(got, expected)| {
            got.r
                .abs_diff(expected.r)
                .max(got.g.abs_diff(expected.g))
                .max(got.b.abs_diff(expected.b))
                .max(got.a.abs_diff(expected.a))
        })
        .max()
        .unwrap_or(0)
}
