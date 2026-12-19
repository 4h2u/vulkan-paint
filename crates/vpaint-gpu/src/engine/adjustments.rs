//! GPU adjustment-layer compositing. Only active for documents containing an
//! adjustment; the legacy layer compositor remains the no-adjustment fast path.

use vpaint_core::{BlendMode, Document, EffectSpec, Layer};

use super::effect_lut;
use super::{ACCUMULATOR_USAGE, LAYER_USAGE, PARAMS_SIZE, WORKGROUP_SIZE};
use super::{CachedLayerTexture, EffectParams, GpuEngine, GpuError, GpuTexture, LayerParams};

impl GpuEngine {
    pub(super) fn composite_adjustment_layers(&mut self, doc: &Document) -> Result<(), GpuError> {
        let (width, height) = (doc.width(), doc.height());
        if width == 0 || height == 0 {
            return Err(GpuError::InvalidSize {
                width,
                height,
                reason: "adjustment canvas dimensions must be nonzero".to_owned(),
            });
        }
        if width > self.max_dimension || height > self.max_dimension {
            return Err(GpuError::InvalidSize {
                width,
                height,
                reason: "adjustment canvas exceeds the GPU texture limit".to_owned(),
            });
        }
        if self.size != (width, height) || self.display.size() != (width, height) {
            self.layer_cache.clear();
        }
        self.ensure_resources(width, height, 1);
        self.ensure_adjustment_scratch(width, height);
        self.last_adjustment_passes = 0;
        self.last_layer_uploads = 0;
        self.last_upload_bytes = 0;
        let src = self.render_adjustment_layers(doc.layers(), width, height, true)?;
        let ping = self
            .ping
            .as_ref()
            .ok_or_else(|| GpuError::Resource("adjustment ping-pong missing".to_owned()))?;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vpaint adjustment display copy"),
            });
        encoder.copy_texture_to_texture(
            ping[src].texture.as_image_copy(),
            self.display.texture.as_image_copy(),
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));
        self.size = (width, height);
        Ok(())
    }

    fn ensure_adjustment_scratch(&mut self, width: u32, height: u32) {
        if self
            .adjustment_scratch
            .as_ref()
            .is_some_and(|texture| texture.size() == (width, height))
        {
            return;
        }
        self.adjustment_scratch = Some(GpuTexture::new(
            &self.device,
            "vpaint adjustment scratch",
            width,
            height,
            wgpu::TextureFormat::Rgba8Unorm,
            ACCUMULATOR_USAGE,
        ));
    }

    fn render_adjustment_layers(
        &mut self,
        layers: &[Layer],
        width: u32,
        height: u32,
        track_uploads: bool,
    ) -> Result<usize, GpuError> {
        // Groups are prepared before the parent accumulator starts, so recursion
        // can reuse the same ping-pong textures without destroying parent pixels.
        for layer in layers.iter().filter(|layer| {
            layer.is_group() && (layer.adjustment.is_none() || !layer.adjustment_enabled)
        }) {
            let revision = layer.render_revision();
            if self.layer_cache.get(&layer.id).is_some_and(|cached| {
                cached.revision == revision && cached.width == width && cached.height == height
            }) {
                continue;
            }
            let texture = GpuTexture::new(
                &self.device,
                "vpaint adjustment group",
                width,
                height,
                wgpu::TextureFormat::Rgba8Unorm,
                LAYER_USAGE,
            );
            let src = self.render_adjustment_layers(&layer.children, width, height, false)?;
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("vpaint adjustment group copy"),
                });
            let ping = self
                .ping
                .as_ref()
                .ok_or_else(|| GpuError::Resource("group ping-pong missing".to_owned()))?;
            encoder.copy_texture_to_texture(
                ping[src].texture.as_image_copy(),
                texture.texture.as_image_copy(),
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            self.queue.submit(Some(encoder.finish()));
            self.layer_cache.insert(
                layer.id,
                CachedLayerTexture {
                    revision,
                    width,
                    height,
                    texture,
                },
            );
            fn remove_children(
                layers: &[Layer],
                cache: &mut std::collections::HashMap<u64, CachedLayerTexture>,
            ) {
                for layer in layers {
                    cache.remove(&layer.id);
                    remove_children(&layer.children, cache);
                }
            }
            remove_children(&layer.children, &mut self.layer_cache);
            if track_uploads {
                self.last_layer_uploads += 1;
                self.last_upload_bytes += width as usize * height as usize * 4;
            }
        }

        let ping = self
            .ping
            .as_ref()
            .ok_or_else(|| GpuError::Resource("adjustment ping-pong missing".to_owned()))?;
        self.clear_adjustment_view(&ping[0].view, &ping[1].view);
        let (mut src, mut dst) = (1usize, 0usize);
        let first = false;
        for layer in layers {
            if !layer.visible || !layer.opacity.is_finite() {
                continue;
            }
            if let Some(spec) = layer.adjustment {
                if !layer.adjustment_enabled || layer.opacity <= 0.0 {
                    continue;
                }
                let scratch = self.adjustment_scratch.as_ref().ok_or_else(|| {
                    GpuError::Resource("adjustment scratch texture missing".to_owned())
                })?;
                let ping = self
                    .ping
                    .as_ref()
                    .ok_or_else(|| GpuError::Resource("adjustment ping-pong missing".to_owned()))?;
                self.run_adjustment_effect(&ping[src].view, spec, &scratch.view, width, height);
                self.last_adjustment_passes += 1;
                self.blend_adjustment_view(
                    &ping[src].view,
                    &scratch.view,
                    &ping[dst].view,
                    BlendMode::Normal,
                    layer.opacity,
                    first,
                );
                std::mem::swap(&mut src, &mut dst);
                continue;
            }
            if !layer.contributes() || layer.opacity <= 0.0 {
                continue;
            }
            if layer.surface.width() != width || layer.surface.height() != height {
                continue;
            }
            self.cache_adjustment_bitmap(layer, width, height, track_uploads);
            let ping = self
                .ping
                .as_ref()
                .ok_or_else(|| GpuError::Resource("adjustment ping-pong missing".to_owned()))?;
            let cached = self
                .layer_cache
                .get(&layer.id)
                .ok_or_else(|| GpuError::Resource("adjustment layer texture missing".to_owned()))?;
            self.blend_adjustment_view(
                &ping[src].view,
                &cached.texture.view,
                &ping[dst].view,
                layer.blend_mode,
                layer.opacity,
                first,
            );
            std::mem::swap(&mut src, &mut dst);
        }
        Ok(src)
    }

    fn cache_adjustment_bitmap(
        &mut self,
        layer: &Layer,
        width: u32,
        height: u32,
        track_uploads: bool,
    ) {
        let id = layer.id;
        let revision = layer.render_revision();
        let matches = self.layer_cache.get(&id).is_some_and(|cached| {
            cached.revision == revision && cached.width == width && cached.height == height
        });
        if matches {
            return;
        }
        let surface = layer.masked_surface();
        let texture = GpuTexture::new(
            &self.device,
            "vpaint adjustment bitmap layer",
            width,
            height,
            wgpu::TextureFormat::Rgba8Unorm,
            LAYER_USAGE,
        );
        self.queue.write_texture(
            texture.texture.as_image_copy(),
            surface.as_bytes(),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.layer_cache.insert(
            id,
            CachedLayerTexture {
                revision,
                width,
                height,
                texture,
            },
        );
        if track_uploads {
            self.last_layer_uploads += 1;
            self.last_upload_bytes += width as usize * height as usize * 4;
        }
    }

    fn run_adjustment_effect(
        &self,
        source: &wgpu::TextureView,
        spec: EffectSpec,
        output: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) {
        let spec = spec.sanitized();
        let params = EffectParams::from_spec(&spec);
        self.queue
            .write_buffer(&self.effect_uniform_buffer, 0, bytemuck::bytes_of(&params));
        if let Some(lut) = effect_lut(&spec) {
            let words = lut.map(u32::from);
            self.queue
                .write_buffer(&self.effect_lut_buffer, 0, bytemuck::bytes_of(&words));
        }
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vpaint adjustment pointwise"),
            layout: &self.effect_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.effect_uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(output),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.effect_lut_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.effect_aux_buffer.as_entire_binding(),
                },
            ],
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vpaint adjustment effect"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("vpaint adjustment effect pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.effect_pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(
                width.div_ceil(WORKGROUP_SIZE),
                height.div_ceil(WORKGROUP_SIZE),
                1,
            );
        }
        self.queue.submit(Some(encoder.finish()));
    }

    fn blend_adjustment_view(
        &self,
        base: &wgpu::TextureView,
        adjusted: &wgpu::TextureView,
        output: &wgpu::TextureView,
        blend_mode: BlendMode,
        opacity: f32,
        first: bool,
    ) {
        let params = LayerParams {
            mode: blend_mode.shader_id(),
            first: u32::from(first),
            has_layer: 1,
            opacity: opacity.clamp(0.0, 1.0),
        };
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&params));
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vpaint adjustment blend"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.uniform_buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(PARAMS_SIZE),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(base),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(output),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(adjusted),
                },
            ],
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vpaint adjustment blend pass"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("vpaint adjustment blend compute"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[0]);
            let (width, height) = self.size;
            pass.dispatch_workgroups(
                width.div_ceil(WORKGROUP_SIZE),
                height.div_ceil(WORKGROUP_SIZE),
                1,
            );
        }
        self.queue.submit(Some(encoder.finish()));
    }

    fn clear_adjustment_view(&self, source: &wgpu::TextureView, output: &wgpu::TextureView) {
        let params = LayerParams {
            mode: 0,
            first: 1,
            has_layer: 0,
            opacity: 0.0,
        };
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&params));
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("vpaint adjustment clear"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(output),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(source),
                },
            ],
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vpaint adjustment clear pass"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("vpaint adjustment clear compute"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[0]);
            let (width, height) = self.size;
            pass.dispatch_workgroups(
                width.div_ceil(WORKGROUP_SIZE),
                height.div_ceil(WORKGROUP_SIZE),
                1,
            );
        }
        self.queue.submit(Some(encoder.finish()));
    }
}
