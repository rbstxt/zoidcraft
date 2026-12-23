//! High-level ZoidCraft project renderer (`ProjectRenderEngine`) bridging
//! `zc-project`, `zc-anim`, `zc-expr`, `zc-plugin`, `zc-scene`, `zc-shader`,
//! and the low-level `wgpu` 3D, compositor, and post-processing effect engines.

mod cache_types;
mod engine_constants;
mod engine_init;
mod engine_state;
mod engine_types;
mod eval_env;
mod frame_rendering;
mod render_timing;
mod selftest;
pub(super) use cache_types::CachedVoronoiStage;
pub(crate) use cache_types::parse_gif_loop_count;
use cache_types::{
    CachedApngComposition, CachedApngTiming, CachedCubeLut, CachedCustomPipeline,
    CachedGifAnimation, CachedGifFrame, CachedGpuMesh, CachedGpuTexture, CachedNodeEffect,
    CachedNodeMaterial, CachedTextCharMeshes, MeshCacheKey, ParsedCubeLut, TextCharMeshCacheKey,
    TextureCacheKey,
};
use engine_constants::{
    CUSTOM_SHADER_VS_WGSL, DEFAULT_TTF_FONT_BYTES, GEIST_MONO_TTF_FONT_BYTES,
    MAX_CACHED_APNG_COMPOSITION_BYTES, MAX_CACHED_APNG_TIMINGS, MAX_CACHED_CUBE_LUTS,
    MAX_CACHED_GIFS, MAX_CACHED_NODE_EFFECTS, MAX_CACHED_NODE_MATERIALS,
    MAX_CACHED_TEXT_CHAR_MESHES, MAX_COMPOSITION_DEPTH, MAX_CUBE_LUT_1D_SIZE, MAX_CUBE_LUT_3D_SIZE,
    MAX_EFFECT_GROUP_DEPTH, MAX_FORM_WORKSPACES, MAX_TEMPORAL_DEPTH,
    NODE_MATERIAL_CACHE_BYTE_BUDGET, SOURCE_CODE_PRO_TTF_FONT_BYTES,
};
pub use engine_constants::{
    MAX_CACHED_MESHES, MAX_CACHED_TEXTURE_BYTES, MAX_CACHED_TEXTURES, RenderContext,
    web_video_asset_hash,
};
pub use engine_state::ProjectRenderEngine;
pub use engine_types::{
    EffectSelfTestEntry, EffectSelfTestReport, RenderFrameOptions, RenderOverrides,
    RenderTimeMeasurement, RenderTimeReport,
};
use engine_types::{RenderTimestampSpan, Scene3DOverride};
use eval_env::{EvalEnv, ShaderFeedbackHistory, TemporalEffectContext};
use selftest::{
    build_selftest_effect_params, count_non_black_rgb_pixels, count_non_zero_pixels,
    generate_synthetic_aux_pattern, generate_synthetic_test_frame,
};

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::f32::consts::{PI, TAU};
use std::num::NonZeroU64;
#[cfg(not(target_arch = "wasm32"))]
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Mutex, OnceLock};

use image::AnimationDecoder;
use tracing::{debug, warn};
use zc_anim::{BezierSegment, EasingKind, InterpolationMode, eval_easing, eval_segment_bezier};
use zc_expr::expresstext::{
    EffectorKind as ExpressTextEffectorKind, EffectorLayer as ExpressTextLayer, EtPropReader,
    EtValue, EvalAux as ExpressTextEvalAux, ExpressEffectorConfig, ExpressTextConfig,
    LETTERS_MODE_KEY, LetterList as ExpressTextLetterList, LettersMode as ExpressTextLettersMode,
    ROTATION_ORDER_KEY, TextTransform as ExpressTextTransform, VoronoiGlyphParams,
    apply_chunk_pose_to_positions, evaluate_expresstext_repeater_instances,
    evaluate_expresstext_voronoi_params, evaluate_stack as evaluate_expresstext_stack,
    parse_express_text_config, shatter_glyph_triangles,
};
use zc_expr::{
    EvalConfig, ExprContext, ExprError, HandleId, HandleRef, KeyframeRecord, NameOrIndex,
    Value as ExprValue,
};
use zc_geom::{
    Aabb3, EulerOrder as GeomEulerOrder, Mat3, Mat4, Quat, Transform3D, Vec2, Vec3, Vec4,
    euler_to_quat, mat4_to_euler,
};
use zc_plugin::PluginRegistry;
use zc_project::{
    CameraKind, CompatMode as ProjectCompatMode, CustomProperty, DrawOp, EffectInstance,
    EffectKind, EulerOrder as ProjectEulerOrder, GradientStop as ProjectGradientStop, Layer,
    LayerKind, LightKind as ProjectLightKind, MaterialSpec, Object3D, Object3DKind,
    PresetShapeKind, Project, PropertyKeyframe, PropertyTrack, PropertyValue, Sequence,
    SequenceControlKind, Shape2DKind, Shape2DNode, Shape3DKind,
    StaticBehavior as ProjectStaticBehavior, Text3DAlign, Uuid, VideoClip,
};
use zc_scene::{
    BevelProfile, BevelSide, CameraShakeMode, CameraShakeParams as SceneCameraShakeParams,
    DeformAxis, DelayMode, DelayParams, EffectorField, EffectorFieldType, FieldFalloffCurve,
    FractureDistribution, GradientStop as ParticleGradientStop, MAX_REPEATS, MeshData,
    ParticleBlending, ParticleSystemParams, PlainParams, PositionDistribution, RepeaterMode,
    RepeaterParams, SPRING_CYCLES, SPRING_DAMPING, ShearParams, Text3DExtendedOptions,
    Text3DParams, TextAlignMode, TextScaleMode, TwistParams, UvMode, VelocityDistribution,
    Vertex3D, VoronoiFractureParams, VoronoiFractureStage, WarpAxis, WarpParams, apply_delay,
    apply_normalized_uv_layout, apply_normalized_uv_layout_with_reference, apply_plain,
    apply_repeater_with_params, apply_shear_with_params, apply_twist_with_params,
    apply_voronoi_fracture_with_params, apply_voronoi_fragment_motion, apply_warp_with_params,
    build_box, build_capsule, build_circle, build_cylinder, build_dodecahedron, build_donut,
    build_fallback_text_mesh, build_fallback_text_mesh_with_options, build_icosahedron,
    build_octahedron, build_preset_model, build_rectangle, build_sphere, build_tetrahedron,
    build_text3d_mesh_with_fallback, build_voronoi_fracture_stage, build_wire_in_bounds,
    compute_deformer_frame, compute_shared_deformer_bounds, evaluate_camera_shake,
    evaluate_particles_cm3_lut, font_has_missing_glyphs, generate_particle_sprite_by_name,
    parse_character_ranges, parse_gltf_or_glb, parse_obj, repeater_echo_frames,
    repeater_instance_transform,
};
use zc_shader::{
    CompileOptions, CompiledCustomShader, CompiledNodeEffect, GradientColorSpace,
    GradientInterpolation, GradientSpec, GradientStop as ShaderGradientStop,
    OpacityStop as ShaderOpacityStop, UniformType, UniformValue, bake_gradient_rgba8,
    bake_gradient_rgba8_with_opacity, compile_node_effect_to_glsl, pack_uniforms,
};

use crate::compositor::{BlendMode, Compositor2D, LayerTransform2D};
use crate::context::{
    GpuContext, RenderError, RenderTarget, TargetPool, f32_to_f16_bits, readback_rgba8,
    readback_rgba8_with_staging,
};
use crate::effects::{
    EffectParamValue as RegParamValue, EffectParams as RegEffectParams, EffectRegistry,
    EffectTargets, MAX_CUSTOM_PIPELINES, PLUGIN_EFFECT_SHADERS, STANDARD_EFFECT_SHADERS,
    datamosh_sample_plan, fnv1a_hash64, lookup_effect_shader,
};
use crate::readback::FrameReadback;
use crate::scene3d::{
    CameraParams, CompatMode as RenderCompatMode, CullSide, CustomMaterial3DDrawCall,
    DofPassParams, GlslCustomMaterial3DDrawCall, GpuMesh, LightKind as RenderLightKind, LineVertex,
    MAX_OPTICAL_FLARE_ELEMENTS, MAX_SCENE_LIGHTS, MaterialBlend, MaterialParams, MeshDrawCall,
    MeshExtraMaps, MeshVertex, OpticalFlareDrawCall, OpticalFlareElement, ParticleBlend,
    ParticleDrawCall, ParticleInstance as RenderParticleInstance, Scene3DExtendedOptions,
    Scene3DPassInput, Scene3DRenderOptions, Scene3DRenderer, SceneLight, ShadingModel, TextureWrap,
    build_camera_helper_lines, build_light_helper_lines, mat4_identity, mat4_mul,
    mat4_orthographic_rh, mat4_perspective_rh,
};
use crate::shape_plus::{
    EvaluatedMask as ShapePlusMask, eval_prop_f64 as shape_plus_eval_prop_f64, rasterize_masks_aa,
    rasterize_shape_plus,
};
use crate::text_plus_2d::{
    evaluate_text_plus_2d_chars, parse_character_selection, shake_angle, text_seeded_random,
};

mod assets_cache;
mod custom_shaders;
mod effectors;
mod effects_pass;
mod eval;
mod expresstext;
mod layer_pass;
mod materials;
mod mesh_builders;
mod raster_2d;
mod scene3d_graph;
mod scene3d_pass;
mod trapcode_assets;
mod trapcode_form;
mod trapcode_particular;
mod trapcode_plexus;

#[cfg(test)]
mod tests;

pub(crate) use assets_cache::hash_asset_record;
use assets_cache::*;
use custom_shaders::*;
use effectors::*;
use eval::*;
use expresstext::*;
pub(crate) use layer_pass::uses_track_matte;
pub use mesh_builders::text3d_letter_positions;
use mesh_builders::*;
use raster_2d::*;
use scene3d_graph::*;
use scene3d_pass::*;
use trapcode_assets::*;
use trapcode_form::*;
use trapcode_particular::*;
use trapcode_plexus::*;

/// Clock source used for render-time measurements.
#[cfg(not(target_arch = "wasm32"))]
type RenderInstant = std::time::Instant;
/// Browser clock source used for render-time measurements.
#[cfg(target_arch = "wasm32")]
type RenderInstant = web_time::Instant;

impl ProjectRenderEngine {
    #[cfg(not(target_arch = "wasm32"))]
    fn read_gpu_render_times(&mut self) -> Option<RenderTimeReport> {
        if self.timestamp_spans.is_empty() {
            return None;
        }
        let readback = self.timestamp_readback_buffer.as_ref().cloned()?;
        let byte_len = u64::from(self.timestamp_next) * 8;
        if byte_len == 0 {
            return None;
        }
        let slice = readback.slice(0..byte_len);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        if self
            .ctx
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .is_err()
        {
            return None;
        }
        if !matches!(rx.recv(), Ok(Ok(()))) {
            return None;
        }
        let period = self.ctx.queue.get_timestamp_period();
        let mut parsed = (|| {
            let data = slice.get_mapped_range().ok()?;
            let mut report = RenderTimeReport {
                measurement: RenderTimeMeasurement::GpuTimestamp,
                tracks: BTreeMap::new(),
                clips: BTreeMap::new(),
            };
            for span in &self.timestamp_spans {
                let start_at = span.start_query as usize * 8;
                let end_at = start_at + 8;
                if end_at + 8 > data.len() {
                    return None;
                }
                let start = u64::from_le_bytes(data[start_at..start_at + 8].try_into().ok()?);
                let end = u64::from_le_bytes(data[end_at..end_at + 8].try_into().ok()?);
                let ticks = end.checked_sub(start)?;
                let millis = ticks as f32 * period / 1_000_000.0;
                if !millis.is_finite() || millis < 0.0 {
                    return None;
                }
                *report.clips.entry(span.clip_id.clone()).or_default() += millis;
                *report.tracks.entry(span.track_id.clone()).or_default() += millis;
            }
            Some(report)
        })();
        readback.unmap();
        if parsed
            .as_ref()
            .is_some_and(|report| report.clips.is_empty())
        {
            parsed = None;
        }
        parsed
    }

    #[cfg(target_arch = "wasm32")]
    fn read_gpu_render_times(&mut self) -> Option<RenderTimeReport> {
        None
    }
}

// ---------------------------------------------------------------------------
// Effect Self-Test Synthetic Frame & Parameter Generators
// ---------------------------------------------------------------------------

#[cfg(test)]
mod gif_loop_tests {
    use super::parse_gif_loop_count;

    #[test]
    fn parse_gif_netscape_loop_count() {
        assert_eq!(parse_gif_loop_count(b"GIF89a\x01\x00\x01\x00"), None);
        let mut infinite = b"GIF89a".to_vec();
        infinite.extend_from_slice(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\x00\x00\x00");
        assert_eq!(parse_gif_loop_count(&infinite), Some(0));

        let mut finite = b"GIF89a".to_vec();
        finite.extend_from_slice(b"\x21\xFF\x0BNETSCAPE2.0\x03\x01\x03\x00\x00");
        assert_eq!(parse_gif_loop_count(&finite), Some(3));
    }
}
