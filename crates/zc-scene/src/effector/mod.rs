mod deformation;
mod delay;
mod fields;
mod math;
mod parity_tests;
mod repeaters;
mod shear_plain;
mod twist_warp;
mod voronoi_api;
mod voronoi_geometry;
mod voronoi_stage;
pub use deformation::{
    DeformerFrame, compute_deformer_frame, compute_shared_deformer_bounds, connected_pieces,
};
use deformation::{is_approx_identity, recompute_deformed_normals};
pub use delay::{DelayMode, DelayParams, apply_delay, delay_weight};
use fields::prepare_field_from_vertices;
pub use fields::{
    EffectorField, EffectorFieldType, FieldFalloffCurve, PreparedEffectorField, evaluate_field,
    prepare_field_for_bounds, prepare_field_from_positions,
};
pub use math::{
    DeformAxis, MAX_REPEATS, SPRING_CYCLES, SPRING_DAMPING, SPRING_MIN_TOTAL, WarpAxis,
    effector_hash_unit_vector, effector_hash01, rotate_xyz_deg,
};
use math::{
    SERIES_LIMIT, TINY, TWIST_PLANES, clamp_unit, finite_or, mul_mat3_vec3, rotate_xyz_mat3,
};
pub use repeaters::{
    RepeaterMode, RepeaterParams, RepeaterTransform, apply_repeater, apply_repeater_with_params,
    repeater_echo_frames, repeater_instance_transform,
};
pub use shear_plain::{PlainParams, ShearParams, apply_plain, apply_shear_with_params};
pub use twist_warp::{
    TwistParams, WarpParams, apply_twist, apply_twist_with_params, apply_warp,
    apply_warp_with_params,
};
pub use voronoi_api::{
    apply_voronoi_fracture, apply_voronoi_fracture_with_params, parse_character_ranges,
};
use voronoi_geometry::{
    CapScratch, ClipOutcome, ClipVert, MAX_VORONOI_OUTPUT_TRIS, PolyPool, build_planar_cap_polys,
    clip_polygon_halfspace,
};
pub use voronoi_geometry::{FractureDistribution, VoronoiFractureParams, voronoi_piece_color};
pub use voronoi_stage::{
    VoronoiFractureStage, apply_voronoi_fragment_motion, build_voronoi_fracture_stage,
    generate_voronoi_sites,
};

use std::f64::consts::{PI, TAU};

use lyon_tessellation::math::point;
use lyon_tessellation::path::Path;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
};
use zc_geom::{Aabb3, EulerOrder, Mat4, Transform3D, Vec2, Vec3};

use crate::fxhash::{FxBuildHasher, FxHashMap};
use crate::mesh::{MeshData, Vertex3D, subdivide_mesh};

// ---------------------------------------------------------------------------
// Shared Zoidium Effector & Repeater PRNG (`zoidium/shared/random.js`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 6-Type Effector Field Evaluator (`effector-core.js:86-212`, `scene-fields.js`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Deformer-Frame Relative Transform (`effector-core.js:324-360`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Connected Pieces & Welded Normals (`effector-core.js:511-530`, `effector-mesh.js`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Repeater: Step, Linear, Random, Echo (`scene-values.js`, `scene-repeaters.js`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Twist Effector (`effector-core.js:214-234`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Warp Effector (`effector-core.js:238-274`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Shear Deformer (`scene-effectors.js:307-373`, `effector-core.js:284-296`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Plain Effector (`effector-core.js:532-567`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Delay Effector (`effector-core.js:572-653`, `effector-evaluate.js:205-252`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Deterministic Voronoi Fracture (`effector-fracture.js:521-921`)
// ---------------------------------------------------------------------------
