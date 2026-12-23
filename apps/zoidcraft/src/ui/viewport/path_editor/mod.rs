//! Bezier path vertex editor supporting multi-mask Shift-selection, free-transform box
//! scaling/rotation, vertex tangent modes, and axis snapping with guide lines.

mod drag_math;
mod path_interaction;
mod selection_box;
mod tests;
mod vertex_actions;
mod vertex_modes;
pub(crate) use drag_math::*;
pub(crate) use path_interaction::*;
pub(crate) use selection_box::*;
pub(crate) use tests::*;
pub(crate) use vertex_actions::*;
pub(crate) use vertex_modes::*;

use super::*;
use std::collections::{BTreeMap, BTreeSet};
