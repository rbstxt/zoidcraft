use super::*;

/// Active focused leaf panel inside the CM3 workspace (drives `1px` `#384668` focus border).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelFocus {
    #[default]
    None,
    Toolbar,
    ElevatorRail,
    SideInspector,
    Viewport,
    PlaybackToolbar,
    Timeline,
    AudioMeter,
}

/// Preview resolution divider for Zoidium `player-plus` plugin (Spec 04 §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewQuality {
    #[default]
    Full,
    Half,
    Quarter,
    Eighth,
}

impl PreviewQuality {
    pub const ALL: [Self; 4] = [Self::Full, Self::Half, Self::Quarter, Self::Eighth];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Full => "Full",
            Self::Half => "Half",
            Self::Quarter => "Quarter",
            Self::Eighth => "1/8",
        }
    }

    /// Compact quality label used in narrow viewports (`800×540`) so `"Quarter"` never clips.
    #[must_use]
    pub const fn compact_label(self) -> &'static str {
        match self {
            Self::Full => "Full",
            Self::Half => "1/2",
            Self::Quarter => "1/4",
            Self::Eighth => "1/8",
        }
    }

    #[must_use]
    pub const fn divisor(self) -> u32 {
        match self {
            Self::Full => 1,
            Self::Half => 2,
            Self::Quarter => 4,
            Self::Eighth => 8,
        }
    }
}

/// Responsive geometry metrics for the Playback & Viewport bottom toolbar.
#[derive(Debug, Clone, Copy)]
pub struct PlaybackToolbarMetrics {
    pub btn_size: f32,
    pub btn_gap: f32,
    pub pill_gap: f32,
    pub icon_size: f32,
    pub edge_pad: f32,
    pub right_pad: f32,
    pub group_gap: f32,
    pub pill_font: f32,
    pub speed_dd_w: f32,
    pub q_w: f32,
    pub compact_quality_labels: bool,
    pub pill_left_inset: f32,
    pub pill_chevron_reserve: f32,
    pub chevron_size: f32,
    pub chevron_right_inset: f32,
}

/// Runtime state for `player-plus` viewport toolbar controls.
#[derive(Debug, Clone, Copy)]
pub struct PlayerPlusState {
    pub drawing_paused: bool,
    pub single_render_requested: bool,
    pub preview_quality: PreviewQuality,
    /// When enabled, dynamically steps down preview scale during playback when frames exceed budget.
    pub adaptive_quality: bool,
    /// Dynamic adaptive resolution divisor (`1`, `2`, `4`, `8`); resets to `1` on pause.
    pub adaptive_divisor: u32,
    /// Upscale filtering mode: `false` = Smooth (`Linear`), `true` = Sharp (`Nearest`).
    pub sharp_upscale: bool,
    /// Render effects at full sequence scale even when preview quality is reduced.
    pub exact_effects: bool,
    /// When `false` (default), playback steps through uncached frames without skipping so the
    /// preview cache builds a contiguous green bar before playing back at real-time speed.
    /// When `true`, playback always advances in real time and drops uncached frames if needed.
    pub drop_frames: bool,
}

impl Default for PlayerPlusState {
    fn default() -> Self {
        Self {
            drawing_paused: false,
            single_render_requested: false,
            preview_quality: PreviewQuality::Full,
            adaptive_quality: false,
            adaptive_divisor: 1,
            sharp_upscale: false,
            exact_effects: false,
            drop_frames: false,
        }
    }
}

/// High-level UI actions bubbled out of [`Cm3Workspace::show`] to `main.rs` / host shell.
#[derive(Debug, Clone)]
pub enum UiAction {
    NewProject,
    OpenPluginTemplate {
        plugin_id: String,
        template_id: String,
    },
    OpenProject,
    DisablePlugins(Vec<String>),
    DisableAllOptionalPlugins,
    ImportEffectPackZip,
    #[cfg(not(target_arch = "wasm32"))]
    ImportEffectPackFolder,
    ImportApiPluginArchive,
    #[cfg(not(target_arch = "wasm32"))]
    ImportApiPluginFolder,
    RemoveEffectPack(String),
    RemoveApiPlugin(String),
    #[cfg(not(target_arch = "wasm32"))]
    ShowApiPluginInFinder(String),
    #[cfg(not(target_arch = "wasm32"))]
    ReloadApiPlugin(String),
    RunApiPluginCommand {
        plugin_id: String,
        command_id: String,
    },
    OpenPluginsTab,
    SaveProject {
        include_assets: bool,
    },
    ImportMedia,
    #[cfg(target_arch = "wasm32")]
    RelinkWebAsset(String),
    #[cfg(target_arch = "wasm32")]
    ImportWebSvg(zc_project::Uuid),
    OpenGraphEditor,
    PickAssetForProperty {
        target_id: String,
        property: String,
        is_lut: bool,
    },
    OpenGraphForProperty {
        target_id: String,
        property: String,
    },
    EditPath {
        clip_id: String,
        source: crate::ui::viewport::PathContourSource,
    },
    OpenTextInspector {
        clip_id: String,
        focus_text: bool,
    },
    OpenSideTab(SideTab),
    StartExport(ExportSettings),
    AddToExportQueue(ExportSettings),
    RunExportQueue,
    CancelExport,
    #[cfg(not(target_arch = "wasm32"))]
    OpenOutputFolder(PathBuf),
    #[cfg(not(target_arch = "wasm32"))]
    OpenFfmpegSetup,
    #[cfg(not(target_arch = "wasm32"))]
    BrowseFfmpegBinary,
    #[cfg(not(target_arch = "wasm32"))]
    ClearFfmpegBinary,
    #[cfg(not(target_arch = "wasm32"))]
    ReprobeFfmpeg,
    #[cfg(not(target_arch = "wasm32"))]
    SaveRecoverySnapshotNow,
    #[cfg(not(target_arch = "wasm32"))]
    RestoreRecoverySnapshot(PathBuf),
    #[cfg(not(target_arch = "wasm32"))]
    DeleteRecoverySnapshot(PathBuf),
    #[cfg(not(target_arch = "wasm32"))]
    CheckForUpdates,
    #[cfg(not(target_arch = "wasm32"))]
    OpenUpdateDetails,
    #[cfg(not(target_arch = "wasm32"))]
    ClearSkippedUpdate,
    OpenWhatsNew,
    EyedropperActivate {
        target_id: String,
        property: String,
    },
    SingleFrameRender,
    CreateFullLayerShapeOrMask,
    StatusMessage(String),
    ImportThemeFile,
    ExportThemeFile {
        file_name: String,
        json: String,
    },
}

/// Rail and active-tab state of one sidebar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidebarState {
    /// Active tab shown in this sidebar.
    pub active_tab: SideTab,
    /// Whether the Elevator drawer is expanded (`300 px`) vs collapsed (`60 px`).
    pub rail_expanded: bool,
    /// Current animated width of the Elevator rail (`60.0..=300.0`).
    pub(crate) rail_width_px: f32,
    /// Roving keyboard-focused tab index inside the Elevator rail.
    pub(crate) rail_focus_index: usize,
    /// Drag-hover auto-switch dwell timer `(tab, hover_start_time_sec)`.
    pub(crate) rail_drag_dwell: Option<(SideTab, f64)>,
}

impl SidebarState {
    #[must_use]
    pub const fn new(active_tab: SideTab) -> Self {
        Self {
            active_tab,
            rail_expanded: false,
            rail_width_px: 60.0,
            rail_focus_index: 0,
            rail_drag_dwell: None,
        }
    }
}

/// Split nodes of the workspace layout tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayoutSplit {
    /// Left column | rest.
    Root,
    /// Viewport (top) / playback + timeline (bottom).
    Right,
    /// Center | right sidebar.
    RightSidebar,
}

impl LayoutSplit {
    pub(crate) fn id(self) -> Id {
        Id::unique(match self {
            Self::Root => "cm3_root_split",
            Self::Right => "cm3_right_split",
            Self::RightSidebar => "cm3_right_sidebar_split",
        })
    }
}

/// Leaf panes and the splits to finish (outermost first).
pub(crate) type LayoutPlan = (Vec<(LayoutLeaf, Rect)>, Vec<(LayoutSplit, Rect)>);

/// Leaf panes of the workspace layout tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LayoutLeaf {
    LeftColumn,
    Viewport,
    Bottom,
    RightSidebar,
}

impl LayoutLeaf {
    pub(crate) fn id(self) -> Id {
        Id::unique(match self {
            Self::LeftColumn => "cm3_root_split_p0",
            Self::Viewport => "cm3_right_split_p0",
            Self::Bottom => "cm3_right_split_p1",
            Self::RightSidebar => "cm3_right_sidebar_pane",
        })
    }
}

/// Builds the plugin-command search entries shown by the workspace command palette.
/// Categories are the contributing plugin names, as API-1 specifies.
pub(crate) fn plugin_command_palette_items(session: &Session) -> Vec<FuzzyItem> {
    let mut items = Vec::new();
    for plugin in session.plugins.enabled_api_plugins() {
        let plugin_id = plugin.manifest.id.clone();
        let plugin_name = plugin.manifest.name.clone();
        for command in &plugin.manifest.contributes.commands {
            let runtime = match &command.run {
                zc_plugin::ContributionRun::Macro { .. } => "macro",
                zc_plugin::ContributionRun::Module(_) => "module runtime pending",
            };
            items.push(FuzzyItem {
                id: format!("{plugin_id}/{}", command.id),
                category: plugin_name.clone(),
                name: command.name.clone(),
                desc: format!("{plugin_id}/{} · {runtime}", command.id),
            });
        }
    }
    items
}

/// Maps a side-panel action to the host-level [`UiAction`].
pub(crate) fn map_panel_action(act: PanelAction) -> UiAction {
    match act {
        PanelAction::NewProject => UiAction::NewProject,
        PanelAction::OpenPluginTemplate {
            plugin_id,
            template_id,
        } => UiAction::OpenPluginTemplate {
            plugin_id,
            template_id,
        },
        PanelAction::DisablePlugins(ids) => UiAction::DisablePlugins(ids),
        PanelAction::DisableAllOptionalPlugins => UiAction::DisableAllOptionalPlugins,
        PanelAction::ImportEffectPackZip => UiAction::ImportEffectPackZip,
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::ImportEffectPackFolder => UiAction::ImportEffectPackFolder,
        PanelAction::ImportApiPluginArchive => UiAction::ImportApiPluginArchive,
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::ImportApiPluginFolder => UiAction::ImportApiPluginFolder,
        PanelAction::RemoveEffectPack(id) => UiAction::RemoveEffectPack(id),
        PanelAction::RemoveApiPlugin(id) => UiAction::RemoveApiPlugin(id),
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::ShowApiPluginInFinder(id) => UiAction::ShowApiPluginInFinder(id),
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::ReloadApiPlugin(id) => UiAction::ReloadApiPlugin(id),
        PanelAction::RunApiPluginCommand {
            plugin_id,
            command_id,
        } => UiAction::RunApiPluginCommand {
            plugin_id,
            command_id,
        },
        PanelAction::OpenPluginsTab => UiAction::OpenPluginsTab,
        PanelAction::ImportMedia => UiAction::ImportMedia,
        #[cfg(target_arch = "wasm32")]
        PanelAction::RelinkWebAsset(id) => UiAction::RelinkWebAsset(id),
        #[cfg(target_arch = "wasm32")]
        PanelAction::ImportWebSvg(id) => UiAction::ImportWebSvg(id),
        PanelAction::StartExport(cfg) => UiAction::StartExport(cfg),
        PanelAction::AddToExportQueue(cfg) => UiAction::AddToExportQueue(cfg),
        PanelAction::RunExportQueue => UiAction::RunExportQueue,
        PanelAction::CancelExport => UiAction::CancelExport,
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::OpenOutputFolder(path) => UiAction::OpenOutputFolder(path),
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::OpenFfmpegSetup => UiAction::OpenFfmpegSetup,
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::BrowseFfmpegBinary => UiAction::BrowseFfmpegBinary,
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::ClearFfmpegBinary => UiAction::ClearFfmpegBinary,
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::ReprobeFfmpeg => UiAction::ReprobeFfmpeg,
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::SaveRecoverySnapshotNow => UiAction::SaveRecoverySnapshotNow,
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::RestoreRecoverySnapshot(path) => UiAction::RestoreRecoverySnapshot(path),
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::DeleteRecoverySnapshot(path) => UiAction::DeleteRecoverySnapshot(path),
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::CheckForUpdates => UiAction::CheckForUpdates,
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::OpenUpdateDetails => UiAction::OpenUpdateDetails,
        #[cfg(not(target_arch = "wasm32"))]
        PanelAction::ClearSkippedUpdate => UiAction::ClearSkippedUpdate,
        PanelAction::OpenWhatsNew => UiAction::OpenWhatsNew,
        PanelAction::EyedropperActivate {
            target_id,
            property,
        } => UiAction::EyedropperActivate {
            target_id,
            property,
        },
        PanelAction::OpenGraphEditor => UiAction::OpenGraphEditor,
        PanelAction::PickAssetForProperty {
            target_id,
            property,
            is_lut,
        } => UiAction::PickAssetForProperty {
            target_id,
            property,
            is_lut,
        },
        PanelAction::OpenGraphForProperty {
            target_id,
            property,
        } => UiAction::OpenGraphForProperty {
            target_id,
            property,
        },
        PanelAction::EditPath { clip_id, source } => UiAction::EditPath { clip_id, source },
        PanelAction::OpenTextInspector {
            clip_id,
            focus_text,
        } => UiAction::OpenTextInspector {
            clip_id,
            focus_text,
        },
        PanelAction::OpenSideTab(tab) => UiAction::OpenSideTab(tab),
        PanelAction::StatusMessage(msg) => UiAction::StatusMessage(msg),
        PanelAction::ImportThemeFile => UiAction::ImportThemeFile,
        PanelAction::ExportThemeFile { file_name, json } => {
            UiAction::ExportThemeFile { file_name, json }
        }
    }
}

/// Complete CM3 + Zoidium root workspace layout controller.
pub struct Cm3Workspace {
    /// Root horizontal split: Left Column (30%) | Right Workspace (70%).
    pub root_split: SplitPanelState,
    /// Right workspace vertical split: Viewport (65%) / Playback + Timeline (35%).
    pub right_split: SplitPanelState,
    /// Bottom-right horizontal split: Timeline | Audio Meter (45px fixed strip).
    pub timeline_meter_split: SplitPanelState,
    /// Left (`[0]`) and right (`[1]`) sidebar rail and active-tab state.
    pub bars: [SidebarState; 2],
    /// Zoidium editor layout (Settings → Editor layout).
    pub editor_layout: EditorLayout,
    /// Sidebar tab order and left/right placement.
    pub sidebar_tabs: SidebarTabs,
    /// Center | right sidebar split (centered layouts).
    pub right_sidebar_split: SplitPanelState,
    /// Sidebar owning `SideInspector` / `ElevatorRail` focus.
    pub focused_side: SidebarSide,
    /// Currently focused leaf panel (drives `#384668` panel focus border & `` ` `` maximize).
    pub focused_panel: PanelFocus,
    /// If `Some`, that leaf panel is maximized across the entire workspace (`` ` `` shortcut).
    pub maximized_panel: Option<PanelFocus>,
    /// Inline editable project name buffer for the top-left Zoidium toolbar.
    pub(crate) project_name_buf: String,
    /// Whether the top-left project name field currently has an active edit session.
    pub(crate) project_name_editing: bool,
    /// Whether the current project has a disk-backed project file. A clean but never-saved
    /// project still shows the muted save reminder dot.
    pub project_has_disk_backing: bool,
    /// Timestamp (seconds) when the project first became dirty, for the 10-minute save reminder accent dot.
    pub(crate) dirty_since_sec: Option<f64>,
    /// Audio level meter state (RMS + peak hold).
    pub audio_meter: AudioMeterState,
    /// Player+ toolbar state.
    pub player_plus: PlayerPlusState,
    /// Player+ viewport checkerboard transparency grid toggle.
    pub transparency_grid: bool,
    /// Motion Path toolbar toggle state.
    pub motion_path_visible: bool,
    /// Active viewport shape/vector drawing tool (`0` = shape pen, `1` = bezier pen, `2` = pencil).
    pub viewport_draw_tool: Option<u8>,
    /// Tracks whether the bottom inspector sub-pane (vs top list sub-pane) is focused on split tabs.
    pub(crate) split_inspector_focus_bottom: bool,
    /// Whether the Graph Editor floating window is currently open (drives Graph toolbar button border).
    pub graph_open: bool,
    /// Whether the Player+ playback speed / render-pause popup menu is open.
    pub(crate) speed_menu_open: bool,
    /// All side-panel inspector states.
    pub panels: PanelsState,
    /// When `true` (e.g. a modal confirmation dialog is open), suppresses workspace shortcuts.
    pub suppress_shortcuts: bool,
    /// Whether the Ctrl/Cmd+K plugin-command palette is open.
    pub command_palette_open: bool,
    /// Persistent query/selection state of the plugin-command palette.
    pub command_palette_state: FuzzyPickerState,
    /// When `true`, the host shell already ran `shortcuts::dispatch_shortcuts_with_focus`, so
    /// `handle_global_shortcuts` only processes workspace-exclusive keys (`Backtick` maximize).
    pub external_shortcuts_dispatched: bool,
    /// Cached `"Paused"` label widths keyed by `(font_scale_bits, editor_font, ppp_bits)`
    /// so the playback toolbar avoids re-shaping `"Paused"` twice on every 60Hz frame.
    pub(crate) cached_paused_label_widths: Option<((u32, EditorFontChoice, u32), f32, f32)>,
}

impl Default for Cm3Workspace {
    fn default() -> Self {
        Self::new()
    }
}
