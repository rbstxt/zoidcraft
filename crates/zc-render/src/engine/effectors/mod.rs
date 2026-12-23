mod core_types;
mod object_effectors;
mod parameter_parsing;
mod property_eval;
mod runtime_chain;
mod tests;
mod text_plus;
pub(super) use core_types::{
    CharacterFractureContext, DeformedInstance, SceneEffectorKind, SharedEffectorBounds,
    VoronoiCharacterConfig, VoronoiCharacterMode, accumulate_effector_bounds,
    apply_voronoi_to_instance, build_whole_character_voronoi_stage, collect_node_effector_chain,
    detect_scene_effector_kind, env_at_frame, parse_voronoi_character_config,
    parse_voronoi_character_mode, transform_mesh_by_mat4, union_aabb,
};
pub(super) use object_effectors::{apply_object_effectors, parse_inline_field};
pub(super) use parameter_parsing::{
    parse_delay_params, parse_geom_euler_order, parse_plain_params, parse_repeater_params,
    parse_shear_params, parse_twist_params, parse_voronoi_params, parse_warp_params,
};
pub(super) use property_eval::{
    eval_obj_bool, eval_obj_f32, eval_obj_f64, eval_obj_i32, eval_obj_str, eval_obj_u32,
    eval_obj_vec3, json_to_property_track, json_to_property_value, lookup_obj_prop_value,
    parse_deform_axis_from_obj, parse_effector_field_from_obj, parse_subdivision_from_obj,
    parse_warp_axis_from_obj,
};
pub(super) use runtime_chain::{apply_scene_effector_chain, compute_instances_shared_bounds};
use text_plus::text_plus_delay_rank;
pub(super) use text_plus::{
    TextPlus3DGroupKind, collect_text_plus_3d_groups, detect_text_plus_3d_group_kind,
    evaluate_text_plus_3d_for_char,
};

use super::*;
use zc_scene::{DeformerFrame, voronoi_piece_color};

// ---------------------------------------------------------------------------
// Effector+, Repeater & ExpressText+ Scene Runtime
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Text+ 3D Modifier Groups (all 7 `zoidium:text-plus/*` groups)
// ---------------------------------------------------------------------------
