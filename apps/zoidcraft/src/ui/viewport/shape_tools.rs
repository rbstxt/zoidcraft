//! Shape & Freehand authoring tools (Rectangle, Rounded Rectangle, Ellipse, Polygon, Star, Freehand).
//!
//! Draws a **mask** when a Scene, video, image, text, composition or Adjustment layer is selected,
//! and creates a **Shape+** path when a Shape+ layer or nothing is selected (one undo step).

use super::*;

/// Normalizes a shape drag into bounding-box corners. `center` makes `a` the center
/// (Alt/Option-drag); `equal` forces equal width and height (Shift-drag).
pub(crate) fn shape_drag_bounds(
    a: [f64; 2],
    b: [f64; 2],
    center: bool,
    equal: bool,
) -> ([f64; 2], [f64; 2]) {
    if center {
        let mut hx = (b[0] - a[0]).abs();
        let mut hy = (b[1] - a[1]).abs();
        if equal {
            let side = hx.max(hy);
            hx = side;
            hy = side;
        }
        return ([a[0] - hx, a[1] - hy], [a[0] + hx, a[1] + hy]);
    }
    if equal {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let side = dx.abs().max(dy.abs());
        return (
            a,
            [
                a[0] + side * if dx < 0.0 { -1.0 } else { 1.0 },
                a[1] + side * if dy < 0.0 { -1.0 } else { 1.0 },
            ],
        );
    }
    (a, b)
}

fn corner_vertex(point: [f64; 2]) -> BezierVertex2D {
    BezierVertex2D {
        point,
        in_h: [0.0, 0.0],
        out_h: [0.0, 0.0],
    }
}

pub(crate) fn build_rect_contour(a: [f64; 2], b: [f64; 2]) -> (Vec<BezierVertex2D>, Vec<String>) {
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    let verts = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
        .into_iter()
        .map(corner_vertex)
        .collect();
    (verts, vec!["corner".to_owned(); 4])
}

pub(crate) fn build_rounded_rect_contour(
    a: [f64; 2],
    b: [f64; 2],
    radius_override: Option<f64>,
) -> (Vec<BezierVertex2D>, Vec<String>) {
    let (x0, x1) = (a[0].min(b[0]), a[0].max(b[0]));
    let (y0, y1) = (a[1].min(b[1]), a[1].max(b[1]));
    let max_r = ((x1 - x0) * 0.5).min((y1 - y0) * 0.5);
    let r = radius_override
        .unwrap_or_else(|| (x1 - x0).min(y1 - y0) * 0.15)
        .clamp(0.0, max_r.max(0.0));
    if r <= 1e-4 {
        return build_rect_contour(a, b);
    }
    let k = r * KAPPA_F64;
    let mut verts = vec![
        corner_vertex([x0 + r, y0]),
        corner_vertex([x1 - r, y0]),
        corner_vertex([x1, y0 + r]),
        corner_vertex([x1, y1 - r]),
        corner_vertex([x1 - r, y1]),
        corner_vertex([x0 + r, y1]),
        corner_vertex([x0, y1 - r]),
        corner_vertex([x0, y0 + r]),
    ];
    verts[1].out_h = [k, 0.0];
    verts[2].in_h = [0.0, -k];
    verts[3].out_h = [0.0, k];
    verts[4].in_h = [k, 0.0];
    verts[5].out_h = [-k, 0.0];
    verts[6].in_h = [0.0, k];
    verts[7].out_h = [0.0, -k];
    verts[0].in_h = [-k, 0.0];
    (verts, vec!["smooth".to_owned(); 8])
}

pub(crate) fn build_ellipse_contour(
    a: [f64; 2],
    b: [f64; 2],
) -> (Vec<BezierVertex2D>, Vec<String>) {
    let cx = 0.5 * (a[0] + b[0]);
    let cy = 0.5 * (a[1] + b[1]);
    let rx = (b[0] - a[0]).abs() * 0.5;
    let ry = (b[1] - a[1]).abs() * 0.5;
    let (kx, ky) = (rx * KAPPA_F64, ry * KAPPA_F64);
    let verts = vec![
        BezierVertex2D {
            point: [cx + rx, cy],
            in_h: [0.0, -ky],
            out_h: [0.0, ky],
        },
        BezierVertex2D {
            point: [cx, cy + ry],
            in_h: [kx, 0.0],
            out_h: [-kx, 0.0],
        },
        BezierVertex2D {
            point: [cx - rx, cy],
            in_h: [0.0, ky],
            out_h: [0.0, -ky],
        },
        BezierVertex2D {
            point: [cx, cy - ry],
            in_h: [-kx, 0.0],
            out_h: [kx, 0.0],
        },
    ];
    (verts, vec!["smooth".to_owned(); 4])
}

pub(crate) fn build_polygon_contour(
    a: [f64; 2],
    b: [f64; 2],
    sides: usize,
    star: bool,
) -> (Vec<BezierVertex2D>, Vec<String>) {
    let sides = sides.clamp(3, 32);
    let cx = 0.5 * (a[0] + b[0]);
    let cy = 0.5 * (a[1] + b[1]);
    let rx = (b[0] - a[0]).abs() * 0.5;
    let ry = (b[1] - a[1]).abs() * 0.5;
    let count = if star { sides * 2 } else { sides };
    let verts = (0..count)
        .map(|i| {
            let scale = if !star || i % 2 == 0 { 1.0 } else { 0.5 };
            let angle =
                -std::f64::consts::FRAC_PI_2 + std::f64::consts::TAU * (i as f64) / (count as f64);
            corner_vertex([cx + rx * scale * angle.cos(), cy + ry * scale * angle.sin()])
        })
        .collect();
    (verts, vec!["corner".to_owned(); count])
}

pub(crate) fn build_quick_shape_contour(
    kind: QuickShapeKind,
    start: [f64; 2],
    current: [f64; 2],
    center: bool,
    equal: bool,
    points: usize,
    corner_radius: Option<f64>,
) -> (Vec<BezierVertex2D>, Vec<String>) {
    let (a, b) = shape_drag_bounds(start, current, center, equal);
    match kind {
        QuickShapeKind::Rectangle => build_rect_contour(a, b),
        QuickShapeKind::RoundedRectangle => build_rounded_rect_contour(a, b, corner_radius),
        QuickShapeKind::Ellipse => build_ellipse_contour(a, b),
        QuickShapeKind::Polygon => build_polygon_contour(a, b, points, false),
        QuickShapeKind::Star => build_polygon_contour(a, b, points, true),
        QuickShapeKind::Freehand => (Vec::new(), Vec::new()),
    }
}

/// Ramer-Douglas-Peucker polyline simplification.
pub(crate) fn rdp_simplify(points: &[[f64; 2]], epsilon: f64) -> Vec<[f64; 2]> {
    if points.len() <= 2 {
        return points.to_vec();
    }
    let a = points[0];
    let b = *points.last().unwrap();
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = dx.hypot(dy);
    let mut max_d = -1.0_f64;
    let mut split_idx = 0usize;
    for (i, &p) in points.iter().enumerate().take(points.len() - 1).skip(1) {
        let d = if len > 1e-9 {
            ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / len
        } else {
            (p[0] - a[0]).hypot(p[1] - a[1])
        };
        if d > max_d {
            max_d = d;
            split_idx = i;
        }
    }
    if max_d > epsilon && split_idx > 0 && split_idx < points.len() - 1 {
        let mut left = rdp_simplify(&points[..=split_idx], epsilon);
        let right = rdp_simplify(&points[split_idx..], epsilon);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![a, b]
    }
}

fn auto_smooth_tangents(
    vertices: &[BezierVertex2D],
    idx: usize,
    closed: bool,
) -> ([f64; 2], [f64; 2]) {
    let n = vertices.len();
    if n < 2 {
        return ([0.0, 0.0], [0.0, 0.0]);
    }
    let prev = if idx > 0 {
        vertices[idx - 1].point
    } else if closed {
        vertices[n - 1].point
    } else {
        vertices[idx].point
    };
    let next = if idx + 1 < n {
        vertices[idx + 1].point
    } else if closed {
        vertices[0].point
    } else {
        vertices[idx].point
    };
    let tx = (next[0] - prev[0]) * 0.2;
    let ty = (next[1] - prev[1]) * 0.2;
    ([-tx, -ty], [tx, ty])
}

pub(crate) fn fit_smooth_bezier_vertices(
    points: &[[f64; 2]],
    closed: bool,
) -> (Vec<BezierVertex2D>, Vec<String>) {
    let mut verts: Vec<BezierVertex2D> = points.iter().copied().map(corner_vertex).collect();
    let mut modes = vec!["smooth".to_owned(); verts.len()];
    for i in 0..verts.len() {
        let (inh, outh) = auto_smooth_tangents(&verts, i, closed);
        verts[i].in_h = inh;
        verts[i].out_h = outh;
        if !closed && (i == 0 || i + 1 == verts.len()) {
            modes[i] = "corner".to_owned();
        }
    }
    (verts, modes)
}

fn commit_shape_contour(
    session: &mut Session,
    clip_id: Option<&str>,
    is_shape_plus: bool,
    verts: &[BezierVertex2D],
    modes: &[String],
    closed: bool,
) -> bool {
    if verts.len() < 2 {
        return false;
    }
    if let Some(cid) = clip_id {
        return commit_new_contour(session, cid, is_shape_plus, verts, modes, closed).is_some();
    }
    // No layer selected: create a new Shape+ layer and add the shape in one undo step.
    let started = session.begin_transaction("Create Shape").is_ok();
    let created = session.add_empty_shape_layer().ok().and_then(|new_id| {
        commit_new_contour(session, &new_id.to_string(), true, verts, modes, closed)
    });
    if started && session.history.is_in_transaction() {
        let _ = session.commit_transaction(created.is_some());
    }
    created.is_some()
}

/// Creates a full-layer mask (non-Shape+ layer selected) or full-frame Shape+ shape
/// (Shape+ layer or nothing selected) in one undo step. Called on double-clicking a shape tool.
pub(crate) fn create_full_layer_shape_or_mask(
    session: &mut Session,
    state: &mut ViewportState,
    kind: QuickShapeKind,
    action: &mut ViewportAction,
) -> bool {
    let (clip_tf, is_sp) = resolve_draw_target(session);
    if clip_tf.as_ref().is_some_and(|tf| tf.locked) {
        return false;
    }
    let [seq_w, seq_h] = session.document().resolution;
    let (w, h) = (f64::from(seq_w.max(1)), f64::from(seq_h.max(1)));
    let (a, b) = if is_sp {
        ([-w * 0.5, -h * 0.5], [w * 0.5, h * 0.5])
    } else {
        ([0.0, 0.0], [w, h])
    };
    let shape_kind = if kind == QuickShapeKind::Freehand {
        QuickShapeKind::Rectangle
    } else {
        kind
    };
    let (verts, modes) = build_quick_shape_contour(
        shape_kind,
        a,
        b,
        false,
        false,
        state.quick_shape_points,
        state.quick_shape_corner_radius,
    );
    let cid = clip_tf.as_ref().map(|tf| tf.clip_id.as_str());
    if commit_shape_contour(session, cid, is_sp, &verts, &modes, true) {
        state.clear_path_vertex_selection();
        state.active_draw_tool = Some(2);
        session.playback.transform_controls_2d = false;
        action.transform_modified = true;
        true
    } else {
        false
    }
}

fn format_shape_badge(
    is_shape_plus: bool,
    kind: QuickShapeKind,
    points: usize,
    radius: Option<f64>,
    dragging: bool,
) -> String {
    let target = if is_shape_plus { "Shape" } else { "Mask" };
    if !dragging {
        return target.to_owned();
    }
    match kind {
        QuickShapeKind::Polygon | QuickShapeKind::Star => format!("{target} · {points} pts"),
        QuickShapeKind::RoundedRectangle => match radius {
            Some(r) => format!("{target} · r {:.0}px", r),
            None => format!("{target} · auto r"),
        },
        _ => target.to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_and_paint_quick_shape_tool(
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
    let (clip_tf, is_sp) = resolve_draw_target(session);
    if clip_tf.as_ref().is_some_and(|tf| tf.locked) {
        return false;
    }
    let local_frame = clip_tf
        .as_ref()
        .map_or(0.0, |tf| session.playback.current_frame - tf.clip_start);
    let mapper = mapper_for_target(clip_tf.as_ref(), is_sp, seq_w, seq_h, canvas_rect);
    let visible_canvas = canvas_rect.intersect(panel_rect);

    let existing_contours = clip_tf
        .as_ref()
        .map(|tf| collect_editable_contours_for_clip(session, &tf.clip_id, local_frame))
        .unwrap_or_default();
    if let Some(tf) = &clip_tf
        && !existing_contours.is_empty()
    {
        let painter = ui.painter().with_clip_rect(panel_rect);
        paint_editable_contours(
            &painter,
            tf,
            &existing_contours,
            None,
            None,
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

    let wants_kb = ui.ctx().egui_wants_keyboard_input();
    let (pointer_pos, primary_pressed, primary_down, modifiers, space_down, esc_pressed) = ui
        .input(|i| {
            (
                i.pointer.latest_pos(),
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.modifiers,
                !wants_kb && i.key_down(egui::Key::Space),
                !wants_kb && i.key_pressed(egui::Key::Escape),
            )
        });
    let snap_disabled = modifiers.command || modifiers.ctrl;
    let snap_targets = collect_snap_targets(
        canvas_rect,
        clip_tf.as_ref(),
        &existing_contours,
        seq_w,
        seq_h,
        &|_, _| false,
    );

    let on_canvas = !pointer_in_hud
        && pointer_pos.is_some_and(|p| {
            pointer_hits_viewport(ui, p, panel_rect) && visible_canvas.contains(p)
        });
    let badge_accent = if is_sp {
        COLOR_SHAPE_PATH
    } else {
        mask_palette_color(existing_contours.len())
    };
    if on_canvas && matches!(state.drag_state, ViewportDragState::None) {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        if let Some(pos) = pointer_pos {
            let painter = ui.painter().with_clip_rect(panel_rect);
            let label = format_shape_badge(
                is_sp,
                state.quick_shape_kind,
                state.quick_shape_points,
                state.quick_shape_corner_radius,
                false,
            );
            paint_tool_cursor_badge(&painter, pos, &label, badge_accent);
        }
    }

    // Start drag.
    if on_canvas
        && matches!(state.drag_state, ViewportDragState::None)
        && primary_pressed
        && let Some(pos) = pointer_pos
    {
        let snapped = snap_screen_point_with_guides(
            pos,
            &snap_targets,
            PATH_SNAP_THRESHOLD_PX,
            snap_disabled,
        );
        let start_src = mapper.screen_to_source(snapped.snapped);
        state.drag_state = ViewportDragState::QuickShapeDraw(QuickShapeDrag {
            clip_id: clip_tf.as_ref().map(|tf| tf.clip_id.clone()),
            is_shape_plus: is_sp,
            kind: state.quick_shape_kind,
            start_source: start_src,
            current_source: start_src,
            raw_points: vec![start_src],
            last_screen: pos,
            points: state.quick_shape_points.clamp(3, 32),
            corner_radius: state.quick_shape_corner_radius,
            space_anchor: None,
        });
        return true;
    }

    let current = std::mem::take(&mut state.drag_state);
    if let ViewportDragState::QuickShapeDraw(mut drag) = current {
        // Escape cancels the active shape draw without creating a mask or Shape+ layer.
        if esc_pressed {
            ui.ctx().input_mut(|i| {
                let _ = i.consume_key(egui::Modifiers::NONE, egui::Key::Escape);
            });
            return true;
        }

        // Up/Down adjusts polygon/star point count or rounded rectangle corner radius while dragging.
        if !wants_kb {
            let (up_pressed, down_pressed) = ui.ctx().input_mut(|i| {
                let up = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)
                    || i.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowUp)
                    || i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowUp);
                let down = i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)
                    || i.consume_key(egui::Modifiers::SHIFT, egui::Key::ArrowDown)
                    || i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowDown);
                (up, down)
            });
            let delta = i32::from(up_pressed) - i32::from(down_pressed);
            if delta != 0 {
                match drag.kind {
                    QuickShapeKind::Polygon | QuickShapeKind::Star => {
                        drag.points = (drag.points as i32 + delta).clamp(3, 32) as usize;
                        state.quick_shape_points = drag.points;
                    }
                    QuickShapeKind::RoundedRectangle => {
                        let base = drag.corner_radius.unwrap_or_else(|| {
                            let (a, b) = shape_drag_bounds(
                                drag.start_source,
                                drag.current_source,
                                modifiers.alt,
                                modifiers.shift,
                            );
                            ((b[0] - a[0]).abs().min((b[1] - a[1]).abs()) * 0.15).max(0.0)
                        });
                        let next = (base + f64::from(delta) * 6.0).clamp(0.0, 500.0);
                        drag.corner_radius = Some(next);
                        state.quick_shape_corner_radius = Some(next);
                    }
                    _ => {}
                }
            }
        }

        let drag_mapper = mapper_for_target(
            clip_tf
                .as_ref()
                .filter(|tf| drag.clip_id.as_deref() == Some(tf.clip_id.as_str())),
            drag.is_shape_plus,
            seq_w,
            seq_h,
            canvas_rect,
        );
        let mut snap_guides = Vec::new();
        if let Some(pos) = pointer_pos {
            if space_down && drag.kind != QuickShapeKind::Freehand {
                if let Some(prev) = drag.space_anchor {
                    let prev_src = drag_mapper.screen_to_source(prev);
                    let cur_src = drag_mapper.screen_to_source(pos);
                    let d = [cur_src[0] - prev_src[0], cur_src[1] - prev_src[1]];
                    drag.start_source[0] += d[0];
                    drag.start_source[1] += d[1];
                    drag.current_source[0] += d[0];
                    drag.current_source[1] += d[1];
                }
                drag.space_anchor = Some(pos);
            } else {
                drag.space_anchor = None;
                let snapped = snap_screen_point_with_guides(
                    pos,
                    &snap_targets,
                    PATH_SNAP_THRESHOLD_PX,
                    snap_disabled,
                );
                snap_guides = snapped.guides;
                drag.current_source = drag_mapper.screen_to_source(snapped.snapped);
                if drag.kind == QuickShapeKind::Freehand && pos.distance(drag.last_screen) >= 3.0 {
                    drag.raw_points.push(drag.current_source);
                    drag.last_screen = pos;
                }
            }
        }

        // Paint live preview + snapping guides + cursor badge.
        let painter = ui.painter().with_clip_rect(panel_rect);
        paint_path_snap_guides(&painter, canvas_rect, &snap_guides);
        let col = if drag.is_shape_plus {
            COLOR_SHAPE_PATH
        } else {
            mask_palette_color(existing_contours.len())
        };
        let stroke = Stroke::new(1.8, col);
        match drag.kind {
            QuickShapeKind::Freehand => {
                let pts: Vec<Pos2> = drag
                    .raw_points
                    .iter()
                    .map(|&p| drag_mapper.source_to_screen(p))
                    .collect();
                if pts.len() >= 2 {
                    painter.add(Shape::line(pts.clone(), stroke));
                    if !drag.is_shape_plus && pts.len() >= 3 {
                        painter.line_segment(
                            [*pts.last().unwrap(), pts[0]],
                            Stroke::new(
                                1.2,
                                Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 150),
                            ),
                        );
                    }
                }
            }
            _ => {
                let (verts, _) = build_quick_shape_contour(
                    drag.kind,
                    drag.start_source,
                    drag.current_source,
                    modifiers.alt,
                    modifiers.shift,
                    drag.points,
                    drag.corner_radius,
                );
                for (_, pts) in sample_contour_screen_segments(&verts, true, &drag_mapper, 16) {
                    painter.add(Shape::line(pts, stroke));
                }
            }
        }
        if let Some(pos) = pointer_pos {
            let label = format_shape_badge(
                drag.is_shape_plus,
                drag.kind,
                drag.points,
                drag.corner_radius,
                true,
            );
            paint_tool_cursor_badge(&painter, pos, &label, col);
        }

        if primary_down {
            ui.ctx().set_cursor_icon(if space_down {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Crosshair
            });
            state.drag_state = ViewportDragState::QuickShapeDraw(drag);
            return true;
        }

        // Commit on release (one undo step, even when creating a new Shape+ layer).
        let (verts, modes, closed) = match drag.kind {
            QuickShapeKind::Freehand => {
                if drag.raw_points.len() < 2 {
                    return true;
                }
                let first_s = drag_mapper.source_to_screen(drag.raw_points[0]);
                let last_s = drag_mapper.source_to_screen(*drag.raw_points.last().unwrap());
                let near_start = drag.raw_points.len() >= 4 && first_s.distance(last_s) <= 14.0;
                let closed = !drag.is_shape_plus || near_start;
                let mut simplified = rdp_simplify(&drag.raw_points, 2.5);
                if near_start && simplified.len() > 3 {
                    simplified.pop();
                }
                let (v, m) = fit_smooth_bezier_vertices(&simplified, closed);
                (v, m, closed)
            }
            _ => {
                let span = (drag.current_source[0] - drag.start_source[0])
                    .hypot(drag.current_source[1] - drag.start_source[1]);
                if span < 2.0 {
                    return true;
                }
                let (v, m) = build_quick_shape_contour(
                    drag.kind,
                    drag.start_source,
                    drag.current_source,
                    modifiers.alt,
                    modifiers.shift,
                    drag.points,
                    drag.corner_radius,
                );
                (v, m, true)
            }
        };
        if commit_shape_contour(
            session,
            drag.clip_id.as_deref(),
            drag.is_shape_plus,
            &verts,
            &modes,
            closed,
        ) {
            state.clear_path_vertex_selection();
            state.active_draw_tool = Some(2);
            session.playback.transform_controls_2d = false;
            action.transform_modified = true;
            ui.ctx().request_repaint();
            if let Some(updated_tf) = active_single_video_clip_transform(session) {
                let updated_contours = collect_editable_contours_for_clip(
                    session,
                    &updated_tf.clip_id,
                    session.playback.current_frame - updated_tf.clip_start,
                );
                if !updated_contours.is_empty() {
                    paint_editable_contours(
                        &painter,
                        &updated_tf,
                        &updated_contours,
                        None,
                        None,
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
            }
        }
        return true;
    }

    state.drag_state = current;
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_step(
        ctx: &egui::Context,
        session: &mut Session,
        state: &mut ViewportState,
        time: f64,
        modifiers: egui::Modifiers,
        mut events: Vec<egui::Event>,
    ) -> ViewportAction {
        let palette = ThemePalette::default();
        let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        let raw = egui::RawInput {
            screen_rect: Some(screen_rect),
            time: Some(time),
            events,
            focused: true,
            ..Default::default()
        };
        let mut action = ViewportAction::default();
        let mut full = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    action = show_viewport(ui, session, state, None, &palette);
                });
        });
        full.textures_delta.clear();
        action
    }

    #[test]
    fn shape_tool_draws_mask_on_video_layer_and_shape_when_unselected_in_one_undo_step() {
        let ctx = egui::Context::default();
        let mut session = Session::new();
        let clip_id = session.document().video_tracks[0].clips[0].id.clone();
        let _ = session
            .selection
            .select_clip(clip_id.clone(), Some("scene"), false);
        session.playback.editing_camera = false;
        let mut state = ViewportState::new();
        state.active_draw_tool = Some(2);
        state.quick_shape_kind = QuickShapeKind::Ellipse;

        let undo_before = session.history.undo_len();
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.0,
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(pos2(160.0, 100.0)),
                egui::Event::PointerButton {
                    pos: pos2(160.0, 100.0),
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.02,
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(pos2(360.0, 240.0)),
                egui::Event::PointerButton {
                    pos: pos2(360.0, 240.0),
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(session.history.undo_len(), undo_before + 1);
        let contours = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
        assert_eq!(contours.len(), 1);
        assert!(matches!(
            contours[0].source,
            PathContourSource::LayerMask { .. }
        ));
        assert_eq!(contours[0].vertices.len(), 4);
        assert!(
            contours[0].vertices[0].out_h[1].abs() > 10.0,
            "ellipse must use proper bezier handles"
        );

        // Unselected: creates new Shape+ layer + path in ONE undo step.
        session.selection.clip_ids.clear();
        let undo_unselected = session.history.undo_len();
        let tracks_before = session.document().video_tracks.len();
        state.quick_shape_kind = QuickShapeKind::Rectangle;
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.06,
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(pos2(120.0, 80.0)),
                egui::Event::PointerButton {
                    pos: pos2(120.0, 80.0),
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.08,
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(pos2(300.0, 220.0)),
                egui::Event::PointerButton {
                    pos: pos2(300.0, 220.0),
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        assert_eq!(session.document().video_tracks.len(), tracks_before + 1);
        assert_eq!(session.history.undo_len(), undo_unselected + 1);
        let new_clip_id = session.selection.clip_ids[0].clone();
        assert!(is_clip_shape_plus(&session, &new_clip_id));
    }

    #[test]
    fn shape_drag_supports_escape_cancel_up_down_points_and_full_layer_double_click() {
        let ctx = egui::Context::default();
        let mut session = Session::new();
        let clip_id = session.document().video_tracks[0].clips[0].id.clone();
        let _ = session
            .selection
            .select_clip(clip_id.clone(), Some("scene"), false);
        session.playback.editing_camera = false;
        let mut state = ViewportState::new();
        state.active_draw_tool = Some(2);
        state.quick_shape_kind = QuickShapeKind::Polygon;

        // Start drag, press Up twice (5 -> 7 sides), then Escape cancels with no mask added.
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.0,
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(pos2(200.0, 120.0)),
                egui::Event::PointerButton {
                    pos: pos2(200.0, 120.0),
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.02,
            egui::Modifiers::NONE,
            vec![egui::Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.04,
            egui::Modifiers::NONE,
            vec![egui::Event::Key {
                key: egui::Key::ArrowUp,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(state.quick_shape_points, 7);
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.06,
            egui::Modifiers::NONE,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(collect_editable_contours_for_clip(&session, &clip_id, 0.0).is_empty());

        // Double-click full layer mask uses sequence resolution [0..1920, 0..1080].
        let mut act = ViewportAction::default();
        assert!(create_full_layer_shape_or_mask(
            &mut session,
            &mut state,
            QuickShapeKind::Rectangle,
            &mut act
        ));
        assert!(act.transform_modified);
        let cs = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].vertices[0].point, [0.0, 0.0]);
        assert_eq!(cs[0].vertices[2].point, [1920.0, 1080.0]);
    }
}
