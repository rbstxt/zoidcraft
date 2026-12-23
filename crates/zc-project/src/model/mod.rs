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
pub(crate) use core_types::*;
pub use core_types::{
    CM3_BLEND_MODE_TOKENS, CompatMode, CustomProperty, DEFAULT_BLENDING, DEFAULT_FONT_PRESET,
    EulerOrder, GradientStop, PROJECT_SCHEMA_VERSION, PropertyKeyframe, PropertyTrack,
    PropertyValue, StaticBehavior, cm3_blend_mode_from_index, normalize_blend_mode_token,
};
pub(crate) use defaults::*;
pub(crate) use layers::*;
pub use layers::{DrawOp, Layer, LayerKind, PresetShapeKind, Shape2DKind, Shape2DNode};
pub(crate) use materials::*;
pub use materials::{
    CustomPbrMaterial, EffectInstance, EffectKind, ImagePlusMaterial, MatcapMaterial, MaterialSpec,
    PbrPlusMaterial, TextureMaterial, VideoMaterial,
};
pub(crate) use objects::*;
pub use objects::{
    CameraData, CameraDofParams, CameraKind, CameraShakeParams, CameraVibrateParams,
    FollowConstraint, LightData, LightKind, ModelData, Object3D, Object3DKind, ObjectConstraints,
    ParticlesData, Shape3DKind, Text3DAlign, Text3DData, TrackToConstraint,
};
pub(crate) use project_assets::*;
pub use project_assets::{
    AssetKind, AssetRecord, AssetSource, MediaItem, MotionBlurSettings, Project,
};
pub(crate) use sequences::*;
pub use sequences::{
    AudioClip, AudioClipData, AudioTrack, CLIP_CUT_KEY, CameraMotionBlurParams, Layer3DProps,
    LayerMask, MARKER_GROUP_COLORS, Marker, MarkerGroup, MaskMode, SceneBackdrop, Sequence,
    SequenceControl, SequenceControlKind, VideoClip, VideoTrack, clip_cut, default_dropdown_items,
    dropdown_items_metadata, marker_groups, next_marker_group_color, next_marker_group_name,
    normalize_marker_group, set_clip_cut,
};
pub(crate) use tests::*;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::sha256::sha256_hex;
