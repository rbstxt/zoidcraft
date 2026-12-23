//! Typed effect parameter values, GPU uniforms, and uniform packing/transform math.

mod ascii_text;
mod core_types;
mod transform_math;
mod uniform_packing;
pub use ascii_text::fnv1a_hash64;
pub(crate) use ascii_text::{
    ascii_char_bitmap_5x7, pack_ascii_custom_ramp_lut, pack_ascii_standard_band_lut,
};
use ascii_text::{ascii_fill_char, pack_ascii_glyph_slots};
pub(crate) use core_types::ADDITIVE_BLEND;
pub use core_types::{
    EffectError, EffectParamValue, EffectParams, EffectTargets, EffectUniforms, parse_blend_mode,
    should_bypass,
};
pub(crate) use transform_math::{
    compute_duplicate_uv_transform, compute_gradient_uv_transform, compute_overlay_uv_transform,
    compute_shake_inverse_homography, compute_transform_inverse_homography, euler_xyz_matrix,
    invert_mat3, mat3_mul_vec, mat3_transpose, smart_motion_blur_analysis_size,
};
pub use uniform_packing::pack_effect_uniforms;

use super::*;
