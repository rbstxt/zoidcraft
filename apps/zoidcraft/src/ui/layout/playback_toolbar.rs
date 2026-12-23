use super::*;

impl Cm3Workspace {
    pub(super) fn show_playback_toolbar(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        session: &mut Session,
        theme: &Cm3Theme,
        actions: &mut Vec<UiAction>,
    ) {
        let rect = snap_rect(rect);
        let focused = self.focused_panel == PanelFocus::PlaybackToolbar;
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, BG_TOOLBAR);

        if Self::clicked_in_pane(ui, rect) {
            self.focused_panel = PanelFocus::PlaybackToolbar;
            self.panels.floating_windows.clear_focus();
        }

        let inner = snap_rect(rect.shrink(1.0));
        let player_plus = session.plugins.is_enabled("player-plus");
        let motion_path = session.plugins.is_enabled("motion-path");
        let scene_selected = selected_clip_is_scene3d(session);
        let editing_camera_active = session
            .selection
            .is_editing_camera_active(&session.playback, scene_selected);

        // Responsive pitch so all 3 groups (including Loop, Graph, Speed/Pause, Quality)
        // fit cleanly with zero clipping across wide, 900×600, 800×540, and 420px min-width layouts.
        let paused_cache_key = (
            theme.font_scale.to_bits(),
            theme.editor_font,
            ui.pixels_per_point().to_bits(),
        );
        let (paused_label_w_small, paused_label_w_compact) = if let Some((key, small_w, compact_w)) =
            self.cached_paused_label_widths
            && key == paused_cache_key
        {
            (small_w, compact_w)
        } else {
            let small_w = ui
                .painter()
                .layout_no_wrap("Paused".to_owned(), theme.font(FONT_SMALL), theme.value())
                .size()
                .x;
            let compact_w = ui
                .painter()
                .layout_no_wrap("Paused".to_owned(), theme.font(FONT_COMPACT), theme.value())
                .size()
                .x;
            self.cached_paused_label_widths = Some((paused_cache_key, small_w, compact_w));
            (small_w, compact_w)
        };
        let m = Self::compute_playback_toolbar_metrics(
            inner.width(),
            paused_label_w_small,
            paused_label_w_compact,
        );
        let btn_size = m.btn_size;
        let btn_gap = m.btn_gap;
        let pill_gap = m.pill_gap;
        let btn_step = btn_size + btn_gap;
        let icon_size = m.icon_size;
        let edge_pad = m.edge_pad;
        let right_pad = m.right_pad;
        let group_gap = m.group_gap;
        let speed_dd_w = m.speed_dd_w;
        let q_w = m.q_w;
        let by = (inner.top() + (inner.height() - btn_size) * 0.5).floor();
        let disabled_tint = Color32::from_rgb(0x52, 0x52, 0x52);

        #[derive(Clone, Copy)]
        enum PbIcon {
            Std(Cm3Icon),
            ShapePen,
            BezierPen,
            DrawPencil,
            MotionPath,
        }

        let pb_icon_btn_resp = |cx: &mut f32,
                                icon: PbIcon,
                                id_key: &str,
                                tip: &str,
                                tint: Color32,
                                accent_border: bool,
                                enabled: bool|
         -> egui::Response {
            let b_rect = snap_rect(Rect::from_min_size(
                Pos2::new(cx.round(), by),
                Vec2::splat(btn_size),
            ));
            *cx += btn_step;
            let sense = if enabled {
                Sense::click()
            } else {
                Sense::hover()
            };
            let mut resp = ui
                .interact(b_rect, Id::unique(("pbtb", id_key)), sense)
                .on_hover_text(tip);
            if enabled {
                resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            }
            if enabled && resp.hovered() && !resp.has_focus() && !accent_border {
                ui.painter().rect_filled(
                    b_rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 10),
                );
            }
            // 2px theme.accent() border ONLY on focus or active open state (never passive hover)
            if enabled && (resp.has_focus() || accent_border) {
                ui.painter().rect_stroke(
                    b_rect,
                    CornerRadius::ZERO,
                    Stroke::new(2.0, theme.accent()),
                    StrokeKind::Inside,
                );
            }
            let ic = Rect::from_center_size(b_rect.center(), Vec2::splat(icon_size));
            match icon {
                PbIcon::Std(icon) => paint_cm3_icon(ui.painter(), ic, icon, tint),
                PbIcon::ShapePen => paint_shape_pen_icon(ui.painter(), ic, tint),
                PbIcon::BezierPen => paint_bezier_pen_icon(ui.painter(), ic, tint),
                PbIcon::DrawPencil => paint_draw_pencil_icon(ui.painter(), ic, tint),
                PbIcon::MotionPath => paint_motion_path_icon(ui.painter(), ic, tint),
            }
            resp
        };

        let pb_icon_btn_enabled = |cx: &mut f32,
                                   icon: PbIcon,
                                   id_key: &str,
                                   tip: &str,
                                   tint: Color32,
                                   accent_border: bool,
                                   enabled: bool|
         -> bool {
            let resp = pb_icon_btn_resp(cx, icon, id_key, tip, tint, accent_border, enabled);
            enabled && resp.clicked()
        };

        let pb_icon_btn =
            |cx: &mut f32, icon: PbIcon, tip: &str, tint: Color32, accent_border: bool| -> bool {
                pb_icon_btn_enabled(cx, icon, tip, tip, tint, accent_border, true)
            };

        // --- LEFT group ---
        let mut left_x = (inner.left() + edge_pad).round();
        if player_plus {
            if pb_icon_btn(
                &mut left_x,
                PbIcon::Std(Cm3Icon::Pause),
                "Player+: pause viewport drawing",
                if self.player_plus.drawing_paused {
                    TOGGLE_ACTIVE
                } else {
                    TEXT_MUTED
                },
                false,
            ) {
                self.player_plus.drawing_paused = !self.player_plus.drawing_paused;
            }
            if pb_icon_btn(
                &mut left_x,
                PbIcon::Std(Cm3Icon::Reset),
                "Player+: render single frame",
                TEXT_MUTED,
                false,
            ) {
                self.player_plus.single_render_requested = true;
                actions.push(UiAction::SingleFrameRender);
            }
            let checker_enabled = !editing_camera_active;
            if pb_icon_btn_enabled(
                &mut left_x,
                PbIcon::Std(Cm3Icon::TransparencyGrid),
                "transparency_grid",
                if checker_enabled {
                    "Player+: toggle transparency grid"
                } else {
                    "Checkerboard applies in Preview mode (exit Editing Camera)"
                },
                if !checker_enabled {
                    disabled_tint
                } else if self.transparency_grid {
                    theme.value()
                } else {
                    TEXT_MUTED
                },
                checker_enabled && self.transparency_grid,
                checker_enabled,
            ) {
                self.transparency_grid = !self.transparency_grid;
            }
        }
        if pb_icon_btn(
            &mut left_x,
            PbIcon::Std(Cm3Icon::Camera),
            "editing camera (c)",
            if editing_camera_active {
                TOGGLE_ACTIVE
            } else {
                TOOLBAR_ICON_INACTIVE
            },
            false,
        ) {
            let _ = toggle_editing_camera_synced(session);
        }
        if pb_icon_btn(
            &mut left_x,
            PbIcon::Std(Cm3Icon::Transform),
            "2D layer transform controls (t)",
            if session.playback.transform_controls_2d {
                TOGGLE_ACTIVE
            } else {
                TOOLBAR_ICON_INACTIVE
            },
            false,
        ) {
            session.playback.toggle_transform_controls_2d();
        }
        if pb_icon_btn(
            &mut left_x,
            PbIcon::ShapePen,
            "pen tool (p) — click to add/delete points on existing paths, or draw mask/shape",
            if self.viewport_draw_tool == Some(0) {
                TOGGLE_ACTIVE
            } else {
                TOOLBAR_ICON_INACTIVE
            },
            false,
        ) {
            self.viewport_draw_tool = if self.viewport_draw_tool == Some(0) {
                None
            } else {
                Some(0)
            };
        }
        if pb_icon_btn(
            &mut left_x,
            PbIcon::BezierPen,
            "bezier path edit tool",
            if self.viewport_draw_tool == Some(1) {
                TOGGLE_ACTIVE
            } else {
                TOOLBAR_ICON_INACTIVE
            },
            false,
        ) {
            self.viewport_draw_tool = if self.viewport_draw_tool == Some(1) {
                None
            } else {
                Some(1)
            };
        }
        let shape_resp = pb_icon_btn_resp(
            &mut left_x,
            PbIcon::DrawPencil,
            "shape_draw_tool",
            "shape & freehand tool — draws mask on selected layer or Shape+ shape (double-click for full layer)",
            if self.viewport_draw_tool == Some(2) {
                TOGGLE_ACTIVE
            } else {
                TOOLBAR_ICON_INACTIVE
            },
            false,
            true,
        );
        if shape_resp.double_clicked() {
            self.viewport_draw_tool = Some(2);
            actions.push(UiAction::CreateFullLayerShapeOrMask);
        } else if shape_resp.clicked() {
            self.viewport_draw_tool = if self.viewport_draw_tool == Some(2) {
                None
            } else {
                Some(2)
            };
        }
        if motion_path
            && pb_icon_btn(
                &mut left_x,
                PbIcon::MotionPath,
                "motion paths overlay",
                if self.motion_path_visible {
                    TOGGLE_ACTIVE
                } else {
                    TOOLBAR_ICON_INACTIVE
                },
                false,
            )
        {
            self.motion_path_visible = !self.motion_path_visible;
        }
        let left_end = (left_x - btn_gap).max(inner.left());

        // Precompute RIGHT group fixed width so CENTER clamps without ever pushing RIGHT off-screen,
        // and so Loop/Graph NEVER jump horizontally when toggling play/pause or cycling quality.
        let right_edge = (inner.right() - right_pad).round();
        let base_right_w = btn_size + btn_gap + btn_size; // Loop + Graph
        let pp_extra_w = pill_gap + speed_dd_w + pill_gap + q_w;
        let transport_w = 5.0 * btn_size + 4.0 * btn_gap;
        let max_right_avail =
            (right_edge - (left_end + group_gap + transport_w + group_gap)).max(0.0);
        let show_pp_right = player_plus && max_right_avail >= base_right_w + pp_extra_w;
        let right_w = if show_pp_right {
            base_right_w + pp_extra_w
        } else {
            base_right_w
        };

        // --- CENTER group (horizontally centered on inner.center().x, clamped between LEFT & RIGHT) ---
        let min_center_x = (left_end + group_gap).round();
        let max_center_x = (right_edge - right_w - group_gap - transport_w)
            .round()
            .max(min_center_x);
        let mut center_x = (inner.center().x - transport_w * 0.5)
            .round()
            .clamp(min_center_x, max_center_x);
        if pb_icon_btn(
            &mut center_x,
            PbIcon::Std(Cm3Icon::Start),
            "jump to start (Home)",
            TOOLBAR_ICON_INACTIVE,
            false,
        ) {
            let _ = session.execute(Command::SetFrame { frame: 0.0 });
        }
        if pb_icon_btn(
            &mut center_x,
            PbIcon::Std(Cm3Icon::PrevFrame),
            "previous frame (Left)",
            TOOLBAR_ICON_INACTIVE,
            false,
        ) {
            let _ = session.execute(Command::StepFrame { delta: -1.0 });
        }
        let playing = session.playback.is_playing();
        if pb_icon_btn(
            &mut center_x,
            PbIcon::Std(if playing {
                Cm3Icon::Pause
            } else {
                Cm3Icon::Play
            }),
            if playing {
                "pause (Space)"
            } else {
                "play (Space)"
            },
            if playing {
                TOGGLE_ACTIVE
            } else {
                TOOLBAR_ICON_INACTIVE
            },
            false,
        ) {
            let _ = session.execute(Command::TogglePlay);
        }
        if pb_icon_btn(
            &mut center_x,
            PbIcon::Std(Cm3Icon::NextFrame),
            "next frame (Right)",
            TOOLBAR_ICON_INACTIVE,
            false,
        ) {
            let _ = session.execute(Command::StepFrame { delta: 1.0 });
        }
        if pb_icon_btn(
            &mut center_x,
            PbIcon::Std(Cm3Icon::End),
            "jump to end (End)",
            TOOLBAR_ICON_INACTIVE,
            false,
        ) {
            let end_f = (session.document().sequence_length - 1.0).max(0.0);
            let _ = session.execute(Command::SetFrame { frame: end_f });
        }
        let transport_end = center_x - btn_gap;

        // --- RIGHT group (fixed-width Speed/Pause pill + fixed-width Quality -> zero layout jump) ---
        let mut rx = (right_edge - right_w)
            .round()
            .max(transport_end + group_gap);

        if rx + btn_size <= right_edge + 0.5
            && pb_icon_btn(
                &mut rx,
                PbIcon::Std(Cm3Icon::Loop),
                "loop playback (Ctrl+L)",
                if session.playback.looping {
                    TOGGLE_ACTIVE
                } else {
                    TOOLBAR_ICON_INACTIVE
                },
                false,
            )
        {
            let _ = session.execute(Command::ToggleLoop);
        }
        if rx + btn_size <= right_edge + 0.5
            && pb_icon_btn(
                &mut rx,
                PbIcon::Std(Cm3Icon::Graph),
                "graph editor (Ctrl+G)",
                TEXT_PRIMARY,
                self.graph_open,
            )
        {
            self.graph_open = !self.graph_open;
            actions.push(UiAction::OpenGraphEditor);
        }

        if show_pp_right {
            let ctrl_h = (btn_size - 2.0).clamp(19.0, 27.0);
            let ctrl_y = (inner.top() + (inner.height() - ctrl_h) * 0.5).floor();
            let q_label = if m.compact_quality_labels {
                self.player_plus.preview_quality.compact_label()
            } else {
                self.player_plus.preview_quality.label()
            };

            // Align gap between Graph button and Speed/Pause pill when btn_gap < pill_gap.
            rx += (pill_gap - btn_gap).max(0.0);

            // Always-visible fixed-width Speed / Render-Pause pill (both playing and paused)
            let speed_rect = snap_rect(Rect::from_min_size(
                Pos2::new(rx.round(), ctrl_y),
                Vec2::new(speed_dd_w, ctrl_h),
            ));
            rx += speed_dd_w + pill_gap;
            let pill_label = if self.player_plus.drawing_paused {
                "Held".to_owned()
            } else if !playing {
                "Paused".to_owned()
            } else {
                let s = session.playback.speed;
                if (s - s.round()).abs() < 1e-3 || ((s * 10.0) - (s * 10.0).round()).abs() < 1e-3 {
                    format!("{s:.1}x")
                } else {
                    format!("{s:.2}x")
                }
            };
            let p_resp = ui
                .interact(
                    speed_rect,
                    Id::unique("pp_speed_pause_dropdown"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Player+: playback speed presets & render pause");
            let bg = if self.player_plus.drawing_paused {
                TOGGLE_ACTIVE
            } else {
                BG_INPUT
            };
            let fg = if self.player_plus.drawing_paused {
                TEXT_BRIGHT
            } else {
                theme.value()
            };
            ui.painter().rect_filled(speed_rect, CornerRadius::ZERO, bg);
            if p_resp.hovered() && !p_resp.has_focus() && !self.player_plus.drawing_paused {
                ui.painter().rect_filled(
                    speed_rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 10),
                );
            }
            paint_panel_border(
                ui.painter(),
                speed_rect,
                if self.speed_menu_open || p_resp.has_focus() {
                    theme.accent()
                } else {
                    BORDER_CONTROL
                },
            );
            let pill_text_clip = Rect::from_min_max(
                speed_rect.left_top(),
                Pos2::new(
                    (speed_rect.right() - m.pill_chevron_reserve).max(speed_rect.left()),
                    speed_rect.bottom(),
                ),
            );
            ui.painter().with_clip_rect(pill_text_clip).text(
                Pos2::new(speed_rect.left() + m.pill_left_inset, speed_rect.center().y),
                Align2::LEFT_CENTER,
                &pill_label,
                theme.font(m.pill_font),
                fg,
            );
            let chevron_rect = Rect::from_center_size(
                Pos2::new(
                    speed_rect.right() - m.chevron_right_inset,
                    speed_rect.center().y - 0.5,
                ),
                Vec2::splat(m.chevron_size),
            );
            paint_cm3_icon(ui.painter(), chevron_rect, Cm3Icon::ChevronDown, fg);
            if p_resp.clicked() {
                self.speed_menu_open = !self.speed_menu_open;
                if !self.speed_menu_open {
                    ui.memory_mut(|m| m.surrender_focus(p_resp.id));
                }
            }

            if self.speed_menu_open {
                let presets: [f64; 5] = [0.25, 0.5, 1.0, 1.5, 2.0];
                let row_h = 24.0_f32;
                let sep_h = 5.0_f32;
                let popup_w = 136.0_f32;
                let popup_h = (presets.len() + 1) as f32 * row_h + sep_h + 4.0;
                let screen_rect = ui.ctx().input(|i| i.viewport_rect());
                let mut popup_x = speed_rect.left().round();
                if popup_x + popup_w > screen_rect.right() - 4.0 {
                    popup_x = (screen_rect.right() - popup_w - 4.0).max(screen_rect.left() + 4.0);
                }
                let mut popup_y = speed_rect.top().round() - popup_h - 2.0;
                if popup_y < screen_rect.top() + 4.0 {
                    popup_y = (speed_rect.bottom().round() + 2.0)
                        .min((screen_rect.bottom() - popup_h - 4.0).max(screen_rect.top() + 4.0));
                }
                let mut close_menu = ui.input(|i| i.key_pressed(Key::Escape));
                let area_resp = Area::new(Id::unique("pp_speed_menu_popup"))
                    .order(Order::Foreground)
                    .fixed_pos(Pos2::new(popup_x, popup_y))
                    .interactable(true)
                    .show(ui.ctx(), |ui| {
                        let inner_w = popup_w - 4.0;
                        let frame_resp = Frame::NONE
                            .fill(BG_INPUT)
                            .inner_margin(egui::Margin::same(2))
                            .show(ui, |ui| {
                                ui.set_min_width(inner_w);
                                ui.set_max_width(inner_w);
                                ui.spacing_mut().item_spacing = Vec2::ZERO;
                                let menu_active_bg = theme.menu_active();
                                let menu_active_fg = theme.contrast_fg(menu_active_bg);
                                for &spd in &presets {
                                    let (r_rect, r_resp) = ui.allocate_exact_size(
                                        Vec2::new(inner_w, row_h),
                                        Sense::click(),
                                    );
                                    let is_cur =
                                        playing && (session.playback.speed - spd).abs() < 1e-3;
                                    if r_resp.hovered() {
                                        ui.painter().rect_filled(
                                            r_rect,
                                            CornerRadius::ZERO,
                                            menu_active_bg,
                                        );
                                    } else if is_cur {
                                        ui.painter().rect_filled(
                                            r_rect,
                                            CornerRadius::ZERO,
                                            BG_DROPDOWN_HOVER,
                                        );
                                    }
                                    let label = if (spd - spd.round()).abs() < 1e-3
                                        || ((spd * 10.0) - (spd * 10.0).round()).abs() < 1e-3
                                    {
                                        format!("{spd:.1}x")
                                    } else {
                                        format!("{spd:.2}x")
                                    };
                                    ui.painter().text(
                                        Pos2::new(r_rect.left() + 8.0, r_rect.center().y),
                                        Align2::LEFT_CENTER,
                                        label,
                                        theme.font(FONT_SMALL),
                                        if r_resp.hovered() {
                                            menu_active_fg
                                        } else if is_cur {
                                            TEXT_BRIGHT
                                        } else {
                                            TEXT_PRIMARY
                                        },
                                    );
                                    if r_resp.clicked() {
                                        let _ = session.execute(Command::SetSpeed { speed: spd });
                                        close_menu = true;
                                    }
                                }

                                // Separator line
                                let (sep_rect, _) = ui
                                    .allocate_exact_size(Vec2::new(inner_w, sep_h), Sense::hover());
                                let sy = sep_rect.center().y.round();
                                ui.painter().rect_filled(
                                    Rect::from_min_max(
                                        Pos2::new(sep_rect.left() + 4.0, sy),
                                        Pos2::new(sep_rect.right() - 4.0, sy + 1.0),
                                    ),
                                    CornerRadius::ZERO,
                                    BORDER_PANEL,
                                );

                                // Pause Render toggle
                                let (pr_rect, pr_resp) = ui
                                    .allocate_exact_size(Vec2::new(inner_w, row_h), Sense::click());
                                if pr_resp.hovered() {
                                    ui.painter().rect_filled(
                                        pr_rect,
                                        CornerRadius::ZERO,
                                        menu_active_bg,
                                    );
                                } else if self.player_plus.drawing_paused {
                                    ui.painter().rect_filled(
                                        pr_rect,
                                        CornerRadius::ZERO,
                                        BG_DROPDOWN_HOVER,
                                    );
                                }
                                let pr_label = if self.player_plus.drawing_paused {
                                    "✓ Pause Render"
                                } else {
                                    "Pause Render"
                                };
                                ui.painter().text(
                                    Pos2::new(pr_rect.left() + 8.0, pr_rect.center().y),
                                    Align2::LEFT_CENTER,
                                    pr_label,
                                    theme.font(FONT_SMALL),
                                    if pr_resp.hovered() {
                                        menu_active_fg
                                    } else if self.player_plus.drawing_paused {
                                        TEXT_BRIGHT
                                    } else {
                                        TEXT_PRIMARY
                                    },
                                );
                                if pr_resp.clicked() {
                                    self.player_plus.drawing_paused =
                                        !self.player_plus.drawing_paused;
                                    close_menu = true;
                                }
                            });
                        paint_panel_border(ui.painter(), frame_resp.response.rect, theme.accent());
                    });

                let clicked_outside = ui.input(|i| {
                    i.pointer.primary_pressed()
                        && i.pointer.interact_pos().is_some_and(|p| {
                            !area_resp.response.rect.contains(p) && !speed_rect.contains(p)
                        })
                });
                if close_menu || clicked_outside {
                    self.speed_menu_open = false;
                    // Ensure closed speed dropdown never retains egui keyboard focus so
                    // Delete/Backspace and transport shortcuts continue firing immediately.
                    ui.memory_mut(|m| m.surrender_focus(p_resp.id));
                }
            } else if p_resp.has_focus() {
                ui.memory_mut(|m| m.surrender_focus(p_resp.id));
            }

            // Fixed-width quality text trigger ("Full" / "Half" / "Quarter" / "1/8")
            let q_rect = snap_rect(Rect::from_min_size(
                Pos2::new(rx.round(), ctrl_y),
                Vec2::new(q_w, ctrl_h),
            ));
            let q_resp = ui
                .interact(q_rect, Id::unique("pp_quality"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(
                    "Player+: Left-click to cycle quality · Right-click for adaptive/upscale options",
                );
            if q_resp.hovered() && !q_resp.has_focus() {
                ui.painter().rect_filled(
                    q_rect,
                    CornerRadius::ZERO,
                    Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 10),
                );
            }
            if q_resp.has_focus() {
                ui.painter().rect_stroke(
                    q_rect,
                    CornerRadius::ZERO,
                    Stroke::new(2.0, theme.accent()),
                    StrokeKind::Inside,
                );
            }
            ui.painter().text(
                Pos2::new(q_rect.center().x, q_rect.center().y - 0.5),
                Align2::CENTER_CENTER,
                q_label,
                theme.font(m.pill_font),
                theme.value(),
            );
            if q_resp.clicked() {
                let idx = PreviewQuality::ALL
                    .iter()
                    .position(|&q| q == self.player_plus.preview_quality)
                    .unwrap_or(0);
                self.player_plus.preview_quality =
                    PreviewQuality::ALL[(idx + 1) % PreviewQuality::ALL.len()];
                self.player_plus.adaptive_divisor = 1;
                ui.memory_mut(|m| m.surrender_focus(q_resp.id));
            }
            q_resp.context_menu(|ui| {
                ui.set_min_width(168.0);
                ui.label(egui::RichText::new("Preview Quality").strong());
                for q in PreviewQuality::ALL {
                    if ui
                        .selectable_label(self.player_plus.preview_quality == q, q.label())
                        .clicked()
                    {
                        self.player_plus.preview_quality = q;
                        self.player_plus.adaptive_divisor = 1;
                        ui.close();
                    }
                }
                ui.separator();
                if ui
                    .checkbox(&mut self.player_plus.adaptive_quality, "Adaptive quality")
                    .changed()
                    && !self.player_plus.adaptive_quality
                {
                    self.player_plus.adaptive_divisor = 1;
                }
                ui.checkbox(
                    &mut self.player_plus.sharp_upscale,
                    "Sharp upscale (Nearest)",
                );
                ui.checkbox(&mut self.player_plus.exact_effects, "Exact effects")
                    .on_hover_text(
                        "Evaluate effects at full sequence resolution (disables preview downsampling)",
                    );
                ui.checkbox(&mut self.player_plus.drop_frames, "Drop frames (realtime)")
                    .on_hover_text(
                        "Skip uncached frames to keep real-time playback speed instead of caching every frame",
                    );
            });
        } else {
            self.speed_menu_open = false;
        }

        let border = if focused {
            theme.accent()
        } else {
            BORDER_PANEL
        };
        paint_panel_border(ui.painter(), rect, border);
    }
}
