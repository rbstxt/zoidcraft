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
pub(crate) use fps_badge::*;
pub(crate) use fps_badge_tests::*;
pub(crate) use hud_chrome::*;
pub(crate) use motion_path_eval::*;
pub(crate) use motion_path_interaction::*;
pub use motion_path_state::layer_2d_to_screen;
pub(crate) use motion_path_state::*;
pub(crate) use motion_path_tests::*;
pub(crate) use motion_path_types::*;
pub(crate) use safe_guides::*;
pub use safe_guides::{SafeGuidesGeometry, compute_safe_guides};
pub(crate) use transform_2d::*;
pub(crate) use zoom_camera_controls::*;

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
