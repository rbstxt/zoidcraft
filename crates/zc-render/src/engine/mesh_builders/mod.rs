mod optical_flares;
mod prepared_mesh_support;
mod shape_meshes;
mod text3d_meshes;
mod trapcode_meshes;
use optical_flares::{
    OpticalFlarePresetProfile, eval_nested_bool, eval_nested_color_rgb, eval_nested_f32,
    eval_optical_element_color, eval_optical_element_vec2, lookup_nested_json,
    resolve_optical_flare_preset, summarize_optical_flare_stack,
};
pub(super) use optical_flares::{
    collect_optical_flare, evaluate_optical_flare_center_layout, evaluate_optical_flare_elements,
    is_optical_flare_object,
};
pub(super) use prepared_mesh_support::{
    build_model_mesh_cpu, build_torus_knot, eval_model_lid_rotation, eval_obj_color_rgb,
    load_obj_from_project, object_shadow_flags, object_uses_normalized_uv, push_prepared_mesh_ex,
};
use shape_meshes::parse_css_stop_luma;
pub(super) use shape_meshes::{build_shape_mesh_cpu, parse_preserved_bool_flag};
pub use text3d_meshes::text3d_letter_positions;
pub(super) use text3d_meshes::{
    build_text3d_character_meshes_with_fallback, build_text3d_mesh_cpu,
    build_text3d_params_and_options, paint_bevel_as_front,
};
use trapcode_meshes::form_smooth_noise;
pub(super) use trapcode_meshes::{
    TrapcodeExtendedKind, TrapcodeKind, build_trapcode_lux_mesh, build_trapcode_stroke_mesh,
    detect_trapcode_extended_kind, detect_trapcode_kind, form_fbm, form_hash3, push_crossed_beam,
};

use super::*;

// ---------------------------------------------------------------------------
// Geometry, OBJ, Effector, Gradient, LUT, and 2D Rasterization Helpers
// ---------------------------------------------------------------------------
