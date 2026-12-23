//! 2D transform handles, motion paths, guides, snapping, HUD, and FPS overlays.

mod fps_badge;
mod fps_badge_tests;
mod hud_chrome;
mod motion_path_eval;
mod motion_path_interaction;
mod motion_path_state;
mod motion_path_tests;
mod motion_path_types;
mod safe_guides;
mod transform_2d;
mod zoom_camera_controls;
use fps_badge::fps_badge_display;
pub(crate) use fps_badge::{average_frame_ms_and_fps, record_frame_time};
pub(crate) use hud_chrome::{
    compute_viewport_hud_guard_rects, hud_pill_button, hud_pill_button_resp,
    paint_and_interact_guides_menu_button, paint_and_interact_viewport_hud,
};
use motion_path_eval::{
    clean_json_f64, clip_homogeneous_halfspace, eval_motion_path_segment,
    format_motion_path_frame_label, is_bezier_tween, is_hold_tween, paint_motion_path_diamond,
    paint_motion_path_tooltip, to_bezier_tween,
};
pub(crate) use motion_path_eval::{
    clip_and_project_3d_segment, constrain_motion_path_delta, eval_motion_path_at,
    motion_path_sample_frames, motion_path_tick_frames, unproject_motion_path_drag_3d,
};
pub(crate) use motion_path_interaction::handle_and_paint_motion_path;
pub use motion_path_state::layer_2d_to_screen;
pub(crate) use motion_path_state::{
    active_single_video_clip_transform, collect_active_motion_path, handle_cursor_icon,
    hit_test_2d_handles, write_clip_transform_scalar, write_clip_transform_vec2,
};
use motion_path_types::{
    COLOR_MOTION_KEY_FILL, COLOR_MOTION_PATH_LINE, COLOR_MOTION_PATH_OUTLINE,
    COLOR_MOTION_PLAYHEAD, COLOR_MOTION_TANGENT, MOTION_PATH_CLIP_NEAR_W_EPS,
    MOTION_PATH_CLIP_XY_GUARD, MOTION_PATH_DRAG_THRESHOLD_PX, MOTION_PATH_MAX_SAMPLES,
    MOTION_PATH_MAX_TICKS, MotionPathHover, MotionPathKeyVisual, MotionPathTangentVisual,
    SceneLayer2DTransform,
};
pub(crate) use motion_path_types::{MotionPathKeyframe, MotionPathTarget};
pub(crate) use safe_guides::paint_safe_guides;
pub use safe_guides::{SafeGuidesGeometry, compute_safe_guides};
pub(crate) use transform_2d::{
    ActiveVideoClipTransform, compute_local_box_bounds, compute_scaled_2d,
    handle_and_paint_transform_2d, unwrapped_rotation_delta,
};
pub(crate) use zoom_camera_controls::{
    handle_2d_viewport_controls, handle_editing_camera_controls, paint_and_interact_2d_zoom_badge,
};

use super::*;

// ---------------------------------------------------------------------------
// Editing Camera (`C`) Pointer / Wheel Handling
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 2D Layer Transform Controls (`T`) Overlay (Spec 01 §5.4)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Motion Paths Plugin Overlay (`motion-path`)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Session Property Extraction & Geometry Helpers
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// FPS Meter & Safe Guides Overlay
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Floating Viewport HUD (3D Gizmo, Camera Switcher, Safe Guides, FPS Meter)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 2D Anchor Drag, Canvas Snapping Guides & Click-to-Select 2D Layers
// ---------------------------------------------------------------------------
