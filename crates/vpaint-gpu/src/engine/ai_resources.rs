//! Reusable GPU buffers for AI shader effects on the existing wgpu 24 device.
//!
//! A buffer returns to the pool only after the caller has waited for the queue
//! (`device.poll(Wait)` in the readback). Reusing an in-flight storage buffer
//! would race the submitted command. This is not cross-process zero-copy.

use super::GpuError;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AiResourceStats {
    pub checkout_hits: u64,
    pub checkout_misses: u64,
    pub recycled: u64,
    pub evicted: u64,
    pub live_bytes: u64,
    pub idle_buffers: usize,
    pub pipeline_reuses: u64,
    pub budget: u64,
}

pub(super) struct AiBufferPool {
    budget: u64,
    live_bytes: u64,
    idle: Vec<IdleBuffer>,
    hits: u64,
    misses: u64,
    recycled: u64,
    evicted: u64,
    pipeline_reuses: u64,
}

struct IdleBuffer {
    size: u64,
    usage: wgpu::BufferUsages,
    buffer: wgpu::Buffer,
}

impl AiBufferPool {
    pub(super) fn new(budget: u64) -> Self {
        Self {
            budget,
            live_bytes: 0,
            idle: Vec::new(),
            hits: 0,
            misses: 0,
            recycled: 0,
            evicted: 0,
            pipeline_reuses: 0,
        }
    }

    pub(super) fn note_pipeline_reuse(&mut self) {
        self.pipeline_reuses += 1;
    }

    pub(super) fn stats(&self) -> AiResourceStats {
        AiResourceStats {
            checkout_hits: self.hits,
            checkout_misses: self.misses,
            recycled: self.recycled,
            evicted: self.evicted,
            live_bytes: self.live_bytes,
            idle_buffers: self.idle.len(),
            pipeline_reuses: self.pipeline_reuses,
            budget: self.budget,
        }
    }

    pub(super) fn checkout(
        &mut self,
        device: &wgpu::Device,
        label: &str,
        size: u64,
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        let size = size.max(16);
        if let Some(index) = self
            .idle
            .iter()
            .position(|item| item.size == size && item.usage == usage)
        {
            self.hits += 1;
            self.live_bytes = self.live_bytes.saturating_sub(size);
            return self.idle.swap_remove(index).buffer;
        }
        self.misses += 1;
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    /// Return a buffer that the GPU is finished with. Oversized returns are dropped.
    pub(super) fn recycle(&mut self, size: u64, usage: wgpu::BufferUsages, buffer: wgpu::Buffer) {
        let size = size.max(16);
        if self.live_bytes.saturating_add(size) > self.budget {
            self.evicted += 1;
            self.evict_until(self.budget.saturating_sub(size.min(self.budget)));
            if self.live_bytes.saturating_add(size) > self.budget {
                self.evicted += 1;
                return;
            }
        }
        self.idle.push(IdleBuffer {
            size,
            usage,
            buffer,
        });
        self.live_bytes = self.live_bytes.saturating_add(size);
        self.recycled += 1;
    }

    fn evict_until(&mut self, limit: u64) {
        while self.live_bytes > limit {
            let Some(old) = self.idle.pop() else {
                break;
            };
            self.live_bytes = self.live_bytes.saturating_sub(old.size);
            self.evicted += 1;
        }
    }
}

pub(super) fn buffer_bytes(width: u32, height: u32) -> Result<u64, GpuError> {
    (width as u64)
        .checked_mul(height as u64)
        .and_then(|n| n.checked_mul(16))
        .ok_or_else(|| GpuError::InvalidSize {
            width,
            height,
            reason: "AI buffer size overflowed".into(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn byte_size_rejects_overflow_without_a_device() {
        assert_eq!(buffer_bytes(1, 1).unwrap(), 16);
        assert_eq!(buffer_bytes(2, 3).unwrap(), 96);
        assert!(buffer_bytes(u32::MAX, u32::MAX).is_err());
    }
}
