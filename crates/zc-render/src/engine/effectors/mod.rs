mod core_types;
mod object_effectors;
mod parameter_parsing;
mod property_eval;
mod runtime_chain;
mod tests;
mod text_plus;
pub(crate) use core_types::*;
pub(crate) use object_effectors::*;
pub(crate) use parameter_parsing::*;
pub(crate) use property_eval::*;
pub(crate) use runtime_chain::*;
pub(crate) use tests::*;
pub(crate) use text_plus::*;

use super::*;
use zc_scene::{DeformerFrame, voronoi_piece_color};

// ---------------------------------------------------------------------------
// Effector+, Repeater & ExpressText+ Scene Runtime
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Text+ 3D Modifier Groups (all 7 `zoidium:text-plus/*` groups)
// ---------------------------------------------------------------------------
