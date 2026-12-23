//! Shadow/DOF/optical-flare encoders, particle sprite helpers, gizmo lines, and matrix math.

mod depth_and_dof;
mod editor_overlays;
mod matrix_math;
mod optical_flares;
mod shadow_lighting;
mod shadow_passes;
mod uniform_builders;
pub(crate) use depth_and_dof::{
    clear_depth_layer, create_depth_array_texture, create_dof_composite_bind_group_layout,
    create_dof_tile_bind_group_layout, create_fullscreen_pipeline, encode_dof_passes,
    material_blend_state,
};
pub(crate) use editor_overlays::{
    build_aabb_wireframe, build_editor_grid_and_axes, push_line_seg, push_octahedron_wireframe,
};
pub use editor_overlays::{
    build_camera_helper_lines, build_light_helper_lines, create_unit_box_mesh,
};
pub(crate) use matrix_math::{
    effective_cull_side, mat4_transform_point, mat4_upper3x3_det, vec3_cross, vec3_dot,
    vec3_normalize, view_space_z,
};
pub use matrix_math::{
    mat4_identity, mat4_look_at_rh, mat4_mul, mat4_orthographic_film_offset, mat4_orthographic_rh,
    mat4_perspective_film_gate, mat4_perspective_frustum_rh, mat4_perspective_rh,
};
pub(crate) use optical_flares::{
    create_optical_flare_bind_group_layout, encode_optical_flares_pass,
};
use optical_flares::{optical_flare_finite, optical_flare_legacy_elements};
use shadow_lighting::fit_spot_shadow_depth_range;
pub(crate) use shadow_lighting::{
    assign_shadow_lights, assign_shadow_lights_with_aabbs, compute_light_view_proj,
    compute_light_view_proj_with_aabbs, fit_directional_shadow_bounds,
    fit_directional_shadow_bounds_with_aabbs, is_area_light_sentinel, is_ies_light_sentinel,
    is_portal_light_sentinel, point_light_cube_face_matrices,
};
pub(crate) use shadow_passes::{
    clamp_shadow_map_size, create_shadow_bind_group_layout, create_shadow_pipeline,
    create_soft_circle_sprite, encode_shadow_layer_pass,
};
pub(crate) use uniform_builders::{
    build_object_uniforms, build_scene_uniforms, build_scene_uniforms_with_sizes,
};

use super::*;
