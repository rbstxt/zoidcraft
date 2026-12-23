mod ies_photometry;
mod ies_tests;
mod object_collection;
mod optical_flare_helpers;
mod particular_params;
mod reflection_mesh_support;
mod scene_collection_types;
mod scene_rendering;
mod trapcode_collection;
pub(crate) use ies_photometry::*;
pub(crate) use ies_tests::*;
pub(crate) use object_collection::*;
pub(crate) use optical_flare_helpers::*;
pub(crate) use particular_params::*;
pub(crate) use reflection_mesh_support::*;
pub(crate) use scene_collection_types::*;
pub(crate) use scene_rendering::*;
pub(crate) use trapcode_collection::*;

use super::*;

/// Evaluated Text+ Character Material group and the letters it holds.
struct CharacterMaterial {
    letters: Vec<usize>,
    material: EvaluatedMaterial,
    slots: HashMap<u32, EvaluatedMaterial>,
    /// The bevel takes the front face's material.
    bevel_front: bool,
}

// ---------------------------------------------------------------------------
// Internal 3D Scene Collection & Camera Helpers
// ---------------------------------------------------------------------------
