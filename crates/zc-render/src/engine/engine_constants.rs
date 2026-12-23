use super::*;

/// Computes the key passed to the WebCodecs bridge for a project video asset.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn web_video_asset_hash(record: &zc_project::AssetRecord) -> u64 {
    hash_asset_record(record)
}

/// Built-in OFL TrueType fallback font (`Geist-Regular.ttf`) used for 3D Text and 2D Text
/// when the referenced font preset/asset key is not embedded in `project.assets`.
pub(crate) static DEFAULT_TTF_FONT_BYTES: &[u8] =
    include_bytes!("../../assets/fonts/Geist-Regular.ttf");

pub(crate) static GEIST_MONO_TTF_FONT_BYTES: &[u8] =
    include_bytes!("../../assets/fonts/GeistMono-Regular.ttf");

pub(crate) static SOURCE_CODE_PRO_TTF_FONT_BYTES: &[u8] =
    include_bytes!("../../assets/fonts/SourceCodePro-Regular.ttf");

/// Alias for [`GpuContext`] exposed alongside [`ProjectRenderEngine`].
pub type RenderContext = GpuContext;

/// Maximum number of GPU meshes retained simultaneously in the bounded mesh cache.
pub const MAX_CACHED_MESHES: usize = 512;

/// Maximum number of decoded image / 2D raster textures retained simultaneously.
pub const MAX_CACHED_TEXTURES: usize = 512;

/// Maximum VRAM byte budget for the decoded image / 2D raster texture cache (256 MiB).
pub const MAX_CACHED_TEXTURE_BYTES: usize = 256 * 1024 * 1024;

/// Maximum nested Precomp+ / Composite recursion depth.
pub(crate) const MAX_COMPOSITION_DEPTH: usize = 16;

pub(crate) const MAX_EFFECT_GROUP_DEPTH: usize = 16;

/// Maximum nested temporal sampling recursion depth (Adjustment + stacked temporal effects).
pub(crate) const MAX_TEMPORAL_DEPTH: usize = 4;

pub(crate) const MAX_CACHED_GIFS: usize = 32;

/// Assets remembered as animated or still PNG; small entries, so every image of a large project fits.
pub(crate) const MAX_CACHED_APNG_TIMINGS: usize = 1024;

/// Maximum CPU bytes retained in post-dispose APNG composition states across all assets.
pub(crate) const MAX_CACHED_APNG_COMPOSITION_BYTES: usize = 256 * 1024 * 1024;

pub(crate) const MAX_CACHED_NODE_MATERIALS: usize = 64;

/// Total GPU byte budget for baked node-material texture maps held by the eval cache.
pub(crate) const NODE_MATERIAL_CACHE_BYTE_BUDGET: usize = 256 * 1024 * 1024;

/// One entry per distinct text and style; "Split into letters" makes one per character.
pub(crate) const MAX_CACHED_TEXT_CHAR_MESHES: usize = 512;

pub(crate) const MAX_CACHED_CUBE_LUTS: usize = 32;

pub(crate) const MAX_CACHED_NODE_EFFECTS: usize = 32;

pub(crate) const MAX_FORM_WORKSPACES: usize = 32;

pub(crate) const MAX_CUBE_LUT_3D_SIZE: u32 = 128;

pub(crate) const MAX_CUBE_LUT_1D_SIZE: usize = 65_536;

/// Fullscreen triangle vertex shader feeding `zc-shader` custom GLSL ES 1.00 fragment shaders.
///
/// Outputs `@location(0) vUv` and `@location(1) vUvScaled` in `[0, 1]^2` with bottom-left `(0, 0)`
/// and top-right `(1, 1)` matching ClipMaker 3 / WebGL 1 (Spec 04 §1.2). Texture sampling flips Y
/// at the `texture2D` boundary inside `zc-shader` so both procedural `vUv` math and `tDiffuse`
/// lookups match CM3 upright.
pub(crate) const CUSTOM_SHADER_VS_WGSL: &str = r#"
pub(crate) struct CustomVsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) v_uv: vec2<f32>,
    @location(1) v_uv_scaled: vec2<f32>,
};

pub(crate) struct CustomVsOutBg {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) v_uv: vec2<f32>,
    @location(1) v_uv_scaled: vec2<f32>,
    @location(2) bg_coord: vec2<f32>,
};

@vertex
pub(crate) fn vs_main(@builtin(vertex_index) idx: u32) -> CustomVsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var uv = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(2.0, 0.0),
        vec2<f32>(0.0, 2.0),
    );
    let c_uv = uv[idx];
    var out_v: CustomVsOut;
    out_v.clip_pos = vec4<f32>(pos[idx], 0.0, 1.0);
    out_v.v_uv = c_uv;
    out_v.v_uv_scaled = c_uv;
    return out_v;
}

@vertex
pub(crate) fn vs_main_bg(@builtin(vertex_index) idx: u32) -> CustomVsOutBg {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var uv = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(2.0, 0.0),
        vec2<f32>(0.0, 2.0),
    );
    let c_uv = uv[idx];
    var out_v: CustomVsOutBg;
    out_v.clip_pos = vec4<f32>(pos[idx], 0.0, 1.0);
    out_v.v_uv = c_uv;
    out_v.v_uv_scaled = c_uv;
    out_v.bg_coord = c_uv;
    return out_v;
}
"#;
