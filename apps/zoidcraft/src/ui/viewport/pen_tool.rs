//! Pen authoring tool: creates masks/Shape+ paths, adds points on segment hover,
//! deletes points on vertex hover (preserving animated keyframes), and snaps with guide lines.

use super::*;
use std::collections::{BTreeMap, BTreeSet};

fn finish_pen_draft(
    session: &mut Session,
    state: &mut ViewportState,
    draft: PenDraftState,
    action: &mut ViewportAction,
) -> bool {
    let close_mask = !draft.is_shape_plus && draft.vertices.len() >= 3;
    if draft.vertices.len() < 2 {
        return false;
    }
    let count = draft.vertices.len();
    if let Some(src) = commit_new_contour(
        session,
        &draft.clip_id,
        draft.is_shape_plus,
        &draft.vertices,
        &draft.vertex_modes,
        close_mask,
    ) {
        state.select_single_path_vertex(draft.clip_id, src, count.saturating_sub(1));
        action.transform_modified = true;
        true
    } else {
        false
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_and_paint_pen_tool(
    ui: &mut Ui,
    session: &mut Session,
    state: &mut ViewportState,
    panel_rect: Rect,
    canvas_rect: Rect,
    seq_w: f32,
    seq_h: f32,
    pointer_in_hud: bool,
    action: &mut ViewportAction,
) -> bool {
    let wants_kb = ui.ctx().egui_wants_keyboard_input();
    let (pointer_pos, primary_pressed, primary_down, modifiers, enter_pressed, esc_pressed) = ui
        .input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.modifiers,
                !wants_kb && i.key_pressed(egui::Key::Enter),
                !wants_kb && i.key_pressed(egui::Key::Escape),
            )
        });
    let visible_canvas = canvas_rect.intersect(panel_rect);
    let on_canvas = !pointer_in_hud
        && pointer_pos.is_some_and(|p| {
            pointer_hits_viewport(ui, p, panel_rect) && visible_canvas.contains(p)
        });

    // Holding Ctrl/Cmd temporarily switches Pen to Selection without discarding the draft.
    if modifiers.command || modifiers.ctrl {
        return handle_and_paint_bezier_paths(
            ui,
            session,
            state,
            panel_rect,
            canvas_rect,
            seq_w,
            seq_h,
            true,
            pointer_in_hud,
            action,
        );
    }

    // With no layer selected, show "Shape" badge; first click creates a Shape+ layer.
    if active_single_video_clip_transform(session).is_none() {
        if on_canvas && let Some(pos) = pointer_pos {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            paint_tool_cursor_badge(
                &ui.painter().with_clip_rect(panel_rect),
                pos,
                "Shape",
                COLOR_SHAPE_PATH,
            );
        }
        if on_canvas
            && primary_pressed
            && matches!(state.drag_state, ViewportDragState::None)
            && session.add_empty_shape_layer().is_ok()
        {
            action.transform_modified = true;
            ui.ctx().request_repaint();
        } else {
            return false;
        }
    }
    let Some(clip_tf) = active_single_video_clip_transform(session) else {
        return false;
    };
    if clip_tf.locked {
        return false;
    }
    let local_frame = session.playback.current_frame - clip_tf.clip_start;
    let is_sp = is_clip_shape_plus(session, &clip_tf.clip_id);
    let mapper = mapper_for_target(Some(&clip_tf), is_sp, seq_w, seq_h, canvas_rect);
    let painter = ui.painter().with_clip_rect(panel_rect);
    let existing = collect_editable_contours_for_clip(session, &clip_tf.clip_id, local_frame);
    if !existing.is_empty() {
        paint_editable_contours(
            &painter,
            &clip_tf,
            &existing,
            state.selected_path_vertex.as_ref(),
            state.selected_path_vertices.as_ref(),
            canvas_rect,
            seq_w,
            seq_h,
            false,
            state.path_point_size,
            state.path_handle_size,
            None,
            None,
        );
    }

    // Hover existing paths when no draft is active: vertex deletes (−), segment adds (+).
    let (hover_vertex, hover_segment) = if state.pen_draft.is_none()
        && on_canvas
        && let Some(pos) = pointer_pos
    {
        let mapper_of = |c: &EditableBezierContour| {
            CanvasPathMapper::from_clip(
                &clip_tf,
                seq_w,
                seq_h,
                canvas_rect,
                c.space,
                c.group_affine,
            )
        };
        let hv = existing.iter().enumerate().find_map(|(ci, c)| {
            if c.locked {
                return None;
            }
            let cm = mapper_of(c);
            c.vertices
                .iter()
                .position(|v| {
                    cm.source_to_screen(v.point).distance(pos) <= state.path_point_size + 5.5
                })
                .map(|vi| (ci, vi))
        });
        let hs = if hv.is_none() {
            existing.iter().enumerate().find_map(|(ci, c)| {
                if c.locked {
                    return None;
                }
                hit_test_contour_segment(pos, &c.vertices, c.closed, &mapper_of(c), 7.0)
                    .map(|(seg_idx, t, _)| (ci, seg_idx, t))
            })
        } else {
            None
        };
        (hv, hs)
    } else {
        (None, None)
    };

    let close_hover = state.pen_draft.as_ref().is_some_and(|d| {
        d.clip_id == clip_tf.clip_id
            && d.vertices.len() >= 2
            && pointer_pos
                .is_some_and(|p| mapper.source_to_screen(d.vertices[0].point).distance(p) <= 10.0)
    });
    let mode_label = if is_sp { "Shape" } else { "Mask" };
    let mode_accent = if is_sp {
        COLOR_SHAPE_PATH
    } else {
        mask_palette_color(existing.len())
    };
    if on_canvas && let Some(pos) = pointer_pos {
        let (cursor, badge, col) = if close_hover {
            (
                CursorIcon::PointingHand,
                format!("{mode_label} ○"),
                mode_accent,
            )
        } else if hover_vertex.is_some() {
            (
                CursorIcon::Crosshair,
                "− Point".to_owned(),
                Color32::from_rgb(0xf4, 0x3f, 0x5e),
            )
        } else if hover_segment.is_some() {
            (
                CursorIcon::Cell,
                "+ Point".to_owned(),
                Color32::from_rgb(0x34, 0xd3, 0x99),
            )
        } else {
            let cur = if state.pen_draft.is_some() {
                CursorIcon::Crosshair
            } else {
                CursorIcon::Cell
            };
            (cur, mode_label.to_owned(), mode_accent)
        };
        ui.ctx().set_cursor_icon(cursor);
        paint_tool_cursor_badge(&painter, pos, &badge, col);
    }

    if esc_pressed && let Some(draft) = state.pen_draft.take() {
        let _ = finish_pen_draft(session, state, draft, action);
        ui.ctx().input_mut(|i| {
            let _ = i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
        });
        return true;
    }
    if enter_pressed && let Some(draft) = state.pen_draft.take() {
        let _ = finish_pen_draft(session, state, draft, action);
        ui.ctx().input_mut(|i| {
            let _ = i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
        });
        return true;
    }

    let snap_targets = collect_snap_targets(
        canvas_rect,
        Some(&clip_tf),
        &existing,
        seq_w,
        seq_h,
        &|_, _| false,
    );
    let mut consumed = false;
    if on_canvas && let Some(pos) = pointer_pos {
        if primary_pressed {
            consumed = true;
            if let Some((ci, vi)) = hover_vertex {
                let c = &existing[ci];
                let map = BTreeMap::from([(c.source.clone(), BTreeSet::from([vi]))]);
                let _ = delete_selected_vertices(
                    session,
                    state,
                    &clip_tf.clip_id,
                    &existing,
                    &map,
                    local_frame,
                    action,
                );
                return true;
            }
            if let Some((ci, seg_idx, t)) = hover_segment {
                let _ = split_existing_segment(
                    session,
                    state,
                    &clip_tf.clip_id,
                    &existing[ci],
                    seg_idx,
                    t,
                    local_frame,
                    action,
                );
                return true;
            }
            if close_hover {
                if let Some(draft) = state.pen_draft.take()
                    && let Some(src) = commit_new_contour(
                        session,
                        &draft.clip_id,
                        draft.is_shape_plus,
                        &draft.vertices,
                        &draft.vertex_modes,
                        true,
                    )
                {
                    state.select_single_path_vertex(draft.clip_id, src, 0);
                    action.transform_modified = true;
                }
            } else {
                let snapped = snap_screen_point_with_guides(
                    pos,
                    &snap_targets,
                    PATH_SNAP_THRESHOLD_PX,
                    false,
                );
                paint_path_snap_guides(&painter, canvas_rect, &snapped.guides);
                let pt = mapper.screen_to_source(snapped.snapped);
                let draft = state.pen_draft.get_or_insert_with(|| PenDraftState {
                    clip_id: clip_tf.clip_id.clone(),
                    is_shape_plus: is_sp,
                    vertices: Vec::new(),
                    vertex_modes: Vec::new(),
                    dragging_handle: false,
                    alt_broke: false,
                });
                if draft.vertices.len() < 256 {
                    draft.vertices.push(BezierVertex2D {
                        point: pt,
                        in_h: [0.0, 0.0],
                        out_h: [0.0, 0.0],
                    });
                    draft.vertex_modes.push("corner".to_owned());
                    draft.dragging_handle = true;
                    draft.alt_broke = false;
                }
            }
        } else if primary_down
            && let Some(draft) = state.pen_draft.as_mut()
            && draft.dragging_handle
            && let Some(last) = draft.vertices.last_mut()
        {
            consumed = true;
            let cur_src = mapper.screen_to_source(pos);
            let mut h = [cur_src[0] - last.point[0], cur_src[1] - last.point[1]];
            if h[0].hypot(h[1]) > 1.5 {
                if modifiers.shift {
                    h = snap_angle_45_deg(h);
                }
                last.out_h = h;
                if modifiers.alt {
                    draft.alt_broke = true;
                    if let Some(m) = draft.vertex_modes.last_mut() {
                        *m = "corner".to_owned();
                    }
                } else if !draft.alt_broke {
                    last.in_h = [-h[0], -h[1]];
                    if let Some(m) = draft.vertex_modes.last_mut() {
                        *m = "symmetric".to_owned();
                    }
                }
            }
        } else if !primary_down && let Some(draft) = state.pen_draft.as_mut() {
            draft.dragging_handle = false;
        } else if hover_vertex.is_none() && hover_segment.is_none() && !close_hover {
            let snapped =
                snap_screen_point_with_guides(pos, &snap_targets, PATH_SNAP_THRESHOLD_PX, false);
            paint_path_snap_guides(&painter, canvas_rect, &snapped.guides);
        }
    }

    if let Some(draft) = &state.pen_draft {
        let col = if draft.is_shape_plus {
            COLOR_SHAPE_PATH
        } else {
            mask_palette_color(existing.len())
        };
        for (_, pts) in flatten_contour_screen_segments(&draft.vertices, false, &mapper, 0.25) {
            if pts.len() >= 2 {
                painter.add(Shape::line(pts, Stroke::new(1.8, col)));
            }
        }
        if let (Some(last), Some(ptr)) = (draft.vertices.last(), pointer_pos)
            && !draft.dragging_handle
            && visible_canvas.contains(ptr)
        {
            painter.line_segment(
                [mapper.source_to_screen(last.point), ptr],
                Stroke::new(
                    1.0,
                    Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 150),
                ),
            );
        }
        for (i, v) in draft.vertices.iter().enumerate() {
            let a_s = mapper.source_to_screen(v.point);
            let hs = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xe5, 0xe7, 0xeb, 190));
            for h in [v.in_h, v.out_h] {
                if h[0].hypot(h[1]) > 1e-3 {
                    let p = mapper.source_to_screen([v.point[0] + h[0], v.point[1] + h[1]]);
                    painter.line_segment([a_s, p], hs);
                    painter.circle(p, 3.5, Color32::WHITE, Stroke::new(1.0, col));
                }
            }
            let near_first = i == 0
                && draft.vertices.len() >= 2
                && pointer_pos.is_some_and(|p| p.distance(a_s) <= 10.0);
            if near_first {
                painter.circle_stroke(a_s, 7.5, Stroke::new(1.8, COLOR_GIZMO_HOVER));
            }
            painter.rect(
                Rect::from_center_size(a_s, vec2(7.0, 7.0)),
                CornerRadius::ZERO,
                if near_first {
                    COLOR_GIZMO_HOVER
                } else {
                    Color32::WHITE
                },
                Stroke::new(1.3, col),
                StrokeKind::Inside,
            );
        }
    }
    consumed
}
