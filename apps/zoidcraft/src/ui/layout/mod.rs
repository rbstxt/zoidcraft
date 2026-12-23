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
pub(crate) use audio_meters::*;
pub use audio_meters::{AudioMeterState, paint_audio_meter};
pub(crate) use file_sidebar::*;
pub(crate) use painting_icons::*;
pub(crate) use playback_chrome::*;
pub(crate) use playback_toolbar::*;
pub(crate) use split_panels::*;
pub use split_panels::{
    SPLITTER_HITBOX_SIZE, SPLITTER_SIZE, SplitOrientation, SplitPanelState, begin_split_panel,
    compute_splitter_hitbox, show_split_pane, show_split_panel,
};
pub(crate) use tests::*;
pub use workspace_core::compute_viewport_canvas_rect;
pub(crate) use workspace_core::*;
pub(crate) use workspace_layout::*;
pub(crate) use workspace_types::*;
pub use workspace_types::{
    Cm3Workspace, PanelFocus, PlaybackToolbarMetrics, PlayerPlusState, PreviewQuality,
    SidebarState, UiAction,
};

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
