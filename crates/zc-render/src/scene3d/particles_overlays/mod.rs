//! Shadow/DOF/optical-flare encoders, particle sprite helpers, gizmo lines, and matrix math.

mod depth_and_dof;
mod editor_overlays;
mod matrix_math;
mod optical_flares;
mod shadow_lighting;
mod shadow_passes;
mod uniform_builders;
pub(crate) use depth_and_dof::*;
pub(crate) use editor_overlays::*;
pub use editor_overlays::{
    build_camera_helper_lines, build_light_helper_lines, create_unit_box_mesh,
};
pub(crate) use matrix_math::*;
pub use matrix_math::{
    mat4_identity, mat4_look_at_rh, mat4_mul, mat4_orthographic_film_offset, mat4_orthographic_rh,
    mat4_perspective_film_gate, mat4_perspective_frustum_rh, mat4_perspective_rh,
};
pub(crate) use optical_flares::*;
pub(crate) use shadow_lighting::*;
pub(crate) use shadow_passes::*;
pub(crate) use uniform_builders::*;

use super::*;
