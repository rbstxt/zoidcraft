use super::*;

/// Computes the exact centered aspect-fit canvas rect inside `viewport_rect` (Spec 01 §1.5).
#[must_use]
pub fn compute_viewport_canvas_rect(viewport_rect: Rect, resolution: [u32; 2]) -> Rect {
    let w = f32::from(resolution[0].max(1) as u16).max(1.0);
    let h = f32::from(resolution[1].max(1) as u16).max(1.0);
    let vw = viewport_rect.width().max(1.0);
    let vh = viewport_rect.height().max(1.0);
    let s = (vw / w).min(vh / h);
    let cw = (w * s).round().max(1.0);
    let ch = (h * s).round().max(1.0);
    let left = viewport_rect.left() + (vw - cw) * 0.5;
    let top = viewport_rect.top() + (vh - ch) * 0.5;
    Rect::from_min_size(Pos2::new(left, top), Vec2::new(cw, ch))
}

impl Cm3Workspace {
    /// Creates a new CM3 workspace initialized with roomy, responsive split ratios.
    #[must_use]
    pub fn new() -> Self {
        Self {
            root_split: SplitPanelState::new(0.31, SplitOrientation::Horizontal, 270.0, 420.0),
            right_split: SplitPanelState::new(0.65, SplitOrientation::Vertical, 120.0, 120.0),
            timeline_meter_split: SplitPanelState::new(
                1.0,
                SplitOrientation::Horizontal,
                240.0,
                44.0,
            ),
            bars: [
                SidebarState::new(SideTab::Media),
                SidebarState::new(SideTab::Objects),
            ],
            editor_layout: EditorLayout::Clipmaker,
            sidebar_tabs: SidebarTabs::default(),
            right_sidebar_split: SplitPanelState::new(
                0.70,
                SplitOrientation::Horizontal,
                300.0,
                270.0,
            ),
            focused_side: SidebarSide::Left,
            focused_panel: PanelFocus::None,
            maximized_panel: None,
            project_name_buf: "project".to_owned(),
            project_name_editing: false,
            project_has_disk_backing: false,
            dirty_since_sec: None,
            audio_meter: AudioMeterState::default(),
            player_plus: PlayerPlusState::default(),
            transparency_grid: false,
            motion_path_visible: false,
            viewport_draw_tool: None,
            split_inspector_focus_bottom: false,
            graph_open: false,
            speed_menu_open: false,
            panels: PanelsState::default(),
            suppress_shortcuts: false,
            command_palette_open: false,
            command_palette_state: FuzzyPickerState::default(),
            external_shortcuts_dispatched: false,
            cached_paused_label_widths: None,
        }
    }

    /// Draws the Ctrl/Cmd+K command palette for commands contributed by enabled API-1 plugins.
    pub(crate) fn show_plugin_command_palette(
        &mut self,
        ctx: &egui::Context,
        session: &Session,
        theme: &Cm3Theme,
        actions: &mut Vec<UiAction>,
    ) {
        if !self.command_palette_open {
            return;
        }
        egui::Area::new(egui::Id::unique("zc_plugin_command_palette_backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::Pos2::ZERO)
            .show(ctx, |ui| {
                let screen = ctx.input(|i| i.viewport_rect());
                let _ = ui.allocate_rect(screen, egui::Sense::click());
                ui.painter().rect_filled(
                    screen,
                    egui::CornerRadius::ZERO,
                    egui::Color32::from_black_alpha(110),
                );
            });

        let items = plugin_command_palette_items(session);
        let mut selected = None;
        let mut close = false;
        egui::Window::new("Commands")
            .id(egui::Id::unique("zc_plugin_command_palette"))
            .order(egui::Order::Tooltip)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::new(0.0, -80.0))
            .frame(
                egui::Frame::NONE
                    .fill(BG_PANEL)
                    .stroke(egui::Stroke::new(1.0, theme.accent()))
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ctx, |ui| {
                if items.is_empty() {
                    ui.allocate_ui(Vec2::new(360.0, 64.0), |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.label(
                                egui::RichText::new("no enabled plugin commands")
                                    .font(theme.font(FONT_SMALL))
                                    .color(TEXT_MUTED),
                            );
                        });
                    });
                } else {
                    ui.allocate_ui(Vec2::new(440.0, 420.0), |ui| {
                        match cm3_fuzzy_picker(
                            ui,
                            egui::Id::unique("zc_plugin_command_palette_picker"),
                            &items,
                            &mut self.command_palette_state,
                            theme,
                        ) {
                            FuzzyPickerEvent::Selected(id) => selected = Some(id),
                            FuzzyPickerEvent::Cancelled => close = true,
                            FuzzyPickerEvent::None => {}
                        }
                    });
                }
            });
        if close {
            self.command_palette_open = false;
            return;
        }
        if let Some(id) = selected {
            self.command_palette_open = false;
            if let Some((plugin_id, command_id)) = id.split_once('/') {
                actions.push(UiAction::RunApiPluginCommand {
                    plugin_id: plugin_id.to_owned(),
                    command_id: command_id.to_owned(),
                });
            }
        }
    }

    /// Responsive minimum sidebar width: keeps inspector controls cleanly usable (`>= 300px`)
    /// at standard/wide windows (`>= 1000px`) while scaling smoothly down to `270px` for `800×540`.
    #[must_use]
    pub fn compute_root_min_sidebar_width(window_width: f32) -> f32 {
        if window_width >= 1000.0 {
            300.0
        } else if window_width <= 800.0 {
            270.0
        } else {
            let t = (window_width - 800.0) / 200.0;
            (270.0 + t * 30.0).round()
        }
    }

    /// The tab that keyboard shortcuts treat as "current": the focused sidebar's tab, or the
    /// left sidebar's tab when no sidebar has focus.
    #[must_use]
    pub fn context_tab(&self) -> SideTab {
        let side = if matches!(
            self.focused_panel,
            PanelFocus::SideInspector | PanelFocus::ElevatorRail
        ) && self.editor_layout.has_right_sidebar()
        {
            self.focused_side
        } else {
            SidebarSide::Left
        };
        self.bars[side.index()].active_tab
    }

    /// Whether `tab` is the active tab of a visible sidebar.
    #[must_use]
    pub fn is_tab_shown(&self, tab: SideTab) -> bool {
        self.bars[0].active_tab == tab
            || (self.editor_layout.has_right_sidebar() && self.bars[1].active_tab == tab)
    }

    /// Shows `tab` in the sidebar that holds it.
    pub fn open_tab(&mut self, tab: SideTab) {
        let side = self.sidebar_tabs.side_of(tab, self.editor_layout);
        self.bars[side.index()].active_tab = tab;
        self.focused_side = side;
    }

    /// Switches the Zoidium editor layout, narrowing the left column for centered layouts.
    pub fn set_editor_layout(&mut self, layout: EditorLayout) {
        if layout == self.editor_layout {
            return;
        }
        let was_centered = self.editor_layout.has_right_sidebar();
        self.editor_layout = layout;
        if layout.has_right_sidebar() && !was_centered {
            self.root_split.ratio = self.root_split.ratio.min(0.24);
        } else if !layout.has_right_sidebar() && was_centered {
            self.root_split.ratio = self.root_split.ratio.max(0.31);
        }
        if !layout.has_right_sidebar() {
            // The focused right-sidebar tab stays open in the single sidebar.
            if self.focused_side == SidebarSide::Right {
                self.bars[0].active_tab = self.bars[1].active_tab;
            }
            self.focused_side = SidebarSide::Left;
        }
        self.ensure_active_tabs(true);
    }

    /// Keeps each visible sidebar's active tab among the tabs it shows.
    pub fn ensure_active_tabs(&mut self, assets_enabled: bool) {
        for side in [SidebarSide::Left, SidebarSide::Right] {
            if side == SidebarSide::Right && !self.editor_layout.has_right_sidebar() {
                continue;
            }
            let tabs = self
                .sidebar_tabs
                .tabs(side, self.editor_layout, assets_enabled);
            let bar = &mut self.bars[side.index()];
            if !tabs.contains(&bar.active_tab)
                && let Some(first) = tabs.first()
            {
                bar.active_tab = if side == SidebarSide::Left && tabs.contains(&SideTab::Media) {
                    SideTab::Media
                } else {
                    *first
                };
            }
        }
    }

    /// Applies a "Panel sizing" preset: sidebar width, viewport height and inspector splits.
    pub fn apply_panel_sizing(&mut self, index: usize) {
        let preset = *apply_editor_layout_preset(index, &mut self.panels);
        self.root_split.ratio = if self.editor_layout.has_right_sidebar() {
            preset.inspector_width_ratio.min(0.24)
        } else {
            preset.inspector_width_ratio
        };
        self.right_split.ratio = preset.viewport_height_ratio;
    }

    /// Applies layout changes requested from the Settings tab.
    pub(crate) fn apply_workspace_requests(&mut self) {
        for request in std::mem::take(&mut self.panels.workspace_requests) {
            match request {
                WorkspaceRequest::Layout(layout) => self.set_editor_layout(layout),
                WorkspaceRequest::PanelSizing(index) => self.apply_panel_sizing(index),
                WorkspaceRequest::ResetLayout => {
                    self.set_editor_layout(EditorLayout::Clipmaker);
                    self.sidebar_tabs = SidebarTabs::default();
                    self.right_sidebar_split.ratio = 0.70;
                    self.apply_panel_sizing(0);
                    self.ensure_active_tabs(true);
                }
            }
        }
        self.panels.current_editor_layout = self.editor_layout;
    }

    /// Replaces the sidebar tab arrangement (e.g. from preferences).
    pub fn set_sidebar_tabs(&mut self, tabs: SidebarTabs) {
        self.sidebar_tabs = tabs;
        self.ensure_active_tabs(true);
    }

    pub(crate) fn clicked_in_pane(ui: &Ui, rect: Rect) -> bool {
        let layer_id = ui.layer_id();
        let press_pos = ui.ctx().input(|i| {
            if i.pointer.primary_pressed() {
                i.pointer.interact_pos()
            } else {
                None
            }
        });
        press_pos.is_some_and(|p| rect.contains(p) && ui.ctx().layer_id_at(p) == Some(layer_id))
    }
}
