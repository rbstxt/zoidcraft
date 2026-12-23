use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::model::{
    AudioClip, AudioClipData, AudioTrack, CLIP_CUT_KEY, CameraData, CompatMode, CustomProperty,
    DrawOp, EffectInstance, EffectKind, Layer, Layer3DProps, LayerKind, LayerMask, Marker,
    MaskMode, MaterialSpec, Object3D, Object3DKind, PresetShapeKind, PropertyTrack, PropertyValue,
    SceneBackdrop, Sequence, SequenceControl, SequenceControlKind, Shape2DKind, Shape2DNode,
    StaticBehavior, VideoClip, VideoTrack, cm3_blend_mode_from_index, normalize_blend_mode_token,
    normalize_marker_group, set_clip_cut,
};

use super::effects::{parse_custom_properties_from_maps, parse_effect};
use super::objects3d::{parse_camera_data, parse_object3d, remap_scene_constraint_targets};
use super::tracks::{
    build_fallback_time_curve, kf_frame, kf_value, parse_property_track, prop_f64, prop_str,
    prop_vec2, prop_vec3, rebase_time_curve_for_clipped_prefix, sanitize_display_name,
    value_as_bool, value_as_f64, value_as_f64_array, value_as_u32,
};

mod clip_links;
mod clips;
mod compositions;
mod layer;
mod masks;
mod shapes2d;
mod time_shift;
mod tracks_controls;

pub(crate) use clip_links::*;
pub(crate) use clips::*;
pub(crate) use compositions::*;
pub(crate) use layer::*;
pub(crate) use masks::*;
pub(crate) use shapes2d::*;
pub(crate) use time_shift::*;
pub(crate) use tracks_controls::*;
