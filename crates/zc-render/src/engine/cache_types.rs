use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct MeshCacheKey {
    pub(super) object_id: Uuid,
    pub(super) content_hash: u64,
}

pub(super) struct CachedGpuMesh {
    pub(super) mesh: Arc<GpuMesh>,
    pub(super) bounds: Aabb3,
    pub(super) has_vertex_colors: bool,
    pub(super) material_slots: Vec<u32>,
    pub(super) last_used: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct TextureCacheKey {
    pub(super) asset_key: String,
    pub(super) content_hash: u64,
    pub(super) premultiply: bool,
}

pub(super) struct CachedGpuTexture {
    pub(super) target: Arc<RenderTarget>,
    pub(super) bytes: usize,
    pub(super) last_used: u64,
}

pub(super) struct CachedGifFrame {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) rgba_straight: Vec<u8>,
    pub(super) end_time_sec: f64,
}

pub(super) struct CachedGifAnimation {
    pub(super) content_hash: u64,
    pub(super) total_duration_sec: f64,
    pub(super) loop_count: Option<u16>,
    pub(super) frames: Vec<CachedGifFrame>,
    pub(super) last_used: u64,
}

pub(super) struct CachedApngTiming {
    pub(super) content_hash: u64,
    /// `None` is a negative probe result for a static or malformed PNG. Caching it avoids
    /// rereading and reparsing ordinary still-image assets on every rendered frame.
    pub(super) timing: Option<Arc<crate::apng::ApngTiming>>,
    pub(super) last_used: u64,
}

pub(super) struct CachedApngComposition {
    pub(super) state: crate::apng::ApngCompositionState,
    pub(super) last_used: u64,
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

pub(super) struct CachedNodeMaterial {
    pub(super) eval: EvaluatedMaterial,
    pub(super) last_used: u64,
    /// Approximate GPU byte cost of the baked maps held alive by this entry.
    pub(super) byte_cost: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct TextCharMeshCacheKey {
    pub(super) font_hash: u64,
    pub(super) text: String,
    pub(super) height_bits: u32,
    pub(super) thickness_bits: u32,
    pub(super) curve_segments: u32,
    pub(super) bevel_enabled: bool,
    pub(super) bevel_thickness_bits: u32,
    pub(super) bevel_size_bits: u32,
    pub(super) bevel_segments: u32,
    pub(super) align: u8,
    pub(super) uv_mode: u8,
    pub(super) letter_spacing_bits: u32,
    pub(super) line_height_bits: u32,
    pub(super) bevel_side: u8,
    pub(super) bevel_profile: u8,
    pub(super) bevel_tension_bits: u32,
    pub(super) kerning: bool,
    pub(super) use_font_line_height: bool,
    pub(super) text_scale_mode: u8,
    pub(super) text_scale_bits: [u32; 3],
}

pub(super) struct CachedTextCharMeshes {
    pub(super) meshes: Arc<Vec<zc_scene::Text3DCharacterMesh>>,
    pub(super) last_used: u64,
}

pub(super) struct ParsedCubeLut {
    pub(super) lut: RegParamValue,
    pub(super) domain_min: [f32; 3],
    pub(super) domain_max: [f32; 3],
}

pub(super) struct CachedCubeLut {
    pub(super) parsed: Arc<ParsedCubeLut>,
    pub(super) last_used: u64,
}

pub(super) struct CachedNodeEffect {
    pub(super) compiled: Arc<CompiledNodeEffect>,
    pub(super) last_used: u64,
}

pub(super) struct CachedVoronoiStage {
    pub(super) stage: Arc<VoronoiFractureStage>,
    pub(super) last_used: u64,
}

pub(super) struct CachedCustomPipeline {
    pub(super) compiled: CompiledCustomShader,
    pub(super) bind_group_layout: wgpu::BindGroupLayout,
    pub(super) pipeline: wgpu::RenderPipeline,
    pub(super) last_used: u64,
}
