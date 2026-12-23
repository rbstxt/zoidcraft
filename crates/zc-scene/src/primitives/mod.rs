//! Geometry+ procedural 3D primitives (Tube, Gear, Helix, Spline, extended RoundedBox),
//! flat-shading normal helper, Material+ normalized UV layout, and CM3 preset 3D models.

mod lathe_superquadric_wire;
mod preset_models;
mod shaped_extrusion;
mod sweeps_splines;
mod uv_contours;
mod uv_index_tests;
pub(crate) use lathe_superquadric_wire::*;
pub use lathe_superquadric_wire::{
    build_lathe_mesh, build_superquadric_mesh, build_wire_in_bounds_closed, build_wire_mesh_closed,
};
pub use preset_models::build_preset_model;
pub(crate) use preset_models::*;
pub(crate) use shaped_extrusion::*;
pub use shaped_extrusion::{apply_flat_normals, build_gear, build_rounded_box_ext, build_tube};
pub(crate) use sweeps_splines::*;
pub use sweeps_splines::{SplineCaps, SplineGradientSpace, build_helix, build_spline};
pub(crate) use uv_contours::*;
#[cfg(test)]
pub use uv_contours::{apply_normalized_uv_layout, apply_normalized_uv_layout_with_reference};
pub(crate) use uv_index_tests::*;

use std::collections::{HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use zc_geom::{Mat4, Vec2, Vec3};

use crate::mesh::{MeshData, UvReferenceFrame, Vertex3D, build_box, build_cylinder};

/* ----------------------------------------------------- Material+ UV layout */

/* ------------------------------------------------------ CM3 Preset Models */
