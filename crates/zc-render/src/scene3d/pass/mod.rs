//! `Scene3DRenderer` state plus the main mesh, shadow, line, particle and custom-material passes.

mod custom_materials;
mod depth_of_field;
mod ies_atlas;
mod msaa_reflection;
mod optical_flares;
mod pipeline_setup;
mod render_entrypoints;
mod renderer_init;
mod scene_rendering;
mod shadows;
pub(crate) use ies_atlas::{CachedIesAtlas, IesAtlasCacheKey};
use ies_atlas::{IES_ATLAS_CACHE_MAX, create_ies_atlas_texture, write_ies_atlas_texture};
use msaa_reflection::{SCENE_MSAA_SAMPLE_COUNT, SceneMsaaAttachments};
pub use renderer_init::Scene3DRenderer;
use shadows::{ShadowLightKey, hash_mat4, shadow_pass_fingerprint};

use super::*;
