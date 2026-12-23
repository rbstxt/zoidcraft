//! 3D translate / rotate / scale gizmo math, interaction, and picking.

mod field_geometry_drag;
mod field_interaction;
mod field_types_eval;
mod gizmo_3d;
mod gizmo_math;
mod raycast_picking;
mod repeater_helpers;
mod scene_plus_helper_tests;
pub(crate) use field_geometry_drag::{
    build_field_wireframe_geometry, compute_field_center_drag, compute_field_extent_drag,
};
use field_geometry_drag::{field_local_basis, rotate_field_local_vec};
use field_interaction::handle_and_paint_falloff_field;
use field_types_eval::{
    COLOR_FIELD_ACTIVE, FIELD_HANDLE_HIT_RADIUS_PX, FIELD_HANDLE_RADIUS_PX, FIELD_RING_SEGMENTS,
    FieldEditDrag, field_edit_drag_id, reconcile_stale_field_edit_drag,
};
pub(crate) use field_types_eval::{
    EvaluatedFalloffField, FieldEditHandle, FieldExtentProperty, FieldWireframeGeometry,
    FieldWireframeKind, evaluate_falloff_field, is_field_effector_kind,
};
pub(crate) use gizmo_3d::{
    compute_gizmo_3d_rotate, compute_gizmo_3d_scale, compute_gizmo_3d_translate,
    handle_and_paint_gizmo_3d,
};
pub(crate) use gizmo_math::{
    dist_point_to_segment_2d, gizmo_3d_axes_for_space, point_in_quad_2d, ray_plane_intersect,
    write_object_3d_scalar, write_object_3d_vec3,
};
pub(crate) use raycast_picking::{
    estimate_object_3d_local_half_extents, ray_aabb_intersect, ray_sphere_intersect,
    raycast_pick_3d_object,
};
use repeater_helpers::{
    COLOR_REPEATER_POINT_FILL, COLOR_REPEATER_POINT_OUTLINE, MAX_REPEATER_HELPER_POINTS,
    REPEATER_POINT_RADIUS_PX, eval_prop_bool_from_keys, eval_prop_i32_from_keys,
    eval_prop_str_from_keys, eval_prop_u32_from_keys, eval_prop_vec3_or_scalar,
};
pub(crate) use repeater_helpers::{
    RepeaterHelperKind, compute_repeater_copy_origins_local, compute_repeater_copy_origins_world,
    detect_repeater_helper_kind, paint_repeater_helper_points,
};

use super::*;

// ---------------------------------------------------------------------------
// Repeater Copy Origin Helper Points (Editor-Only Viewport Overlay)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Interactive Falloff Field 3D Wireframe & Drag Handles
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Interactive Shape+ & LayerMask Bezier Canvas Authoring
// ---------------------------------------------------------------------------
