use super::*;

pub(crate) fn compute_viewport_hud_guard_rects(
    panel_rect: Rect,
    selected_scene_3d: bool,
    state: &ViewportState,
) -> Vec<Rect> {
    let mut rects = Vec::new();
    if panel_rect.width() < 180.0 || panel_rect.height() < 64.0 {
        return rects;
    }
    let margin = 8.0;
    let pill_h = 24.0;
    let left_w = if selected_scene_3d {
        360.0_f32
    } else if state.active_draw_tool == Some(2) {
        364.0_f32
    } else if state.active_draw_tool == Some(1) {
        190.0_f32
    } else if state.active_draw_tool == Some(0) {
        138.0_f32
    } else {
        84.0_f32
    }
    .min((panel_rect.width() - margin * 2.0).max(0.0));
    if left_w > 0.0 {
        rects.push(Rect::from_min_size(
            pos2(panel_rect.left() + margin, panel_rect.top() + margin),
            vec2(left_w, pill_h),
        ));
    }
    if state.show_fps_overlay && panel_rect.width() >= 280.0 {
        let fps_w = 128.0_f32;
        rects.push(Rect::from_min_size(
            pos2(
                panel_rect.right() - margin - fps_w,
                panel_rect.top() + margin,
            ),
            vec2(fps_w, pill_h),
        ));
    }
    rects
}

pub(crate) fn hud_pill_button_resp(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    id_salt: &str,
    label: &str,
    active: bool,
    tooltip: &str,
) -> egui::Response {
    let resp = ui
        .interact(rect, ui.scope_id().with(id_salt), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip);
    let bg = if active {
        Color32::from_rgb(0x3a, 0x55, 0x7a)
    } else if resp.hovered() {
        Color32::from_rgb(0x33, 0x33, 0x33)
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect.shrink(1.0), CornerRadius::same(2), bg);
    }
    let fg = if active {
        Color32::WHITE
    } else if resp.hovered() {
        Color32::from_rgb(0xe8, 0xe8, 0xe8)
    } else {
        Color32::from_rgb(0xb4, 0xb4, 0xb4)
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::monospace(10.5),
        fg,
    );
    resp
}

pub(crate) fn hud_pill_button(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    id_salt: &str,
    label: &str,
    active: bool,
    tooltip: &str,
) -> bool {
    hud_pill_button_resp(ui, painter, rect, id_salt, label, active, tooltip)
        .clicked_by(PointerButton::Primary)
}

pub(crate) fn paint_and_interact_guides_menu_button(
    ui: &mut Ui,
    painter: &egui::Painter,
    rect: Rect,
    id_salt: &str,
    popup_salt: &str,
    state: &mut ViewportState,
) {
    let any_active = state.show_safe_guides && state.safe_guides.any_enabled();
    let resp = ui
        .interact(rect, ui.scope_id().with(id_salt), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(
            "Safe Guides menu (Action Safe 90%, Title Safe 80%, Rule of Thirds, Center Crosshair)",
        );
    let bg = if any_active {
        Color32::from_rgb(0x3a, 0x55, 0x7a)
    } else if resp.hovered() {
        Color32::from_rgb(0x33, 0x33, 0x33)
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect.shrink(1.0), CornerRadius::same(2), bg);
    }
    let fg = if any_active {
        Color32::WHITE
    } else if resp.hovered() {
        Color32::from_rgb(0xe8, 0xe8, 0xe8)
    } else {
        Color32::from_rgb(0xb4, 0xb4, 0xb4)
    };
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        "Guides ▾",
        FontId::monospace(10.0),
        fg,
    );

    let popup_id = ui.make_persistent_id(popup_salt);
    // Do NOT manually call `Popup::toggle_id` — `Popup::menu(&resp)` already toggles on click.
    egui::Popup::menu(&resp)
        .id(popup_id)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(172.0);
            let mut changed = false;
            if ui
                .checkbox(&mut state.safe_guides.action_safe, "Action Safe (90%)")
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(&mut state.safe_guides.title_safe, "Title Safe (80%)")
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(&mut state.safe_guides.rule_of_thirds, "Rule of Thirds")
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(&mut state.safe_guides.center_crosshair, "Center Crosshair")
                .changed()
            {
                changed = true;
            }
            ui.separator();
            let toggle_all_label = if state.safe_guides.all_enabled() {
                "Hide All Guides"
            } else {
                "Toggle All"
            };
            if ui.button(toggle_all_label).clicked() {
                let next = !state.safe_guides.all_enabled();
                state.safe_guides.set_all(next);
                changed = true;
            }
            if changed {
                state.show_safe_guides = state.safe_guides.any_enabled();
            }
        });
}

pub(crate) fn paint_and_interact_viewport_hud(
    ui: &mut Ui,
    session: &mut Session,
    state: &mut ViewportState,
    panel_rect: Rect,
    selected_scene_3d: bool,
    action: &mut ViewportAction,
) {
    if panel_rect.width() < 180.0 || panel_rect.height() < 64.0 {
        return;
    }
    let margin = 8.0;
    let pill_h = 22.0;
    let painter = ui.painter().with_clip_rect(panel_rect);
    let pill_bg = Color32::from_rgba_unmultiplied(0x1b, 0x1b, 0x1b, 226);
    let pill_stroke = Stroke::new(1.0, Color32::from_rgb(0x42, 0x42, 0x42));
    let sep_stroke = Stroke::new(1.0, Color32::from_rgb(0x36, 0x36, 0x36));

    // Top-left floating pill.
    let mut x = panel_rect.left() + margin;
    let y = panel_rect.top() + margin;

    if selected_scene_3d {
        // W / E / R | World/Local | Camera Switcher | Guides ▾
        let scene_cameras: Vec<(String, String)> = active_scene_3d_clip(session)
            .map(|(clip, _, _)| {
                clip.objects_3d
                    .iter()
                    .filter(|o| is_camera_3d_kind(&o.kind))
                    .map(|o| {
                        let label = if o.name.trim().is_empty() {
                            "Camera".to_owned()
                        } else {
                            o.name.clone()
                        };
                        (o.id.clone(), label)
                    })
                    .collect()
            })
            .unwrap_or_default();

        // Clear stale active_camera_id if camera was deleted.
        if let Some(ref cid) = state.active_camera_id
            && !scene_cameras.iter().any(|(id, _)| id == cid)
        {
            state.active_camera_id = None;
        }

        let mode_w = 24.0;
        let space_w = 46.0;
        let cam_w = 114.0;
        let guides_w = 64.0;
        let total_w = mode_w * 3.0 + space_w + cam_w + guides_w + 4.0;
        let pill_rect = Rect::from_min_size(pos2(x, y), vec2(total_w, pill_h));
        painter.rect(
            pill_rect,
            CornerRadius::same(3),
            pill_bg,
            pill_stroke,
            StrokeKind::Inside,
        );

        if hud_pill_button(
            ui,
            &painter,
            Rect::from_min_size(pos2(x, y), vec2(mode_w, pill_h)),
            "vp_hud_gizmo_move",
            "W",
            state.gizmo_3d_mode == Gizmo3DMode::Translate,
            "Translate Gizmo (W)",
        ) {
            state.gizmo_3d_mode = Gizmo3DMode::Translate;
        }
        x += mode_w;
        if hud_pill_button(
            ui,
            &painter,
            Rect::from_min_size(pos2(x, y), vec2(mode_w, pill_h)),
            "vp_hud_gizmo_rot",
            "E",
            state.gizmo_3d_mode == Gizmo3DMode::Rotate,
            "Rotate Gizmo (E)",
        ) {
            state.gizmo_3d_mode = Gizmo3DMode::Rotate;
        }
        x += mode_w;
        if hud_pill_button(
            ui,
            &painter,
            Rect::from_min_size(pos2(x, y), vec2(mode_w, pill_h)),
            "vp_hud_gizmo_scale",
            "R",
            state.gizmo_3d_mode == Gizmo3DMode::Scale,
            "Scale Gizmo (R)",
        ) {
            state.gizmo_3d_mode = Gizmo3DMode::Scale;
        }
        x += mode_w;

        painter.line_segment(
            [pos2(x + 0.5, y + 3.0), pos2(x + 0.5, y + pill_h - 3.0)],
            sep_stroke,
        );
        x += 1.0;

        let space_label = match state.gizmo_3d_space {
            Gizmo3DSpace::World => "World",
            Gizmo3DSpace::Local => "Local",
        };
        if hud_pill_button(
            ui,
            &painter,
            Rect::from_min_size(pos2(x, y), vec2(space_w, pill_h)),
            "vp_hud_gizmo_space",
            space_label,
            state.gizmo_3d_space == Gizmo3DSpace::Local,
            "Toggle World / Local transform space",
        ) {
            state.gizmo_3d_space = match state.gizmo_3d_space {
                Gizmo3DSpace::World => Gizmo3DSpace::Local,
                Gizmo3DSpace::Local => Gizmo3DSpace::World,
            };
        }
        x += space_w;

        painter.line_segment(
            [pos2(x + 0.5, y + 3.0), pos2(x + 0.5, y + pill_h - 3.0)],
            sep_stroke,
        );
        x += 1.0;

        // Camera Switcher dropdown inside HUD strip.
        let cam_rect = Rect::from_min_size(pos2(x, y), vec2(cam_w, pill_h));
        let current_cam_label: String = if let Some(ref cid) = state.active_camera_id {
            scene_cameras
                .iter()
                .find(|(id, _)| id == cid)
                .map_or_else(|| "Scene Cam".to_owned(), |(_, name)| name.clone())
        } else if session.playback.editing_camera {
            "Editor Cam".to_owned()
        } else {
            "Active Cam".to_owned()
        };
        let cam_resp = ui
            .interact(
                cam_rect,
                ui.scope_id().with("vp_hud_cam_btn"),
                Sense::click(),
            )
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Switch viewport 3D camera");
        if cam_resp.hovered() {
            painter.rect_filled(
                cam_rect.shrink(1.0),
                CornerRadius::same(2),
                Color32::from_rgb(0x33, 0x33, 0x33),
            );
        }
        let short_label = if current_cam_label.chars().count() > 11 {
            let truncated: String = current_cam_label.chars().take(10).collect();
            format!("{truncated}… ▾")
        } else {
            format!("{current_cam_label} ▾")
        };
        painter.text(
            cam_rect.center(),
            Align2::CENTER_CENTER,
            short_label,
            FontId::monospace(10.0),
            Color32::from_rgb(0xd4, 0xd4, 0xd4),
        );
        // `Popup::menu(&cam_resp)` already toggles open/closed on primary click;
        // do NOT call `Popup::toggle_id` manually (which double-toggles in the same frame!).
        let popup_id = ui.make_persistent_id("vp_hud_cam_switcher_popup");
        egui::Popup::menu(&cam_resp).id(popup_id).show(|ui| {
            ui.set_min_width(150.0);
            let is_editor = session.playback.editing_camera && state.active_camera_id.is_none();
            if ui.selectable_label(is_editor, "Editor Camera").clicked() {
                session.playback.editing_camera = true;
                state.active_camera_id = None;
                action.camera_changed = true;
                ui.close();
            }
            let is_active_scene =
                !session.playback.editing_camera && state.active_camera_id.is_none();
            if ui
                .selectable_label(is_active_scene, "Active Scene Camera")
                .clicked()
            {
                session.playback.editing_camera = false;
                state.active_camera_id = None;
                action.camera_changed = true;
                ui.close();
            }
            if !scene_cameras.is_empty() {
                ui.separator();
                for (cid, cname) in &scene_cameras {
                    let selected = state.active_camera_id.as_deref() == Some(cid.as_str());
                    if ui.selectable_label(selected, cname).clicked() {
                        session.playback.editing_camera = false;
                        state.active_camera_id = Some(cid.clone());
                        action.camera_changed = true;
                        ui.close();
                    }
                }
            }
        });
        x += cam_w;

        painter.line_segment(
            [pos2(x + 0.5, y + 3.0), pos2(x + 0.5, y + pill_h - 3.0)],
            sep_stroke,
        );
        x += 1.0;

        paint_and_interact_guides_menu_button(
            ui,
            &painter,
            Rect::from_min_size(pos2(x, y), vec2(guides_w, pill_h)),
            "vp_hud_guides_3d",
            "vp_hud_guides_3d_popup",
            state,
        );
    } else {
        let guides_w = 64.0;
        let extra_w = if state.active_draw_tool == Some(2) {
            292.0
        } else if state.active_draw_tool == Some(1) {
            118.0
        } else if state.active_draw_tool == Some(0) {
            54.0
        } else {
            0.0
        };
        let total_w = guides_w + extra_w;
        let pill_rect = Rect::from_min_size(pos2(x, y), vec2(total_w, pill_h));
        painter.rect(
            pill_rect,
            CornerRadius::same(3),
            pill_bg,
            pill_stroke,
            StrokeKind::Inside,
        );
        paint_and_interact_guides_menu_button(
            ui,
            &painter,
            Rect::from_min_size(pos2(x, y), vec2(guides_w, pill_h)),
            "vp_hud_guides_2d",
            "vp_hud_guides_2d_popup",
            state,
        );
        x += guides_w;

        if state.active_draw_tool == Some(2) {
            painter.line_segment(
                [pos2(x + 0.5, y + 3.0), pos2(x + 0.5, y + pill_h - 3.0)],
                sep_stroke,
            );
            x += 1.0;
            let btn_w = 40.0;
            let shape_buttons = [
                (
                    "vp_hud_qs_free",
                    "Free",
                    QuickShapeKind::Freehand,
                    "Freehand Path (draws mask on selected layer, or Shape+ shape)",
                ),
                (
                    "vp_hud_qs_rect",
                    "Rect",
                    QuickShapeKind::Rectangle,
                    "Rectangle (Shift equal, Alt center, Space move, Esc cancel, double-click full layer)",
                ),
                (
                    "vp_hud_qs_round",
                    "Round",
                    QuickShapeKind::RoundedRectangle,
                    "Rounded Rectangle (Shift equal, Alt center, Space move, Up/Down radius, double-click full layer)",
                ),
                (
                    "vp_hud_qs_oval",
                    "Oval",
                    QuickShapeKind::Ellipse,
                    "Ellipse (Shift circle, Alt center, Space move, Esc cancel, double-click full layer)",
                ),
                (
                    "vp_hud_qs_poly",
                    "Poly",
                    QuickShapeKind::Polygon,
                    "Polygon (Shift equal, Alt center, Space move, Up/Down points, double-click full layer)",
                ),
                (
                    "vp_hud_qs_star",
                    "Star",
                    QuickShapeKind::Star,
                    "Star (Shift equal, Alt center, Space move, Up/Down points, double-click full layer)",
                ),
            ];
            for (id, label, kind, tip) in shape_buttons {
                let resp = hud_pill_button_resp(
                    ui,
                    &painter,
                    Rect::from_min_size(pos2(x, y), vec2(btn_w, pill_h)),
                    id,
                    label,
                    state.quick_shape_kind == kind,
                    tip,
                );
                if resp.double_clicked_by(PointerButton::Primary) {
                    state.quick_shape_kind = kind;
                    let _ = create_full_layer_shape_or_mask(session, state, kind, action);
                } else if resp.clicked_by(PointerButton::Primary) {
                    state.quick_shape_kind = kind;
                }
                x += btn_w;
            }
            painter.line_segment(
                [pos2(x + 0.5, y + 3.0), pos2(x + 0.5, y + pill_h - 3.0)],
                sep_stroke,
            );
            x += 1.0;
            let (_, is_sp) = resolve_draw_target(session);
            let mode_rect = Rect::from_min_size(pos2(x, y), vec2(50.0, pill_h));
            painter.text(
                mode_rect.center(),
                Align2::CENTER_CENTER,
                if is_sp { "Shape" } else { "Mask" },
                FontId::monospace(10.0),
                if is_sp {
                    COLOR_SHAPE_PATH
                } else {
                    Color32::from_rgb(0xf5, 0x9e, 0x0b)
                },
            );
        } else if state.active_draw_tool == Some(0) {
            painter.line_segment(
                [pos2(x + 0.5, y + 3.0), pos2(x + 0.5, y + pill_h - 3.0)],
                sep_stroke,
            );
            x += 1.0;
            let (_, is_sp) = resolve_draw_target(session);
            let mode_rect = Rect::from_min_size(pos2(x, y), vec2(53.0, pill_h));
            painter.text(
                mode_rect.center(),
                Align2::CENTER_CENTER,
                if is_sp { "Shape" } else { "Mask" },
                FontId::monospace(10.0),
                if is_sp {
                    COLOR_SHAPE_PATH
                } else {
                    Color32::from_rgb(0xf5, 0x9e, 0x0b)
                },
            );
        } else if state.active_draw_tool == Some(1) {
            painter.line_segment(
                [pos2(x + 0.5, y + 3.0), pos2(x + 0.5, y + pill_h - 3.0)],
                sep_stroke,
            );
            x += 1.0;
            for (id, label, btn_w, tooltip, point, decrease) in [
                (
                    "vp_hud_point_minus",
                    "Point −",
                    54.0,
                    "Smaller path anchor points",
                    true,
                    true,
                ),
                (
                    "vp_hud_point_plus",
                    "Point +",
                    54.0,
                    "Larger path anchor points",
                    true,
                    false,
                ),
                (
                    "vp_hud_handle_minus",
                    "Handle −",
                    62.0,
                    "Smaller tangent handles",
                    false,
                    true,
                ),
                (
                    "vp_hud_handle_plus",
                    "Handle +",
                    62.0,
                    "Larger tangent handles",
                    false,
                    false,
                ),
            ] {
                if hud_pill_button(
                    ui,
                    &painter,
                    Rect::from_min_size(pos2(x, y), vec2(btn_w, pill_h)),
                    id,
                    label,
                    false,
                    tooltip,
                ) {
                    let value = if point {
                        &mut state.path_point_size
                    } else {
                        &mut state.path_handle_size
                    };
                    let (min, max) = if point { (3.0, 10.0) } else { (2.0, 8.0) };
                    *value = (*value + if decrease { -0.5 } else { 0.5 }).clamp(min, max);
                }
                x += btn_w;
            }
        }
    }

    // Top-right FPS Meter badge (single canonical overlay gated on `state.show_fps_overlay`).
    if state.show_fps_overlay && panel_rect.width() >= 280.0 {
        let (avg_ms, fps) = average_frame_ms_and_fps(&state.last_frame_times);
        let target_fps = session.document().fps.max(1.0) as f32;
        let (label, fps_color) =
            fps_badge_display(avg_ms, fps, target_fps, session.playback.is_playing());
        let fps_w = (label.len() as f32 * 6.4 + 14.0).max(114.0);
        let fps_rect = Rect::from_min_size(
            pos2(panel_rect.right() - margin - fps_w, y),
            vec2(fps_w, pill_h),
        );
        let fps_resp = ui
            .interact(
                fps_rect,
                ui.scope_id().with("vp_hud_fps_badge"),
                Sense::click(),
            )
            .on_hover_text("Viewport frame rate (click to hide)");
        painter.rect(
            fps_rect,
            CornerRadius::same(3),
            pill_bg,
            pill_stroke,
            StrokeKind::Inside,
        );
        painter.text(
            fps_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::monospace(10.5),
            fps_color,
        );
        if fps_resp.clicked_by(PointerButton::Primary) {
            state.show_fps_overlay = false;
            state.show_fps_meter = false;
        }
    }
}
