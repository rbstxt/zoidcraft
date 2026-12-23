//! Complete catalog and default parameter factory for all 44 standard ClipMaker 3
//! post-processing effects, Custom Shader, Effect Group, and Zoidium native plugin effects.

use std::collections::BTreeMap;
use std::f64::consts::FRAC_PI_2;

use uuid::Uuid;

use crate::model::{EffectInstance, EffectKind, GradientStop, PropertyTrack, PropertyValue};

mod api;
mod catalog_types;
mod standard_catalog;
mod standard_defaults;
mod zoidium_catalog;
mod zoidium_defaults;

pub use api::*;
pub use catalog_types::*;
pub(crate) use standard_catalog::*;
pub(crate) use standard_defaults::*;
pub(crate) use zoidium_catalog::*;
pub(crate) use zoidium_defaults::*;

#[cfg(test)]
mod tests;
