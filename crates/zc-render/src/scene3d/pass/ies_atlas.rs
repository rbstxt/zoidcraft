use super::*;

pub(crate) const IES_ATLAS_CACHE_MAX: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct IesAtlasCacheKey {
    pub(crate) present_bits: u16,
    pub(crate) profile_hashes: [[u8; 32]; MAX_SCENE_LIGHTS],
}

impl IesAtlasCacheKey {
    pub(crate) fn from_lights(lights: &[SceneLight]) -> Option<Self> {
        let mut key = Self {
            present_bits: 0,
            profile_hashes: [[0; 32]; MAX_SCENE_LIGHTS],
        };
        let mut any = false;
        for (idx, light) in lights.iter().take(MAX_SCENE_LIGHTS).enumerate() {
            if let Some(profile) = light.ies_profile.as_ref() {
                key.present_bits |= 1_u16 << idx;
                key.profile_hashes[idx] = profile.content_hash;
                any = true;
            }
        }
        any.then_some(key)
    }
}

pub(crate) struct CachedIesAtlas {
    pub(crate) _texture: wgpu::Texture,
    pub(crate) view: wgpu::TextureView,
    pub(crate) last_used: u64,
}

pub(crate) fn create_ies_atlas_texture(ctx: &GpuContext, label: &str) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: IES_ATLAS_WIDTH as u32,
            height: (IES_ATLAS_SLOT_HEIGHT * MAX_SCENE_LIGHTS) as u32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

pub(crate) fn write_ies_atlas_texture(ctx: &GpuContext, texture: &wgpu::Texture, bytes: &[u8]) {
    ctx.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some((IES_ATLAS_WIDTH * 4) as u32),
            rows_per_image: Some((IES_ATLAS_SLOT_HEIGHT * MAX_SCENE_LIGHTS) as u32),
        },
        wgpu::Extent3d {
            width: IES_ATLAS_WIDTH as u32,
            height: (IES_ATLAS_SLOT_HEIGHT * MAX_SCENE_LIGHTS) as u32,
            depth_or_array_layers: 1,
        },
    );
}
