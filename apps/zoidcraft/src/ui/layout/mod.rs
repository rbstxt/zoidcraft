//! Pixel-exact recursive binary Split Panel engine, CM3 workspace shell,
//! animated Elevator rail, File & Playback toolbars, Audio Level Meter,
//! and global shortcut dispatcher (Spec 01 §1 & §6).

mod audio_meters;
mod file_sidebar;
mod painting_icons;
mod playback_chrome;
mod playback_toolbar;
mod split_panels;
mod tests;
mod workspace_core;
mod workspace_layout;
mod workspace_types;
use audio_meters::paint_meter_channel;
pub use audio_meters::{AudioMeterState, paint_audio_meter};
use painting_icons::{
    paint_bezier_pen_icon, paint_crisp_rect_filled, paint_draw_pencil_icon, paint_motion_path_icon,
    paint_panel_border, paint_shape_pen_icon, push_crisp_quad, snap_rect,
};
use split_panels::{
    HALF_SPLITTER, SplitDragAnchor, finish_split_panel, handle_split_drag_response,
    paint_splitter_bar, pre_layout_split_panel, update_split_ratio_from_anchor,
};
pub use split_panels::{
    SPLITTER_HITBOX_SIZE, SPLITTER_SIZE, SplitOrientation, SplitPanelState, begin_split_panel,
    compute_splitter_hitbox, show_split_pane, show_split_panel,
};
pub use workspace_core::compute_viewport_canvas_rect;
pub use workspace_types::{
    Cm3Workspace, PanelFocus, PlaybackToolbarMetrics, PlayerPlusState, PreviewQuality,
    SidebarState, UiAction,
};
use workspace_types::{LayoutLeaf, LayoutPlan, LayoutSplit, map_panel_action};

#[cfg(not(target_arch = "wasm32"))]
use std::path::PathBuf;

use egui::{
    Align, Align2, Area, Color32, CornerRadius, CursorIcon, Frame, Id, Key, Layout, Mesh, Order,
    Painter, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, Ui, UiBuilder,
    Vec2,
};
use zc_session::{Command, Session};

use super::panels::{
    ExportSettings, PanelAction, PanelsState, SideTab, WorkspaceRequest,
    apply_editor_layout_preset, begin_side_panels, finish_side_panels, show_side_panel_content,
};
use super::shortcuts::{selected_clip_is_scene3d, toggle_editing_camera_synced};
use super::theme::{
    AUDIO_PEAK_YELLOW, BG_DROPDOWN_HOVER, BG_INPUT, BG_PANEL, BG_SUNKEN, BG_TITLE, BG_TOOLBAR,
    BORDER_BUTTON_HOVER, BORDER_CONTROL, BORDER_OPTION_ACTIVE, BORDER_PANEL, BORDER_RAIL_FOCUS,
    Cm3Icon, Cm3Theme, EditorFontChoice, FONT_BODY, FONT_COMPACT, FONT_SMALL, FONT_TAB,
    TEXT_BRIGHT, TEXT_DISABLED, TEXT_MUTED, TEXT_PRIMARY, TEXT_STRONG, TOGGLE_ACTIVE,
    TOOLBAR_ICON_INACTIVE, VOID_BLACK, paint_cm3_icon,
};
use super::workspace_layout::{EditorLayout, SidebarSide, SidebarTabs, TabMove};

// ---------------------------------------------------------------------------
// 0. Pixel-Snapping & Crisp 1px Border Helpers
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 1. Recursive Binary Split Panel Engine (Spec 01 §1.1)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 2. Aspect-Fit Viewport Rect & Audio Level Meter (Spec 01 §1.5 & §1.7)
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// 3. Focus, Player+, Actions & Workspace State
// ---------------------------------------------------------------------------

#[allow(dead_code)]
fn _keep_theme_imports_used() -> (Color32, Color32, Color32, Frame, Shape) {
    (
        TEXT_PRIMARY,
        TEXT_DISABLED,
        TEXT_BRIGHT,
        Frame::NONE,
        Shape::Noop,
    )
}
