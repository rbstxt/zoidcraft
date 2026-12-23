mod optical_flares;
mod prepared_mesh_support;
mod shape_meshes;
mod text3d_meshes;
mod trapcode_meshes;
pub(crate) use optical_flares::*;
pub(crate) use prepared_mesh_support::*;
pub(crate) use shape_meshes::*;
pub use text3d_meshes::text3d_letter_positions;
pub(crate) use text3d_meshes::*;
pub(crate) use trapcode_meshes::*;

use super::*;

// ---------------------------------------------------------------------------
// Geometry, OBJ, Effector, Gradient, LUT, and 2D Rasterization Helpers
// ---------------------------------------------------------------------------
