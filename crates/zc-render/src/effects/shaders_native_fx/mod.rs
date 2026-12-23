//! Clean-room WGSL fragment shaders for all 16 Zoidium `nativeEffects` GPU
//! shaders plus temporal/helper shaders (`framemix`, `shutteraccum`,
//! `magiclooks_tool`, `magiclooks_blur`, and `ccpixelpolly` mesh shader).
//!
//! All shaders follow `EFFECT_COMMON_WGSL` bindings and maintain 100% Linux
//! OpenGL/GLES `wgpu` compatibility (no `discard`, explicit `textureSampleLevel`).

mod keying;
mod magic_looks;
mod polly_mesh;
mod procedural;
mod shadow_input;
mod tables;
mod temporal;
mod temporal_helpers;
mod transitions;

pub use keying::*;
pub use magic_looks::*;
pub use polly_mesh::*;
pub use procedural::*;
pub use shadow_input::*;
pub use tables::*;
pub use temporal::*;
pub use temporal_helpers::*;
pub use transitions::*;
