//! Native GPU plugin effect runners, Magic Looks chain, text/polly helpers, and CPU bake helpers.

mod compression_effects;
mod gpu_utilities;
mod magic_looks_color;
mod magic_looks_ops;
mod magic_looks_specs;
mod motion_and_tracery;
mod pixel_polly;
mod text_field;
pub(crate) use compression_effects::*;
pub(crate) use gpu_utilities::*;
pub(crate) use magic_looks_color::*;
pub(crate) use magic_looks_ops::*;
pub(crate) use magic_looks_specs::*;
pub(crate) use motion_and_tracery::*;
pub(crate) use pixel_polly::*;
pub(crate) use text_field::*;

use super::*;

// ============================================================================
// CPU Helpers for Native FX & Multi-Pass Plugin Effects
// ============================================================================

// ============================================================================
// Magic Looks 29-Tool Chain Parser
// ============================================================================

// ============================================================================
// Text Field Formatter & Single-Stroke Polyline Rasterizer (`numbers`/`timecode`)
// ============================================================================

// ============================================================================
// CC Pixel Polly 3D Shattered Polygon Mesh Builder (`fxtrans-math.js`)
// ============================================================================
