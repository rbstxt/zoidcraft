use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct MeshCacheKey {
    pub(crate) object_id: Uuid,
    pub(crate) content_hash: u64,
}

pub(crate) struct CachedGpuMesh {
    pub(crate) mesh: Arc<GpuMesh>,
    pub(crate) bounds: Aabb3,
    pub(crate) has_vertex_colors: bool,
    pub(crate) material_slots: Vec<u32>,
    pub(crate) last_used: u64,
    /// Plugin geometry meshes are dropped when the provider changes (plugin update/disable).
    pub(crate) is_plugin_geometry: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct TextureCacheKey {
    pub(crate) asset_key: String,
    pub(crate) content_hash: u64,
    pub(crate) premultiply: bool,
}

pub(crate) struct CachedGpuTexture {
    pub(crate) target: Arc<RenderTarget>,
    pub(crate) bytes: usize,
    pub(crate) last_used: u64,
}

pub(crate) struct CachedGifFrame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba_straight: Vec<u8>,
    pub(crate) end_time_sec: f64,
}

pub(crate) struct CachedGifAnimation {
    pub(crate) content_hash: u64,
    pub(crate) total_duration_sec: f64,
    pub(crate) loop_count: Option<u16>,
    pub(crate) frames: Vec<CachedGifFrame>,
    pub(crate) last_used: u64,
}

pub(crate) struct CachedApngTiming {
    pub(crate) content_hash: u64,
    /// `None` is a negative probe result for a static or malformed PNG. Caching it avoids
    /// rereading and reparsing ordinary still-image assets on every rendered frame.
    pub(crate) timing: Option<Arc<crate::apng::ApngTiming>>,
    pub(crate) last_used: u64,
}

pub(crate) struct CachedApngComposition {
    pub(crate) state: crate::apng::ApngCompositionState,
    pub(crate) last_used: u64,
}

/// Parses the optional NETSCAPE2.0 / ANIMEXTS1.0 loop count from raw GIF bytes.
/// Returns `Some(0)` for infinite looping, `Some(n)` for `n` repeats after first play,
/// or `None` if no application loop extension is present.
pub(crate) fn parse_gif_loop_count(bytes: &[u8]) -> Option<u16> {
    const NETSCAPE: &[u8] = b"\x21\xFF\x0BNETSCAPE2.0";
    const ANIMEXTS: &[u8] = b"\x21\xFF\x0BANIMEXTS1.0";
    for sig in [NETSCAPE, ANIMEXTS] {
        if let Some(pos) = bytes.windows(sig.len()).position(|w| w == sig) {
            let sub = pos + sig.len();
            if sub + 4 <= bytes.len() && bytes[sub] == 3 && bytes[sub + 1] == 1 {
                return Some(u16::from_le_bytes([bytes[sub + 2], bytes[sub + 3]]));
            }
        }
    }
    None
}

pub(crate) struct CachedNodeMaterial {
    pub(crate) eval: EvaluatedMaterial,
    pub(crate) last_used: u64,
    /// Approximate GPU byte cost of the baked maps held alive by this entry.
    pub(crate) byte_cost: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct TextCharMeshCacheKey {
    pub(crate) font_hash: u64,
    pub(crate) text: String,
    pub(crate) height_bits: u32,
    pub(crate) thickness_bits: u32,
    pub(crate) curve_segments: u32,
    pub(crate) bevel_enabled: bool,
    pub(crate) bevel_thickness_bits: u32,
    pub(crate) bevel_size_bits: u32,
    pub(crate) bevel_segments: u32,
    pub(crate) align: u8,
    pub(crate) uv_mode: u8,
    pub(crate) letter_spacing_bits: u32,
    pub(crate) line_height_bits: u32,
    pub(crate) bevel_side: u8,
    pub(crate) bevel_profile: u8,
    pub(crate) bevel_tension_bits: u32,
    pub(crate) kerning: bool,
    pub(crate) use_font_line_height: bool,
    pub(crate) text_scale_mode: u8,
    pub(crate) text_scale_bits: [u32; 3],
}

pub(crate) struct CachedTextCharMeshes {
    pub(crate) meshes: Arc<Vec<zc_scene::Text3DCharacterMesh>>,
    pub(crate) last_used: u64,
}

pub(crate) struct ParsedCubeLut {
    pub(crate) lut: RegParamValue,
    pub(crate) domain_min: [f32; 3],
    pub(crate) domain_max: [f32; 3],
}

pub(crate) struct CachedCubeLut {
    pub(crate) parsed: Arc<ParsedCubeLut>,
    pub(crate) last_used: u64,
}

pub(crate) struct CachedNodeEffect {
    pub(crate) compiled: Arc<CompiledNodeEffect>,
    pub(crate) last_used: u64,
}

pub(crate) struct CachedVoronoiStage {
    pub(crate) stage: Arc<VoronoiFractureStage>,
    pub(crate) last_used: u64,
}

pub(crate) struct CachedCustomPipeline {
    pub(crate) compiled: CompiledCustomShader,
    pub(crate) bind_group_layout: wgpu::BindGroupLayout,
    pub(crate) pipeline: wgpu::RenderPipeline,
    pub(crate) last_used: u64,
}
