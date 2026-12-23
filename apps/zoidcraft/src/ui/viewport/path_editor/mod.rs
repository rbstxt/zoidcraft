//! Bezier path vertex editor supporting multi-mask Shift-selection, free-transform box
//! scaling/rotation, vertex tangent modes, and axis snapping with guide lines.

mod drag_math;
mod path_interaction;
mod selection_box;
mod tests;
mod vertex_actions;
mod vertex_modes;
pub(crate) use drag_math::apply_bezier_drag_step;
use drag_math::{apply_drag_to_targets, build_drag_targets, transform_vertex_screen};
pub(crate) use path_interaction::handle_and_paint_bezier_paths;
pub(crate) use selection_box::{
    SelectedVerticesBox, compute_multi_selected_vertices_box, effective_selected_indices,
    paint_editable_contours, paint_multi_vertex_transform_box,
};
use vertex_actions::begin_bezier_drag;
pub(crate) use vertex_actions::{
    apply_bezier_marquee_selection, delete_selected_vertices, show_bezier_context_menu,
    split_existing_segment,
};
pub(crate) use vertex_modes::{apply_handle_drag, apply_vertex_mode_to_contour};

use super::*;
use std::collections::{BTreeMap, BTreeSet};
