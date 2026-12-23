//! Scene-3D renderer, matrix, shader and GPU regression tests.

mod custom_material_ies_tests;
mod lighting_particle_tests;
mod material_plus_tests;
mod mesh_rendering_tests;
mod optical_flare_tests;
mod shader_validation_tests;
mod shadow_tests;
mod test_helpers;
mod uniform_camera_tests;
use super::*;
use test_helpers::{
    create_split_quad_mesh_data, headless_ctx_or_skip, ortho_front_camera, readback_rgba8,
    render_rect_lit_quad_center,
};
