use super::*;

/// Deletes selected vertices across one or more masks / Shape+ paths in one undo step.
#[allow(clippy::too_many_arguments)]
pub(crate) fn delete_selected_vertices(
    session: &mut Session,
    state: &mut ViewportState,
    clip_id: &str,
    contours: &[EditableBezierContour],
    selected_map: &BTreeMap<PathContourSource, BTreeSet<usize>>,
    local_frame: f64,
    action: &mut ViewportAction,
) -> bool {
    let multi = selected_map.len() > 1;
    let started = multi && session.begin_transaction("Delete Vertices").is_ok();
    let mut changed = false;
    let mut next_sel = BTreeMap::new();
    for c in contours {
        if c.locked {
            continue;
        }
        let Some(sel) = selected_map.get(&c.source) else {
            continue;
        };
        let valid: Vec<usize> = sel
            .iter()
            .copied()
            .filter(|&i| i < c.vertices.len())
            .collect();
        let min_verts = if c.closed { 2 } else { 1 };
        if valid.is_empty() || c.vertices.len().saturating_sub(valid.len()) < min_verts {
            continue;
        }
        let first_removed = valid[0];
        let (mut verts, mut vids, mut modes) = (
            c.vertices.clone(),
            c.vertex_ids.clone(),
            c.vertex_modes.clone(),
        );
        for &idx in valid.iter().rev() {
            verts.remove(idx);
            vids.remove(idx);
            modes.remove(idx);
        }
        if commit_contour_edit_with_op(
            session,
            clip_id,
            &c.source,
            &verts,
            &vids,
            &modes,
            c.closed,
            local_frame,
            &PathTopologyOp::DeleteVertices { indices: valid },
        ) {
            changed = true;
            if !verts.is_empty() {
                next_sel.insert(
                    c.source.clone(),
                    BTreeSet::from([first_removed.min(verts.len() - 1)]),
                );
            }
        }
    }
    if started && session.history.is_in_transaction() {
        let _ = session.commit_transaction(changed);
    }
    if changed {
        state.set_multi_path_vertex_selection(clip_id.to_owned(), next_sel, None);
        action.transform_modified = true;
    }
    changed
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_bezier_marquee_selection(
    marquee: &mut BezierMarqueeState,
    contours: &[EditableBezierContour],
    clip_tf: &ActiveVideoClipTransform,
    canvas_rect: Rect,
    seq_w: f32,
    seq_h: f32,
    state: &mut ViewportState,
) {
    let rect = Rect::from_two_pos(marquee.start_screen, marquee.current_screen);
    let mut next_map: BTreeMap<PathContourSource, BTreeSet<usize>> = if marquee.shift_additive {
        marquee
            .initial_selection
            .as_ref()
            .filter(|init| init.clip_id == clip_tf.clip_id)
            .map(|init| init.by_source.clone())
            .unwrap_or_default()
    } else {
        BTreeMap::new()
    };
    for c in contours {
        if c.locked {
            continue;
        }
        let mapper = CanvasPathMapper::from_clip(
            clip_tf,
            seq_w,
            seq_h,
            canvas_rect,
            c.space,
            c.group_affine,
        );
        let inside: BTreeSet<usize> = c
            .vertices
            .iter()
            .enumerate()
            .filter(|(_, v)| rect.contains(mapper.source_to_screen(v.point)))
            .map(|(i, _)| i)
            .collect();
        if !inside.is_empty() {
            next_map.entry(c.source.clone()).or_default().extend(inside);
        }
    }
    if next_map.is_empty() {
        if !marquee.shift_additive {
            state.clear_path_vertex_selection();
        }
    } else {
        state.set_multi_path_vertex_selection(clip_tf.clip_id.clone(), next_map, None);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn show_bezier_context_menu(
    ui: &mut Ui,
    session: &mut Session,
    state: &mut ViewportState,
    clip_tf: &ActiveVideoClipTransform,
    contours: &[EditableBezierContour],
    local_frame: f64,
    action: &mut ViewportAction,
) -> bool {
    let Some(menu) = state.bezier_context_menu.clone() else {
        return false;
    };
    let Some(contour) = contours.iter().find(|c| {
        c.source == menu.source && !c.locked && !clip_tf.locked && menu.clip_id == clip_tf.clip_id
    }) else {
        state.bezier_context_menu = None;
        return false;
    };
    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.bezier_context_menu = None;
        return true;
    }

    let mut targets = state.selected_vertex_indices_for(&clip_tf.clip_id, &contour.source);
    if targets.is_empty()
        && let Some(vi) = menu.vertex_index
        && vi < contour.vertices.len()
    {
        targets.insert(vi);
    }
    let current_mode = menu
        .vertex_index
        .or_else(|| targets.iter().next().copied())
        .and_then(|i| contour.vertex_modes.get(i))
        .map_or("corner", String::as_str);
    let min_verts = if contour.closed { 2 } else { 1 };
    let can_delete =
        !targets.is_empty() && contour.vertices.len().saturating_sub(targets.len()) >= min_verts;
    let first_vi = menu
        .vertex_index
        .filter(|i| *i < contour.vertices.len())
        .or_else(|| (targets.len() == 1).then(|| *targets.iter().next().unwrap()));

    let vp = ui.ctx().input(|i| i.viewport_rect());
    let (est_w, est_h) = (188.0_f32, 188.0_f32);
    let cx = menu
        .screen_pos
        .x
        .min(vp.right() - est_w - 6.0)
        .max(vp.left() + 4.0)
        .round();
    let cy = menu
        .screen_pos
        .y
        .min(vp.bottom() - est_h - 6.0)
        .max(vp.top() + 4.0)
        .round();

    let (mut close, mut chosen_mode, mut toggle_closed, mut set_first, mut do_delete) =
        (false, None::<&'static str>, false, false, false);
    let area = egui::Area::new(ui.scope_id().with("bezier_context_menu_area"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(cx, cy))
        .show(ui.ctx(), |ui| {
            egui::Frame::NONE
                .fill(Color32::from_rgb(0x24, 0x24, 0x24))
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x3f, 0x3f, 0x3f)))
                .inner_margin(egui::Margin::symmetric(4, 4))
                .show(ui, |ui| {
                    ui.set_min_width(est_w - 8.0);
                    ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                    let item = |ui: &mut Ui, label: &str, enabled: bool, danger: bool| {
                        let (r, resp) = ui.allocate_exact_size(
                            vec2(est_w - 10.0, 22.0),
                            if enabled {
                                Sense::click()
                            } else {
                                Sense::hover()
                            },
                        );
                        let resp = if enabled {
                            resp.on_hover_cursor(CursorIcon::PointingHand)
                        } else {
                            resp
                        };
                        if enabled && resp.hovered() {
                            ui.painter().rect_filled(
                                r,
                                CornerRadius::ZERO,
                                Color32::from_rgb(0x2d, 0x5c, 0x9b),
                            );
                        }
                        let fg = if !enabled {
                            Color32::from_rgb(0x66, 0x66, 0x66)
                        } else if danger && !resp.hovered() {
                            Color32::from_rgb(0xdf, 0x9b, 0x9b)
                        } else if resp.hovered() {
                            Color32::from_rgb(0xf4, 0xf4, 0xf4)
                        } else {
                            Color32::from_rgb(0xdc, 0xdc, 0xdc)
                        };
                        ui.painter().text(
                            pos2(r.left() + 8.0, r.center().y),
                            Align2::LEFT_CENTER,
                            label,
                            FontId::monospace(12.0),
                            fg,
                        );
                        enabled && resp.clicked()
                    };
                    let has = !targets.is_empty();
                    let mark = |on: bool, name: &str| {
                        if has && on {
                            format!("✓ {name}")
                        } else {
                            format!("  {name}")
                        }
                    };
                    if item(
                        ui,
                        &mark(
                            current_mode != "smooth" && current_mode != "symmetric",
                            "Corner",
                        ),
                        has,
                        false,
                    ) {
                        chosen_mode = Some("corner");
                        close = true;
                    }
                    if item(ui, &mark(current_mode == "smooth", "Smooth"), has, false) {
                        chosen_mode = Some("smooth");
                        close = true;
                    }
                    if item(
                        ui,
                        &mark(current_mode == "symmetric", "Symmetric"),
                        has,
                        false,
                    ) {
                        chosen_mode = Some("symmetric");
                        close = true;
                    }
                    ui.separator();
                    if item(
                        ui,
                        if contour.closed {
                            "  Open Path"
                        } else {
                            "  Close Path"
                        },
                        true,
                        false,
                    ) {
                        toggle_closed = true;
                        close = true;
                    }
                    if item(
                        ui,
                        "  Set First Vertex",
                        contour.closed && first_vi.is_some(),
                        false,
                    ) {
                        set_first = true;
                        close = true;
                    }
                    ui.separator();
                    let del_lbl = if targets.len() > 1 {
                        format!("  Delete {} Vertices", targets.len())
                    } else {
                        "  Delete Vertex".to_owned()
                    };
                    if item(ui, &del_lbl, can_delete, true) {
                        do_delete = true;
                        close = true;
                    }
                });
        });

    if let Some(mode) = chosen_mode {
        let (mut verts, mut modes) = (contour.vertices.clone(), contour.vertex_modes.clone());
        for &idx in &targets {
            apply_vertex_mode_to_contour(&mut verts, &mut modes, idx, mode, contour.closed);
        }
        action.transform_modified |= commit_contour_edit(
            session,
            &clip_tf.clip_id,
            &contour.source,
            &verts,
            &contour.vertex_ids,
            &modes,
            contour.closed,
            local_frame,
        );
    } else if toggle_closed {
        action.transform_modified |= commit_contour_edit(
            session,
            &clip_tf.clip_id,
            &contour.source,
            &contour.vertices,
            &contour.vertex_ids,
            &contour.vertex_modes,
            !contour.closed,
            local_frame,
        );
    } else if set_first
        && let Some(index) = first_vi
        && let Ok(clip_uuid) = Uuid::parse_str(&clip_tf.clip_id)
        && session
            .edit_path(clip_uuid, &to_path_target(&contour.source), |p| {
                p.set_first_vertex(index)
            })
            .is_ok()
    {
        state.select_single_path_vertex(clip_tf.clip_id.clone(), contour.source.clone(), 0);
        action.transform_modified = true;
    } else if do_delete {
        let map = BTreeMap::from([(contour.source.clone(), targets)]);
        let _ = delete_selected_vertices(
            session,
            state,
            &clip_tf.clip_id,
            contours,
            &map,
            local_frame,
            action,
        );
    }

    let menu_rect = area.response.rect;
    let inside = ui.input(|i| {
        i.pointer
            .latest_pos()
            .is_some_and(|p| menu_rect.contains(p))
    });
    let clicked_out = !state.bezier_context_menu_opened_this_frame
        && ui.input(|i| {
            (i.pointer.primary_pressed() || i.pointer.secondary_pressed())
                && i.pointer
                    .interact_pos()
                    .or_else(|| i.pointer.latest_pos())
                    .is_some_and(|p| !menu_rect.contains(p))
        });
    if close || clicked_out {
        state.bezier_context_menu = None;
    }
    close || inside
}

#[allow(clippy::too_many_arguments)]
pub(super) fn begin_bezier_drag(
    session: &mut Session,
    state: &mut ViewportState,
    clip_tf: &ActiveVideoClipTransform,
    contours: &[EditableBezierContour],
    primary_source: PathContourSource,
    part: BezierDragPart,
    label: &str,
    hit_pos: Pos2,
    pos: Pos2,
    modifiers: egui::Modifiers,
    drag_map: &BTreeMap<PathContourSource, BTreeSet<usize>>,
    bbox: Option<(Pos2, Pos2, Pos2)>,
    canvas_rect: Rect,
    seq_w: f32,
    seq_h: f32,
    local_frame: f64,
    action: &mut ViewportAction,
) -> bool {
    let Some(pc) = contours.iter().find(|c| c.source == primary_source) else {
        return false;
    };
    if session.begin_transaction(label).is_err() {
        return false;
    }
    let pm = CanvasPathMapper::from_clip(
        clip_tf,
        seq_w,
        seq_h,
        canvas_rect,
        pc.space,
        pc.group_affine,
    );
    let (pivot, handle, opp) = bbox.unwrap_or((Pos2::ZERO, Pos2::ZERO, Pos2::ZERO));
    let mut drag = BezierEditDrag {
        clip_id: clip_tf.clip_id.clone(),
        primary_source,
        part,
        start_source_pos: pm.screen_to_source(hit_pos),
        start_screen_pos: hit_pos,
        targets: build_drag_targets(contours, drag_map),
        changed: false,
        box_pivot_screen: pivot,
        box_handle_screen: handle,
        box_opposite_screen: opp,
        broken_opposite: None,
    };
    if pos.distance(hit_pos) > 0.5 {
        let _ = apply_bezier_drag_step(
            session,
            clip_tf,
            contours,
            &mut drag,
            pos,
            modifiers,
            canvas_rect,
            seq_w,
            seq_h,
            local_frame,
            action,
        );
    }
    state.drag_state = ViewportDragState::BezierEdit(drag);
    true
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn split_existing_segment(
    session: &mut Session,
    state: &mut ViewportState,
    clip_id: &str,
    contour: &EditableBezierContour,
    seg_idx: usize,
    t: f64,
    local_frame: f64,
    action: &mut ViewportAction,
) -> bool {
    if contour.vertices.len() >= 256 {
        return false;
    }
    let next_idx = (seg_idx + 1) % contour.vertices.len();
    let (new_v0, mid, new_v1) =
        subdivide_cubic_bezier(&contour.vertices[seg_idx], &contour.vertices[next_idx], t);
    let (mut verts, mut vids, mut modes) = (
        contour.vertices.clone(),
        contour.vertex_ids.clone(),
        contour.vertex_modes.clone(),
    );
    verts[seg_idx] = new_v0;
    verts[next_idx] = new_v1;
    let insert_pos = seg_idx + 1;
    verts.insert(insert_pos, mid);
    let new_vid = (vids.len() + 1..)
        .map(|n| format!("v{n}"))
        .find(|id| !vids.contains(id))
        .unwrap_or_default();
    vids.insert(insert_pos, new_vid);
    modes.insert(insert_pos, "smooth".to_owned());
    if commit_contour_edit_with_op(
        session,
        clip_id,
        &contour.source,
        &verts,
        &vids,
        &modes,
        contour.closed,
        local_frame,
        &PathTopologyOp::InsertSplit { seg_idx, t },
    ) {
        state.select_single_path_vertex(clip_id.to_owned(), contour.source.clone(), insert_pos);
        action.transform_modified = true;
        true
    } else {
        false
    }
}
