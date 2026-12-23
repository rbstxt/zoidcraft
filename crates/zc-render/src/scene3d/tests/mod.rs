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
pub(crate) use custom_material_ies_tests::*;
pub(crate) use lighting_particle_tests::*;
pub(crate) use material_plus_tests::*;
pub(crate) use mesh_rendering_tests::*;
pub(crate) use optical_flare_tests::*;
pub(crate) use shader_validation_tests::*;
pub(crate) use shadow_tests::*;
pub(crate) use test_helpers::*;
pub(crate) use uniform_camera_tests::*;
