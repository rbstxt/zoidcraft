use super::*;

pub(crate) fn paint_and_interact_2d_zoom_badge(
    ui: &mut Ui,
    state: &mut ViewportState,
    panel_rect: Rect,
) -> bool {
    if panel_rect.width() < 120.0 || panel_rect.height() < 36.0 {
        return false;
    }
    let zoom_pct = (state.zoom_2d * 100.0).round() as i32;
    let pct_label = format!("{zoom_pct}%");
    let pct_w = (pct_label.len() as f32 * 6.8 + 12.0).max(44.0);
    let reset_w = 42.0;
    let pill_h = 22.0;
    let pill_w = pct_w + reset_w + 1.0;
    let margin = 8.0;

    let pill_rect = Rect::from_min_size(
        pos2(
            panel_rect.right() - margin - pill_w,
            panel_rect.bottom() - margin - pill_h,
        ),
        vec2(pill_w, pill_h),
    );
    let pct_rect = Rect::from_min_size(pill_rect.min, vec2(pct_w, pill_h));
    let reset_rect = Rect::from_min_size(
        pos2(pct_rect.right() + 1.0, pill_rect.top()),
        vec2(reset_w, pill_h),
    );

    let pct_resp = ui
        .interact(
            pct_rect,
            ui.scope_id().with("viewport_2d_zoom_pct"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Double-click to reset view (Cmd/Ctrl+0)");
    let reset_resp = ui
        .interact(
            reset_rect,
            ui.scope_id().with("viewport_2d_zoom_reset"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Reset view to 100% fit (Cmd/Ctrl+0)");

    let painter = ui.painter().with_clip_rect(panel_rect);
    painter.rect(
        pill_rect,
        CornerRadius::same(3),
        Color32::from_rgba_unmultiplied(0x1b, 0x1b, 0x1b, 224),
        Stroke::new(1.0, Color32::from_rgb(0x44, 0x44, 0x44)),
        StrokeKind::Inside,
    );
    if reset_resp.hovered() {
        painter.rect_filled(
            reset_rect.shrink(1.0),
            CornerRadius::same(2),
            Color32::from_rgb(0x3a, 0x3a, 0x3a),
        );
    }
    painter.line_segment(
        [
            pos2(pct_rect.right() + 0.5, pill_rect.top() + 3.0),
            pos2(pct_rect.right() + 0.5, pill_rect.bottom() - 3.0),
        ],
        Stroke::new(1.0, Color32::from_rgb(0x38, 0x38, 0x38)),
    );
    painter.text(
        pct_rect.center(),
        Align2::CENTER_CENTER,
        pct_label,
        FontId::monospace(11.0),
        Color32::from_rgb(0xd8, 0xd8, 0xd8),
    );
    painter.text(
        reset_rect.center(),
        Align2::CENTER_CENTER,
        "Reset",
        FontId::monospace(10.5),
        if reset_resp.hovered() {
            Color32::WHITE
        } else {
            Color32::from_rgb(0xac, 0xac, 0xac)
        },
    );

    let consumed = pct_resp.hovered()
        || reset_resp.hovered()
        || pct_resp.clicked()
        || pct_resp.double_clicked()
        || reset_resp.clicked();
    if reset_resp.clicked_by(PointerButton::Primary)
        || pct_resp.double_clicked_by(PointerButton::Primary)
    {
        state.reset_2d_view();
    }
    consumed
}

pub(crate) fn handle_2d_viewport_controls(
    ui: &mut Ui,
    state: &mut ViewportState,
    panel_rect: Rect,
    fit_rect: Rect,
    panel_resp: &egui::Response,
) {
    if !matches!(
        state.drag_state,
        ViewportDragState::None | ViewportDragState::Canvas2DPan
    ) {
        return;
    }

    let wants_kb = ui.ctx().egui_wants_keyboard_input();
    let (g, pointer_delta, primary_down, middle_down, hover_pos, space_down) = ui.input(|i| {
        (
            state.gesture_classifier.sample(i),
            i.pointer.delta(),
            i.pointer.primary_down(),
            i.pointer.middle_down(),
            i.pointer.hover_pos(),
            !wants_kb && i.key_down(egui::Key::Space),
        )
    });

    let interact_pos = panel_resp.interact_pointer_pos().or(hover_pos);

    // Double-click empty viewport area resets 2D zoom & pan to 100% fit.
    if panel_resp.double_clicked_by(PointerButton::Primary)
        && interact_pos.is_some_and(|p| pointer_hits_viewport(ui, p, panel_rect))
    {
        state.reset_2d_view();
        return;
    }

    if let Some(pos) = hover_pos
        && pointer_hits_viewport(ui, pos, panel_rect)
    {
        if g.has_pinch() {
            state.zoom_2d_at(panel_rect, pos, g.pinch_zoom.clamp(0.5, 2.0));
            state.clamp_pan_2d(panel_rect, fit_rect);
        } else if g.has_mod_wheel_zoom() {
            // Dampen discrete Ctrl/Cmd+wheel zoom so 1 wheel tick is ~1.15x-1.20x instead of ~1.65x.
            let factor = g.mod_wheel_zoom.powf(0.35).clamp(0.82, 1.22);
            state.zoom_2d_at(panel_rect, pos, factor);
            state.clamp_pan_2d(panel_rect, fit_rect);
        } else if g.device == ScrollDevice::Trackpad && g.has_scroll() {
            state.pan_2d_by(g.scroll_delta, panel_rect, fit_rect);
        } else if g.device == ScrollDevice::MouseWheel && g.has_scroll() {
            if g.modifiers.shift {
                let dx = g.scroll_delta.x + g.scroll_delta.y;
                state.pan_2d_by(vec2(dx, 0.0), panel_rect, fit_rect);
            } else if g.scroll_delta.y.abs() > 0.01 {
                // Keep discrete wheel zoom responsive (~1.15x-1.20x per notch, never ~1.65x+).
                let factor = (g.scroll_delta.y * 0.0014).clamp(-0.18, 0.18).exp();
                state.zoom_2d_at(panel_rect, pos, factor);
                state.clamp_pan_2d(panel_rect, fit_rect);
            }
        }
    }

    // Middle-drag or Space+Left-drag pans the 2D canvas.
    if matches!(state.drag_state, ViewportDragState::None)
        && interact_pos.is_some_and(|p| pointer_hits_viewport(ui, p, panel_rect))
        && (panel_resp.drag_started_by(PointerButton::Middle)
            || (space_down && panel_resp.drag_started_by(PointerButton::Primary)))
    {
        state.drag_state = ViewportDragState::Canvas2DPan;
    }

    match state.drag_state {
        ViewportDragState::Canvas2DPan => {
            if middle_down || (space_down && primary_down) {
                if pointer_delta.length_sq() > 0.0 {
                    state.pan_2d_by(pointer_delta, panel_rect, fit_rect);
                }
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            } else {
                state.drag_state = ViewportDragState::None;
            }
        }
        ViewportDragState::None
            if space_down
                && hover_pos.is_some_and(|p| pointer_hits_viewport(ui, p, panel_rect)) =>
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        _ => {}
    }
}

pub(crate) fn handle_editing_camera_controls(
    ui: &mut Ui,
    state: &mut ViewportState,
    panel_rect: Rect,
    canvas_rect: Rect,
    panel_resp: &egui::Response,
    action: &mut ViewportAction,
) {
    if !matches!(
        state.drag_state,
        ViewportDragState::None | ViewportDragState::CameraOrbit | ViewportDragState::CameraPan
    ) {
        return;
    }

    let wants_kb = ui.ctx().egui_wants_keyboard_input();
    let (g, pointer_delta, primary_down, secondary_down, middle_down, hover_pos, space_down) = ui
        .input(|i| {
            (
                state.gesture_classifier.sample(i),
                i.pointer.delta(),
                i.pointer.primary_down(),
                i.pointer.secondary_down(),
                i.pointer.middle_down(),
                i.pointer.hover_pos(),
                !wants_kb && i.key_down(egui::Key::Space),
            )
        });

    let speed_mult = if g.modifiers.shift {
        2.5
    } else if g.ctrl_or_cmd {
        0.25
    } else {
        1.0
    };

    let interact_pos = panel_resp.interact_pointer_pos().or(hover_pos);

    // Double-click resets the editing camera (only when directly on the viewport layer).
    if panel_resp.double_clicked_by(PointerButton::Primary)
        && interact_pos.is_some_and(|p| pointer_hits_viewport(ui, p, panel_rect))
    {
        state.camera.reset();
        action.camera_changed = true;
        return;
    }

    // Trackpad pinch / rotate / two-finger orbit & pan, plus fixed mouse wheel dolly.
    if let Some(pos) = hover_pos
        && pointer_hits_viewport(ui, pos, panel_rect)
    {
        if g.has_pinch() {
            let scale = 1.0 / g.pinch_zoom.clamp(0.5, 2.0).powf(speed_mult);
            state.camera.dolly_scale(scale);
            action.camera_changed = true;
        }
        if g.has_rotate() {
            // Two-finger twist rotates camera yaw cleanly around target.
            state.camera.orbit(g.rotate_radians / 0.005, 0.0, 1.0);
            action.camera_changed = true;
        }

        if g.device == ScrollDevice::Trackpad {
            if g.modifiers.shift && g.has_raw_wheel() {
                // Use un-remapped raw wheel points so egui's Shift->X fold does not drop Y pan.
                state.camera.pan_viewport(
                    g.raw_wheel_points.x,
                    g.raw_wheel_points.y,
                    canvas_rect.height(),
                    1.0,
                );
                action.camera_changed = true;
            } else if g.ctrl_or_cmd && (g.has_raw_wheel() || g.has_mod_wheel_zoom()) {
                let dy = if g.raw_wheel_points.y.abs() > 0.01 {
                    g.raw_wheel_points.y
                } else {
                    g.mod_wheel_zoom.ln() / 0.005
                };
                state.camera.dolly(-dy, 0.25);
                action.camera_changed = true;
            } else if g.has_scroll() {
                // Unmodified two-finger trackpad swipe orbits the 3D camera.
                state.camera.orbit(g.scroll_delta.x, g.scroll_delta.y, 1.0);
                action.camera_changed = true;
            }
        } else {
            // Soften discrete mouse-wheel ticks so 15+ notches dolly smoothly & controllably
            // without collapsing the 3D scene/grid into a tiny speck.
            const DISCRETE_WHEEL_DOLLY_SCALE: f32 = 0.35;
            if g.has_mod_wheel_zoom() {
                // Ctrl/Cmd + discrete wheel -> 0.25x precision dolly.
                let dy = g.mod_wheel_zoom.ln() / 0.005;
                state.camera.dolly(-dy, 0.25 * DISCRETE_WHEEL_DOLLY_SCALE);
                action.camera_changed = true;
            } else if g.modifiers.shift
                && (g.scroll_delta.x.abs() > 0.01 || g.scroll_delta.y.abs() > 0.01)
            {
                // Shift + discrete wheel -> 2.5x fast dolly (egui folds vertical wheel into X on Shift).
                let dy = if g.scroll_delta.y.abs() > 0.01 {
                    g.scroll_delta.y
                } else {
                    g.scroll_delta.x
                };
                state.camera.dolly(-dy, 2.5 * DISCRETE_WHEEL_DOLLY_SCALE);
                action.camera_changed = true;
            } else if g.scroll_delta.y.abs() > 0.01 {
                state
                    .camera
                    .dolly(-g.scroll_delta.y, DISCRETE_WHEEL_DOLLY_SCALE);
                action.camera_changed = true;
            }
        }
    }

    // Left-drag -> orbit; Right-drag, Middle-drag, Shift+Left-drag, Shift+Middle-drag, or Space+Left-drag -> pan.
    if matches!(state.drag_state, ViewportDragState::None)
        && interact_pos.is_some_and(|p| pointer_hits_viewport(ui, p, panel_rect))
    {
        if panel_resp.drag_started_by(PointerButton::Secondary)
            || panel_resp.drag_started_by(PointerButton::Middle)
            || ((space_down || g.modifiers.shift)
                && panel_resp.drag_started_by(PointerButton::Primary))
        {
            state.drag_state = ViewportDragState::CameraPan;
        } else if panel_resp.drag_started_by(PointerButton::Primary) {
            state.drag_state = ViewportDragState::CameraOrbit;
        }
    }

    match state.drag_state {
        ViewportDragState::CameraOrbit => {
            if primary_down {
                if pointer_delta.length_sq() > 0.0 {
                    state
                        .camera
                        .orbit(pointer_delta.x, pointer_delta.y, speed_mult);
                    action.camera_changed = true;
                }
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            } else {
                state.drag_state = ViewportDragState::None;
            }
        }
        ViewportDragState::CameraPan => {
            if secondary_down || middle_down || ((space_down || g.modifiers.shift) && primary_down)
            {
                if pointer_delta.length_sq() > 0.0 {
                    // When Shift acts as the pan modifier (Shift+Left or Shift+Middle),
                    // preserve 1:1 cursor-to-world pan speed instead of multiplying by 2.5x.
                    let pan_speed = if g.modifiers.shift && (primary_down || middle_down) {
                        1.0
                    } else {
                        speed_mult
                    };
                    state.camera.pan_viewport(
                        pointer_delta.x,
                        pointer_delta.y,
                        canvas_rect.height(),
                        pan_speed,
                    );
                    action.camera_changed = true;
                }
                ui.ctx().set_cursor_icon(CursorIcon::Move);
            } else {
                state.drag_state = ViewportDragState::None;
            }
        }
        _ => {}
    }
}
