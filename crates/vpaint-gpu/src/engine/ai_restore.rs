//! One-pass AI Denoise / AI Sharpen on the existing wgpu 24 device.
//! Integer recipe matches `vpaint_core::ai_restore`. A shader failure is an
//! error so the caller can fall back to the CPU reference.

use vpaint_core::{
    AiRestoreKind, Rgba8, Surface, ai_restore::denoise_amount_q, ai_restore::sharpen_amount_q,
};

use super::{GpuEngine, GpuError};

const SHADER: &str = include_str!("../../shaders/ai_restore.wgsl");

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    width: u32,
    height: u32,
    mode: u32,
    gate: u32,
    amount_q: i32,
    radius: u32,
}

pub(super) struct RestorePipeline {
    pipeline: wgpu::ComputePipeline,
    layout: wgpu::BindGroupLayout,
}

impl GpuEngine {
    pub fn apply_ai_restore(
        &mut self,
        input: &Surface,
        kind: AiRestoreKind,
        strength: f32,
    ) -> Result<Surface, GpuError> {
        if input.is_empty() {
            return Ok(input.clone());
        }
        self.ensure_ai_restore()?;
        let width = input.width();
        let height = input.height();
        let pixels = pack(input);
        let bytes = (pixels.len() * 4) as u64;
        let device = std::sync::Arc::clone(&self.device);
        let queue = std::sync::Arc::clone(&self.queue);
        let pipeline = self
            .ai_restore
            .as_ref()
            .ok_or_else(|| GpuError::Resource("AI restore pipeline was not created".into()))?;
        let src = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vpaint ai restore src"),
            size: bytes.max(4),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&src, 0, bytemuck::cast_slice(&pixels));
        let dst = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vpaint ai restore dst"),
            size: bytes.max(4),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let params = Params {
            width,
            height,
            mode: if kind == AiRestoreKind::Sharpen { 1 } else { 0 },
            gate: 0,
            amount_q: if kind == AiRestoreKind::Sharpen {
                sharpen_amount_q(strength)
            } else {
                denoise_amount_q(strength)
            },
            radius: 1,
        };
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vpaint ai restore params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&uniform, 0, bytemuck::bytes_of(&params));
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vpaint ai restore bind"),
            layout: &pipeline.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: src.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: dst.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("vpaint ai restore"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("vpaint ai restore pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
        }
        queue.submit(Some(encoder.finish()));
        let read = read_u32(&device, &queue, &dst, pixels.len())?;
        Ok(unpack(width, height, &read))
    }

    fn ensure_ai_restore(&mut self) -> Result<(), GpuError> {
        if self.ai_restore.is_some() {
            return Ok(());
        }
        self.ai_restore = Some(RestorePipeline::new(&self.device)?);
        Ok(())
    }
}

impl RestorePipeline {
    fn new(device: &wgpu::Device) -> Result<Self, GpuError> {
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("vpaint ai restore"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        super::pop_error_scope(device, GpuError::Shader)?;
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vpaint ai restore layout"),
            entries: &[uniform(0), storage(1, true), storage(2, false)],
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("vpaint ai restore pipeline"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("vpaint ai restore pipeline layout"),
                    bind_group_layouts: &[&layout],
                    push_constant_ranges: &[],
                }),
            ),
            module: &module,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        super::pop_error_scope(device, GpuError::Pipeline)?;
        Ok(Self { pipeline, layout })
    }
}

fn uniform(binding: u32) -> wgpu::BindGroupLayoutEntry {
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

fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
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

fn pack(input: &Surface) -> Vec<u32> {
    input
        .pixels()
        .iter()
        .map(|px| {
            u32::from(px.r)
                | (u32::from(px.g) << 8)
                | (u32::from(px.b) << 16)
                | (u32::from(px.a) << 24)
        })
        .collect()
}

fn unpack(width: u32, height: u32, pixels: &[u32]) -> Surface {
    let mut out = Surface::transparent(width, height);
    for (i, packed) in pixels.iter().enumerate() {
        let x = (i as u32) % width;
        let y = (i as u32) / width;
        out.set(
            vpaint_core::Point::new(x as i32, y as i32),
            Rgba8::new(
                (packed & 0xff) as u8,
                ((packed >> 8) & 0xff) as u8,
                ((packed >> 16) & 0xff) as u8,
                ((packed >> 24) & 0xff) as u8,
            ),
        );
    }
    out
}

fn read_u32(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
    count: usize,
) -> Result<Vec<u32>, GpuError> {
    let bytes = count * 4;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("vpaint ai restore readback"),
        size: bytes as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("vpaint ai restore readback"),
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
    let pixels: Vec<u32> = bytemuck::cast_slice(&data).to_vec();
    drop(data);
    readback.unmap();
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_shader_parses_without_a_device() {
        wgpu::naga::front::wgsl::parse_str(SHADER).expect("ai restore shader");
        assert!(SHADER.contains("bloc97"));
    }
}
