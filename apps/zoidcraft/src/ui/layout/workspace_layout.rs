use super::*;

impl Cm3Workspace {
    /// Renders the complete pixel-exact CM3 workspace inside `ui.max_rect()` and returns
    /// any host-level [`UiAction`]s triggered this frame.
    ///
    /// - `draw_viewport(ui, rect, is_focused)` plugs in `viewport.rs` (3D/2D compositor canvas).
    /// - `draw_timeline(ui, rect, is_focused)` plugs in `timeline.rs` (ruler, dope sheet, tracks).
    pub fn show(
        &mut self,
        ui: &mut Ui,
        session: &mut Session,
        theme: &mut Cm3Theme,
        mut draw_viewport: impl FnMut(&mut Ui, Rect, bool, &mut Session),
        mut draw_timeline: impl FnMut(&mut Ui, Rect, bool, &mut Session),
    ) -> Vec<UiAction> {
        let mut actions = Vec::new();
        let full_rect = ui.max_rect();

        // Flush integer-snapped root rect so panel 1px #333333 borders sit flush at window edges
        // and the active elevator tab sits flush at x=0 (no spurious 1px outer black perimeter).
        let root_rect = Rect::from_min_max(
            Pos2::new(full_rect.min.x.round(), full_rect.min.y.round()),
            Pos2::new(full_rect.max.x.round(), full_rect.max.y.round()),
        );
        ui.painter()
            .rect_filled(root_rect, CornerRadius::ZERO, VOID_BLACK);

        // Global shortcuts (strictly guarded against active text inputs & floating windows)
        self.handle_global_shortcuts(ui.ctx(), session, &mut actions);
        self.show_plugin_command_palette(ui.ctx(), session, theme, &mut actions);

        // Maximized leaf panel mode (CM3 Backquote `` ` `` shortcut, Spec 01 §6.2)
        if let Some(max_panel) = self.maximized_panel {
            match max_panel {
                PanelFocus::Viewport => {
                    self.show_viewport_frame(ui, root_rect, session, theme, &mut draw_viewport);
                    return actions;
                }
                PanelFocus::Timeline => {
                    self.show_timeline_frame(ui, root_rect, session, theme, &mut draw_timeline);
                    return actions;
                }
                PanelFocus::SideInspector => {
                    let side = if self.editor_layout.has_right_sidebar() {
                        self.focused_side
                    } else {
                        SidebarSide::Left
                    };
                    begin_side_panels(session, &mut self.panels);
                    let mut panel_actions = Vec::new();
                    self.show_sidebar_pane(
                        ui,
                        side,
                        root_rect,
                        root_rect,
                        session,
                        theme,
                        &mut panel_actions,
                    );
                    finish_side_panels(
                        ui.ctx(),
                        root_rect,
                        session,
                        theme,
                        &mut self.panels,
                        &mut panel_actions,
                    );
                    actions.extend(panel_actions.into_iter().map(map_panel_action));
                    self.apply_workspace_requests();
                    return actions;
                }
                PanelFocus::None
                | PanelFocus::Toolbar
                | PanelFocus::ElevatorRail
                | PanelFocus::PlaybackToolbar
                | PanelFocus::AudioMeter => {
                    // Unsupported focus targets clear maximize and fall through without blanking.
                    self.maximized_panel = None;
                }
            }
        }

        let assets_enabled = session.plugins.is_enabled("asset-manager");
        self.ensure_active_tabs(assets_enabled);

        // Keep minimum sidebar width responsive (>= 300px at >= 1000px, scaling smoothly down to 270px at 800x540).
        self.root_split.min_pane_0 = Self::compute_root_min_sidebar_width(root_rect.width());
        // The root split's second pane also holds the right sidebar in CM3 / VE2 Centered.
        self.root_split.min_pane_1 = if matches!(
            self.editor_layout,
            EditorLayout::ClipmakerCentered | EditorLayout::VideoEditorCentered
        ) {
            600.0
        } else {
            420.0
        };

        self.panels.current_editor_layout = self.editor_layout;
        let (leaves, splits) = self.plan_layout(ui, root_rect);
        begin_side_panels(session, &mut self.panels);
        let mut panel_actions = Vec::new();
        for (leaf, rect) in leaves {
            show_split_pane(ui, leaf.id(), rect, |ui, rect| {
                self.show_layout_leaf(
                    ui,
                    leaf,
                    rect,
                    root_rect,
                    session,
                    theme,
                    &mut actions,
                    &mut panel_actions,
                    &mut draw_viewport,
                    &mut draw_timeline,
                );
            });
        }
        // Splitter hitboxes register after every pane, innermost first.
        for (split, rect) in splits.into_iter().rev() {
            finish_split_panel(ui, split.id(), rect, self.split_state_mut(split));
        }
        finish_side_panels(
            ui.ctx(),
            root_rect,
            session,
            theme,
            &mut self.panels,
            &mut panel_actions,
        );
        actions.extend(panel_actions.into_iter().map(map_panel_action));
        self.apply_workspace_requests();

        actions
    }

    /// Splits `root_rect` for the current [`EditorLayout`], applying live splitter drags.
    /// Returns the leaf panes and the splits to finish (outermost first).
    pub(crate) fn plan_layout(&mut self, ui: &Ui, root_rect: Rect) -> LayoutPlan {
        let mut leaves = Vec::with_capacity(4);
        let mut splits = Vec::with_capacity(3);
        let mut split = |ws: &mut Self, which: LayoutSplit, rect: Rect| {
            splits.push((which, rect));
            pre_layout_split_panel(ui, which.id(), rect, ws.split_state_mut(which))
        };
        match self.editor_layout {
            EditorLayout::Clipmaker => {
                let (left, rest) = split(self, LayoutSplit::Root, root_rect);
                let (viewport, bottom) = split(self, LayoutSplit::Right, rest);
                leaves.extend([
                    (LayoutLeaf::LeftColumn, left),
                    (LayoutLeaf::Viewport, viewport),
                    (LayoutLeaf::Bottom, bottom),
                ]);
            }
            EditorLayout::ClipmakerCentered => {
                let (left, rest) = split(self, LayoutSplit::Root, root_rect);
                let (center, right) = split(self, LayoutSplit::RightSidebar, rest);
                let (viewport, bottom) = split(self, LayoutSplit::Right, center);
                leaves.extend([
                    (LayoutLeaf::LeftColumn, left),
                    (LayoutLeaf::Viewport, viewport),
                    (LayoutLeaf::Bottom, bottom),
                    (LayoutLeaf::RightSidebar, right),
                ]);
            }
            EditorLayout::VideoEditor => {
                let (top, bottom) = split(self, LayoutSplit::Right, root_rect);
                let (left, viewport) = split(self, LayoutSplit::Root, top);
                leaves.extend([
                    (LayoutLeaf::LeftColumn, left),
                    (LayoutLeaf::Viewport, viewport),
                    (LayoutLeaf::Bottom, bottom),
                ]);
            }
            EditorLayout::VideoEditorCentered => {
                let (top, bottom) = split(self, LayoutSplit::Right, root_rect);
                let (left, rest) = split(self, LayoutSplit::Root, top);
                let (viewport, right) = split(self, LayoutSplit::RightSidebar, rest);
                leaves.extend([
                    (LayoutLeaf::LeftColumn, left),
                    (LayoutLeaf::Viewport, viewport),
                    (LayoutLeaf::RightSidebar, right),
                    (LayoutLeaf::Bottom, bottom),
                ]);
            }
            EditorLayout::VideoEditorCentered2 => {
                let (main, right) = split(self, LayoutSplit::RightSidebar, root_rect);
                let (top, bottom) = split(self, LayoutSplit::Right, main);
                let (left, viewport) = split(self, LayoutSplit::Root, top);
                leaves.extend([
                    (LayoutLeaf::LeftColumn, left),
                    (LayoutLeaf::Viewport, viewport),
                    (LayoutLeaf::Bottom, bottom),
                    (LayoutLeaf::RightSidebar, right),
                ]);
            }
        }
        (leaves, splits)
    }

    pub(crate) fn split_state_mut(&mut self, split: LayoutSplit) -> &mut SplitPanelState {
        match split {
            LayoutSplit::Root => &mut self.root_split,
            LayoutSplit::Right => &mut self.right_split,
            LayoutSplit::RightSidebar => &mut self.right_sidebar_split,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_layout_leaf(
        &mut self,
        ui: &mut Ui,
        leaf: LayoutLeaf,
        rect: Rect,
        root_rect: Rect,
        session: &mut Session,
        theme: &mut Cm3Theme,
        actions: &mut Vec<UiAction>,
        panel_actions: &mut Vec<PanelAction>,
        draw_viewport: &mut impl FnMut(&mut Ui, Rect, bool, &mut Session),
        draw_timeline: &mut impl FnMut(&mut Ui, Rect, bool, &mut Session),
    ) {
        match leaf {
            LayoutLeaf::LeftColumn => {
                let left_rect = snap_rect(rect);
                // Fixed 40px File & History Toolbar at top + 3px black gap + Elevator/Inspector below
                let toolbar_h = 40.0_f32.min(left_rect.height()).round();
                let toolbar_rect = snap_rect(Rect::from_min_size(
                    left_rect.left_top(),
                    Vec2::new(left_rect.width(), toolbar_h),
                ));
                let lower_rect = snap_rect(Rect::from_min_max(
                    Pos2::new(
                        left_rect.left(),
                        (toolbar_rect.bottom() + SPLITTER_SIZE).min(left_rect.bottom()),
                    ),
                    left_rect.right_bottom(),
                ));
                self.show_file_history_toolbar(ui, toolbar_rect, session, theme, actions);
                self.show_sidebar_pane(
                    ui,
                    SidebarSide::Left,
                    lower_rect,
                    root_rect,
                    session,
                    theme,
                    panel_actions,
                );
            }
            LayoutLeaf::Viewport => {
                self.show_viewport_frame(ui, rect, session, theme, draw_viewport);
            }
            LayoutLeaf::Bottom => {
                self.show_bottom_stack(ui, rect, session, theme, actions, draw_timeline);
            }
            LayoutLeaf::RightSidebar => {
                self.show_sidebar_pane(
                    ui,
                    SidebarSide::Right,
                    rect,
                    root_rect,
                    session,
                    theme,
                    panel_actions,
                );
            }
        }
    }

    /// 40px Playback Toolbar above the Timeline and the fixed 44px Audio Level Meter strip.
    pub(crate) fn show_bottom_stack(
        &mut self,
        ui: &mut Ui,
        bottom_rect: Rect,
        session: &mut Session,
        theme: &Cm3Theme,
        actions: &mut Vec<UiAction>,
        draw_timeline: &mut impl FnMut(&mut Ui, Rect, bool, &mut Session),
    ) {
        let bottom_rect = snap_rect(bottom_rect);
        let pb_h = 40.0_f32.min(bottom_rect.height()).round();
        let pb_rect = snap_rect(Rect::from_min_size(
            bottom_rect.left_top(),
            Vec2::new(bottom_rect.width(), pb_h),
        ));
        let tl_row_rect = snap_rect(Rect::from_min_max(
            Pos2::new(
                bottom_rect.left(),
                (pb_rect.bottom() + SPLITTER_SIZE).min(bottom_rect.bottom()),
            ),
            bottom_rect.right_bottom(),
        ));

        self.show_playback_toolbar(ui, pb_rect, session, theme, actions);

        // Fixed 44px Audio Level Meter right strip with non-draggable 3px divider
        let avail_w = tl_row_rect.width().max(0.0);
        let meter_w = 44.0_f32.min(avail_w).round();
        let div_w = SPLITTER_SIZE.min((avail_w - meter_w).max(0.0)).round();
        let tl_w = (avail_w - meter_w - div_w).max(0.0).round();
        let tl_rect = snap_rect(Rect::from_min_size(
            tl_row_rect.left_top(),
            Vec2::new(tl_w, tl_row_rect.height()),
        ));
        let div_rect = snap_rect(Rect::from_min_size(
            Pos2::new(tl_rect.right(), tl_row_rect.top()),
            Vec2::new(div_w, tl_row_rect.height()),
        ));
        let meter_rect = snap_rect(Rect::from_min_size(
            Pos2::new(div_rect.right(), tl_row_rect.top()),
            Vec2::new(meter_w, tl_row_rect.height()),
        ));
        ui.painter()
            .rect_filled(div_rect, CornerRadius::ZERO, VOID_BLACK);

        show_split_pane(
            ui,
            Id::unique("cm3_timeline_meter_p0"),
            tl_rect,
            |ui, tl_rect| {
                self.show_timeline_frame(ui, tl_rect, session, theme, draw_timeline);
            },
        );
        show_split_pane(
            ui,
            Id::unique("cm3_timeline_meter_p1"),
            meter_rect,
            |ui, meter_rect| {
                if Self::clicked_in_pane(ui, meter_rect) {
                    self.focused_panel = PanelFocus::AudioMeter;
                    self.panels.floating_windows.clear_focus();
                }
                paint_audio_meter(
                    ui,
                    meter_rect,
                    self.focused_panel == PanelFocus::AudioMeter,
                    &self.audio_meter,
                    theme,
                );
            },
        );
    }
}
