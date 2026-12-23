use super::*;

pub(crate) struct ActiveVideoClipTransform {
    pub(crate) clip_id: String,
    pub(crate) clip_start: f64,
    pub(crate) locked: bool,
    pub(crate) pos_2d: GeomVec2,
    pub(crate) scale_2d: GeomVec2,
    pub(crate) anchor_2d: GeomVec2,
    pub(crate) rotation: f32,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_and_paint_transform_2d(
    ui: &mut Ui,
    session: &mut Session,
    state: &mut ViewportState,
    panel_rect: Rect,
    canvas_rect: Rect,
    panel_resp: &egui::Response,
    seq_w: f32,
    seq_h: f32,
    action: &mut ViewportAction,
) -> bool {
    let Some(clip_tf) = active_single_video_clip_transform(session) else {
        return false;
    };

    let ratio = canvas_rect.width() / seq_w.max(1.0);
    let pivot = layer_2d_to_screen(clip_tf.pos_2d, canvas_rect, ratio);
    let (u_min_x, u_max_x, u_min_y, u_max_y) =
        compute_local_box_bounds(clip_tf.scale_2d, clip_tf.anchor_2d, seq_w, seq_h, ratio);
    let u_cx = 0.5 * (u_min_x + u_max_x);
    let u_cy = 0.5 * (u_min_y + u_max_y);

    // Rotation in screen Y-down space matches CM3's `-rotation` radians.
    let (sin_r, cos_r) = (-clip_tf.rotation).sin_cos();
    let local_to_screen = |lx: f32, ly: f32| -> Pos2 {
        pos2(
            pivot.x + lx * cos_r - ly * sin_r,
            pivot.y + lx * sin_r + ly * cos_r,
        )
    };

    let tl = local_to_screen(u_min_x, u_min_y);
    let tr = local_to_screen(u_max_x, u_min_y);
    let br = local_to_screen(u_max_x, u_max_y);
    let bl = local_to_screen(u_min_x, u_max_y);

    let top_mid = local_to_screen(u_cx, u_min_y);
    let right_mid = local_to_screen(u_max_x, u_cy);
    let bot_mid = local_to_screen(u_cx, u_max_y);
    let left_mid = local_to_screen(u_min_x, u_cy);

    let visible_canvas = canvas_rect.intersect(panel_rect);
    let safe_pad = HANDLE_SIZE_PX * 0.5 + 2.0;
    let panel_safe_rect =
        if panel_rect.width() > safe_pad * 2.0 && panel_rect.height() > safe_pad * 2.0 {
            panel_rect.shrink(safe_pad)
        } else {
            panel_rect
        };
    let safe_min_x = panel_safe_rect.left().min(panel_safe_rect.right());
    let safe_max_x = panel_safe_rect.left().max(panel_safe_rect.right());
    let safe_min_y = panel_safe_rect.top().min(panel_safe_rect.bottom());
    let safe_max_y = panel_safe_rect.top().max(panel_safe_rect.bottom());
    // Keep handles that lie right on/near the viewport panel edge cleanly inside `panel_safe_rect`
    // so corner and edge handles are never half-clipped off-screen at 100% scale.
    let clamp_edge_handle = |pt: Pos2| -> Pos2 {
        if panel_rect.expand(safe_pad + 4.0).contains(pt) {
            pos2(
                pt.x.clamp(safe_min_x, safe_max_x),
                pt.y.clamp(safe_min_y, safe_max_y),
            )
        } else {
            pt
        }
    };

    let tl_h = clamp_edge_handle(tl);
    let tr_h = clamp_edge_handle(tr);
    let br_h = clamp_edge_handle(br);
    let bl_h = clamp_edge_handle(bl);
    let top_mid_h = clamp_edge_handle(top_mid);
    let right_mid_h = clamp_edge_handle(right_mid);
    let bot_mid_h = clamp_edge_handle(bot_mid);
    let left_mid_h = clamp_edge_handle(left_mid);

    // Keep the top rotation handle stem pointing outward whenever space exists inside `panel_rect`
    // (including letterbox margin). Only shorten outward or place a compact inset handle if flush
    // against the very top edge of `panel_rect`.
    let rot_outer = local_to_screen(u_cx, u_min_y - ROTATION_STEM_PX);
    let rot_pos = if panel_safe_rect.contains(rot_outer) {
        rot_outer
    } else {
        // Compute outward unit vector in screen space (local -Y direction).
        let out_dir = (rot_outer - top_mid).normalized();
        let clamped_outer = pos2(
            rot_outer.x.clamp(safe_min_x, safe_max_x),
            rot_outer.y.clamp(safe_min_y, safe_max_y),
        );
        let outward_clearance = (clamped_outer - top_mid_h).dot(out_dir);
        if outward_clearance >= 10.0 {
            // Still cleanly outward, just shortened to stay inside `panel_safe_rect`.
            top_mid_h + out_dir * outward_clearance.min(ROTATION_STEM_PX)
        } else if panel_rect.expand(4.0).contains(top_mid) {
            // Flush against the panel edge: keep a compact tidy inset handle below `top_mid_h`.
            let inset_pt = top_mid_h - out_dir * 14.0;
            pos2(
                inset_pt.x.clamp(safe_min_x, safe_max_x),
                inset_pt.y.clamp(safe_min_y, safe_max_y),
            )
        } else {
            rot_outer
        }
    };

    let handles = [
        (Transform2DHandle::Rotate, rot_pos),
        (Transform2DHandle::TopLeft, tl_h),
        (Transform2DHandle::Top, top_mid_h),
        (Transform2DHandle::TopRight, tr_h),
        (Transform2DHandle::Right, right_mid_h),
        (Transform2DHandle::BottomRight, br_h),
        (Transform2DHandle::Bottom, bot_mid_h),
        (Transform2DHandle::BottomLeft, bl_h),
        (Transform2DHandle::Left, left_mid_h),
    ];

    // Paint bounding box (1px #666666 outer box expanded by 1px + 1px #cccccc inner box),
    // rotation stem, handles & pivot crosshair. Clipped to `panel_rect` so edge handles and
    // outward rotation stems in letterbox space are never clipped off.
    let painter = ui.painter().with_clip_rect(panel_rect);
    let tl_out = local_to_screen(u_min_x - 1.0, u_min_y - 1.0);
    let tr_out = local_to_screen(u_max_x + 1.0, u_min_y - 1.0);
    let br_out = local_to_screen(u_max_x + 1.0, u_max_y + 1.0);
    let bl_out = local_to_screen(u_min_x - 1.0, u_max_y + 1.0);
    painter.add(Shape::closed_line(
        vec![tl_out, tr_out, br_out, bl_out],
        Stroke::new(1.0, COLOR_BOX_OUTER),
    ));
    painter.add(Shape::closed_line(
        vec![tl, tr, br, bl],
        Stroke::new(1.0, COLOR_BOX_INNER),
    ));
    painter.line_segment([top_mid_h, rot_pos], Stroke::new(1.0, COLOR_BOX_INNER));

    // Pivot crosshair at `position` (which corresponds to local `anchor`), interactive!
    let anchor_hovered = matches!(state.drag_state, ViewportDragState::Transform2D(ref d) if d.handle == Transform2DHandle::Anchor)
        || ui
            .input(|i| i.pointer.latest_pos())
            .is_some_and(|p| visible_canvas.contains(p) && p.distance(pivot) <= 9.0);
    let cross_r = if anchor_hovered { 7.5 } else { 6.0 };
    let pivot_color = if anchor_hovered {
        COLOR_GIZMO_HOVER
    } else {
        COLOR_PIVOT_ACCENT
    };
    painter.line_segment(
        [
            pos2(pivot.x - cross_r, pivot.y),
            pos2(pivot.x + cross_r, pivot.y),
        ],
        Stroke::new(1.5, pivot_color),
    );
    painter.line_segment(
        [
            pos2(pivot.x, pivot.y - cross_r),
            pos2(pivot.x, pivot.y + cross_r),
        ],
        Stroke::new(1.5, pivot_color),
    );
    painter.circle_stroke(
        pivot,
        if anchor_hovered { 5.0 } else { 4.0 },
        Stroke::new(
            1.25,
            if anchor_hovered {
                COLOR_GIZMO_HOVER
            } else {
                COLOR_BOX_INNER
            },
        ),
    );

    // Paint active 2D canvas snapping guide lines when dragging Body.
    if let Some((gx, gy)) = state.active_snap_guides {
        if let Some(sx) = gx {
            let screen_x = canvas_rect.center().x + sx * ratio;
            let is_thirds = (sx.abs() - seq_w / 6.0).abs() < 1.0;
            let col = if is_thirds {
                COLOR_SNAP_THIRDS
            } else {
                COLOR_SNAP_CENTER
            };
            painter.line_segment(
                [
                    pos2(screen_x, visible_canvas.top()),
                    pos2(screen_x, visible_canvas.bottom()),
                ],
                Stroke::new(1.0, col),
            );
        }
        if let Some(sy) = gy {
            let screen_y = canvas_rect.center().y - sy * ratio;
            let is_thirds = (sy.abs() - seq_h / 6.0).abs() < 1.0;
            let col = if is_thirds {
                COLOR_SNAP_THIRDS
            } else {
                COLOR_SNAP_CENTER
            };
            painter.line_segment(
                [
                    pos2(visible_canvas.left(), screen_y),
                    pos2(visible_canvas.right(), screen_y),
                ],
                Stroke::new(1.0, col),
            );
        }
    }

    for (kind, pt) in handles {
        if kind == Transform2DHandle::Rotate {
            painter.circle(
                pt,
                HANDLE_SIZE_PX * 0.5,
                COLOR_HANDLE_FILL,
                Stroke::new(1.0, COLOR_HANDLE_BORDER),
            );
        } else {
            let hr = Rect::from_center_size(pt, vec2(HANDLE_SIZE_PX, HANDLE_SIZE_PX));
            painter.rect(
                hr,
                CornerRadius::ZERO,
                COLOR_HANDLE_FILL,
                Stroke::new(1.0, COLOR_HANDLE_BORDER),
                StrokeKind::Inside,
            );
        }
    }

    // Pointer hit-testing & live drag state machine.
    let wants_kb = ui.ctx().egui_wants_keyboard_input();
    let (pointer_pos, press_origin, primary_pressed, primary_down, modifiers, space_down) = ui
        .input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.press_origin(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.modifiers,
                !wants_kb && i.key_down(egui::Key::Space),
            )
        });
    // On `primary_pressed`, hit-test `press_origin` before `latest_pos` so brisk click-drag flicks
    // (> 8.5 px movement in the press frame) still grab the corner/edge/rotation handle instead of
    // falling through to `Transform2DHandle::Body`.
    let hit_pos = if primary_pressed {
        press_origin.or(pointer_pos)
    } else {
        pointer_pos
    };

    // Hover cursor feedback & drag start (skipped on locked tracks, Space-pan, or when covered by another layer).
    // Passive hover intentionally returns `false` so scroll, right/middle pan, and double-click
    // pass straight through to the Editing Camera or 2D Viewport controller.
    if !clip_tf.locked
        && !space_down
        && matches!(state.drag_state, ViewportDragState::None)
        && let Some(pos) = hit_pos
        && pointer_hits_viewport(ui, pos, panel_rect)
        && panel_rect.expand(HANDLE_SIZE_PX * 0.5).contains(pos)
        && let Some(h) = hit_test_2d_handles(
            &handles,
            pos,
            pivot,
            u_min_x,
            u_max_x,
            u_min_y,
            u_max_y,
            clip_tf.rotation,
            panel_rect,
        )
    {
        ui.ctx().set_cursor_icon(handle_cursor_icon(h));
        let is_primary_double_click = panel_resp.double_clicked_by(PointerButton::Primary)
            || ui.input(|i| i.pointer.button_double_clicked(PointerButton::Primary));
        if primary_pressed
            && !(is_editing_camera_active(session) && is_primary_double_click)
            && session.begin_transaction("2D Layer Transform").is_ok()
        {
            let start_angle = -(pos.y - pivot.y).atan2(pos.x - pivot.x);
            state.drag_state = ViewportDragState::Transform2D(Transform2DDrag {
                clip_id: clip_tf.clip_id.clone(),
                handle: h,
                start_pointer: pos,
                prev_pointer: pos,
                center_screen: pivot,
                init_pos: clip_tf.pos_2d,
                init_scale: clip_tf.scale_2d,
                init_anchor: clip_tf.anchor_2d,
                init_rotation: clip_tf.rotation,
                start_angle,
                accum_rotation: 0.0,
                changed: false,
            });
            // Fall through into the drag-update pass below so coalesced press+move flicks apply
            // their delta from `press_origin` -> `latest_pos` immediately with zero frame lag.
        } else {
            return false;
        }
    }

    let current = std::mem::take(&mut state.drag_state);
    if let ViewportDragState::Transform2D(mut drag) = current {
        let local_frame = session.playback.current_frame - clip_tf.clip_start;
        if let Some(pos) = pointer_pos {
            let delta = pos - drag.start_pointer;
            if !drag.changed && delta.length() > 0.5 {
                drag.changed = true;
            }
            // Only write commands once the pointer has actually moved (`drag.changed == true`)
            // so a plain click never leaks keyframes on animated properties.
            if drag.changed {
                match drag.handle {
                    Transform2DHandle::Body => {
                        let raw_pos = GeomVec2::new(
                            drag.init_pos.x + delta.x / ratio,
                            drag.init_pos.y - delta.y / ratio,
                        );
                        let (next_pos, guides) = if modifiers.alt {
                            (raw_pos, None)
                        } else {
                            let snap = snap_2d_position(
                                raw_pos,
                                drag.init_scale,
                                drag.init_anchor,
                                drag.init_rotation,
                                seq_w,
                                seq_h,
                                6.0 / ratio.max(1e-4),
                            );
                            let g = if snap.guide_x.is_some() || snap.guide_y.is_some() {
                                Some((snap.guide_x, snap.guide_y))
                            } else {
                                None
                            };
                            (snap.snapped_pos, g)
                        };
                        state.active_snap_guides = guides;
                        write_clip_transform_vec2(
                            session,
                            &drag.clip_id,
                            "position",
                            local_frame,
                            next_pos,
                        );
                        action.transform_modified = true;
                    }
                    Transform2DHandle::Anchor => {
                        state.active_snap_guides = None;
                        let world_delta = GeomVec2::new(delta.x / ratio, -delta.y / ratio);
                        let (next_anchor, next_pos) = compute_anchor_drag_2d(
                            drag.init_anchor,
                            drag.init_pos,
                            drag.init_scale,
                            drag.init_rotation,
                            world_delta,
                            !modifiers.alt,
                        );
                        write_clip_transform_vec2(
                            session,
                            &drag.clip_id,
                            "anchor",
                            local_frame,
                            next_anchor,
                        );
                        if !modifiers.alt {
                            write_clip_transform_vec2(
                                session,
                                &drag.clip_id,
                                "position",
                                local_frame,
                                next_pos,
                            );
                        }
                        action.transform_modified = true;
                    }
                    Transform2DHandle::Rotate => {
                        state.active_snap_guides = None;
                        let prev_vec = drag.prev_pointer - drag.center_screen;
                        let cur_vec = pos - drag.center_screen;
                        if let Some(d_angle) = unwrapped_rotation_delta(prev_vec, cur_vec) {
                            drag.accum_rotation += d_angle;
                            drag.prev_pointer = pos;
                        }
                        let mut next_rot = drag.init_rotation + drag.accum_rotation;
                        if modifiers.shift {
                            let snap = 15.0_f32.to_radians();
                            next_rot = (next_rot / snap).round() * snap;
                        }
                        write_clip_transform_scalar(
                            session,
                            &drag.clip_id,
                            "rotation",
                            local_frame,
                            f64::from(next_rot),
                        );
                        action.transform_modified = true;
                    }
                    scale_handle => {
                        state.active_snap_guides = None;
                        let next_scale = compute_scaled_2d(
                            scale_handle,
                            delta,
                            drag.init_scale,
                            drag.init_rotation,
                            drag.init_anchor,
                            seq_w,
                            seq_h,
                            ratio,
                            modifiers.shift,
                        );
                        write_clip_transform_vec2(
                            session,
                            &drag.clip_id,
                            "scale",
                            local_frame,
                            next_scale,
                        );
                        action.transform_modified = true;
                    }
                }
            }
        }

        if primary_down {
            ui.ctx().set_cursor_icon(handle_cursor_icon(drag.handle));
            state.drag_state = ViewportDragState::Transform2D(drag);
            return true;
        }
        state.active_snap_guides = None;
        if session.history.is_in_transaction() {
            let _ = session.commit_transaction(drag.changed);
        }
        // Let non-drag pointer releases (such as double-click to reset Editing Camera) pass through.
        return drag.changed;
    }

    state.drag_state = current;
    false
}

/// Computes `(u_min_x, u_max_x, u_min_y, u_max_y)` of the 2D layer bounding box in rotated
/// Y-down screen-pixel coordinates centered at the layer pivot (`position` / `anchor`).
pub(crate) fn compute_local_box_bounds(
    scale_2d: GeomVec2,
    anchor_2d: GeomVec2,
    seq_w: f32,
    seq_h: f32,
    ratio: f32,
) -> (f32, f32, f32, f32) {
    let bx0 = (-seq_w * 0.5 - anchor_2d.x) * scale_2d.x * ratio;
    let bx1 = (seq_w * 0.5 - anchor_2d.x) * scale_2d.x * ratio;
    let by0 = -(seq_h * 0.5 - anchor_2d.y) * scale_2d.y * ratio;
    let by1 = -(-seq_h * 0.5 - anchor_2d.y) * scale_2d.y * ratio;

    let u_cx = 0.5 * (bx0 + bx1);
    let u_cy = 0.5 * (by0 + by1);
    let half_w = (0.5 * (bx1 - bx0).abs()).max(8.0);
    let half_h = (0.5 * (by1 - by0).abs()).max(8.0);
    (u_cx - half_w, u_cx + half_w, u_cy - half_h, u_cy + half_h)
}

/// Per-frame continuous rotation delta in CM3 CCW radians using `atan2(cross, dot)`, avoiding
/// `±2π` branch-cut jumps across the `-X` axis.
pub(crate) fn unwrapped_rotation_delta(prev_vec: Vec2, cur_vec: Vec2) -> Option<f32> {
    if prev_vec.length_sq() <= 1e-4 || cur_vec.length_sq() <= 1e-4 {
        return None;
    }
    // Screen Y is down, so CCW (+rotation in CM3 Y-up) is `prev.y * cur.x - prev.x * cur.y`.
    let cross = prev_vec.y * cur_vec.x - prev_vec.x * cur_vec.y;
    let dot = prev_vec.x * cur_vec.x + prev_vec.y * cur_vec.y;
    Some(cross.atan2(dot))
}

/// Computes updated 2D layer scale from a handle drag, preserving negative-scale orientation
/// without flipping inside-out, respecting `anchor`, and supporting both horizontal and
/// vertical movement when `proportional` (Shift) is held.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_scaled_2d(
    handle: Transform2DHandle,
    delta_screen: Vec2,
    init_scale: GeomVec2,
    init_rotation: f32,
    init_anchor: GeomVec2,
    seq_w: f32,
    seq_h: f32,
    ratio: f32,
    proportional: bool,
) -> GeomVec2 {
    let (sr, cr) = (-init_rotation).sin_cos();
    let local_dx = delta_screen.x * cr + delta_screen.y * sr;
    let local_dy = -delta_screen.x * sr + delta_screen.y * cr;

    let (sx_sign, sy_sign) = match handle {
        Transform2DHandle::TopLeft => (-1.0_f32, -1.0_f32),
        Transform2DHandle::Top => (0.0, -1.0),
        Transform2DHandle::TopRight => (1.0, -1.0),
        Transform2DHandle::Right => (1.0, 0.0),
        Transform2DHandle::BottomRight => (1.0, 1.0),
        Transform2DHandle::Bottom => (0.0, 1.0),
        Transform2DHandle::BottomLeft => (-1.0, 1.0),
        Transform2DHandle::Left => (-1.0, 0.0),
        _ => (0.0, 0.0),
    };

    let safe_ratio = ratio.max(1e-4);
    let flip_x = if init_scale.x < 0.0 { -1.0 } else { 1.0 };
    let flip_y = if init_scale.y < 0.0 { -1.0 } else { 1.0 };

    let raw_sx = if sx_sign != 0.0 {
        let layer_edge_x = (sx_sign * flip_x) * (seq_w * 0.5) - init_anchor.x;
        let denom_x = if layer_edge_x.abs() >= 1.0 {
            layer_edge_x * safe_ratio
        } else {
            (sx_sign * flip_x) * (seq_w * 0.5 * safe_ratio).max(1.0)
        };
        init_scale.x + local_dx / denom_x
    } else {
        init_scale.x
    };

    let raw_sy = if sy_sign != 0.0 {
        let q_y = -(sy_sign * flip_y) * (seq_h * 0.5);
        let layer_edge_y = -(q_y - init_anchor.y);
        let denom_y = if layer_edge_y.abs() >= 1.0 {
            layer_edge_y * safe_ratio
        } else {
            (sy_sign * flip_y) * (seq_h * 0.5 * safe_ratio).max(1.0)
        };
        init_scale.y + local_dy / denom_y
    } else {
        init_scale.y
    };

    let mut next_sx = raw_sx;
    let mut next_sy = raw_sy;

    if proportional {
        let factor_x = (sx_sign != 0.0 && init_scale.x.abs() > 1e-4).then(|| raw_sx / init_scale.x);
        let factor_y = (sy_sign != 0.0 && init_scale.y.abs() > 1e-4).then(|| raw_sy / init_scale.y);
        let uniform = match (factor_x, factor_y) {
            (Some(fx), Some(fy)) => {
                if (fx - 1.0).abs() >= (fy - 1.0).abs() {
                    Some(fx)
                } else {
                    Some(fy)
                }
            }
            (Some(fx), None) => Some(fx),
            (None, Some(fy)) => Some(fy),
            (None, None) => None,
        };
        if let Some(u) = uniform {
            next_sx = init_scale.x * u;
            next_sy = init_scale.y * u;
        }
    }

    GeomVec2::new(next_sx, next_sy)
}
