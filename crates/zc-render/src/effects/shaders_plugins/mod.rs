//! Clean-room WGSL fragment shaders for all 12 toggleable Zoidium native GPU
//! plugin effects:
//! `colorcurves`, `radialblurspin`, `dropshadow`, `vhs`, `jpegdamage`,
//! `datamosh`, `tracery`, `ascii`, `magiclooks`, `sglow`, `smartmotionblur`,
//! and `echo`.
//!
//! Every shader is a pure deterministic function of `(inputs, parameters, seed, frame)`.

mod ascii_shader;
mod color_shadow_shaders;
mod datamosh_shader;
mod jpeg_damage_shader;
mod looks_glow_shaders;
mod motion_echo_shaders;
mod tracery_shader;
mod vhs_shader;
pub use ascii_shader::SHADER_ASCII;
pub(crate) use ascii_shader::*;
pub(crate) use color_shadow_shaders::*;
pub use color_shadow_shaders::{SHADER_COLOR_CURVES, SHADER_DROP_SHADOW, SHADER_RADIAL_BLUR_SPIN};
pub use datamosh_shader::SHADER_DATAMOSH;
pub(crate) use datamosh_shader::*;
pub use jpeg_damage_shader::SHADER_JPEG_DAMAGE;
pub(crate) use jpeg_damage_shader::*;
pub(crate) use looks_glow_shaders::*;
pub use looks_glow_shaders::{SHADER_MAGIC_LOOKS, SHADER_SGLOW};
pub(crate) use motion_echo_shaders::*;
pub use motion_echo_shaders::{SHADER_ECHO, SHADER_SMART_MOTION_BLUR};
pub use tracery_shader::SHADER_TRACERY;
pub(crate) use tracery_shader::*;
pub use vhs_shader::SHADER_VHS;
pub(crate) use vhs_shader::*;

/// All 12 Zoidium native toggleable GPU plugin effect shaders.
pub const PLUGIN_EFFECT_SHADERS: [(&str, &str); 12] = [
    ("colorcurves", SHADER_COLOR_CURVES),
    ("radialblurspin", SHADER_RADIAL_BLUR_SPIN),
    ("dropshadow", SHADER_DROP_SHADOW),
    ("vhs", SHADER_VHS),
    ("jpegdamage", SHADER_JPEG_DAMAGE),
    ("datamosh", SHADER_DATAMOSH),
    ("tracery", SHADER_TRACERY),
    ("ascii", SHADER_ASCII),
    ("magiclooks", SHADER_MAGIC_LOOKS),
    ("sglow", SHADER_SGLOW),
    ("smartmotionblur", SHADER_SMART_MOTION_BLUR),
    ("echo", SHADER_ECHO),
];
