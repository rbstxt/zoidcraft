//! Native GPU plugin effect runners, Magic Looks chain, text/polly helpers, and CPU bake helpers.

mod compression_effects;
mod gpu_utilities;
mod magic_looks_color;
mod magic_looks_ops;
mod magic_looks_specs;
mod motion_and_tracery;
mod pixel_polly;
mod text_field;
pub(crate) use compression_effects::datamosh_sample_plan;
pub(crate) use magic_looks_color::{
    bake_curves_json_rgba8, bake_scurve_json_rgba8, dominant_channel_triple,
    eval_monotone_cubic_curve, parse_curve_points_value, rgb_hue_cpu, srgb_to_linear_cpu,
};
use magic_looks_specs::magic_looks_flat_enable_keys;
pub(crate) use magic_looks_specs::{
    MagicLooksToolSpec, build_magic_looks_tool_spec, canonical_magic_looks_tool_mode,
    has_magic_looks_chain, json_bool, json_color, json_f32, json_string, json_wheel_color,
    parse_hex_color, parse_magic_looks_chain,
};
pub(crate) use pixel_polly::{PollyVertex, build_pixel_polly_mesh, polly_hash01, polly_rot_axis3};
pub(crate) use text_field::{
    TextFieldRaster, format_numbers_text, format_smpte_from_frames, format_smpte_from_seconds,
    format_timecode_text, glyph_segments, rasterize_text_field_coverage, seg_dist_2d,
};
use text_field::{civil_from_days, days_from_civil, gregorian_date_from_offset_days};

use super::*;

// ============================================================================
// CPU Helpers for Native FX & Multi-Pass Plugin Effects
// ============================================================================

// ============================================================================
// Magic Looks 29-Tool Chain Parser
// ============================================================================

// ============================================================================
// Text Field Formatter & Single-Stroke Polyline Rasterizer (`numbers`/`timecode`)
// ============================================================================

// ============================================================================
// CC Pixel Polly 3D Shattered Polygon Mesh Builder (`fxtrans-math.js`)
// ============================================================================
