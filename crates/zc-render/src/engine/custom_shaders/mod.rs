mod compile_options;
mod curves_and_luts;
mod feedback_and_text_raster;
mod gradient_baking;
mod layer_input_parsing;
mod shader_application;
mod shader_plus_paths;
mod shader_plus_text;
mod uniform_scanning;
pub(super) use compile_options::{build_custom_shader_compile_options, parse_palette_colors_json};
use compile_options::{format_glsl_define_float, insert_json_define_map, property_value_to_define};
pub(super) use curves_and_luts::{
    bake_color_curves_lut_rgba8, bake_shader_plus_curve_rgba16f, eval_monotone_cubic_curve,
    parse_cube_lut_bytes, parse_curve_points,
};
use feedback_and_text_raster::{
    ShaderFeedbackBinding, shader_feedback_first_frame, shader_feedback_input_key,
    shader_feedback_output_capacity,
};
pub(super) use gradient_baking::{
    bake_project_gradient_spec_rgba8, convert_gradient_stops, convert_size_gradient_stops,
    parse_css_rgba, parse_gradient_color_space, parse_gradient_interpolation,
    parse_particle_size_stop,
};
use layer_input_parsing::{
    extract_layer_input_ref, extract_layer_input_stage, is_custom_shader_layer_input_prop,
    is_layer_input_kind_str, is_layer_input_token_prefix, json_as_bool,
    sanitize_dropdown_item_ident, shader_references_ident,
};
use shader_plus_paths::{
    ShaderPathGeometry, empty_shader_path_bake, find_reference_mask_geometry, inline_path_geometry,
    sample_shader_path_points, shader_path_clip, typed_mask_geometry,
};
pub(super) use shader_plus_paths::{ShaderPlusPathBake, bake_shader_plus_path_rgba16f};
pub(super) use shader_plus_text::{
    ShaderPlusTextOptions, bake_shader_plus_gradient_json, parse_shader_plus_text_options,
};
pub(super) use uniform_scanning::{expr_value_to_uniform, fix_property_name, sanitize_ctl_name};
use uniform_scanning::{
    shader_declares_sampler2d, shader_declares_uniform, strip_glsl_comments_for_scan,
};

use super::effects_pass::temporal_sample_env;
use super::*;
