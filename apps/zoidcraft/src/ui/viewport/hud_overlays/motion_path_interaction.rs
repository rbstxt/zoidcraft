use super::*;

#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_and_paint_motion_path(
    ui: &mut Ui,
    session: &mut Session,
    state: &mut ViewportState,
    panel_rect: Rect,
    canvas_rect: Rect,
    seq_w: f32,
    seq_h: f32,
    action: &mut ViewportAction,
) -> bool {
    let Some(target) = collect_active_motion_path(session) else {
        return false;
    };
    if target.keyframes.len() < 2 {
        return false;
    }

    let cur_local = session.playback.current_frame - target.frame_offset;
    let ratio = canvas_rect.width() / seq_w.max(1.0);
    let visible_canvas = canvas_rect.intersect(panel_rect);
    if !visible_canvas.is_positive() {
        return false;
    }

    // Phase 1: Snapshot camera, per-frame parent transforms, frustum-clipped splines, speed ticks,
    // playhead point, and keyframe/tangent screen visuals while borrowing `session` immutably.
    let (active_cam, scene_2d_tf, polylines, ticks, playhead_screen, key_nodes) = {
        let editing_cam_mode =
            is_editing_camera_active(session) && state.active_camera_id.is_none();
        let clip_ref = session
            .document()
            .video_tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.id == target.clip_id);

        let active_cam = if target.is_3d {
            clip_ref.map(|clip| {
                resolve_active_3d_camera(session, state, clip, cur_local, canvas_rect, seq_w, seq_h)
            })
        } else {
            None
        };
        let scene_2d_tf = if target.is_3d && !editing_cam_mode {
            clip_ref.map_or(SceneLayer2DTransform::IDENTITY, |clip| {
                SceneLayer2DTransform::from_clip(clip, cur_local)
            })
        } else {
            SceneLayer2DTransform::IDENTITY
        };

        let obj_index = if target.is_3d && target.parent_id.is_some() {
            clip_ref.map(|clip| build_object_3d_index(&clip.objects_3d))
        } else {
            None
        };

        let parent_world_at = |frame: f64| -> Mat4 {
            if !target.is_3d {
                return Mat4::IDENTITY;
            }
            if let (Some(pid), Some(clip), Some(idx)) =
                (target.parent_id.as_deref(), clip_ref, obj_index.as_ref())
            {
                compute_object_3d_world_matrix_indexed(&clip.objects_3d, idx, pid, frame)
            } else {
                target.parent_world
            }
        };

        let project_pt_with_parent = |local_p: Vec3, parent_m: Mat4| -> Option<Pos2> {
            if target.is_3d {
                let cam = active_cam.as_ref()?;
                let world = parent_m.transform_point3(local_p);
                let raw = cam.project_world_point(world, canvas_rect)?;
                Some(scene_2d_tf.apply_to_canvas_point(raw, canvas_rect, ratio))
            } else {
                Some(layer_2d_to_screen(
                    GeomVec2::new(local_p.x, local_p.y),
                    canvas_rect,
                    ratio,
                ))
            }
        };

        let first_kf_frame = target.keyframes[0].frame;
        let last_kf_frame = target.keyframes[target.keyframes.len() - 1].frame;
        let vis_start = if target.clip_length > 0.0 {
            first_kf_frame.max(0.0)
        } else {
            first_kf_frame
        };
        let vis_end = if target.clip_length > 0.0 {
            last_kf_frame.min(target.clip_length)
        } else {
            last_kf_frame
        };
        let total_vis_span = (vis_end - vis_start).max(1e-6);

        let mut polylines: Vec<(Vec<Pos2>, bool)> = Vec::new();
        let mut ticks: Vec<Pos2> = Vec::new();

        for pair in target.keyframes.windows(2) {
            let k0 = &pair[0];
            let k1 = &pair[1];
            let seg_start = k0.frame.max(vis_start);
            let seg_end = k1.frame.min(vis_end);
            if seg_end <= seg_start + 1e-9 {
                continue;
            }

            if is_hold_tween(k1.tween) {
                let pm0 = parent_world_at(seg_start);
                let pm1 = parent_world_at(seg_end);
                if target.is_3d {
                    if let Some(cam) = active_cam.as_ref()
                        && let Some([pa, pb]) = clip_and_project_3d_segment(
                            cam.view_proj,
                            pm0.transform_point3(k0.value),
                            pm1.transform_point3(k1.value),
                            canvas_rect,
                        )
                    {
                        polylines.push((
                            vec![
                                scene_2d_tf.apply_to_canvas_point(pa, canvas_rect, ratio),
                                scene_2d_tf.apply_to_canvas_point(pb, canvas_rect, ratio),
                            ],
                            true,
                        ));
                    }
                } else if let (Some(pa), Some(pb)) = (
                    project_pt_with_parent(k0.value, pm0),
                    project_pt_with_parent(k1.value, pm1),
                ) {
                    polylines.push((vec![pa, pb], true));
                }
                continue;
            }

            let sample_frames = motion_path_sample_frames(seg_start, seg_end, total_vis_span);
            if target.is_3d {
                if let Some(cam) = active_cam.as_ref() {
                    let mut strip: Vec<Pos2> = Vec::new();
                    let mut prev_world: Option<Vec3> = None;
                    for &sf in &sample_frames {
                        let local_p = eval_motion_path_segment(k0, k1, sf);
                        let world_p = parent_world_at(sf).transform_point3(local_p);
                        if let Some(pw) = prev_world {
                            if let Some([pa_raw, pb_raw]) =
                                clip_and_project_3d_segment(cam.view_proj, pw, world_p, canvas_rect)
                            {
                                let pa =
                                    scene_2d_tf.apply_to_canvas_point(pa_raw, canvas_rect, ratio);
                                let pb =
                                    scene_2d_tf.apply_to_canvas_point(pb_raw, canvas_rect, ratio);
                                let continuous =
                                    strip.last().is_some_and(|last| last.distance(pa) <= 1.5);
                                if !continuous {
                                    if strip.len() >= 2 {
                                        polylines.push((std::mem::take(&mut strip), false));
                                    } else {
                                        strip.clear();
                                    }
                                    strip.push(pa);
                                }
                                strip.push(pb);
                            } else if strip.len() >= 2 {
                                polylines.push((std::mem::take(&mut strip), false));
                            } else {
                                strip.clear();
                            }
                        }
                        prev_world = Some(world_p);
                    }
                    if strip.len() >= 2 {
                        polylines.push((strip, false));
                    }
                }
            } else {
                let mut strip = Vec::with_capacity(sample_frames.len());
                for &sf in &sample_frames {
                    let local_p = eval_motion_path_segment(k0, k1, sf);
                    if let Some(sp) = project_pt_with_parent(local_p, Mat4::IDENTITY) {
                        strip.push(sp);
                    }
                }
                if strip.len() >= 2 {
                    polylines.push((strip, false));
                }
            }

            // Per-frame speed-density dots (tight = slow, wide = fast).
            for f in motion_path_tick_frames(seg_start, seg_end, total_vis_span) {
                let local_p = eval_motion_path_segment(k0, k1, f);
                if let Some(sp) = project_pt_with_parent(local_p, parent_world_at(f)) {
                    ticks.push(sp);
                }
            }
        }

        let playhead_screen = eval_motion_path_at(&target.keyframes, cur_local)
            .and_then(|p| project_pt_with_parent(p, parent_world_at(cur_local)));

        let mut key_nodes = Vec::with_capacity(target.keyframes.len());
        for (kidx, kf) in target.keyframes.iter().enumerate() {
            if target.clip_length > 0.0
                && (kf.frame < -1e-4 || kf.frame > target.clip_length + 1e-4)
            {
                continue;
            }
            let pm = parent_world_at(kf.frame);
            let sp = project_pt_with_parent(kf.value, pm);

            let build_tangent = |is_out: bool,
                                 neighbor_opt: Option<&MotionPathKeyframe>|
             -> Option<MotionPathTangentVisual> {
                let sp = sp?;
                let neighbor = neighbor_opt?;
                let seg_tween = if is_out { neighbor.tween } else { kf.tween };
                if is_hold_tween(seg_tween) {
                    return None;
                }
                let span = (neighbor.frame - kf.frame).abs();
                if span <= 1e-6 {
                    return None;
                }
                let seg_vec = neighbor.value - kf.value;
                if seg_vec.length() <= 1e-4 {
                    return None;
                }
                let seg_is_bezier = is_bezier_tween(seg_tween);
                let (left_kf, right_kf) = if is_out {
                    (kf, neighbor)
                } else {
                    (neighbor, kf)
                };
                let corr = zc_anim::correct_curve(
                    span,
                    left_kf.control_points[1][0],
                    right_kf.control_points[0][0],
                );
                let cp = if is_out {
                    kf.control_points[1]
                } else {
                    kf.control_points[0]
                };
                let dt_eff = if seg_is_bezier {
                    (cp[0].abs() * corr).clamp(span * 0.06, span * 0.94)
                } else {
                    span / 3.0
                };
                let frac = (dt_eff / span) as f32;
                let dv_eff = if seg_is_bezier {
                    (cp[1] * corr) as f32
                } else {
                    0.0
                };
                let handle_local = kf.value + seg_vec * frac + Vec3::new(0.0, dv_eff * 0.25, 0.0);
                let hp = project_pt_with_parent(handle_local, pm)?;
                let neighbor_pm = parent_world_at(neighbor.frame);
                let neighbor_screen =
                    project_pt_with_parent(neighbor.value, neighbor_pm).unwrap_or(hp);
                // Keep collapsed handles from blocking their own keyframe diamond.
                if hp.distance(sp) < 9.5 {
                    return None;
                }
                Some(MotionPathTangentVisual {
                    is_out,
                    screen: hp,
                    is_bezier: seg_is_bezier,
                    neighbor_screen,
                    neighbor_frame: neighbor.frame,
                    neighbor_tween: neighbor.tween,
                    neighbor_cp: neighbor.control_points,
                    neighbor_continuous: neighbor.continuous_tangent,
                    span,
                })
            };

            let prev_kf = kidx.checked_sub(1).and_then(|i| target.keyframes.get(i));
            let next_kf = target.keyframes.get(kidx + 1);
            key_nodes.push(MotionPathKeyVisual {
                kidx,
                frame: kf.frame,
                value: kf.value,
                tween: kf.tween,
                control_points: kf.control_points,
                continuous_tangent: kf.continuous_tangent,
                parent_world: pm,
                screen: sp,
                in_handle: build_tangent(false, prev_kf),
                out_handle: build_tangent(true, next_kf),
            });
        }

        (
            active_cam,
            scene_2d_tf,
            polylines,
            ticks,
            playhead_screen,
            key_nodes,
        )
    };

    // Phase 2: Read input, resolve hover & active drag visuals, and paint overlay.
    let wants_kb = ui.ctx().egui_wants_keyboard_input();
    let (
        pointer_pos,
        press_origin,
        primary_pressed,
        primary_down,
        space_down,
        shift_down,
        alt_down,
    ) = ui.input(|i| {
        (
            i.pointer.latest_pos(),
            i.pointer.press_origin(),
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            !wants_kb && i.key_down(egui::Key::Space),
            i.modifiers.shift,
            i.modifiers.alt,
        )
    });
    let hit_pos = if primary_pressed {
        press_origin.or(pointer_pos)
    } else {
        pointer_pos
    };

    let active_drag_frame = match &state.drag_state {
        ViewportDragState::MotionPathKey(d) if d.target_id == target.target_id => {
            Some((d.local_frame, d.handle_kind))
        }
        _ => None,
    };

    // Determine closest hovered keyframe diamond or tangent handle (handles take priority when visible).
    let pointer_valid = hit_pos.is_some_and(|ptr| {
        !space_down && pointer_hits_viewport(ui, ptr, panel_rect) && visible_canvas.contains(ptr)
    });

    // First check which keyframe diamond is closest (used both for hit-testing and for showing
    // discoverable tangent handles on hovered keyframes).
    let hovered_key_idx = if pointer_valid
        && matches!(state.drag_state, ViewportDragState::None)
        && let Some(ptr) = hit_pos
    {
        let mut best: Option<(usize, f32)> = None;
        for (idx, node) in key_nodes.iter().enumerate() {
            if let Some(sp) = node.screen {
                let d = ptr.distance(sp);
                if d <= 9.5 && best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((idx, d));
                }
            }
        }
        best.map(|(idx, _)| idx)
    } else {
        None
    };

    let should_show_handles_for = |idx: usize, node: &MotionPathKeyVisual| -> bool {
        let is_current = (node.frame - cur_local).abs() < 0.5;
        let is_hovered = hovered_key_idx == Some(idx);
        let is_dragged = active_drag_frame.is_some_and(|(f, _)| (f - node.frame).abs() < 1e-6);
        is_current || is_hovered || is_dragged
    };

    let hovered = if pointer_valid
        && matches!(state.drag_state, ViewportDragState::None)
        && let Some(ptr) = hit_pos
    {
        let mut best_handle: Option<(usize, bool, f32)> = None;
        if !target.locked {
            for (idx, node) in key_nodes.iter().enumerate() {
                let show_all = should_show_handles_for(idx, node);
                for h_opt in [node.out_handle.as_ref(), node.in_handle.as_ref()] {
                    if let Some(h) = h_opt
                        && (h.is_bezier || show_all)
                    {
                        let d = ptr.distance(h.screen);
                        if d <= 8.5 && best_handle.is_none_or(|(_, _, bd)| d < bd) {
                            best_handle = Some((idx, h.is_out, d));
                        }
                    }
                }
            }
        }
        if let Some((idx, is_out, _)) = best_handle {
            Some(MotionPathHover::Tangent(idx, is_out))
        } else {
            hovered_key_idx.map(MotionPathHover::Keyframe)
        }
    } else {
        None
    };

    let painter = ui.painter().with_clip_rect(visible_canvas);

    // 2a. Trajectory splines (dark outline underneath crisp blue core; muted line for Hold jumps).
    for (pts, is_hold) in &polylines {
        if pts.len() < 2 {
            continue;
        }
        if *is_hold {
            painter.add(Shape::line(
                pts.clone(),
                Stroke::new(
                    1.25,
                    Color32::from_rgba_unmultiplied(
                        COLOR_MOTION_PATH.r(),
                        COLOR_MOTION_PATH.g(),
                        COLOR_MOTION_PATH.b(),
                        115,
                    ),
                ),
            ));
        } else {
            painter.add(Shape::line(
                pts.clone(),
                Stroke::new(3.5, COLOR_MOTION_PATH_OUTLINE),
            ));
            painter.add(Shape::line(
                pts.clone(),
                Stroke::new(1.75, COLOR_MOTION_PATH_LINE),
            ));
        }
    }

    // 2b. Per-frame speed-density tick dots.
    for &tp in &ticks {
        painter.circle_filled(tp, 2.0, COLOR_MOTION_PATH_OUTLINE);
        painter.circle_filled(tp, 1.35, COLOR_MOTION_PATH_LINE);
    }

    // 2c. Bezier / velocity tangent handles.
    for (idx, node) in key_nodes.iter().enumerate() {
        let Some(sp) = node.screen else {
            continue;
        };
        let show_all = should_show_handles_for(idx, node);
        for h_opt in [node.in_handle.as_ref(), node.out_handle.as_ref()] {
            let Some(h) = h_opt else {
                continue;
            };
            if !h.is_bezier && !show_all {
                continue;
            }
            let is_active_h = hovered == Some(MotionPathHover::Tangent(idx, h.is_out))
                || active_drag_frame.is_some_and(|(f, hk)| {
                    (f - node.frame).abs() < 1e-6
                        && matches!(
                            (hk, h.is_out),
                            (MotionPathHandleKind::OutTangent, true)
                                | (MotionPathHandleKind::InTangent, false)
                        )
                });
            let alpha = if h.is_bezier || is_active_h { 255 } else { 180 };
            let handle_col = Color32::from_rgba_unmultiplied(
                COLOR_MOTION_TANGENT.r(),
                COLOR_MOTION_TANGENT.g(),
                COLOR_MOTION_TANGENT.b(),
                alpha,
            );
            painter.line_segment([sp, h.screen], Stroke::new(3.0, COLOR_MOTION_PATH_OUTLINE));
            painter.line_segment([sp, h.screen], Stroke::new(1.25, handle_col));
            let knob_r = if is_active_h { 4.4 } else { 3.5 };
            painter.circle_filled(h.screen, knob_r + 1.1, COLOR_MOTION_PATH_OUTLINE);
            painter.circle_filled(h.screen, knob_r, handle_col);
        }
    }

    // 2d. Active playhead marker ring on the path.
    if let Some(pp) = playhead_screen {
        painter.circle_stroke(pp, 5.5, Stroke::new(3.5, COLOR_MOTION_PATH_OUTLINE));
        painter.circle_stroke(pp, 5.5, Stroke::new(1.75, COLOR_MOTION_PLAYHEAD));
    }

    // 2e. Keyframe diamonds.
    for (idx, node) in key_nodes.iter().enumerate() {
        let Some(sp) = node.screen else {
            continue;
        };
        let is_current = (node.frame - cur_local).abs() < 0.5;
        let is_hovered = hovered == Some(MotionPathHover::Keyframe(idx));
        let is_dragged = active_drag_frame.is_some_and(|(f, hk)| {
            (f - node.frame).abs() < 1e-6 && hk == MotionPathHandleKind::Keyframe
        });
        let emphasized = is_current || is_hovered || is_dragged;
        let radius = if emphasized { 6.4 } else { 5.0 };
        let fill = if emphasized {
            COLOR_MOTION_ACTIVE
        } else {
            COLOR_MOTION_KEY_FILL
        };
        let stroke = if emphasized {
            Stroke::new(1.5, Color32::BLACK)
        } else {
            Stroke::new(1.5, COLOR_MOTION_PATH_LINE)
        };
        paint_motion_path_diamond(&painter, sp, radius, fill, stroke);
    }

    // 2f. Shift-constrained axis guide & hover/drag `F<frame>` tooltip.
    let mut tooltip_info: Option<(Pos2, String)> = None;
    if let ViewportDragState::MotionPathKey(ref drag) = state.drag_state
        && drag.target_id == target.target_id
        && let Some(node) = key_nodes
            .iter()
            .find(|n| (n.frame - drag.local_frame).abs() < 1e-6)
    {
        let timeline_f = target.frame_offset + drag.local_frame;
        let mut label = format_motion_path_frame_label(timeline_f);
        if drag.handle_kind == MotionPathHandleKind::Keyframe && shift_down && drag.changed {
            let delta = drag.current_pos - drag.orig_pos;
            let (_, axis_opt) = constrain_motion_path_delta(delta, drag.is_3d, true);
            if let Some(axis) = axis_opt {
                let (axis_name, axis_vec, axis_col) = match axis {
                    0 => ("X", Vec3::X, COLOR_GIZMO_X),
                    1 => ("Y", Vec3::Y, COLOR_GIZMO_Y),
                    _ => ("Z", Vec3::Z, COLOR_GIZMO_Z),
                };
                label.push_str(" · ");
                label.push_str(axis_name);
                if drag.is_3d {
                    if let Some(cam) = active_cam.as_ref() {
                        let world_o = node.parent_world.transform_point3(drag.orig_pos);
                        let span_world =
                            (cam.world_units_per_px(world_o, canvas_rect) * 180.0).max(10.0);
                        let world_a = node
                            .parent_world
                            .transform_point3(drag.orig_pos - axis_vec * span_world);
                        let world_b = node
                            .parent_world
                            .transform_point3(drag.orig_pos + axis_vec * span_world);
                        if let Some([pa, pb]) = clip_and_project_3d_segment(
                            cam.view_proj,
                            world_a,
                            world_b,
                            canvas_rect,
                        ) {
                            painter.line_segment(
                                [
                                    scene_2d_tf.apply_to_canvas_point(pa, canvas_rect, ratio),
                                    scene_2d_tf.apply_to_canvas_point(pb, canvas_rect, ratio),
                                ],
                                Stroke::new(1.25, axis_col),
                            );
                        }
                    }
                } else if let Some(sp) = node.screen {
                    let seg = if axis == 0 {
                        [
                            pos2(visible_canvas.left(), sp.y),
                            pos2(visible_canvas.right(), sp.y),
                        ]
                    } else {
                        [
                            pos2(sp.x, visible_canvas.top()),
                            pos2(sp.x, visible_canvas.bottom()),
                        ]
                    };
                    painter.line_segment(seg, Stroke::new(1.25, axis_col));
                }
            }
        }
        let anchor = match drag.handle_kind {
            MotionPathHandleKind::Keyframe => node.screen,
            MotionPathHandleKind::InTangent => node.in_handle.as_ref().map(|h| h.screen),
            MotionPathHandleKind::OutTangent => node.out_handle.as_ref().map(|h| h.screen),
        };
        if let Some(a) = anchor {
            tooltip_info = Some((a, label));
        }
    } else if let Some(hov) = hovered {
        match hov {
            MotionPathHover::Keyframe(idx) => {
                let node = &key_nodes[idx];
                ui.ctx().set_cursor_icon(if target.locked {
                    CursorIcon::PointingHand
                } else {
                    CursorIcon::Move
                });
                if let Some(sp) = node.screen {
                    tooltip_info = Some((
                        sp,
                        format_motion_path_frame_label(target.frame_offset + node.frame),
                    ));
                }
            }
            MotionPathHover::Tangent(idx, is_out) => {
                let node = &key_nodes[idx];
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                let h_opt = if is_out {
                    node.out_handle.as_ref()
                } else {
                    node.in_handle.as_ref()
                };
                if let Some(h) = h_opt {
                    let prefix = if is_out { "Out" } else { "In" };
                    let f_lbl = format_motion_path_frame_label(target.frame_offset + node.frame);
                    tooltip_info = Some((h.screen, format!("{prefix} · {f_lbl}")));
                }
            }
        }
    }
    if let Some((anchor, label)) = tooltip_info {
        paint_motion_path_tooltip(&painter, anchor, &label, visible_canvas);
    }

    // Phase 3: Gesture start, active drag mutation, click-to-seek, and Alt-click Bezier toggle.
    if primary_pressed
        && matches!(state.drag_state, ViewportDragState::None)
        && let (Some(hov), Some(ptr)) = (hovered, hit_pos)
    {
        match hov {
            MotionPathHover::Tangent(idx, is_out) => {
                if !target.locked
                    && session
                        .begin_transaction("Edit Motion Path Tangent")
                        .is_ok()
                {
                    let node = &key_nodes[idx];
                    state.drag_state = ViewportDragState::MotionPathKey(MotionPathDrag {
                        target_id: target.target_id.clone(),
                        is_3d: target.is_3d,
                        local_frame: node.frame,
                        tween: node.tween,
                        handle_kind: if is_out {
                            MotionPathHandleKind::OutTangent
                        } else {
                            MotionPathHandleKind::InTangent
                        },
                        orig_pos: node.value,
                        current_pos: node.value,
                        orig_control_points: node.control_points,
                        continuous: !alt_down && node.continuous_tangent,
                        last_pointer: ptr,
                        changed: false,
                    });
                }
            }
            MotionPathHover::Keyframe(idx) => {
                let node = &key_nodes[idx];
                if target.locked {
                    // On locked tracks, clicking a keyframe diamond still jumps the playhead.
                    let timeline_frame = target.frame_offset + node.frame;
                    let total_frames = session.document().sequence_length;
                    session.playback.set_frame(timeline_frame, total_frames);
                    action.force_refresh = true;
                    return true;
                }
                if session
                    .begin_transaction("Edit Motion Path Keyframe")
                    .is_ok()
                {
                    state.drag_state = ViewportDragState::MotionPathKey(MotionPathDrag {
                        target_id: target.target_id.clone(),
                        is_3d: target.is_3d,
                        local_frame: node.frame,
                        tween: node.tween,
                        handle_kind: MotionPathHandleKind::Keyframe,
                        orig_pos: node.value,
                        current_pos: node.value,
                        orig_control_points: node.control_points,
                        continuous: node.continuous_tangent,
                        last_pointer: ptr,
                        changed: false,
                    });
                }
            }
        }
    }

    let current = std::mem::take(&mut state.drag_state);
    if let ViewportDragState::MotionPathKey(mut drag) = current {
        let node_opt = key_nodes
            .iter()
            .find(|n| (n.frame - drag.local_frame).abs() < 1e-6);

        if let Some(pos) = pointer_pos {
            let total_delta = pos - drag.last_pointer;
            if !drag.changed && total_delta.length() >= MOTION_PATH_DRAG_THRESHOLD_PX {
                drag.changed = true;
            }
            if drag.changed {
                match drag.handle_kind {
                    MotionPathHandleKind::Keyframe => {
                        if drag.is_3d {
                            if let Some(cam) = active_cam.as_ref()
                                && let (Some(press_cam_pos), Some(cur_cam_pos)) = (
                                    scene_2d_tf.unapply_from_canvas_point(
                                        drag.last_pointer,
                                        canvas_rect,
                                        ratio,
                                    ),
                                    scene_2d_tf.unapply_from_canvas_point(pos, canvas_rect, ratio),
                                )
                            {
                                let parent_m =
                                    node_opt.map_or(target.parent_world, |n| n.parent_world);
                                if let Some(local_delta) = unproject_motion_path_drag_3d(
                                    cam,
                                    parent_m,
                                    drag.orig_pos,
                                    press_cam_pos,
                                    cur_cam_pos,
                                    canvas_rect,
                                ) {
                                    let (constrained, _) =
                                        constrain_motion_path_delta(local_delta, true, shift_down);
                                    drag.current_pos = drag.orig_pos + constrained;
                                    let val = json!([
                                        clean_json_f64(drag.current_pos.x),
                                        clean_json_f64(drag.current_pos.y),
                                        clean_json_f64(drag.current_pos.z)
                                    ]);
                                    let _ = session.execute(Command::SetKeyframe {
                                        target_id: drag.target_id.clone(),
                                        property: "position".to_string(),
                                        frame: drag.local_frame,
                                        value: val,
                                        tween: Some(drag.tween),
                                    });
                                    action.transform_modified = true;
                                }
                            }
                        } else {
                            let raw_delta =
                                Vec3::new(total_delta.x / ratio, -total_delta.y / ratio, 0.0);
                            let (constrained, _) =
                                constrain_motion_path_delta(raw_delta, false, shift_down);
                            drag.current_pos = drag.orig_pos + constrained;
                            let val = json!([
                                clean_json_f64(drag.current_pos.x),
                                clean_json_f64(drag.current_pos.y)
                            ]);
                            let _ = session.execute(Command::SetKeyframe {
                                target_id: drag.target_id.clone(),
                                property: "position".to_string(),
                                frame: drag.local_frame,
                                value: val,
                                tween: Some(drag.tween),
                            });
                            action.transform_modified = true;
                        }
                    }
                    MotionPathHandleKind::InTangent | MotionPathHandleKind::OutTangent => {
                        if alt_down {
                            drag.continuous = false;
                        }
                        let is_out = drag.handle_kind == MotionPathHandleKind::OutTangent;
                        if let Some(node) = node_opt
                            && let Some(key_sp) = node.screen
                        {
                            let h_opt = if is_out {
                                node.out_handle.as_ref()
                            } else {
                                node.in_handle.as_ref()
                            };
                            if let Some(h) = h_opt {
                                let seg_screen = h.neighbor_screen - key_sp;
                                let seg_screen_len = seg_screen.length().max(12.0);
                                let along_dir = seg_screen / seg_screen_len;
                                let mut perp_dir = vec2(-along_dir.y, along_dir.x);
                                if perp_dir.y > 0.0 {
                                    perp_dir = -perp_dir;
                                }
                                let along_px = total_delta.dot(along_dir);
                                let perp_px = total_delta.dot(perp_dir);
                                let value_per_px = if drag.is_3d {
                                    active_cam.as_ref().map_or(0.25, |cam| {
                                        let w_kf = node.parent_world.transform_point3(node.value);
                                        f64::from(cam.world_units_per_px(w_kf, canvas_rect))
                                    })
                                } else {
                                    1.0 / f64::from(ratio.max(0.1))
                                };

                                let mut cp = drag.orig_control_points;
                                if is_out {
                                    let base_dt = if h.is_bezier {
                                        drag.orig_control_points[1][0].max(0.5)
                                    } else {
                                        h.span / 3.0
                                    };
                                    let base_dv = if h.is_bezier {
                                        drag.orig_control_points[1][1]
                                    } else {
                                        0.0
                                    };
                                    let next_dt = (base_dt
                                        + f64::from(along_px)
                                            * (h.span / f64::from(seg_screen_len)))
                                    .min(h.span)
                                    .max(h.span.min(0.5));
                                    let next_dv = if shift_down {
                                        0.0
                                    } else {
                                        base_dv + f64::from(perp_px) * value_per_px
                                    };
                                    cp[1] = [next_dt, next_dv];
                                    if drag.continuous && node.kidx > 0 {
                                        let dt_in = if drag.orig_control_points[0][0] < -0.5 {
                                            drag.orig_control_points[0][0]
                                        } else {
                                            -next_dt
                                        };
                                        cp[0] = [dt_in, next_dv * (dt_in / next_dt)];
                                    }
                                    let _ = session.set_keyframe_bezier_handles(
                                        &drag.target_id,
                                        "position",
                                        drag.local_frame,
                                        cp,
                                        drag.continuous,
                                        None,
                                    );
                                    if !h.is_bezier && !is_hold_tween(h.neighbor_tween) {
                                        let _ = session.set_keyframe_bezier_handles(
                                            &drag.target_id,
                                            "position",
                                            h.neighbor_frame,
                                            h.neighbor_cp,
                                            h.neighbor_continuous,
                                            Some(to_bezier_tween(h.neighbor_tween)),
                                        );
                                    }
                                } else {
                                    let base_dt = if h.is_bezier {
                                        drag.orig_control_points[0][0].min(-0.5)
                                    } else {
                                        -h.span / 3.0
                                    };
                                    let base_dv = if h.is_bezier {
                                        drag.orig_control_points[0][1]
                                    } else {
                                        0.0
                                    };
                                    let next_dt = (base_dt
                                        - f64::from(along_px)
                                            * (h.span / f64::from(seg_screen_len)))
                                    .max(-h.span)
                                    .min(-h.span.min(0.5));
                                    let next_dv = if shift_down {
                                        0.0
                                    } else {
                                        base_dv + f64::from(perp_px) * value_per_px
                                    };
                                    cp[0] = [next_dt, next_dv];
                                    if drag.continuous && node.kidx + 1 < target.keyframes.len() {
                                        let dt_out = if drag.orig_control_points[1][0] > 0.5 {
                                            drag.orig_control_points[1][0]
                                        } else {
                                            -next_dt
                                        };
                                        cp[1] = [dt_out, next_dv * (dt_out / next_dt)];
                                    }
                                    let _ = session.set_keyframe_bezier_handles(
                                        &drag.target_id,
                                        "position",
                                        drag.local_frame,
                                        cp,
                                        drag.continuous,
                                        Some(to_bezier_tween(drag.tween)),
                                    );
                                }
                                action.transform_modified = true;
                            }
                        }
                    }
                }
            }
        }

        if primary_down {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            state.drag_state = ViewportDragState::MotionPathKey(drag);
            return true;
        }

        // Pointer released: handle Alt-click Linear/Bezier toggle, plain click-to-seek, or drag commit.
        if !drag.changed && drag.handle_kind == MotionPathHandleKind::Keyframe {
            if alt_down && let Some(node) = node_opt {
                let mut toggled = false;
                let prev_kf = node
                    .kidx
                    .checked_sub(1)
                    .and_then(|i| target.keyframes.get(i));
                let next_kf = target.keyframes.get(node.kidx + 1);
                let in_is_bezier = prev_kf.is_some() && is_bezier_tween(node.tween);
                let out_is_bezier = next_kf.is_some_and(|nk| is_bezier_tween(nk.tween));
                let to_linear = in_is_bezier || out_is_bezier;

                if to_linear {
                    if in_is_bezier {
                        let _ = session.set_keyframe_bezier_handles(
                            &drag.target_id,
                            "position",
                            node.frame,
                            node.control_points,
                            node.continuous_tangent,
                            Some(1),
                        );
                        toggled = true;
                    }
                    if let Some(nk) = next_kf
                        && out_is_bezier
                    {
                        let _ = session.set_keyframe_bezier_handles(
                            &drag.target_id,
                            "position",
                            nk.frame,
                            nk.control_points,
                            nk.continuous_tangent,
                            Some(1),
                        );
                        toggled = true;
                    }
                } else {
                    let mut cp = node.control_points;
                    if let Some(pk) = prev_kf
                        && !is_hold_tween(node.tween)
                    {
                        let span = (node.frame - pk.frame).max(1.0);
                        cp[0] = [-span / 3.0, 0.0];
                        let _ = session.set_keyframe_bezier_handles(
                            &drag.target_id,
                            "position",
                            node.frame,
                            cp,
                            true,
                            Some(to_bezier_tween(node.tween)),
                        );
                        toggled = true;
                    }
                    if let Some(nk) = next_kf
                        && !is_hold_tween(nk.tween)
                    {
                        let span = (nk.frame - node.frame).max(1.0);
                        cp[1] = [span / 3.0, 0.0];
                        let _ = session.set_keyframe_bezier_handles(
                            &drag.target_id,
                            "position",
                            node.frame,
                            cp,
                            true,
                            None,
                        );
                        let _ = session.set_keyframe_bezier_handles(
                            &drag.target_id,
                            "position",
                            nk.frame,
                            nk.control_points,
                            nk.continuous_tangent,
                            Some(to_bezier_tween(nk.tween)),
                        );
                        toggled = true;
                    }
                }
                if session.history.is_in_transaction() {
                    let _ = session.commit_transaction(toggled);
                }
                if toggled {
                    action.transform_modified = true;
                }
            } else {
                if session.history.is_in_transaction() {
                    let _ = session.commit_transaction(false);
                }
                let timeline_frame = target.frame_offset + drag.local_frame;
                let total_frames = session.document().sequence_length;
                session.playback.set_frame(timeline_frame, total_frames);
                action.force_refresh = true;
            }
            return true;
        }

        if session.history.is_in_transaction() {
            let _ = session.commit_transaction(drag.changed);
        }
        return true;
    }

    state.drag_state = current;
    false
}
