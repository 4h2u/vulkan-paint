//! Anime4K Mode A (CNN-S) on the existing wgpu 24 device.
//!
//! Intermediates are `vec4<f32>` storage buffers, not `Rgba8Unorm`, because the
//! kernels produce values outside 0–1. Clamp-Highlights, geometric alpha and
//! 8-bit quantization stay in `vpaint_core` so the GPU and CPU paths share them.
//! Pipelines are created on first use: a shader failure does not take down the
//! compositor.

use vpaint_core::{Surface, ai_upscale::ConvPass};

use super::ai_resources::{AiBufferPool, AiResourceStats};
use super::{GpuEngine, GpuError, WORKGROUP_SIZE};

const CONV_SHADER: &str = include_str!("../../shaders/anime4k_conv.wgsl");
const DTS_SHADER: &str = include_str!("../../shaders/anime4k_dts.wgsl");
const FLAG_RELU: u32 = 1;
const FLAG_ADD: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ConvParams {
    width: u32,
    height: u32,
    tap_count: u32,
    flags: u32,
    bias: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GpuTap {
    dx: i32,
    dy: i32,
    group: u32,
    _pad: u32,
    mat: [f32; 16],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DtsParams {
    src_w: u32,
    src_h: u32,
    _pad0: u32,
    _pad1: u32,
}

pub(super) struct GpuKernels {
    conv_pipeline: wgpu::ComputePipeline,
    conv_layout: wgpu::BindGroupLayout,
    dts_pipeline: wgpu::ComputePipeline,
    dts_layout: wgpu::BindGroupLayout,
    restore: Vec<wgpu::Buffer>,
    upscale: Vec<wgpu::Buffer>,
    /// Readback/staging buffers reused only after `poll(Wait)`.
    pool: AiBufferPool,
}

impl GpuEngine {
    /// Anime4K 2×/4× on this device. `Err` is a real GPU failure (shader, size,
    /// readback); the caller falls back to the CPU reference.
    pub fn apply_ai_upscale(&mut self, input: &Surface, factor: u32) -> Result<Surface, GpuError> {
        let (width, height) = (input.width(), input.height());
        let (out_w, out_h) =
            vpaint_core::ai_upscale::output_size(width, height, factor).map_err(|err| {
                GpuError::InvalidSize {
                    width,
                    height,
                    reason: err.to_string(),
                }
            })?;
        self.ensure_ai_kernels()?;
        let features = self.run_ai_cnn(input, factor, out_w, out_h)?;
        vpaint_core::ai_upscale::finish_cnn(&features, input, factor).map_err(|err| {
            GpuError::InvalidSize {
                width: out_w,
                height: out_h,
                reason: err.to_string(),
            }
        })
    }

    fn ensure_ai_kernels(&mut self) -> Result<(), GpuError> {
        if let Some(kernels) = self.ai_kernels.as_mut() {
            kernels.pool.note_pipeline_reuse();
            return Ok(());
        }
        self.ai_kernels = Some(GpuKernels::new(&self.device)?);
        Ok(())
    }

    /// Pipeline reuse and staging-buffer pool counters. Not a VRAM claim.
    pub fn ai_resource_stats(&self) -> AiResourceStats {
        self.ai_kernels
            .as_ref()
            .map(|kernels| kernels.pool.stats())
            .unwrap_or_default()
    }

    fn run_ai_cnn(
        &mut self,
        input: &Surface,
        factor: u32,
        out_w: u32,
        out_h: u32,
    ) -> Result<Vec<[f32; 4]>, GpuError> {
        let device = std::sync::Arc::clone(&self.device);
        let queue = std::sync::Arc::clone(&self.queue);
        let kernels = self
            .ai_kernels
            .as_mut()
            .ok_or_else(|| GpuError::Resource("AI upscale kernels were not created".into()))?;
        let pixels = f32_image(input);
        let original = upload_f32(&device, &queue, "vpaint ai original", &pixels, input.width(), input.height())?;
        let restored = kernels.run_convs(
            &device,
            &queue,
            &original,
            &original,
            input.width(),
            input.height(),
            vpaint_core::ai_upscale::RESTORE_PASSES,
            &kernels.restore,
        )?;
        drop(original);
        let mut current = restored;
        let mut width = input.width();
        let mut height = input.height();
        let steps = if factor == 4 { 2 } else { 1 };
        for _ in 0..steps {
            let features = kernels.run_convs(
                &device,
                &queue,
                &current,
                &current,
                width,
                height,
                vpaint_core::ai_upscale::UPSCALE_PASSES,
                &kernels.upscale,
            )?;
            let next = kernels.depth_to_space(
                &device,
                &queue,
                &features,
                &current,
                width,
                height,
            )?;
            drop(features);
            drop(current);
            current = next;
            width *= 2;
            height *= 2;
        }
        if width != out_w || height != out_h {
            return Err(GpuError::InvalidSize {
                width,
                height,
                reason: format!("AI upscale produced {width}×{height}, expected {out_w}×{out_h}"),
            });
        }
        read_f32(
            &device,
            &queue,
            &mut kernels.pool,
            &current,
            out_w,
            out_h,
        )
    }
}

impl GpuKernels {
    fn new(device: &wgpu::Device) -> Result<Self, GpuError> {
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let conv_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vpaint anime4k conv"),
            source: wgpu::ShaderSource::Wgsl(CONV_SHADER.into()),
        });
        let dts_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vpaint anime4k depth-to-space"),
            source: wgpu::ShaderSource::Wgsl(DTS_SHADER.into()),
        });
        super::pop_error_scope(device, GpuError::Shader)?;

        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let conv_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vpaint anime4k conv layout"),
            entries: &[
                uniform_entry(0),
                storage_entry(1, true),
                storage_entry(2, true),
                storage_entry(3, false),
                storage_entry(4, true),
            ],
        });
        let dts_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vpaint anime4k dts layout"),
            entries: &[
                uniform_entry(0),
                storage_entry(1, true),
                storage_entry(2, true),
                storage_entry(3, false),
            ],
        });
        let conv_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("vpaint anime4k conv"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("vpaint anime4k conv pipeline"),
                    bind_group_layouts: &[&conv_layout],
                    push_constant_ranges: &[],
                }),
            ),
            module: &conv_shader,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let dts_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("vpaint anime4k dts"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("vpaint anime4k dts pipeline"),
                    bind_group_layouts: &[&dts_layout],
                    push_constant_ranges: &[],
                }),
            ),
            module: &dts_shader,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        super::pop_error_scope(device, GpuError::Pipeline)?;

        Ok(Self {
            conv_pipeline,
            conv_layout,
            dts_pipeline,
            dts_layout,
            restore: upload_passes(device, vpaint_core::ai_upscale::RESTORE_PASSES)?,
            upscale: upload_passes(device, vpaint_core::ai_upscale::UPSCALE_PASSES)?,
            // A few full-HD RGBA frames of staging, not a second device.
            pool: AiBufferPool::new(32 * 1024 * 1024),
        })
    }

    fn run_convs(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        src: &wgpu::Buffer,
        add_image: &wgpu::Buffer,
        width: u32,
        height: u32,
        passes: &[ConvPass],
        weights: &[wgpu::Buffer],
    ) -> Result<wgpu::Buffer, GpuError> {
        let mut previous: Option<wgpu::Buffer> = None;
        for (pass, weight) in passes.iter().zip(weights.iter()) {
            let source = previous.as_ref().unwrap_or(src);
            let output = alloc_f32(device, "vpaint ai conv", width, height)?;
            let flags = (if pass.relu_split { FLAG_RELU } else { 0 })
                | (if pass.add_source { FLAG_ADD } else { 0 });
            let params = ConvParams {
                width,
                height,
                tap_count: pass.taps.len() as u32,
                flags,
                bias: pass.bias,
            };
            let uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("vpaint ai conv params"),
                size: std::mem::size_of::<ConvParams>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&params));
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("vpaint ai conv bind"),
                layout: &self.conv_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: source.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: weight.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: output.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: add_image.as_entire_binding(),
                    },
                ],
            });
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vpaint ai conv"),
            });
            {
                let mut compute = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("vpaint ai conv pass"),
                    timestamp_writes: None,
                });
                compute.set_pipeline(&self.conv_pipeline);
                compute.set_bind_group(0, &bind, &[]);
                compute.dispatch_workgroups(
                    width.div_ceil(WORKGROUP_SIZE),
                    height.div_ceil(WORKGROUP_SIZE),
                    1,
                );
            }
            queue.submit(Some(encoder.finish()));
            previous = Some(output);
        }
        previous.ok_or_else(|| GpuError::Resource("AI upscale conv chain was empty".into()))
    }

    fn depth_to_space(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        features: &wgpu::Buffer,
        image: &wgpu::Buffer,
        src_w: u32,
        src_h: u32,
    ) -> Result<wgpu::Buffer, GpuError> {
        let out_w = src_w * 2;
        let out_h = src_h * 2;
        let output = alloc_f32(device, "vpaint ai dts", out_w, out_h)?;
        let params = DtsParams {
            src_w,
            src_h,
            _pad0: 0,
            _pad1: 0,
        };
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vpaint ai dts params"),
            size: std::mem::size_of::<DtsParams>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&params));
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vpaint ai dts bind"),
            layout: &self.dts_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: features.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: image.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("vpaint ai dts"),
        });
        {
            let mut compute = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("vpaint ai dts pass"),
                timestamp_writes: None,
            });
            compute.set_pipeline(&self.dts_pipeline);
            compute.set_bind_group(0, &bind, &[]);
            compute.dispatch_workgroups(
                out_w.div_ceil(WORKGROUP_SIZE),
                out_h.div_ceil(WORKGROUP_SIZE),
                1,
            );
        }
        queue.submit(Some(encoder.finish()));
        Ok(output)
    }
}

fn upload_passes(
    device: &wgpu::Device,
    passes: &[ConvPass],
) -> Result<Vec<wgpu::Buffer>, GpuError> {
    passes
        .iter()
        .map(|pass| {
            let taps: Vec<GpuTap> = pass
                .taps
                .iter()
                .map(|tap| GpuTap {
                    dx: i32::from(tap.dx),
                    dy: i32::from(tap.dy),
                    group: u32::from(tap.group),
                    _pad: 0,
                    mat: tap.mat,
                })
                .collect();
            let bytes = bytemuck::cast_slice(&taps);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(pass.name),
                size: bytes.len().max(16) as u64,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: true,
            });
            buffer
                .slice(..bytes.len() as u64)
                .get_mapped_range_mut()
                .copy_from_slice(bytes);
            buffer.unmap();
            Ok(buffer)
        })
        .collect()
}

fn f32_image(input: &Surface) -> Vec<[f32; 4]> {
    input
        .pixels()
        .iter()
        .copied()
        .map(vpaint_core::Rgba8::to_f32)
        .collect()
}

fn upload_f32(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    pixels: &[[f32; 4]],
    width: u32,
    height: u32,
) -> Result<wgpu::Buffer, GpuError> {
    let buffer = alloc_f32(device, label, width, height)?;
    queue.write_buffer(&buffer, 0, bytemuck::cast_slice(pixels));
    Ok(buffer)
}

fn alloc_f32(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
) -> Result<wgpu::Buffer, GpuError> {
    let bytes = super::ai_resources::buffer_bytes(width, height)?;
    let limits = device.limits();
    if bytes > limits.max_storage_buffer_binding_size.into() || bytes > limits.max_buffer_size {
        return Err(GpuError::InvalidSize {
            width,
            height,
            reason: format!(
                "AI upscale needs a {bytes} byte storage buffer; device allows {} binding / {} buffer",
                limits.max_storage_buffer_binding_size, limits.max_buffer_size
            ),
        });
    }
    Ok(device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.max(16),
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    }))
}

fn read_f32(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pool: &mut AiBufferPool,
    source: &wgpu::Buffer,
    width: u32,
    height: u32,
) -> Result<Vec<[f32; 4]>, GpuError> {
    let bytes = (width as usize) * (height as usize) * 16;
    let usage = wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST;
    let readback = pool.checkout(device, "vpaint ai readback", bytes as u64, usage);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("vpaint ai readback"),
    });
    encoder.copy_buffer_to_buffer(source, 0, &readback, 0, bytes as u64);
    queue.submit(Some(encoder.finish()));
    let slice = readback.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    let _ = device.poll(wgpu::Maintain::Wait);
    receiver
        .recv()
        .map_err(|err| GpuError::Readback(err.to_string()))?
        .map_err(|err| GpuError::Readback(err.to_string()))?;
    let data = slice.get_mapped_range();
    let pixels: Vec<[f32; 4]> = bytemuck::cast_slice(&data).to_vec();
    drop(data);
    readback.unmap();
    // The copy and map have completed; the buffer is idle and may be reused.
    pool.recycle(bytes as u64, usage, readback);
    Ok(pixels)
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anime4k_wgsl_parses_without_a_device() {
        wgpu::naga::front::wgsl::parse_str(CONV_SHADER).expect("conv shader");
        wgpu::naga::front::wgsl::parse_str(DTS_SHADER).expect("depth-to-space shader");
        assert!(CONV_SHADER.contains("bloc97"));
        assert!(DTS_SHADER.contains("MIT"));
    }
}
