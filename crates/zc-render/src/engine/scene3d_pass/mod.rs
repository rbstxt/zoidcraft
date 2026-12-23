mod ies_photometry;
mod ies_tests;
mod object_collection;
mod optical_flare_helpers;
mod particular_params;
mod reflection_mesh_support;
mod scene_collection_types;
mod scene_rendering;
mod trapcode_collection;
use ies_photometry::{
    ParsedIes, ies_profile_from_parsed, parse_ies_lm63, resolve_ies_profile, sample_ies_lm63,
};
use optical_flare_helpers::parse_optical_flare_source_mode;
pub(super) use particular_params::{
    default_scene_camera, eval_obj_percent_or_fraction, parse_form_base_shape,
};
use particular_params::{
    eval_particular_color_over_life, eval_particular_size_over_life, parse_particular_blend_mode,
    parse_particular_color_over_life, parse_particular_emitter_shape,
    parse_particular_size_over_life, parse_plexus_geometry_type, parse_plexus_primitive_shape,
};
pub(super) use scene_collection_types::{
    CachedMeshHandle, CollectedCameraHelper, CollectedLightHelper, CollectedOpticalFlare,
    CollectedScene3D, EvaluatedMaterial, OpticalFlareSourceMode, PreparedCustomMaterialMesh,
    PreparedMeshSpec, PreparedParticlesSpec, push_prepared_mesh_3d, transform_aabb_world,
};
use scene_collection_types::{
    PendingEffectedMesh, kelvin_to_rgb, rectangular_light_width_axis, target_light_direction,
};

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
