use super::*;

impl Cm3Workspace {
    pub(crate) fn show_file_history_toolbar(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        session: &mut Session,
        theme: &Cm3Theme,
        actions: &mut Vec<UiAction>,
    ) {
        let rect = snap_rect(rect);
        let focused = self.focused_panel == PanelFocus::Toolbar;
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, BG_TOOLBAR);

        if Self::clicked_in_pane(ui, rect) {
            self.focused_panel = PanelFocus::Toolbar;
            self.panels.floating_windows.clear_focus();
        }

        let inner = snap_rect(rect.shrink(1.0));
        let compact = inner.width() < 310.0;
        let btn_sz = if compact { 26.0_f32 } else { 29.0_f32 };
        let btn_gap = if compact { 3.0_f32 } else { 4.0_f32 };
        let sep_w = if compact { 7.0_f32 } else { 10.0_f32 };
        let icon_sz = if compact { 22.0_f32 } else { 25.0_f32 };
        let edge_pad = if compact { 4.0_f32 } else { 5.0_f32 };
        let name_gap = if compact { 5.0_f32 } else { 6.0_f32 };
        // 5 buttons (New, Open, Save | Undo, Redo) + 3 inner gaps + Undo/Redo separator
        let buttons_total_w = 5.0 * btn_sz + 3.0 * btn_gap + sep_w;
        let avail_for_name =
            (inner.width() - edge_pad - name_gap - buttons_total_w - edge_pad).max(0.0);
        let show_name_col = avail_for_name >= 56.0;

        let now = ui.input(|i| i.time);
        let is_dirty = session.is_dirty();
        if is_dirty {
            self.dirty_since_sec.get_or_insert(now);
        } else {
            self.dirty_since_sec = None;
        }
        let reminder_secs = f64::from(self.panels.app_settings.save_reminder_minutes) * 60.0;
        let reminder_enabled = reminder_secs > 0.0;
        let save_overdue = reminder_enabled
            && self
                .dirty_since_sec
                .is_some_and(|start| now - start >= reminder_secs);
        let unsaved_to_disk = reminder_enabled && (is_dirty || !self.project_has_disk_backing);
        let save_tooltip = if !reminder_enabled {
            "save (ctrl-s)".to_owned()
        } else if is_dirty {
            let elapsed = self
                .dirty_since_sec
                .map_or(0.0, |start| (now - start).max(0.0));
            if elapsed < 60.0 {
                "Unsaved · <1 min
save (ctrl-s)"
                    .to_owned()
            } else {
                format!(
                    "Unsaved · {:.0} min
save (ctrl-s)",
                    (elapsed / 60.0).floor()
                )
            }
        } else if !self.project_has_disk_backing {
            "Not saved to disk
save (ctrl-s)"
                .to_owned()
        } else {
            "save (ctrl-s)".to_owned()
        };

        // Column 1: Zoidium inline project name input (always visible down to narrow widths)
        let name_edit_id = Id::unique("zoidium_toolbar_project_name");
        if !self.project_name_editing {
            let trimmed = session.document().project_name.trim();
            self.project_name_buf = if trimmed.is_empty() {
                "project".to_owned()
            } else {
                session.document().project_name.clone()
            };
        }

        let mut cursor_x = if show_name_col {
            let max_name_w = if compact { 112.0_f32 } else { 280.0_f32 };
            let name_w = avail_for_name.min(max_name_w).round();
            let name_h = 29.0_f32.min((inner.height() - 6.0).max(20.0)).round();
            let name_y = (inner.top() + (inner.height() - name_h) * 0.5).round();
            let name_rect = snap_rect(Rect::from_min_size(
                Pos2::new((inner.left() + edge_pad).round(), name_y),
                Vec2::new(name_w, name_h),
            ));
            let name_focused = ui.memory(|m| m.has_focus(name_edit_id));
            // Always paint BG_INPUT (#202020) fill & crisp 1px BORDER_CONTROL (#1b1b1b) border even when unfocused
            ui.painter()
                .rect_filled(name_rect, CornerRadius::ZERO, BG_INPUT);
            paint_panel_border(
                ui.painter(),
                name_rect,
                if name_focused {
                    theme.accent()
                } else {
                    BORDER_CONTROL
                },
            );
            let (esc_pressed, enter_pressed) =
                ui.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter)));
            let edit_rect = Rect::from_min_max(
                Pos2::new(name_rect.left() + 6.0, name_rect.top() + 3.0),
                Pos2::new(
                    (name_rect.right() - 4.0).max(name_rect.left() + 7.0),
                    (name_rect.bottom() - 2.0).max(name_rect.top() + 5.0),
                ),
            );
            let resp = ui
                .scope_builder(
                    UiBuilder::new()
                        .max_rect(edit_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.spacing_mut().interact_size.y = 0.0;
                        ui.add(
                            TextEdit::singleline(&mut self.project_name_buf)
                                .id(name_edit_id)
                                .frame(Frame::NONE)
                                .font(theme.font(if compact { FONT_SMALL } else { FONT_BODY }))
                                .text_color(theme.value())
                                .desired_width((name_w - 10.0).max(20.0)),
                        )
                    },
                )
                .inner;
            if resp.gained_focus() {
                self.project_name_editing = true;
                self.focused_panel = PanelFocus::Toolbar;
                self.panels.floating_windows.clear_focus();
            }
            if self.project_name_editing && esc_pressed {
                let fallback = session.document().project_name.trim();
                self.project_name_buf = if fallback.is_empty() {
                    "project".to_owned()
                } else {
                    session.document().project_name.clone()
                };
                self.project_name_editing = false;
                ui.memory_mut(|m| m.surrender_focus(name_edit_id));
            } else if self.project_name_editing
                && (resp.lost_focus() || (resp.has_focus() && enter_pressed))
            {
                let trimmed = self.project_name_buf.trim().to_owned();
                if !trimmed.is_empty() && trimmed != session.document().project_name {
                    let _ = session.execute(Command::SetProjectName { name: trimmed });
                } else {
                    let fallback = session.document().project_name.trim();
                    self.project_name_buf = if fallback.is_empty() {
                        "project".to_owned()
                    } else {
                        session.document().project_name.clone()
                    };
                }
                self.project_name_editing = false;
                ui.memory_mut(|m| m.surrender_focus(name_edit_id));
            } else if resp.has_focus() {
                self.project_name_editing = true;
            }
            (name_rect.right() + name_gap).round()
        } else {
            (inner.center().x - buttons_total_w * 0.5)
                .max(inner.left() + 2.0)
                .round()
        };

        // Column 2: New, Load, Save [dirty dot], divider gap, Undo, Redo
        let btn_y = (inner.top() + (inner.height() - btn_sz) * 0.5).round();
        let disabled_icon_tint = Color32::from_rgb(0x52, 0x52, 0x52);

        let toolbar_btn = |cursor_x: &mut f32,
                           icon: Cm3Icon,
                           tip: &str,
                           enabled: bool,
                           dirty_dot: bool,
                           advance_gap: f32|
         -> bool {
            let b_rect = snap_rect(Rect::from_min_size(
                Pos2::new(cursor_x.round(), btn_y),
                Vec2::splat(btn_sz),
            ));
            *cursor_x += btn_sz + advance_gap;
            let sense = if enabled {
                Sense::click()
            } else {
                Sense::hover()
            };
            let mut resp = ui
                .interact(b_rect, Id::unique(("ftb", tip)), sense)
                .on_hover_text(tip);
            if enabled {
                resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            }
            if enabled && resp.hovered() && !resp.has_focus() {
                ui.painter().rect_filled(
                    b_rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 10),
                );
            }
            // 2px theme.accent() border ONLY on keyboard/active focus (not passive hover)
            if enabled && resp.has_focus() {
                ui.painter().rect_stroke(
                    b_rect,
                    CornerRadius::ZERO,
                    Stroke::new(2.0, theme.accent()),
                    StrokeKind::Inside,
                );
            }
            let icon_rect = Rect::from_center_size(b_rect.center(), Vec2::splat(icon_sz));
            let tint = if enabled {
                TOOLBAR_ICON_INACTIVE
            } else {
                disabled_icon_tint
            };
            paint_cm3_icon(ui.painter(), icon_rect, icon, tint);

            // Zoidium 8px save reminder dot at top-right of Save (radius 4px, center right-7.5, top+6.5)
            if dirty_dot {
                let dot_center = Pos2::new(b_rect.right() - 7.5, b_rect.top() + 6.5);
                let dot_color = if save_overdue {
                    theme.accent()
                } else {
                    TEXT_MUTED
                };
                ui.painter().circle_filled(dot_center, 4.0, dot_color);
            }
            enabled && resp.clicked()
        };

        if toolbar_btn(
            &mut cursor_x,
            Cm3Icon::New,
            "new (ctrl-m)",
            true,
            false,
            btn_gap,
        ) {
            actions.push(UiAction::NewProject);
        }
        if toolbar_btn(
            &mut cursor_x,
            Cm3Icon::Load,
            "open (ctrl-o)",
            true,
            false,
            btn_gap,
        ) {
            actions.push(UiAction::OpenProject);
        }
        if toolbar_btn(
            &mut cursor_x,
            Cm3Icon::Save,
            &save_tooltip,
            true,
            unsaved_to_disk,
            sep_w,
        ) {
            let include_assets = !ui.input(|i| i.modifiers.shift);
            actions.push(UiAction::SaveProject { include_assets });
        }
        if toolbar_btn(
            &mut cursor_x,
            Cm3Icon::Undo,
            "undo (ctrl-z)",
            session.history.can_undo(),
            false,
            btn_gap,
        ) {
            let _ = session.execute(Command::Undo);
        }
        if toolbar_btn(
            &mut cursor_x,
            Cm3Icon::Redo,
            "redo (ctrl-y)",
            session.history.can_redo(),
            false,
            0.0,
        ) {
            let _ = session.execute(Command::Redo);
        }

        let border = if focused {
            theme.accent()
        } else {
            BORDER_PANEL
        };
        paint_panel_border(ui.painter(), rect, border);
    }

    /// One sidebar: the 60px Elevator rail (left edge for the left sidebar, right edge for the
    /// right sidebar; the expanded drawer overlays the inspector) and the active tab's panel.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn show_sidebar_pane(
        &mut self,
        ui: &mut Ui,
        side: SidebarSide,
        rect: Rect,
        viewport_rect: Rect,
        session: &mut Session,
        theme: &mut Cm3Theme,
        panel_actions: &mut Vec<PanelAction>,
    ) {
        let rect = snap_rect(rect);
        let viewport_rect = snap_rect(viewport_rect);
        let assets_enabled = session.plugins.is_enabled("asset-manager");
        let si = side.index();
        let mirrored = side == SidebarSide::Right;
        let active_tab = self.bars[si].active_tab;

        // Animate rail width: 200ms expand, 50ms collapse (Spec 01 §1.4 & §7)
        let max_rail_w = 300.0_f32.min(viewport_rect.width().max(60.0)).round();
        {
            let dt = ui.input(|i| i.stable_dt).clamp(0.0, 0.1);
            let bar = &mut self.bars[si];
            let target_w = if bar.rail_expanded { max_rail_w } else { 60.0 };
            let duration = if bar.rail_expanded { 0.20 } else { 0.05 };
            let speed = 240.0 / duration;
            if (bar.rail_width_px - target_w).abs() > 0.5 {
                if bar.rail_width_px < target_w {
                    bar.rail_width_px = (bar.rail_width_px + speed * dt).min(target_w);
                } else {
                    bar.rail_width_px = (bar.rail_width_px - speed * dt).max(target_w);
                }
                ui.ctx().request_repaint();
            } else {
                bar.rail_width_px = target_w;
            }
        }

        // The inspector always sits flush beside the 60px rail so the expanded drawer overlays
        // it without reflowing.
        let rail_base_w = 60.0_f32.min(rect.width()).round();
        let (inspector_rect, rail_base_rect) = if mirrored {
            let rail_left = (rect.right() - rail_base_w).max(rect.left());
            (
                snap_rect(Rect::from_min_max(
                    rect.left_top(),
                    Pos2::new(rail_left, rect.bottom()),
                )),
                snap_rect(Rect::from_min_max(
                    Pos2::new(rail_left, rect.top()),
                    rect.right_bottom(),
                )),
            )
        } else {
            (
                snap_rect(Rect::from_min_max(
                    Pos2::new((rect.left() + rail_base_w).min(rect.right()), rect.top()),
                    rect.right_bottom(),
                )),
                snap_rect(Rect::from_min_size(
                    rect.left_top(),
                    Vec2::new(rail_base_w, rect.height()),
                )),
            )
        };

        let is_split_side_tab = match active_tab {
            SideTab::Objects => session
                .selection
                .clip_ids
                .first()
                .and_then(|id| {
                    session
                        .document()
                        .video_tracks
                        .iter()
                        .chain(session.document().audio_tracks.iter())
                        .flat_map(|t| t.clips.iter())
                        .find(|c| &c.id == id)
                })
                .is_some_and(|c| c.kind == "scene"),
            SideTab::Effects => session.selection.clip_ids.first().is_some_and(|id| {
                session
                    .document()
                    .video_tracks
                    .iter()
                    .chain(session.document().audio_tracks.iter())
                    .flat_map(|t| t.clips.iter())
                    .any(|c| &c.id == id)
            }),
            _ => false,
        };

        if Self::clicked_in_pane(ui, inspector_rect) {
            self.focused_panel = PanelFocus::SideInspector;
            self.focused_side = side;
            self.panels.floating_windows.clear_focus();
            if is_split_side_tab {
                let split_state = match active_tab {
                    SideTab::Objects => self.panels.objects_split,
                    _ => self.panels.effects_split,
                };
                let (_top_r, _sp_r, bot_r) = split_state.compute_rects(inspector_rect);
                if let Some(pos) = ui.ctx().input(|i| i.pointer.interact_pos()) {
                    self.split_inspector_focus_bottom = bot_r.contains(pos);
                }
            }
        }
        let side_focused =
            self.focused_panel == PanelFocus::SideInspector && self.focused_side == side;

        ui.painter()
            .rect_filled(inspector_rect, CornerRadius::ZERO, BG_PANEL);

        // Objects & Effects split-pane tabs own their own sibling 1px panel borders & edge-to-edge 3px splitter.
        let inspector_inner = if is_split_side_tab {
            inspector_rect
        } else {
            snap_rect(inspector_rect.shrink(1.0))
        };
        ui.scope_builder(
            UiBuilder::new()
                .max_rect(inspector_inner)
                .id_salt(if mirrored {
                    "side_inspector_content_right"
                } else {
                    "side_inspector_content"
                }),
            |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(inspector_inner));
                show_side_panel_content(
                    ui,
                    active_tab,
                    inspector_inner,
                    viewport_rect,
                    session,
                    theme,
                    &mut self.panels,
                    panel_actions,
                );
            },
        );

        if is_split_side_tab {
            if side_focused {
                let split_state = match active_tab {
                    SideTab::Objects => self.panels.objects_split,
                    _ => self.panels.effects_split,
                };
                let (top_r, _sp_r, bot_r) = split_state.compute_rects(inspector_rect);
                let focused_sub_rect = if self.split_inspector_focus_bottom {
                    bot_r
                } else {
                    top_r
                };
                paint_panel_border(ui.painter(), focused_sub_rect, theme.accent());
            }
        } else {
            let insp_border = if side_focused {
                theme.accent()
            } else {
                BORDER_PANEL
            };
            paint_panel_border(ui.painter(), inspector_rect, insp_border);
        }

        // Render Elevator Rail: overlay Area when expanded/animating, inline 60px strip when collapsed.
        if self.bars[si].rail_width_px > 60.5 {
            ui.painter()
                .rect_filled(rail_base_rect, CornerRadius::ZERO, VOID_BLACK);

            let drawer_w = self.bars[si].rail_width_px.min(max_rail_w).round();
            let drawer_rect = snap_rect(if mirrored {
                Rect::from_min_max(
                    Pos2::new(rect.right() - drawer_w, rect.top()),
                    rect.right_bottom(),
                )
            } else {
                Rect::from_min_size(rect.left_top(), Vec2::new(drawer_w, rect.height()))
            });

            // Collapse expanded drawer on clicks outside rail or Escape (but not while a tab
            // context menu is open, so its items stay clickable).
            if self.bars[si].rail_expanded && !egui::Popup::is_any_open(ui.ctx()) {
                let wants_kb = ui.ctx().egui_wants_keyboard_input();
                let should_collapse = ui.ctx().input(|i| {
                    (i.pointer.primary_pressed()
                        && i.pointer
                            .interact_pos()
                            .is_some_and(|p| !drawer_rect.contains(p)))
                        || (!wants_kb && i.key_pressed(Key::Escape))
                });
                if should_collapse {
                    self.bars[si].rail_expanded = false;
                }
            }

            Area::new(Id::unique("cm3_elevator_drawer_overlay").with(si))
                .order(Order::Foreground)
                .fixed_pos(drawer_rect.left_top())
                .interactable(true)
                .show(ui.ctx(), |ui| {
                    // Drawer overlay shadow: 5px 0 10px rgba(0,0,0,0.5), cast toward the inspector.
                    for (dx, alpha) in [(2.0, 95), (6.0, 55), (10.0, 22)] {
                        let sh = if mirrored {
                            Rect::from_min_size(
                                Pos2::new(drawer_rect.left() - dx, drawer_rect.top()),
                                Vec2::new(dx, drawer_rect.height()),
                            )
                        } else {
                            Rect::from_min_size(
                                Pos2::new(drawer_rect.right(), drawer_rect.top()),
                                Vec2::new(dx, drawer_rect.height()),
                            )
                        };
                        ui.painter().rect_filled(
                            sh,
                            CornerRadius::ZERO,
                            Color32::from_black_alpha(alpha),
                        );
                    }
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(drawer_rect)
                            .id_salt(("cm3_elevator_drawer_content", si)),
                        |ui| {
                            ui.set_clip_rect(drawer_rect);
                            self.show_elevator_rail(ui, side, drawer_rect, assets_enabled, theme);
                        },
                    );
                });
        } else {
            self.show_elevator_rail(ui, side, rail_base_rect, assets_enabled, theme);
        }
    }

    /// Computes the ordered sidebar tabs visible for the current plugin state (hiding `Assets`
    /// when `asset-manager` is disabled, e.g. in Core Mode).
    #[must_use]
    #[cfg(test)]
    pub fn visible_side_tabs(assets_enabled: bool) -> Vec<SideTab> {
        SideTab::ALL
            .iter()
            .copied()
            .filter(|tab| assets_enabled || *tab != SideTab::Assets)
            .collect()
    }
}
