use super::*;

#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_and_paint_bezier_paths(
    ui: &mut Ui,
    session: &mut Session,
    state: &mut ViewportState,
    panel_rect: Rect,
    canvas_rect: Rect,
    seq_w: f32,
    seq_h: f32,
    force_edit: bool,
    pointer_in_hud: bool,
    action: &mut ViewportAction,
) -> bool {
    state.bezier_context_menu_opened_this_frame = false;
    let Some(clip_tf) = active_single_video_clip_transform(session) else {
        state.bezier_marquee = None;
        state.bezier_context_menu = None;
        return false;
    };
    let local_frame = session.playback.current_frame - clip_tf.clip_start;
    let mut contours = collect_editable_contours_for_clip(session, &clip_tf.clip_id, local_frame);
    if contours.is_empty() {
        state.bezier_marquee = None;
        state.bezier_context_menu = None;
        return false;
    }
    if state
        .bezier_marquee
        .as_ref()
        .is_some_and(|m| m.clip_id != clip_tf.clip_id || clip_tf.locked)
    {
        state.bezier_marquee = None;
    }
    if state
        .bezier_context_menu
        .as_ref()
        .is_some_and(|m| m.clip_id != clip_tf.clip_id || clip_tf.locked)
    {
        state.bezier_context_menu = None;
    }

    let painter = ui.painter().with_clip_rect(panel_rect);
    let paint_all =
        |state: &ViewportState, contours: &[EditableBezierContour], active_part, hover_pos| {
            paint_editable_contours(
                &painter,
                &clip_tf,
                contours,
                state.selected_path_vertex.as_ref(),
                state.selected_path_vertices.as_ref(),
                canvas_rect,
                seq_w,
                seq_h,
                force_edit,
                state.path_point_size,
                state.path_handle_size,
                active_part,
                hover_pos,
            );
        };
    let mapper_of = |c: &EditableBezierContour| {
        CanvasPathMapper::from_clip(&clip_tf, seq_w, seq_h, canvas_rect, c.space, c.group_affine)
    };

    let wants_kb = ui.ctx().egui_wants_keyboard_input();
    let (
        pointer_pos,
        press_origin,
        primary_pressed,
        primary_down,
        secondary_pressed,
        double_clicked,
        modifiers,
        space_down,
    ) = ui.input(|i| {
        (
            i.pointer.latest_pos(),
            i.pointer.press_origin(),
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.secondary_pressed(),
            i.pointer.button_double_clicked(PointerButton::Primary),
            i.modifiers,
            !wants_kb && i.key_down(egui::Key::Space),
        )
    });

    // Delete / Backspace removes selected vertices across all selected masks/paths.
    let sel_map = state.active_bezier_selection_map(&clip_tf.clip_id);
    if !wants_kb && !clip_tf.locked && !sel_map.is_empty() {
        let del = ui.ctx().input_mut(|i| {
            i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)
                || i.consume_key(egui::Modifiers::NONE, egui::Key::Backspace)
        });
        if del {
            if delete_selected_vertices(
                session,
                state,
                &clip_tf.clip_id,
                &contours,
                &sel_map,
                local_frame,
                action,
            ) {
                contours =
                    collect_editable_contours_for_clip(session, &clip_tf.clip_id, local_frame);
            }
            paint_all(state, &contours, None, pointer_pos);
            return true;
        }
    }

    // Active drag update before painting.
    let current_drag = std::mem::take(&mut state.drag_state);
    if let ViewportDragState::BezierEdit(mut drag) = current_drag {
        let mut guides = Vec::new();
        if let Some(pos) = pointer_pos {
            let (updated, g) = apply_bezier_drag_step(
                session,
                &clip_tf,
                &contours,
                &mut drag,
                pos,
                modifiers,
                canvas_rect,
                seq_w,
                seq_h,
                local_frame,
                action,
            );
            guides = g;
            if updated {
                contours =
                    collect_editable_contours_for_clip(session, &clip_tf.clip_id, local_frame);
            }
        }
        paint_path_snap_guides(&painter, canvas_rect, &guides);
        paint_all(state, &contours, Some(drag.part), pointer_pos);
        if primary_down {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            state.drag_state = ViewportDragState::BezierEdit(drag);
            return true;
        }
        if session.history.is_in_transaction() {
            let _ = session.commit_transaction(drag.changed);
        }
        return drag.changed;
    }
    state.drag_state = current_drag;

    // Active marquee box selection.
    if let Some(mut marquee) = state.bezier_marquee.take() {
        if let Some(pos) = pointer_pos {
            marquee.current_screen = pos;
        }
        let dragged = marquee.start_screen.distance(marquee.current_screen) >= 3.0;
        if dragged {
            apply_bezier_marquee_selection(
                &mut marquee,
                &contours,
                &clip_tf,
                canvas_rect,
                seq_w,
                seq_h,
                state,
            );
        }
        paint_all(state, &contours, None, pointer_pos);
        if dragged {
            let mr = Rect::from_two_pos(marquee.start_screen, marquee.current_screen);
            painter.rect_filled(
                mr,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(0x58, 0xa6, 0xff, 32),
            );
            painter.rect_stroke(
                mr,
                CornerRadius::ZERO,
                Stroke::new(1.0, Color32::from_rgb(0x58, 0xa6, 0xff)),
                StrokeKind::Inside,
            );
        }
        if primary_down {
            if dragged {
                ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            }
            state.bezier_marquee = Some(marquee);
            return force_edit || dragged;
        }
        if !dragged && !marquee.shift_additive {
            state.clear_path_vertex_selection();
        }
        return force_edit || dragged;
    }

    paint_all(state, &contours, None, pointer_pos);
    if state.bezier_context_menu.is_some()
        && show_bezier_context_menu(ui, session, state, &clip_tf, &contours, local_frame, action)
    {
        return true;
    }
    if clip_tf.locked
        || space_down
        || pointer_in_hud
        || !matches!(state.drag_state, ViewportDragState::None)
    {
        return false;
    }
    let Some(pos) = pointer_pos else {
        return false;
    };
    let hit_pos = if primary_pressed || secondary_pressed {
        press_origin.unwrap_or(pos)
    } else {
        pos
    };
    if !pointer_hits_viewport(ui, hit_pos, panel_rect) {
        return false;
    }

    // Right-click context menu.
    if secondary_pressed {
        let mut opened = None;
        'outer: for c in contours.iter().filter(|c| !c.locked) {
            let m = mapper_of(c);
            for (vi, v) in c.vertices.iter().enumerate() {
                if hit_pos.distance(m.source_to_screen(v.point)) <= state.path_point_size + 5.5 {
                    if !state
                        .selected_vertex_indices_for(&clip_tf.clip_id, &c.source)
                        .contains(&vi)
                    {
                        state.select_single_path_vertex(
                            clip_tf.clip_id.clone(),
                            c.source.clone(),
                            vi,
                        );
                    }
                    opened = Some(BezierContextMenu {
                        clip_id: clip_tf.clip_id.clone(),
                        source: c.source.clone(),
                        vertex_index: Some(vi),
                        screen_pos: hit_pos,
                    });
                    break 'outer;
                }
            }
        }
        if opened.is_none() {
            for c in contours.iter().filter(|c| !c.locked) {
                if hit_test_contour_segment(hit_pos, &c.vertices, c.closed, &mapper_of(c), 8.0)
                    .is_some()
                {
                    opened = Some(BezierContextMenu {
                        clip_id: clip_tf.clip_id.clone(),
                        source: c.source.clone(),
                        vertex_index: None,
                        screen_pos: hit_pos,
                    });
                    break;
                }
            }
        }
        if let Some(menu) = opened {
            state.bezier_context_menu = Some(menu);
            state.bezier_context_menu_opened_this_frame = true;
            let _ = show_bezier_context_menu(
                ui,
                session,
                state,
                &clip_tf,
                &contours,
                local_frame,
                action,
            );
            return true;
        }
    }

    // 1. Tangent handles.
    for c in contours.iter().filter(|c| !c.locked) {
        let m = mapper_of(c);
        for (vi, v) in c.vertices.iter().enumerate() {
            let a_s = m.source_to_screen(v.point);
            let a_d = hit_pos.distance(a_s);
            let check = |h: [f64; 2]| {
                if h[0].hypot(h[1]) <= 1e-3 {
                    return false;
                }
                let hs = m.source_to_screen([v.point[0] + h[0], v.point[1] + h[1]]);
                let hd = hit_pos.distance(hs);
                a_s.distance(hs) > 6.0 && hd <= state.path_handle_size + 5.0 && hd < a_d
            };
            let part = if check(v.in_h) {
                Some(BezierDragPart::InHandle(vi))
            } else if check(v.out_h) {
                Some(BezierDragPart::OutHandle(vi))
            } else {
                None
            };
            if let Some(part) = part {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
                if primary_pressed {
                    state.select_single_path_vertex(clip_tf.clip_id.clone(), c.source.clone(), vi);
                    let map = BTreeMap::from([(c.source.clone(), BTreeSet::from([vi]))]);
                    return begin_bezier_drag(
                        session,
                        state,
                        &clip_tf,
                        &contours,
                        c.source.clone(),
                        part,
                        "Edit Bezier Handle",
                        hit_pos,
                        pos,
                        modifiers,
                        &map,
                        None,
                        canvas_rect,
                        seq_w,
                        seq_h,
                        local_frame,
                        action,
                    );
                }
                return false;
            }
        }
    }

    // 2. Anchor points (Shift-click accumulates across multiple masks/paths).
    for c in contours.iter().filter(|c| !c.locked) {
        let m = mapper_of(c);
        for (vi, v) in c.vertices.iter().enumerate() {
            if hit_pos.distance(m.source_to_screen(v.point)) <= state.path_point_size + 5.5 {
                ui.ctx().set_cursor_icon(CursorIcon::Move);
                if double_clicked || (primary_pressed && modifiers.alt) {
                    let (mut verts, mut modes) = (c.vertices.clone(), c.vertex_modes.clone());
                    let next = if matches!(modes[vi].as_str(), "smooth" | "symmetric") {
                        "corner"
                    } else {
                        "smooth"
                    };
                    apply_vertex_mode_to_contour(&mut verts, &mut modes, vi, next, c.closed);
                    if commit_contour_edit(
                        session,
                        &clip_tf.clip_id,
                        &c.source,
                        &verts,
                        &c.vertex_ids,
                        &modes,
                        c.closed,
                        local_frame,
                    ) {
                        state.select_single_path_vertex(
                            clip_tf.clip_id.clone(),
                            c.source.clone(),
                            vi,
                        );
                        action.transform_modified = true;
                    }
                    return true;
                }
                if primary_pressed {
                    let drag_map = if modifiers.shift {
                        if !state.toggle_path_vertex_selection(
                            clip_tf.clip_id.clone(),
                            c.source.clone(),
                            vi,
                        ) {
                            return true;
                        }
                        state.active_bezier_selection_map(&clip_tf.clip_id)
                    } else if sel_map.get(&c.source).is_some_and(|s| s.contains(&vi)) {
                        sel_map.clone()
                    } else {
                        state.select_single_path_vertex(
                            clip_tf.clip_id.clone(),
                            c.source.clone(),
                            vi,
                        );
                        BTreeMap::from([(c.source.clone(), BTreeSet::from([vi]))])
                    };
                    return begin_bezier_drag(
                        session,
                        state,
                        &clip_tf,
                        &contours,
                        c.source.clone(),
                        BezierDragPart::Anchor(vi),
                        "Move Bezier Vertex",
                        hit_pos,
                        pos,
                        modifiers,
                        &drag_map,
                        None,
                        canvas_rect,
                        seq_w,
                        seq_h,
                        local_frame,
                        action,
                    );
                }
                return false;
            }
        }
    }

    // 3. Multi-vertex Free Transform box handles.
    let bbox = compute_multi_selected_vertices_box(
        &clip_tf,
        &contours,
        &sel_map,
        canvas_rect,
        seq_w,
        seq_h,
    );
    if let Some(bbox) = bbox
        && let Some((part, hs, opp)) = bbox.hit_test(hit_pos)
    {
        ui.ctx().set_cursor_icon(match part {
            BezierDragPart::BoxRotate => CursorIcon::Grab,
            BezierDragPart::BoxScale { sx, sy } if sx == sy => CursorIcon::ResizeNwSe,
            _ => CursorIcon::ResizeNeSw,
        });
        if primary_pressed && let Some(primary_src) = sel_map.keys().next().cloned() {
            let lbl = if matches!(part, BezierDragPart::BoxRotate) {
                "Rotate Bezier Vertices"
            } else {
                "Scale Bezier Vertices"
            };
            return begin_bezier_drag(
                session,
                state,
                &clip_tf,
                &contours,
                primary_src,
                part,
                lbl,
                hit_pos,
                pos,
                modifiers,
                &sel_map,
                Some((bbox.pivot, hs, opp)),
                canvas_rect,
                seq_w,
                seq_h,
                local_frame,
                action,
            );
        }
        return false;
    }

    // 4. Bezier segments (click to split in Edit mode, Shift-drag to move contour).
    if force_edit || modifiers.command || modifiers.ctrl {
        for c in contours.iter().filter(|c| !c.locked) {
            if let Some((seg_idx, t, _)) =
                hit_test_contour_segment(hit_pos, &c.vertices, c.closed, &mapper_of(c), 7.0)
            {
                if modifiers.shift {
                    ui.ctx().set_cursor_icon(CursorIcon::Move);
                    if primary_pressed {
                        let map = BTreeMap::from([(c.source.clone(), BTreeSet::from([0]))]);
                        return begin_bezier_drag(
                            session,
                            state,
                            &clip_tf,
                            &contours,
                            c.source.clone(),
                            BezierDragPart::WholeContour,
                            "Move Bezier Path",
                            hit_pos,
                            pos,
                            modifiers,
                            &map,
                            None,
                            canvas_rect,
                            seq_w,
                            seq_h,
                            local_frame,
                            action,
                        );
                    }
                } else {
                    ui.ctx().set_cursor_icon(CursorIcon::Cell);
                    if primary_pressed {
                        return split_existing_segment(
                            session,
                            state,
                            &clip_tf.clip_id,
                            c,
                            seg_idx,
                            t,
                            local_frame,
                            action,
                        );
                    }
                }
            }
        }
    }

    // 5. Dragging inside multi-vertex transform box translates all selected vertices across masks.
    if !modifiers.shift
        && let Some(bbox) = bbox
        && bbox.rect.contains(hit_pos)
    {
        ui.ctx().set_cursor_icon(CursorIcon::Move);
        if primary_pressed
            && let Some((ps, fs)) = sel_map.iter().next()
            && let Some(&fi) = fs.iter().next()
        {
            return begin_bezier_drag(
                session,
                state,
                &clip_tf,
                &contours,
                ps.clone(),
                BezierDragPart::Anchor(fi),
                "Move Bezier Vertices",
                hit_pos,
                pos,
                modifiers,
                &sel_map,
                None,
                canvas_rect,
                seq_w,
                seq_h,
                local_frame,
                action,
            );
        }
        return false;
    }

    // 6. Marquee selection across unlocked contours.
    let can_marquee = force_edit
        || (!session.playback.transform_controls_2d && !is_editing_camera_active(session));
    if primary_pressed && can_marquee {
        let initial_selection = (!sel_map.is_empty()).then(|| BezierVertexSelection {
            clip_id: clip_tf.clip_id.clone(),
            by_source: sel_map,
        });
        let mut marquee = BezierMarqueeState {
            clip_id: clip_tf.clip_id.clone(),
            start_screen: hit_pos,
            current_screen: pos,
            shift_additive: modifiers.shift,
            initial_selection,
        };
        let dragged = marquee.start_screen.distance(marquee.current_screen) >= 3.0;
        if force_edit && !modifiers.shift {
            state.clear_path_vertex_selection();
        }
        if dragged {
            apply_bezier_marquee_selection(
                &mut marquee,
                &contours,
                &clip_tf,
                canvas_rect,
                seq_w,
                seq_h,
                state,
            );
            let mr = Rect::from_two_pos(marquee.start_screen, marquee.current_screen);
            painter.rect_filled(
                mr,
                CornerRadius::ZERO,
                Color32::from_rgba_unmultiplied(0x58, 0xa6, 0xff, 32),
            );
            painter.rect_stroke(
                mr,
                CornerRadius::ZERO,
                Stroke::new(1.0, Color32::from_rgb(0x58, 0xa6, 0xff)),
                StrokeKind::Inside,
            );
        }
        state.bezier_marquee = Some(marquee);
        return force_edit || dragged;
    }
    false
}
