use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};
use uuid::Uuid;

use crate::model::{
    CameraData, CameraDofParams, CameraKind, CameraMotionBlurParams, CameraShakeParams,
    CameraVibrateParams, CompatMode, EulerOrder, FollowConstraint, GradientStop, LightData,
    LightKind, MaterialSpec, ModelData, Object3D, Object3DKind, ObjectConstraints, ParticlesData,
    PropertyTrack, PropertyValue, Shape3DKind, Text3DAlign, Text3DData, TrackToConstraint,
};

use super::effects::parse_custom_properties_from_maps;
use super::materials::parse_material;
use super::tracks::{
    infer_default_value, parse_gradient_stops, parse_particle_color_stops,
    parse_particle_size_stops, parse_property_track, prop_f64, prop_str, prop_str_or_number,
    prop_vec2, prop_vec3, prop_vec4, value_as_bool, value_as_f64, value_as_f64_array, value_as_u32,
};

mod animated_props;
mod constraints;
mod light_camera_particles;
mod parse_object3d;
mod preserved_props;
mod shape_text;
mod string_typed;

pub(crate) use animated_props::*;
pub(crate) use constraints::*;
pub(crate) use light_camera_particles::*;
pub(crate) use parse_object3d::*;
pub(crate) use preserved_props::*;
pub(crate) use shape_text::*;
pub(crate) use string_typed::*;

#[cfg(test)]
mod tests;
