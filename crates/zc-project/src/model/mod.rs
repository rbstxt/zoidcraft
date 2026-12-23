//! Clean-room ZoidCraft project data model covering sequences, tracks, clips,
//! 2D compositing layers, 3D scene graph objects, materials, constraints,
//! effects, assets, and lossless preservation of unknown/plugin data.

mod core_types;
mod defaults;
mod layers;
mod materials;
mod objects;
mod project_assets;
mod sequences;
mod tests;
pub use core_types::{
    CM3_BLEND_MODE_TOKENS, CompatMode, CustomProperty, DEFAULT_BLENDING, DEFAULT_FONT_PRESET,
    EulerOrder, GradientStop, PROJECT_SCHEMA_VERSION, PropertyKeyframe, PropertyTrack,
    PropertyValue, StaticBehavior, cm3_blend_mode_from_index, normalize_blend_mode_token,
};
use defaults::{
    default_background_color, default_bevel_detail, default_bevel_profile, default_bevel_tension,
    default_blending, default_camera_mb_samples, default_film_gate, default_focal_length,
    default_fps, default_gear_bevel_segments, default_gear_bevel_size, default_gear_inner_radius,
    default_gear_outer_radius, default_gear_teeth, default_gear_thickness,
    default_gear_tooth_width, default_gradient_white, default_helix_height,
    default_helix_path_segments, default_helix_radial_segments, default_helix_radius,
    default_helix_tube_radius, default_helix_turns, default_motion_blur_samples,
    default_motion_blur_sensitivity, default_motion_blur_shutter, default_motion_blur_track_frame,
    default_one_f64, default_opacity_one, default_option_on, default_project_version,
    default_resolution, default_side_both, default_spline_cap_style, default_spline_caps,
    default_spline_gradient_space, default_spline_interpolation, default_spline_path_segments,
    default_spline_points, default_spline_radial_segments, default_spline_thickness, default_true,
    default_tube_height, default_tube_inner_radius, default_tube_outer_radius,
    default_tube_radial_segments, default_vec2_one, default_vec2_zero, default_vec3_one,
    default_vec3_zero, default_vibrate_frequency, deserialize_number_track_or_number,
    deserialize_option_track_or_number, deserialize_track_or_number,
};
pub use layers::{DrawOp, Layer, LayerKind, PresetShapeKind, Shape2DKind, Shape2DNode};
pub use materials::{
    CustomPbrMaterial, EffectInstance, EffectKind, ImagePlusMaterial, MatcapMaterial, MaterialSpec,
    PbrPlusMaterial, TextureMaterial, VideoMaterial,
};
pub use objects::{
    CameraData, CameraDofParams, CameraKind, CameraShakeParams, CameraVibrateParams,
    FollowConstraint, LightData, LightKind, ModelData, Object3D, Object3DKind, ObjectConstraints,
    ParticlesData, Shape3DKind, Text3DAlign, Text3DData, TrackToConstraint,
};
pub use project_assets::{
    AssetKind, AssetRecord, AssetSource, MediaItem, MotionBlurSettings, Project,
};
pub use sequences::{
    AudioClip, AudioClipData, AudioTrack, CLIP_CUT_KEY, CameraMotionBlurParams, Layer3DProps,
    LayerMask, MARKER_GROUP_COLORS, Marker, MarkerGroup, MaskMode, SceneBackdrop, Sequence,
    SequenceControl, SequenceControlKind, VideoClip, VideoTrack, clip_cut, default_dropdown_items,
    dropdown_items_metadata, marker_groups, next_marker_group_color, next_marker_group_name,
    normalize_marker_group, set_clip_cut,
};
use sequences::{is_false, valid_marker_group_color};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::sha256::sha256_hex;
