use super::*;

pub(crate) struct CustomPipelineEntry {
    pub(crate) pipeline: wgpu::RenderPipeline,
    pub(crate) last_used: u64,
}

pub(crate) const DEFAULT_EFFECT_SCRATCH_MAX_BYTES: usize = 128 * 1024 * 1024;

pub(crate) struct ScratchTarget {
    pub(crate) _texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) bytes: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ScratchKey {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: wgpu::TextureFormat,
}

pub(crate) struct PooledScratchEntry {
    pub(crate) target: ScratchTarget,
    pub(crate) last_used_epoch: u64,
}

pub(crate) struct EffectScratchPool {
    pub(crate) buckets: HashMap<ScratchKey, Vec<PooledScratchEntry>>,
    pub(crate) pooled_bytes: usize,
    pub(crate) max_bytes: usize,
    pub(crate) epoch: u64,
}

impl EffectScratchPool {
    pub(crate) fn new(max_bytes: usize) -> Self {
        Self {
            buckets: HashMap::new(),
            pooled_bytes: 0,
            max_bytes,
            epoch: 0,
        }
    }

    pub(crate) fn begin_frame(&mut self) {
        self.epoch = self.epoch.saturating_add(1);
    }

    pub(crate) fn acquire(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        label: &str,
    ) -> ScratchTarget {
        let w = width.max(1);
        let h = height.max(1);
        let key = ScratchKey {
            width: w,
            height: h,
            format,
        };
        if let Some(entries) = self.buckets.get_mut(&key)
            && let Some(entry) = entries.pop()
        {
            self.pooled_bytes = self.pooled_bytes.saturating_sub(entry.target.bytes);
            return entry.target;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bpp = match format {
            wgpu::TextureFormat::Rgba16Float => 8usize,
            _ => 4usize,
        };
        let bytes = (w as usize).saturating_mul(h as usize).saturating_mul(bpp);
        ScratchTarget {
            _texture: texture,
            view,
            width: w,
            height: h,
            format,
            bytes,
        }
    }

    pub(crate) fn release(&mut self, target: ScratchTarget) {
        let bytes = target.bytes;
        if self.max_bytes == 0 || bytes > self.max_bytes {
            return;
        }
        let key = ScratchKey {
            width: target.width,
            height: target.height,
            format: target.format,
        };
        self.buckets
            .entry(key)
            .or_default()
            .push(PooledScratchEntry {
                target,
                last_used_epoch: self.epoch,
            });
        self.pooled_bytes = self.pooled_bytes.saturating_add(bytes);
        self.evict_to_budget();
    }

    pub(crate) fn trim_stale(&mut self, max_age_frames: u64) {
        let cutoff = self.epoch.saturating_sub(max_age_frames);
        let mut removed_bytes = 0usize;
        self.buckets.retain(|_, entries| {
            entries.retain(|entry| {
                if entry.last_used_epoch < cutoff {
                    removed_bytes = removed_bytes.saturating_add(entry.target.bytes);
                    false
                } else {
                    true
                }
            });
            !entries.is_empty()
        });
        self.pooled_bytes = self.pooled_bytes.saturating_sub(removed_bytes);
    }

    pub(crate) fn clear(&mut self) {
        self.buckets.clear();
        self.pooled_bytes = 0;
    }

    pub(crate) fn evict_to_budget(&mut self) {
        while self.pooled_bytes > self.max_bytes {
            let mut oldest: Option<(ScratchKey, usize, u64)> = None;
            for (&key, entries) in &self.buckets {
                for (idx, entry) in entries.iter().enumerate() {
                    let is_older = match oldest {
                        None => true,
                        Some((_, _, best)) => entry.last_used_epoch < best,
                    };
                    if is_older {
                        oldest = Some((key, idx, entry.last_used_epoch));
                    }
                }
            }
            let Some((key, idx, _)) = oldest else {
                break;
            };
            if let Some(entries) = self.buckets.get_mut(&key) {
                let removed = entries.swap_remove(idx);
                self.pooled_bytes = self.pooled_bytes.saturating_sub(removed.target.bytes);
            }
        }
    }
}
