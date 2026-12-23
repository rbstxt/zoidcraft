use super::*;

impl Cm3Workspace {
    /// Computes per-slot vertical height so the menu toggle and all visible sidebar tabs fit
    /// cleanly even at compact heights like `900×600`, while preserving exact `50px` slots at
    /// standard heights (`>= 720px`).
    #[must_use]
    pub fn compute_elevator_slot_height(rail_height: f32, visible_tab_count: usize) -> f32 {
        let total_slots = (visible_tab_count + 1).max(1) as f32;
        (rail_height / total_slots).floor().clamp(34.0, 50.0)
    }

    /// Computes a fixed-width Player+ Speed/Pause pill that accommodates `"Paused"` + chevron
    /// with zero clipping even in compact `900×600` layout and zero horizontal jump on play/pause.
    #[must_use]
    pub fn compute_speed_pill_width(compact: bool, paused_label_width: f32) -> f32 {
        let base: f32 = if compact { 80.0 } else { 88.0 };
        // 6px left inset + full `"Paused"` label + 20px right breathing room & chevron.
        let needed = paused_label_width.ceil() + 26.0;
        base.max(needed).min(112.0).round()
    }

    /// Computes responsive sizing for the 3-group Playback & Viewport toolbar across wide,
    /// compact (`900×600`), narrow (`800×540` ~525px), and ultra-narrow (`>= 418px`) widths
    /// so `Loop`, `Graph`, `Paused`, and `Full` are never clipped off the right edge.
    #[must_use]
    pub fn compute_playback_toolbar_metrics(
        inner_width: f32,
        paused_w_small: f32,
        paused_w_compact: f32,
    ) -> PlaybackToolbarMetrics {
        if inner_width >= 690.0 {
            PlaybackToolbarMetrics {
                btn_size: 29.0,
                btn_gap: 2.0,
                pill_gap: 2.0,
                icon_size: 25.0,
                edge_pad: 5.0,
                right_pad: 8.0,
                group_gap: 6.0,
                pill_font: FONT_SMALL,
                speed_dd_w: Self::compute_speed_pill_width(false, paused_w_small),
                q_w: 54.0,
                compact_quality_labels: false,
                pill_left_inset: 6.0,
                pill_chevron_reserve: 17.0,
                chevron_size: 11.0,
                chevron_right_inset: 8.5,
            }
        } else if inner_width >= 565.0 {
            PlaybackToolbarMetrics {
                btn_size: 25.0,
                btn_gap: 1.0,
                pill_gap: 1.0,
                icon_size: 21.0,
                edge_pad: 3.0,
                right_pad: 4.0,
                group_gap: 4.0,
                pill_font: FONT_SMALL,
                speed_dd_w: Self::compute_speed_pill_width(true, paused_w_small),
                q_w: 50.0,
                compact_quality_labels: false,
                pill_left_inset: 6.0,
                pill_chevron_reserve: 17.0,
                chevron_size: 11.0,
                chevron_right_inset: 8.5,
            }
        } else if inner_width >= 490.0 {
            PlaybackToolbarMetrics {
                btn_size: 22.0,
                btn_gap: 1.0,
                pill_gap: 1.0,
                icon_size: 18.0,
                edge_pad: 2.0,
                right_pad: 3.0,
                group_gap: 3.0,
                pill_font: FONT_COMPACT,
                speed_dd_w: (paused_w_compact.ceil() + 20.0).clamp(62.0, 74.0).round(),
                q_w: 38.0,
                compact_quality_labels: true,
                pill_left_inset: 4.0,
                pill_chevron_reserve: 14.0,
                chevron_size: 9.0,
                chevron_right_inset: 7.0,
            }
        } else {
            PlaybackToolbarMetrics {
                btn_size: 19.0,
                btn_gap: 0.0,
                pill_gap: 1.0,
                icon_size: 16.0,
                edge_pad: 2.0,
                right_pad: 2.0,
                group_gap: 2.0,
                pill_font: FONT_COMPACT,
                speed_dd_w: (paused_w_compact.ceil() + 18.0).clamp(56.0, 66.0).round(),
                q_w: 32.0,
                compact_quality_labels: true,
                pill_left_inset: 4.0,
                pill_chevron_reserve: 13.0,
                chevron_size: 9.0,
                chevron_right_inset: 6.5,
            }
        }
    }

    pub(crate) fn show_elevator_rail(
        &mut self,
        ui: &mut Ui,
        side: SidebarSide,
        rail_rect: Rect,
        assets_enabled: bool,
        theme: &Cm3Theme,
    ) {
        let rail_rect = snap_rect(rail_rect);
        let si = side.index();
        let mirrored = side == SidebarSide::Right;
        let layout = self.editor_layout;
        ui.painter()
            .rect_filled(rail_rect, CornerRadius::ZERO, VOID_BLACK);
        let rail_focused =
            self.focused_panel == PanelFocus::ElevatorRail && self.focused_side == side;
        let visible_tabs = self.sidebar_tabs.tabs(side, layout, assets_enabled);
        let tab_count = visible_tabs.len();
        if tab_count > 0 && self.bars[si].rail_focus_index >= tab_count {
            self.bars[si].rail_focus_index = tab_count - 1;
        }
        let slot_h = Self::compute_elevator_slot_height(rail_rect.height(), tab_count);
        let icon_sz = (slot_h - 16.0).clamp(22.0, 30.0).round();
        let tab_font_sz = if slot_h < 42.0 {
            (FONT_TAB * (slot_h / 50.0)).clamp(15.0, FONT_TAB)
        } else {
            FONT_TAB
        };
        // Icons stay centered in the 60px rail strip; the drawer grows away from the screen edge.
        let icon_x = |r: Rect| -> f32 {
            if mirrored {
                (r.right() - 30.0).round()
            } else {
                (r.left() + 30.0).round()
            }
        };

        // Keyboard navigation when rail has focus (Spec 01 §1.4)
        let mut rail_key_navigated = false;
        if rail_focused
            && tab_count > 0
            && !self.suppress_shortcuts
            && !ui.ctx().egui_wants_keyboard_input()
        {
            let bar = &mut self.bars[si];
            ui.input(|i| {
                if i.key_pressed(Key::ArrowDown) {
                    bar.rail_focus_index = (bar.rail_focus_index + 1) % tab_count;
                    rail_key_navigated = true;
                } else if i.key_pressed(Key::ArrowUp) {
                    bar.rail_focus_index = (bar.rail_focus_index + tab_count - 1) % tab_count;
                    rail_key_navigated = true;
                } else if i.key_pressed(Key::Enter) {
                    bar.active_tab = visible_tabs[bar.rail_focus_index];
                    bar.rail_expanded = false;
                }
            });
        }

        // Top Menu Toggle button (scales smoothly with slot_h so all 12 items fit at 900×600)
        let menu_rect = snap_rect(Rect::from_min_size(
            rail_rect.left_top(),
            Vec2::new(rail_rect.width(), slot_h.min(rail_rect.height())),
        ));
        let menu_resp = ui
            .interact(
                menu_rect,
                Id::unique("elevator_menu_btn").with(si),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(if self.bars[si].rail_expanded {
                "collapse sidebar"
            } else {
                "expand sidebar"
            });
        if menu_resp.hovered() {
            ui.painter()
                .rect_filled(menu_rect, CornerRadius::ZERO, BG_TITLE);
        }
        // Accent border on menu button ONLY on focus (not on hover)
        if menu_resp.has_focus() {
            ui.painter().rect_stroke(
                menu_rect,
                CornerRadius::ZERO,
                Stroke::new(2.0, theme.accent()),
                StrokeKind::Inside,
            );
        }
        let menu_icon_rect = Rect::from_center_size(
            Pos2::new(icon_x(menu_rect), menu_rect.center().y.round()),
            Vec2::splat(icon_sz),
        );
        paint_cm3_icon(ui.painter(), menu_icon_rect, Cm3Icon::Menu, TEXT_STRONG);
        if menu_resp.clicked() {
            self.bars[si].rail_expanded = !self.bars[si].rail_expanded;
            self.focused_panel = PanelFocus::ElevatorRail;
            self.focused_side = side;
            self.panels.floating_windows.clear_focus();
        }

        // Scrollable Tab Strip (scales cleanly to fit all tabs at 900×600, scrolls if even shorter)
        let strip_rect = snap_rect(Rect::from_min_max(
            Pos2::new(rail_rect.left(), menu_rect.bottom()),
            rail_rect.right_bottom(),
        ));
        let now = ui.input(|i| i.time);
        // Only trigger drag-hover auto-switch on real drag payloads, never raw primary_down().
        let has_drag_payload = egui::DragAndDrop::has_any_payload(ui.ctx());
        let mut hovered_tab_this_frame: Option<SideTab> = None;
        let accent = theme.accent();
        let contrast = theme.contrast_fg(accent);
        let selected_fg = if contrast == TEXT_BRIGHT {
            TEXT_STRONG
        } else {
            contrast
        };
        let arrangement = self.sidebar_tabs.clone();
        let mut menu_request: Option<(SideTab, Option<TabMove>)> = None;
        let mut clicked_tab: Option<(usize, SideTab)> = None;
        let active_tab = self.bars[si].active_tab;
        let focus_index = self.bars[si].rail_focus_index;

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(strip_rect)
                .id_salt(("elevator_tab_strip", si)),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(strip_rect));
                ScrollArea::vertical()
                    .id_salt(("elevator_tabs_scroll", si))
                    .scroll_bar_visibility(
                        egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                    )
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::ZERO;
                        for (idx, tab) in visible_tabs.iter().copied().enumerate() {
                            let (row_rect, _) = ui.allocate_exact_size(
                                Vec2::new(strip_rect.width(), slot_h),
                                Sense::hover(),
                            );
                            // Stable id so the tab context menu survives the drawer collapsing.
                            let row_resp = ui
                                .interact(
                                    row_rect,
                                    Id::unique(("cm3_elevator_tab", si, tab.title())),
                                    Sense::click(),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(tab.title());
                            let draw_row = snap_rect(row_rect);

                            if rail_key_navigated && rail_focused && focus_index == idx {
                                row_resp.scroll_to_me(None);
                            }

                            let selected = active_tab == tab;
                            if selected {
                                ui.painter()
                                    .rect_filled(draw_row, CornerRadius::ZERO, accent);
                            } else if row_resp.hovered() {
                                ui.painter()
                                    .rect_filled(draw_row, CornerRadius::ZERO, BG_TITLE);
                            }

                            if rail_focused && focus_index == idx {
                                ui.painter().rect_stroke(
                                    draw_row,
                                    CornerRadius::ZERO,
                                    Stroke::new(2.0, BORDER_RAIL_FOCUS),
                                    StrokeKind::Inside,
                                );
                            }

                            let fg = if selected { selected_fg } else { TEXT_STRONG };
                            let icon_rect = Rect::from_center_size(
                                Pos2::new(icon_x(draw_row), draw_row.center().y.round()),
                                Vec2::splat(icon_sz),
                            );
                            paint_cm3_icon(ui.painter(), icon_rect, tab.icon(), fg);

                            // Tab label when expanded, 62px from the rail's screen edge
                            if strip_rect.width() > 64.0 {
                                let (label_pos, align) = if mirrored {
                                    (
                                        Pos2::new(
                                            (draw_row.right() - 62.0).round(),
                                            draw_row.center().y,
                                        ),
                                        Align2::RIGHT_CENTER,
                                    )
                                } else {
                                    (
                                        Pos2::new(
                                            (draw_row.left() + 62.0).round(),
                                            draw_row.center().y,
                                        ),
                                        Align2::LEFT_CENTER,
                                    )
                                };
                                ui.painter().with_clip_rect(draw_row).text(
                                    label_pos,
                                    align,
                                    tab.title(),
                                    theme.font(tab_font_sz),
                                    fg,
                                );
                            }

                            if row_resp.clicked() {
                                clicked_tab = Some((idx, tab));
                            }

                            // Zoidium sidebar tab context menu: reorder and move between sidebars.
                            row_resp.context_menu(|ui| {
                                ui.set_min_width(180.0);
                                for (mv, label) in [
                                    (TabMove::Top, "Move to top"),
                                    (TabMove::Up, "Move up"),
                                    (TabMove::Down, "Move down"),
                                    (TabMove::Bottom, "Move to bottom"),
                                ] {
                                    let enabled =
                                        arrangement.can_move(tab, mv, layout, assets_enabled);
                                    if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                                        menu_request = Some((tab, Some(mv)));
                                        ui.close();
                                    }
                                }
                                if layout.has_right_sidebar() {
                                    ui.separator();
                                    let enabled =
                                        arrangement.can_transfer(tab, layout, assets_enabled);
                                    let label = format!("Move to {} sidebar", side.other().label());
                                    if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
                                        menu_request = Some((tab, None));
                                        ui.close();
                                    }
                                }
                            });

                            if row_resp.hovered() && has_drag_payload && !selected {
                                hovered_tab_this_frame = Some(tab);
                            }
                        }
                    });
            },
        );

        if let Some((idx, tab)) = clicked_tab {
            let bar = &mut self.bars[si];
            bar.active_tab = tab;
            bar.rail_focus_index = idx;
            bar.rail_expanded = false;
            self.focused_side = side;
            // Split-pane tabs (Objects, Effects) remain unfocused until a sub-pane is clicked.
            self.focused_panel = if matches!(tab, SideTab::Objects | SideTab::Effects) {
                PanelFocus::None
            } else {
                PanelFocus::SideInspector
            };
            self.split_inspector_focus_bottom = false;
            self.panels.floating_windows.clear_focus();
        }

        match menu_request {
            Some((tab, Some(mv))) => {
                self.sidebar_tabs.move_tab(tab, mv, layout, assets_enabled);
            }
            Some((tab, None)) => {
                let was_active = self.bars[si].active_tab == tab;
                self.sidebar_tabs.transfer(tab, layout, assets_enabled);
                if was_active {
                    self.open_tab(tab);
                }
                self.ensure_active_tabs(assets_enabled);
            }
            None => {}
        }

        // 200ms drag-hover auto-switch timer (Spec 01 §1.4)
        let bar = &mut self.bars[si];
        match (hovered_tab_this_frame, bar.rail_drag_dwell) {
            (Some(tab), Some((prev_tab, start_t))) if tab == prev_tab => {
                if now - start_t >= 0.20 {
                    bar.active_tab = tab;
                    bar.rail_drag_dwell = None;
                } else {
                    ui.ctx().request_repaint();
                }
            }
            (Some(tab), _) => {
                bar.rail_drag_dwell = Some((tab, now));
                ui.ctx().request_repaint();
            }
            (None, _) => {
                bar.rail_drag_dwell = None;
            }
        }
    }

    pub(crate) fn show_viewport_frame(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        session: &mut Session,
        theme: &Cm3Theme,
        draw_viewport: &mut impl FnMut(&mut Ui, Rect, bool, &mut Session),
    ) {
        let rect = snap_rect(rect);
        let focused = self.focused_panel == PanelFocus::Viewport;
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, BG_SUNKEN);

        let inner = snap_rect(rect.shrink(1.0));
        if Self::clicked_in_pane(ui, rect) {
            self.focused_panel = PanelFocus::Viewport;
            self.panels.floating_windows.clear_focus();
        }

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(inner)
                .id_salt("cm3_viewport_pane"),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(inner));
                draw_viewport(ui, inner, focused, session);
            },
        );

        let border = if focused {
            theme.accent()
        } else {
            BORDER_PANEL
        };
        paint_panel_border(ui.painter(), rect, border);
    }

    pub(crate) fn show_timeline_frame(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        session: &mut Session,
        theme: &Cm3Theme,
        draw_timeline: &mut impl FnMut(&mut Ui, Rect, bool, &mut Session),
    ) {
        let rect = snap_rect(rect);
        let focused = self.focused_panel == PanelFocus::Timeline;
        ui.painter().rect_filled(rect, CornerRadius::ZERO, BG_PANEL);

        let inner = snap_rect(rect.shrink(1.0));
        if Self::clicked_in_pane(ui, rect) {
            self.focused_panel = PanelFocus::Timeline;
            self.panels.floating_windows.clear_focus();
        }

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(inner)
                .id_salt("cm3_timeline_pane"),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(inner));
                draw_timeline(ui, inner, focused, session);
            },
        );

        let border = if focused {
            theme.accent()
        } else {
            BORDER_PANEL
        };
        paint_panel_border(ui.painter(), rect, border);
    }

    pub(crate) fn handle_global_shortcuts(
        &mut self,
        ctx: &egui::Context,
        session: &mut Session,
        actions: &mut Vec<UiAction>,
    ) {
        // Strict input-focus & modal guard (Spec 01 §6.1)
        if self.suppress_shortcuts
            || ctx.egui_wants_keyboard_input()
            || ctx.text_edit_focused()
            || self.project_name_editing
        {
            return;
        }

        // Inside floating windows, only Undo / Redo / Save forward to CM3 (Spec 01 §4.8)
        let in_floating = self.panels.floating_windows.focused_id.is_some();
        let in_shader_editor =
            self.panels.floating_windows.focused_id.as_deref() == Some("shader_editor");

        // When host shell already dispatched shortcuts via `shortcuts::dispatch_shortcuts_with_focus`,
        // only handle workspace-exclusive Backtick maximize so suppressed keys (e.g. Space during
        // pointer drag or Inspector Delete) are never re-fired here.
        if self.external_shortcuts_dispatched {
            if !in_floating {
                ctx.input(|i| {
                    let ctrl = i.modifiers.ctrl || i.modifiers.command;
                    let alt = i.modifiers.alt;
                    if !ctrl && !alt && i.key_pressed(Key::Backtick) {
                        if self.maximized_panel.is_some() {
                            self.maximized_panel = None;
                        } else if matches!(
                            self.focused_panel,
                            PanelFocus::Viewport | PanelFocus::Timeline | PanelFocus::SideInspector
                        ) {
                            self.maximized_panel = Some(self.focused_panel);
                        }
                    }
                });
            }
            return;
        }

        ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.command;
            let shift = i.modifiers.shift;
            let alt = i.modifiers.alt;

            // Project & History (also forwarded from floating windows; avoid Ctrl+S clash with Shader Editor)
            if ctrl && !alt && !shift && i.key_pressed(Key::Z) {
                let _ = session.execute(Command::Undo);
                return;
            }
            if ctrl && !alt && (i.key_pressed(Key::Y) || (shift && i.key_pressed(Key::Z))) {
                let _ = session.execute(Command::Redo);
                return;
            }
            if ctrl && !alt && !in_shader_editor && i.key_pressed(Key::S) {
                actions.push(UiAction::SaveProject {
                    include_assets: !shift,
                });
                return;
            }

            if in_floating {
                return;
            }

            let non_repeat_space = i.events.iter().any(|ev| {
                matches!(
                    ev,
                    egui::Event::Key {
                        key: Key::Space,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if !modifiers.ctrl && !modifiers.command && !modifiers.shift && !modifiers.alt
                )
            });

            if ctrl && !shift && !alt && (i.key_pressed(Key::N) || i.key_pressed(Key::M)) {
                actions.push(UiAction::NewProject);
            } else if ctrl && !shift && !alt && i.key_pressed(Key::O) {
                actions.push(UiAction::OpenProject);
            } else if ctrl && !shift && !alt && i.key_pressed(Key::L) {
                let _ = session.execute(Command::ToggleLoop);
            } else if ctrl && !shift && !alt && i.key_pressed(Key::G) {
                self.graph_open = !self.graph_open;
                actions.push(UiAction::OpenGraphEditor);
            } else if !ctrl && !alt && i.key_pressed(Key::Backtick) {
                if self.maximized_panel.is_some() {
                    self.maximized_panel = None;
                } else if matches!(
                    self.focused_panel,
                    PanelFocus::Viewport | PanelFocus::Timeline | PanelFocus::SideInspector
                ) {
                    self.maximized_panel = Some(self.focused_panel);
                }
            } else if non_repeat_space && !i.pointer.primary_down() {
                let _ = session.execute(Command::TogglePlay);
            } else if !ctrl && !shift && !alt && i.key_pressed(Key::Home) {
                let _ = session.execute(Command::SetFrame { frame: 0.0 });
            } else if !ctrl && !shift && !alt && i.key_pressed(Key::End) {
                let end_f = (session.document().sequence_length - 1.0).max(0.0);
                let _ = session.execute(Command::SetFrame { frame: end_f });
            } else if !ctrl && !alt && i.key_pressed(Key::ArrowLeft) {
                let delta = if shift { -5.0 } else { -1.0 };
                let _ = session.execute(Command::StepFrame { delta });
            } else if !ctrl && !alt && i.key_pressed(Key::ArrowRight) {
                let delta = if shift { 5.0 } else { 1.0 };
                let _ = session.execute(Command::StepFrame { delta });
            } else if !ctrl && !shift && !alt && i.key_pressed(Key::J) {
                let speed =
                    crate::ui::shortcuts::next_shuttle_reverse_speed(session.playback.speed);
                let _ = session.execute(Command::SetSpeed { speed });
            } else if !ctrl && !shift && !alt && i.key_pressed(Key::K) {
                let _ = session.execute(Command::SetSpeed { speed: 0.0 });
                session.playback.last_speed = 1.0;
            } else if !ctrl && !shift && !alt && i.key_pressed(Key::L) {
                let speed =
                    crate::ui::shortcuts::next_shuttle_forward_speed(session.playback.speed);
                let _ = session.execute(Command::SetSpeed { speed });
            } else if !ctrl
                && !shift
                && !alt
                && i.key_pressed(Key::C)
                && self.focused_panel != PanelFocus::Timeline
            {
                let _ = toggle_editing_camera_synced(session);
            } else if !ctrl && !shift && !alt && i.key_pressed(Key::T) {
                session.playback.toggle_transform_controls_2d();
            }
        });
    }
}
