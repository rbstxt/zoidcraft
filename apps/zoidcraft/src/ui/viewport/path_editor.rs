//! Bezier path vertex editor supporting multi-mask Shift-selection, free-transform box
//! scaling/rotation, vertex tangent modes, and axis snapping with guide lines.

use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// Applies a vertex tangent mode (`"corner"`, `"smooth"`, or `"symmetric"`) to vertex `idx`.
pub(crate) fn apply_vertex_mode_to_contour(
    vertices: &mut [BezierVertex2D],
    modes: &mut [String],
    idx: usize,
    mode: &str,
    closed: bool,
) {
    let n = vertices.len();
    if idx >= n || idx >= modes.len() {
        return;
    }
    if mode == "corner" {
        modes[idx] = "corner".to_owned();
        vertices[idx].in_h = [0.0, 0.0];
        vertices[idx].out_h = [0.0, 0.0];
        return;
    }
    if !matches!(mode, "smooth" | "symmetric") {
        modes[idx] = "corner".to_owned();
        return;
    }
    modes[idx] = mode.to_owned();
    let pt = vertices[idx].point;
    let unit = |v: [f64; 2]| -> ([f64; 2], f64) {
        let len = v[0].hypot(v[1]);
        if len > 1e-9 {
            ([v[0] / len, v[1] / len], len)
        } else {
            ([0.0, 0.0], 0.0)
        }
    };
    let (b_dir, before_len) = if closed || idx > 0 {
        let prev = vertices[if idx > 0 { idx - 1 } else { n - 1 }].point;
        unit([pt[0] - prev[0], pt[1] - prev[1]])
    } else {
        ([0.0, 0.0], 0.0)
    };
    let (a_dir, after_len) = if closed || idx + 1 < n {
        let next = vertices[(idx + 1) % n].point;
        unit([next[0] - pt[0], next[1] - pt[1]])
    } else {
        ([0.0, 0.0], 0.0)
    };
    let (mut dir, dir_len) = unit([b_dir[0] + a_dir[0], b_dir[1] + a_dir[1]]);
    if dir_len <= 1e-9 {
        dir = [1.0, 0.0];
    }
    let cur_out = vertices[idx].out_h[0].hypot(vertices[idx].out_h[1]);
    let cur_in = vertices[idx].in_h[0].hypot(vertices[idx].in_h[1]);
    let out_len = if cur_out > 1e-4 {
        cur_out
    } else if after_len > 1e-4 {
        after_len / 3.0
    } else if before_len > 1e-4 {
        before_len / 3.0
    } else {
        30.0
    };
    let in_len = if mode == "symmetric" {
        out_len
    } else if cur_in > 1e-4 {
        cur_in
    } else if before_len > 1e-4 {
        before_len / 3.0
    } else {
        out_len
    };
    vertices[idx].in_h = [-dir[0] * in_len, -dir[1] * in_len];
    vertices[idx].out_h = [dir[0] * out_len, dir[1] * out_len];
}

/// Applies an interactive tangent handle drag obeying `"symmetric"`, `"smooth"`, `"corner"`,
/// and `Alt`-drag broken-handle behavior.
pub(crate) fn apply_handle_drag(
    vertex: &mut BezierVertex2D,
    mode: &mut String,
    is_in_handle: bool,
    new_handle: [f64; 2],
    alt_down: bool,
    broken_opposite: &mut Option<[f64; 2]>,
    current_opposite: [f64; 2],
) {
    let set_pair = |v: &mut BezierVertex2D, dragged: [f64; 2], opp: [f64; 2]| {
        if is_in_handle {
            v.in_h = dragged;
            v.out_h = opp;
        } else {
            v.out_h = dragged;
            v.in_h = opp;
        }
    };
    if alt_down {
        let frozen = *broken_opposite.get_or_insert(current_opposite);
        set_pair(vertex, new_handle, frozen);
        *mode = "corner".to_owned();
        return;
    }
    *broken_opposite = None;
    let init_opp = if is_in_handle {
        vertex.out_h
    } else {
        vertex.in_h
    };
    let next_opp = match mode.as_str() {
        "symmetric" => [-new_handle[0], -new_handle[1]],
        "smooth" => {
            let (dl, ol) = (
                new_handle[0].hypot(new_handle[1]),
                init_opp[0].hypot(init_opp[1]),
            );
            if dl > 1e-6 && ol > 1e-4 {
                [-new_handle[0] / dl * ol, -new_handle[1] / dl * ol]
            } else {
                init_opp
            }
        }
        _ => init_opp,
    };
    set_pair(vertex, new_handle, next_opp);
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct SelectedVerticesBox {
    pub(crate) rect: Rect,
    pub(crate) pivot: Pos2,
    pub(crate) top_mid: Pos2,
    pub(crate) rotate_handle: Pos2,
}

impl SelectedVerticesBox {
    pub(crate) fn corner_handles(&self) -> [(i8, i8, Pos2, Pos2); 4] {
        [
            (-1, -1, self.rect.left_top(), self.rect.right_bottom()),
            (1, -1, self.rect.right_top(), self.rect.left_bottom()),
            (1, 1, self.rect.right_bottom(), self.rect.left_top()),
            (-1, 1, self.rect.left_bottom(), self.rect.right_top()),
        ]
    }

    pub(crate) fn hit_test(&self, pos: Pos2) -> Option<(BezierDragPart, Pos2, Pos2)> {
        if pos.distance(self.rotate_handle) <= 8.5 {
            return Some((BezierDragPart::BoxRotate, self.rotate_handle, self.pivot));
        }
        self.corner_handles()
            .into_iter()
            .find(|(_, _, h, _)| pos.distance(*h) <= 8.5)
            .map(|(sx, sy, h, opp)| (BezierDragPart::BoxScale { sx, sy }, h, opp))
    }
}

pub(crate) fn compute_multi_selected_vertices_box(
    clip_tf: &ActiveVideoClipTransform,
    contours: &[EditableBezierContour],
    selected_map: &BTreeMap<PathContourSource, BTreeSet<usize>>,
    canvas_rect: Rect,
    seq_w: f32,
    seq_h: f32,
) -> Option<SelectedVerticesBox> {
    let (mut min_x, mut min_y, mut max_x, mut max_y, mut count) = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
        0usize,
    );
    for c in contours {
        if c.locked {
            continue;
        }
        let Some(indices) = selected_map.get(&c.source) else {
            continue;
        };
        let mapper = CanvasPathMapper::from_clip(
            clip_tf,
            seq_w,
            seq_h,
            canvas_rect,
            c.space,
            c.group_affine,
        );
        for &idx in indices {
            if let Some(v) = c.vertices.get(idx) {
                let p = mapper.source_to_screen(v.point);
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x);
                max_y = max_y.max(p.y);
                count += 1;
            }
        }
    }
    if count < 2 || !min_x.is_finite() || !min_y.is_finite() {
        return None;
    }
    let pivot = pos2((min_x + max_x) * 0.5, (min_y + max_y) * 0.5);
    let rect = Rect::from_min_max(
        pos2(min_x - 12.0, min_y - 12.0),
        pos2(max_x + 12.0, max_y + 12.0),
    );
    let top_mid = pos2(rect.center().x, rect.top());
    Some(SelectedVerticesBox {
        rect,
        pivot,
        top_mid,
        rotate_handle: pos2(top_mid.x, top_mid.y - 24.0),
    })
}

pub(crate) fn paint_multi_vertex_transform_box(
    painter: &egui::Painter,
    bbox: &SelectedVerticesBox,
    active_part: Option<BezierDragPart>,
    hover_pos: Option<Pos2>,
) {
    let accent = Color32::from_rgba_unmultiplied(0x58, 0xa6, 0xff, 210);
    let border = Stroke::new(1.1, Color32::from_rgb(0x1b, 0x1b, 0x1b));
    let hot = |pos: Pos2| hover_pos.is_some_and(|p| p.distance(pos) <= 8.5);
    painter.rect_stroke(
        bbox.rect,
        CornerRadius::ZERO,
        Stroke::new(1.0, accent),
        StrokeKind::Inside,
    );
    let ps = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x58, 0xa6, 0xff, 160));
    painter.line_segment(
        [
            pos2(bbox.pivot.x - 4.0, bbox.pivot.y),
            pos2(bbox.pivot.x + 4.0, bbox.pivot.y),
        ],
        ps,
    );
    painter.line_segment(
        [
            pos2(bbox.pivot.x, bbox.pivot.y - 4.0),
            pos2(bbox.pivot.x, bbox.pivot.y + 4.0),
        ],
        ps,
    );
    painter.line_segment([bbox.top_mid, bbox.rotate_handle], Stroke::new(1.0, accent));
    let rot_hot = matches!(active_part, Some(BezierDragPart::BoxRotate)) || hot(bbox.rotate_handle);
    painter.circle(
        bbox.rotate_handle,
        4.5,
        if rot_hot {
            COLOR_GIZMO_HOVER
        } else {
            Color32::WHITE
        },
        border,
    );
    for (sx, sy, h, _) in bbox.corner_handles() {
        let is_hot = matches!(active_part, Some(BezierDragPart::BoxScale { sx: a, sy: b }) if a == sx && b == sy)
            || hot(h);
        painter.rect(
            Rect::from_center_size(h, vec2(7.0, 7.0)),
            CornerRadius::ZERO,
            if is_hot {
                COLOR_GIZMO_HOVER
            } else {
                Color32::WHITE
            },
            border,
            StrokeKind::Inside,
        );
    }
}

pub(crate) fn effective_selected_indices(
    clip_id: &str,
    source: &PathContourSource,
    selected_vertex: Option<&SelectedPathVertex>,
    selected_vertices: Option<&BezierVertexSelection>,
) -> BTreeSet<usize> {
    if selected_vertex.is_none() {
        return BTreeSet::new();
    }
    if let Some(m) = selected_vertices
        && m.clip_id == clip_id
        && let Some(set) = m.by_source.get(source)
        && !set.is_empty()
    {
        return set.clone();
    }
    if let Some(s) = selected_vertex
        && s.clip_id == clip_id
        && s.source == *source
    {
        return BTreeSet::from([s.vertex_index]);
    }
    BTreeSet::new()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_editable_contours(
    painter: &egui::Painter,
    clip_tf: &ActiveVideoClipTransform,
    contours: &[EditableBezierContour],
    selected_vertex: Option<&SelectedPathVertex>,
    selected_vertices: Option<&BezierVertexSelection>,
    canvas_rect: Rect,
    seq_w: f32,
    seq_h: f32,
    force_edit: bool,
    point_size: f32,
    handle_size: f32,
    active_drag_part: Option<BezierDragPart>,
    hover_pos: Option<Pos2>,
) {
    let mut selected_map = BTreeMap::new();
    for c in contours {
        let set = effective_selected_indices(
            &clip_tf.clip_id,
            &c.source,
            selected_vertex,
            selected_vertices,
        );
        if !set.is_empty() {
            selected_map.insert(c.source.clone(), set);
        }
    }
    for c in contours {
        let mapper = CanvasPathMapper::from_clip(
            clip_tf,
            seq_w,
            seq_h,
            canvas_rect,
            c.space,
            c.group_affine,
        );
        let stroke = Stroke::new(if force_edit { 1.8 } else { 1.5 }, c.color);
        for (_, pts) in sample_contour_screen_segments(&c.vertices, c.closed, &mapper, 20) {
            if pts.len() >= 2 {
                painter.add(Shape::line(pts, stroke));
            }
        }
        let sel = selected_map.get(&c.source);
        let n = c.vertices.len();
        for (vi, v) in c.vertices.iter().enumerate() {
            let a_s = mapper.source_to_screen(v.point);
            let is_sel = sel.is_some_and(|s| s.contains(&vi));
            let nbr_sel = sel.is_some_and(|s| {
                s.iter().any(|&si| {
                    si.abs_diff(vi) == 1
                        || (c.closed && ((si == 0 && vi + 1 == n) || (vi == 0 && si + 1 == n)))
                })
            });
            let fill = if is_sel {
                COLOR_GIZMO_HOVER
            } else {
                Color32::WHITE
            };
            if force_edit || is_sel || nbr_sel {
                let hs = Stroke::new(1.0, Color32::from_rgba_unmultiplied(0xe5, 0xe7, 0xeb, 180));
                for h in [v.in_h, v.out_h] {
                    if h[0].hypot(h[1]) > 1e-3 {
                        let hp = mapper.source_to_screen([v.point[0] + h[0], v.point[1] + h[1]]);
                        painter.line_segment([a_s, hp], hs);
                        painter.circle(hp, handle_size, fill, Stroke::new(1.0, c.color));
                    }
                }
            }
            let border = Stroke::new(1.25, c.color);
            match c.vertex_modes.get(vi).map_or("corner", String::as_str) {
                "symmetric" => {
                    painter.circle(a_s, point_size, fill, border);
                    painter.circle_filled(a_s, 1.5, c.color);
                }
                "smooth" => {
                    painter.circle(a_s, (point_size - 0.5).max(2.0), fill, border);
                }
                _ => {
                    let side = ((point_size - 1.0).max(3.0) * 2.0).round();
                    painter.rect(
                        Rect::from_center_size(a_s, vec2(side, side)),
                        CornerRadius::ZERO,
                        fill,
                        border,
                        StrokeKind::Inside,
                    );
                }
            }
        }
    }
    if let Some(bbox) = compute_multi_selected_vertices_box(
        clip_tf,
        contours,
        &selected_map,
        canvas_rect,
        seq_w,
        seq_h,
    ) {
        paint_multi_vertex_transform_box(painter, &bbox, active_drag_part, hover_pos);
    }
}

fn transform_vertex_screen(
    v: &BezierVertex2D,
    mapper: &CanvasPathMapper,
    map_pt: &dyn Fn(Pos2) -> Pos2,
) -> BezierVertex2D {
    let new_pt = mapper.screen_to_source(map_pt(mapper.source_to_screen(v.point)));
    let map_h = |h: [f64; 2]| {
        if h[0].hypot(h[1]) <= 1e-8 {
            return [0.0, 0.0];
        }
        let tip = mapper.screen_to_source(map_pt(
            mapper.source_to_screen([v.point[0] + h[0], v.point[1] + h[1]]),
        ));
        [tip[0] - new_pt[0], tip[1] - new_pt[1]]
    };
    BezierVertex2D {
        point: new_pt,
        in_h: map_h(v.in_h),
        out_h: map_h(v.out_h),
    }
}

fn build_drag_targets(
    contours: &[EditableBezierContour],
    selected_map: &BTreeMap<PathContourSource, BTreeSet<usize>>,
) -> Vec<BezierContourDragTarget> {
    contours
        .iter()
        .filter(|c| !c.locked)
        .filter_map(|c| {
            let sel = selected_map.get(&c.source)?;
            (!sel.is_empty()).then(|| BezierContourDragTarget {
                source: c.source.clone(),
                space: c.space,
                group_affine: c.group_affine,
                init_vertices: c.vertices.clone(),
                init_modes: c.vertex_modes.clone(),
                init_vertex_ids: c.vertex_ids.clone(),
                closed: c.closed,
                selected_indices: sel.iter().copied().collect(),
            })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn apply_drag_to_targets(
    session: &mut Session,
    clip_tf: &ActiveVideoClipTransform,
    drag: &BezierEditDrag,
    canvas_rect: Rect,
    seq_w: f32,
    seq_h: f32,
    local_frame: f64,
    whole_contour: bool,
    map_pt: impl Fn(Pos2) -> Pos2,
) -> bool {
    let mut committed = false;
    for t in &drag.targets {
        let mapper = CanvasPathMapper::from_clip(
            clip_tf,
            seq_w,
            seq_h,
            canvas_rect,
            t.space,
            t.group_affine,
        );
        let mut verts = t.init_vertices.clone();
        if whole_contour {
            for (i, dst) in verts.iter_mut().enumerate() {
                dst.point = mapper
                    .screen_to_source(map_pt(mapper.source_to_screen(t.init_vertices[i].point)));
            }
        } else {
            for &si in &t.selected_indices {
                if let (Some(init_v), Some(dst_v)) = (t.init_vertices.get(si), verts.get_mut(si)) {
                    *dst_v = transform_vertex_screen(init_v, &mapper, &map_pt);
                }
            }
        }
        committed |= commit_contour_edit(
            session,
            &drag.clip_id,
            &t.source,
            &verts,
            &t.init_vertex_ids,
            &t.init_modes,
            t.closed,
            local_frame,
        );
    }
    committed
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_bezier_drag_step(
    session: &mut Session,
    clip_tf: &ActiveVideoClipTransform,
    contours: &[EditableBezierContour],
    drag: &mut BezierEditDrag,
    pos: Pos2,
    modifiers: egui::Modifiers,
    canvas_rect: Rect,
    seq_w: f32,
    seq_h: f32,
    local_frame: f64,
    action: &mut ViewportAction,
) -> (bool, Vec<PathSnapGuide>) {
    let Some(primary) = drag
        .targets
        .iter()
        .find(|t| t.source == drag.primary_source)
    else {
        return (false, Vec::new());
    };
    let pm = CanvasPathMapper::from_clip(
        clip_tf,
        seq_w,
        seq_h,
        canvas_rect,
        primary.space,
        primary.group_affine,
    );
    let cur_src = pm.screen_to_source(pos);
    let moved =
        (cur_src[0] - drag.start_source_pos[0]).hypot(cur_src[1] - drag.start_source_pos[1]) > 0.1
            || pos.distance(drag.start_screen_pos) > 0.5
            || (matches!(
                drag.part,
                BezierDragPart::BoxScale { .. } | BezierDragPart::BoxRotate
            ) && pos.distance(drag.box_handle_screen) > 0.5);
    drag.changed |= moved;
    if !drag.changed {
        return (false, Vec::new());
    }

    let snap_disabled = modifiers.command || modifiers.ctrl;
    let mut guides = Vec::new();
    let committed = match drag.part {
        BezierDragPart::Anchor(_) | BezierDragPart::WholeContour => {
            let whole = matches!(drag.part, BezierDragPart::WholeContour);
            let mut ds = pos - drag.start_screen_pos;
            if modifiers.shift {
                let s = snap_angle_45_deg([f64::from(ds.x), f64::from(ds.y)]);
                ds = vec2(s[0] as f32, s[1] as f32);
            } else if !whole
                && let BezierDragPart::Anchor(ai) = drag.part
                && let Some(init_v) = primary.init_vertices.get(ai)
            {
                let dragged: BTreeMap<_, _> = drag
                    .targets
                    .iter()
                    .map(|t| (&t.source, &t.selected_indices))
                    .collect();
                let targets = collect_snap_targets(
                    canvas_rect,
                    Some(clip_tf),
                    contours,
                    seq_w,
                    seq_h,
                    &|src, vi| dragged.get(src).is_some_and(|l| l.contains(&vi)),
                );
                let proposed = pm.source_to_screen(init_v.point) + ds;
                let res = snap_screen_point_with_guides(
                    proposed,
                    &targets,
                    PATH_SNAP_THRESHOLD_PX,
                    snap_disabled,
                );
                ds += res.snapped - proposed;
                guides = res.guides;
            }
            apply_drag_to_targets(
                session,
                clip_tf,
                drag,
                canvas_rect,
                seq_w,
                seq_h,
                local_frame,
                whole,
                |p| p + ds,
            )
        }
        BezierDragPart::InHandle(idx) | BezierDragPart::OutHandle(idx) => {
            let is_in = matches!(drag.part, BezierDragPart::InHandle(_));
            if idx >= primary.init_vertices.len() {
                false
            } else {
                let mut verts = primary.init_vertices.clone();
                let mut modes = primary.init_modes.clone();
                let mut h = [
                    cur_src[0] - verts[idx].point[0],
                    cur_src[1] - verts[idx].point[1],
                ];
                if modifiers.shift {
                    h = snap_angle_45_deg(h);
                }
                let opp = contours
                    .iter()
                    .find(|c| c.source == primary.source)
                    .and_then(|c| c.vertices.get(idx))
                    .map_or_else(
                        || {
                            if is_in {
                                verts[idx].out_h
                            } else {
                                verts[idx].in_h
                            }
                        },
                        |v| if is_in { v.out_h } else { v.in_h },
                    );
                apply_handle_drag(
                    &mut verts[idx],
                    &mut modes[idx],
                    is_in,
                    h,
                    modifiers.alt,
                    &mut drag.broken_opposite,
                    opp,
                );
                commit_contour_edit(
                    session,
                    &drag.clip_id,
                    &primary.source,
                    &verts,
                    &primary.init_vertex_ids,
                    &modes,
                    primary.closed,
                    local_frame,
                )
            }
        }
        BezierDragPart::BoxScale { .. } => {
            let pivot = if modifiers.alt {
                drag.box_pivot_screen
            } else {
                drag.box_opposite_screen
            };
            let ratio = |num: f32, den: f32| {
                if den.abs() > 1e-4 {
                    f64::from(num / den)
                } else {
                    1.0
                }
            };
            let (mut fx, mut fy) = (
                ratio(pos.x - pivot.x, drag.box_handle_screen.x - pivot.x),
                ratio(pos.y - pivot.y, drag.box_handle_screen.y - pivot.y),
            );
            if modifiers.shift {
                let u = if (fx - 1.0).abs() >= (fy - 1.0).abs() {
                    fx
                } else {
                    fy
                };
                fx = u;
                fy = u;
            }
            let clamp_nz = |f: f64| {
                if f.abs() < 0.02 {
                    0.02_f64.copysign(f)
                } else {
                    f
                }
            };
            let (fx, fy) = (clamp_nz(fx), clamp_nz(fy));
            apply_drag_to_targets(
                session,
                clip_tf,
                drag,
                canvas_rect,
                seq_w,
                seq_h,
                local_frame,
                false,
                |p| {
                    pos2(
                        (f64::from(pivot.x) + f64::from(p.x - pivot.x) * fx) as f32,
                        (f64::from(pivot.y) + f64::from(p.y - pivot.y) * fy) as f32,
                    )
                },
            )
        }
        BezierDragPart::BoxRotate => {
            let pivot = drag.box_pivot_screen;
            let a0 = f64::from(drag.box_handle_screen.y - pivot.y)
                .atan2(f64::from(drag.box_handle_screen.x - pivot.x));
            let a1 = f64::from(pos.y - pivot.y).atan2(f64::from(pos.x - pivot.x));
            let mut angle = a1 - a0;
            if modifiers.shift {
                let step = std::f64::consts::PI / 12.0;
                angle = (angle / step).round() * step;
            }
            let (s, c) = angle.sin_cos();
            apply_drag_to_targets(
                session,
                clip_tf,
                drag,
                canvas_rect,
                seq_w,
                seq_h,
                local_frame,
                false,
                |p| {
                    let (rx, ry) = (f64::from(p.x - pivot.x), f64::from(p.y - pivot.y));
                    pos2(
                        (f64::from(pivot.x) + rx * c - ry * s) as f32,
                        (f64::from(pivot.y) + rx * s + ry * c) as f32,
                    )
                },
            )
        }
    };
    if committed {
        action.transform_modified = true;
    }
    (committed, guides)
}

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
fn begin_bezier_drag(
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

#[cfg(test)]
mod tests {
    use super::*;

    fn make_shape_plus_rect_session(closed: bool) -> (Session, String, PathContourSource) {
        let mut session = Session::new();
        let track_id = session.document().video_tracks[0].id.clone();
        let res = session
            .execute(Command::AddClip {
                track_id,
                kind: "zoidium:shape-plus/shape-layer".to_owned(),
                name: Some("Bezier Test".to_owned()),
                start: 0.0,
                length: 120.0,
            })
            .expect("add shape-plus clip");
        let clip_id = res["clip_id"].as_str().expect("clip_id").to_owned();
        let clip_uuid = Uuid::parse_str(&clip_id).expect("clip uuid");
        let payload = json!({
            "schemaVersion": 1, "renderVersion": 1, "nextId": 5,
            "contents": [{
                "id": "s1", "kind": "group",
                "properties": { "name": "Group 1", "enabled": 1, "anchor": [0.0, 0.0], "position": [0.0, 0.0], "scale": [1.0, 1.0], "rotation": 0.0, "opacity": 1.0 },
                "contents": [{
                    "id": "s2", "kind": "path",
                    "vertexIds": ["v1", "v2", "v3", "v4"],
                    "vertexModes": { "v1": "corner", "v2": "corner", "v3": "smooth", "v4": "smooth" },
                    "properties": {
                        "name": "Path", "enabled": 1, "closed": if closed { 1 } else { 0 },
                        "path": [
                            -300.0, -150.0, 0.0, 0.0, 0.0, 0.0,
                             300.0, -150.0, 0.0, 0.0, 0.0, 0.0,
                             300.0,  150.0, 0.0, -30.0, 0.0, 30.0,
                            -300.0,  150.0, 0.0, 30.0, 0.0, -30.0
                        ]
                    }
                }]
            }]
        });
        session
            .execute(Command::UpdateShapePlusPayload {
                clip_id: clip_uuid,
                payload,
            })
            .expect("payload");
        let _ = session.selection.select_clip(
            clip_id.clone(),
            Some("zoidium:shape-plus/shape-layer"),
            false,
        );
        session.playback.editing_camera = false;
        (
            session,
            clip_id,
            PathContourSource::ShapePlus {
                item_id: "s2".to_owned(),
            },
        )
    }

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

    fn click(pos: Pos2, modifiers: egui::Modifiers) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers,
            },
            egui::Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers,
            },
        ]
    }

    fn add_rect_mask(
        session: &mut Session,
        clip_uuid: Uuid,
        id: &str,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    ) -> PathContourSource {
        let path = zc_session::path_model::new_path(
            &[
                zc_session::path_model::PathVertex::corner([x0, y0]),
                zc_session::path_model::PathVertex::corner([x1, y0]),
                zc_session::path_model::PathVertex::corner([x1, y1]),
                zc_session::path_model::PathVertex::corner([x0, y1]),
            ],
            vec!["corner".to_owned(); 4],
            true,
        );
        let mut mask = zc_session::path_model::new_layer_mask(0, &path);
        mask.id = id.to_owned();
        session
            .execute(Command::AddLayerMask {
                clip_id: clip_uuid,
                mask,
            })
            .expect("add mask");
        PathContourSource::LayerMask {
            mask_id: id.to_owned(),
        }
    }

    #[test]
    fn multi_vertex_shift_click_marquee_and_simultaneous_drag() {
        let ctx = egui::Context::default();
        let (mut session, clip_id, source) = make_shape_plus_rect_session(true);
        let mut state = ViewportState::new();
        state.active_draw_tool = Some(1);
        let (v0_s, v1_s, v2_s) = (pos2(220.0, 230.0), pos2(420.0, 230.0), pos2(420.0, 130.0));
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.0,
            egui::Modifiers::NONE,
            click(v0_s, egui::Modifiers::NONE),
        );
        assert_eq!(
            state.selected_vertex_indices_for(&clip_id, &source),
            BTreeSet::from([0])
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.04,
            egui::Modifiers::SHIFT,
            click(v1_s, egui::Modifiers::SHIFT),
        );
        assert_eq!(
            state.selected_vertex_indices_for(&clip_id, &source),
            BTreeSet::from([0, 1])
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.08,
            egui::Modifiers::SHIFT,
            click(v1_s, egui::Modifiers::SHIFT),
        );
        assert_eq!(
            state.selected_vertex_indices_for(&clip_id, &source),
            BTreeSet::from([0])
        );
        // Marquee over {2, 3}, then drag v2 by (+30, -15) px -> (+90, +45) in Shape+ coords.
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.12,
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(pos2(200.0, 110.0)),
                egui::Event::PointerButton {
                    pos: pos2(200.0, 110.0),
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
            0.14,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerMoved(pos2(440.0, 150.0))],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.16,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerButton {
                pos: pos2(440.0, 150.0),
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(
            state.selected_vertex_indices_for(&clip_id, &source),
            BTreeSet::from([2, 3])
        );
        let drag_end = pos2(v2_s.x + 30.0, v2_s.y - 15.0);
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.18,
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(v2_s),
                egui::Event::PointerButton {
                    pos: v2_s,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let act = run_step(
            &ctx,
            &mut session,
            &mut state,
            0.20,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerMoved(drag_end)],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.22,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerButton {
                pos: drag_end,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(act.transform_modified);
        let verts = &collect_editable_contours_for_clip(&session, &clip_id, 0.0)[0].vertices;
        assert!((verts[2].point[0] - 390.0).abs() < 2.0 && (verts[2].point[1] - 195.0).abs() < 2.0);
        assert!((verts[1].point[0] - 300.0).abs() < 1e-3);
    }

    #[test]
    fn shift_select_and_drag_across_two_masks_is_one_undo_step() {
        let ctx = egui::Context::default();
        let mut session = Session::new();
        let clip_id = session.document().video_tracks[0].clips[0].id.clone();
        let clip_uuid = Uuid::parse_str(&clip_id).expect("uuid");
        let _ = session
            .selection
            .select_clip(clip_id.clone(), Some("scene"), false);
        session.playback.editing_camera = false;
        let m1 = add_rect_mask(&mut session, clip_uuid, "m1", 300.0, 270.0, 600.0, 540.0);
        let m2 = add_rect_mask(&mut session, clip_uuid, "m2", 1200.0, 270.0, 1500.0, 540.0);
        let mut state = ViewportState::new();
        state.active_draw_tool = Some(1);

        // On 640x360 (scale 1/3): m1.v0 = (100, 90), m2.v0 = (400, 90).
        let (p1, p2) = (pos2(100.0, 90.0), pos2(400.0, 90.0));
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.0,
            egui::Modifiers::NONE,
            click(p1, egui::Modifiers::NONE),
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.04,
            egui::Modifiers::SHIFT,
            click(p2, egui::Modifiers::SHIFT),
        );
        assert_eq!(
            state.selected_vertex_indices_for(&clip_id, &m1),
            BTreeSet::from([0])
        );
        assert_eq!(
            state.selected_vertex_indices_for(&clip_id, &m2),
            BTreeSet::from([0])
        );

        let undo_before = session.history.undo_len();
        let drag_end = pos2(p1.x + 20.0, p1.y + 10.0);
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.08,
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(p1),
                egui::Event::PointerButton {
                    pos: p1,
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
            0.10,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerMoved(drag_end)],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.12,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerButton {
                pos: drag_end,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert_eq!(
            session.history.undo_len(),
            undo_before + 1,
            "multi-mask drag must be one undo step"
        );
        let cs = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
        assert!(
            (cs[0].vertices[0].point[0] - 360.0).abs() < 3.0
                && (cs[0].vertices[0].point[1] - 300.0).abs() < 3.0
        );
        assert!(
            (cs[1].vertices[0].point[0] - 1260.0).abs() < 3.0
                && (cs[1].vertices[0].point[1] - 300.0).abs() < 3.0
        );
    }

    #[test]
    fn pen_adds_point_on_animated_mask_and_deletes_vertex_on_hover() {
        let ctx = egui::Context::default();
        let mut session = Session::new();
        let clip_id = session.document().video_tracks[0].clips[0].id.clone();
        let clip_uuid = Uuid::parse_str(&clip_id).expect("uuid");
        let _ = session
            .selection
            .select_clip(clip_id.clone(), Some("scene"), false);
        session.playback.editing_camera = false;
        let m1 = add_rect_mask(
            &mut session,
            clip_uuid,
            "m_anim",
            480.0,
            270.0,
            1440.0,
            810.0,
        );
        session
            .edit_path(clip_uuid, &to_path_target(&m1), |p| {
                p.set_animated(true, 0.0)?;
                p.toggle_key(20.0)
            })
            .expect("animate mask");
        let mut state = ViewportState::new();
        state.active_draw_tool = Some(0); // Pen tool

        // Click midpoint of top segment (screen 320, 90) -> inserts 5th vertex on BOTH keyframes.
        let mid_s = pos2(320.0, 90.0);
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.0,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerMoved(mid_s)],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.02,
            egui::Modifiers::NONE,
            click(mid_s, egui::Modifiers::NONE),
        );
        let path_after_add = session
            .editable_path(clip_uuid, &to_path_target(&m1))
            .expect("path");
        assert_eq!(
            zc_session::path_model::path_key_frames(&path_after_add.track),
            vec![0.0, 20.0]
        );
        assert_eq!(path_after_add.vertices_at(0.0).len(), 5);
        assert_eq!(path_after_add.vertices_at(20.0).len(), 5);

        // Hover & click vertex 0 (screen 160, 90) -> deletes vertex across BOTH keyframes.
        let v0_s = pos2(160.0, 90.0);
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.06,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerMoved(v0_s)],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.08,
            egui::Modifiers::NONE,
            click(v0_s, egui::Modifiers::NONE),
        );
        let path_after_del = session
            .editable_path(clip_uuid, &to_path_target(&m1))
            .expect("path");
        assert_eq!(path_after_del.vertices_at(0.0).len(), 4);
        assert_eq!(path_after_del.vertices_at(20.0).len(), 4);
    }

    #[test]
    fn snapping_hits_frame_center_and_cmd_disables_it() {
        let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
        let targets = collect_snap_targets(canvas, None, &[], 1920.0, 1080.0, &|_, _| false);
        let near_center = pos2(323.0, 177.0);
        let snapped =
            snap_screen_point_with_guides(near_center, &targets, PATH_SNAP_THRESHOLD_PX, false);
        assert_eq!(snapped.snapped, pos2(320.0, 180.0));
        assert_eq!(snapped.guides.len(), 2);
        let disabled =
            snap_screen_point_with_guides(near_center, &targets, PATH_SNAP_THRESHOLD_PX, true);
        assert_eq!(disabled.snapped, near_center);
        assert!(disabled.guides.is_empty());
    }

    #[test]
    fn vertex_tangent_modes_smooth_symmetric_and_alt_break() {
        let mut v = BezierVertex2D {
            point: [0.0, 0.0],
            in_h: [-20.0, 0.0],
            out_h: [40.0, 0.0],
        };
        let mut mode = "smooth".to_owned();
        let mut broken = None;
        let init_in = v.in_h;
        apply_handle_drag(
            &mut v,
            &mut mode,
            false,
            [0.0, 50.0],
            false,
            &mut broken,
            init_in,
        );
        assert_eq!(mode, "smooth");
        assert!((v.out_h[0] - 0.0).abs() < 1e-6 && (v.out_h[1] - 50.0).abs() < 1e-6);
        assert!((v.in_h[0] - 0.0).abs() < 1e-6 && (v.in_h[1] - (-20.0)).abs() < 1e-6);

        let mut mode_sym = "symmetric".to_owned();
        let sym_init_in = v.in_h;
        apply_handle_drag(
            &mut v,
            &mut mode_sym,
            false,
            [30.0, 40.0],
            false,
            &mut broken,
            sym_init_in,
        );
        assert_eq!(mode_sym, "symmetric");
        assert!((v.in_h[0] - (-30.0)).abs() < 1e-6 && (v.in_h[1] - (-40.0)).abs() < 1e-6);

        let frozen_in = v.in_h;
        apply_handle_drag(
            &mut v,
            &mut mode_sym,
            false,
            [60.0, -10.0],
            true,
            &mut broken,
            frozen_in,
        );
        assert_eq!(mode_sym, "corner");
        assert!((v.out_h[0] - 60.0).abs() < 1e-6 && (v.out_h[1] - (-10.0)).abs() < 1e-6);
        assert!((v.in_h[0] - frozen_in[0]).abs() < 1e-6 && (v.in_h[1] - frozen_in[1]).abs() < 1e-6);

        let mut verts = vec![
            BezierVertex2D {
                point: [0.0, 0.0],
                in_h: [0.0, 0.0],
                out_h: [0.0, 0.0],
            },
            BezierVertex2D {
                point: [100.0, 0.0],
                in_h: [0.0, 0.0],
                out_h: [0.0, 0.0],
            },
            BezierVertex2D {
                point: [100.0, 100.0],
                in_h: [0.0, 0.0],
                out_h: [0.0, 0.0],
            },
        ];
        let mut modes = vec!["corner".to_owned(); 3];
        apply_vertex_mode_to_contour(&mut verts, &mut modes, 1, "symmetric", true);
        assert_eq!(modes[1], "symmetric");
        assert!(verts[1].out_h[0].hypot(verts[1].out_h[1]) > 10.0);
        assert!((verts[1].in_h[0] + verts[1].out_h[0]).abs() < 1e-6);
        assert!((verts[1].in_h[1] + verts[1].out_h[1]).abs() < 1e-6);
        apply_vertex_mode_to_contour(&mut verts, &mut modes, 1, "corner", true);
        assert_eq!(modes[1], "corner");
        assert_eq!(verts[1].in_h, [0.0, 0.0]);
        assert_eq!(verts[1].out_h, [0.0, 0.0]);
    }

    #[test]
    fn delete_key_removes_selected_vertices_respects_min_count_and_consumes_key() {
        let ctx = egui::Context::default();
        let (mut session, clip_id, source) = make_shape_plus_rect_session(true);
        let mut state = ViewportState::new();
        state.active_draw_tool = Some(1);
        state.set_path_vertex_selection(
            clip_id.clone(),
            source.clone(),
            BTreeSet::from([1, 3]),
            Some(1),
        );

        let palette = ThemePalette::default();
        let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
        let press_key =
            |session: &mut Session, state: &mut ViewportState, time: f64, key: egui::Key| {
                let mut key_still_present = true;
                let raw = egui::RawInput {
                    screen_rect: Some(screen_rect),
                    time: Some(time),
                    events: vec![
                        egui::Event::ModifiersChanged(egui::Modifiers::NONE),
                        egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    focused: true,
                    ..Default::default()
                };
                let mut act = ViewportAction::default();
                let mut full = ctx.run_ui(raw, |ui| {
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| {
                            act = show_viewport(ui, session, state, None, &palette);
                            key_still_present = ui.input(|i| i.key_pressed(key));
                        });
                });
                full.textures_delta.clear();
                (act, key_still_present)
            };

        let (act, still) = press_key(&mut session, &mut state, 0.02, egui::Key::Delete);
        assert!(act.transform_modified);
        assert_eq!(
            collect_editable_contours_for_clip(&session, &clip_id, 0.0)[0]
                .vertices
                .len(),
            2
        );
        assert!(!still, "Delete key must be consumed");

        let (act2, still2) = press_key(&mut session, &mut state, 0.04, egui::Key::Backspace);
        assert!(!act2.transform_modified);
        assert_eq!(
            collect_editable_contours_for_clip(&session, &clip_id, 0.0)[0]
                .vertices
                .len(),
            2
        );
        assert!(!still2);
    }

    #[test]
    fn multi_vertex_free_transform_box_scales_and_rotates_selected_vertices_and_handles() {
        let ctx = egui::Context::default();
        let (mut session, clip_id, source) = make_shape_plus_rect_session(true);
        let mut state = ViewportState::new();
        state.active_draw_tool = Some(1);
        state.set_path_vertex_selection(
            clip_id.clone(),
            source.clone(),
            BTreeSet::from([2, 3]),
            Some(2),
        );
        let clip_tf = active_single_video_clip_transform(&session).expect("clip tf");
        let canvas_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
        let sel_map = BTreeMap::from([(source, BTreeSet::from([2, 3]))]);
        let contours = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
        let bbox = compute_multi_selected_vertices_box(
            &clip_tf,
            &contours,
            &sel_map,
            canvas_rect,
            1920.0,
            1080.0,
        )
        .expect("bounding box");

        let tr = bbox.rect.right_top();
        let tr_drag = pos2(tr.x + 50.0, tr.y - 24.0);
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.0,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerMoved(tr)],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.02,
            egui::Modifiers::NONE,
            vec![
                egui::Event::PointerMoved(tr),
                egui::Event::PointerButton {
                    pos: tr,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let scale_act = run_step(
            &ctx,
            &mut session,
            &mut state,
            0.04,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerMoved(tr_drag)],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.06,
            egui::Modifiers::NONE,
            vec![egui::Event::PointerButton {
                pos: tr_drag,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(scale_act.transform_modified);
        let scaled = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
        assert!(scaled[0].vertices[2].point[0] > 350.0);
        assert!(scaled[0].vertices[2].out_h[1].abs() > 40.0);
        assert!((scaled[0].vertices[0].point[0] - (-300.0)).abs() < 1e-3);

        let bbox2 = compute_multi_selected_vertices_box(
            &clip_tf,
            &scaled,
            &sel_map,
            canvas_rect,
            1920.0,
            1080.0,
        )
        .expect("bounding box after scale");
        let rot_h = bbox2.rotate_handle;
        let rot_90 = pos2(bbox2.pivot.x + (bbox2.pivot.y - rot_h.y), bbox2.pivot.y);
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.08,
            egui::Modifiers::SHIFT,
            vec![
                egui::Event::PointerMoved(rot_h),
                egui::Event::PointerButton {
                    pos: rot_h,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::SHIFT,
                },
            ],
        );
        let rot_act = run_step(
            &ctx,
            &mut session,
            &mut state,
            0.10,
            egui::Modifiers::SHIFT,
            vec![egui::Event::PointerMoved(rot_90)],
        );
        run_step(
            &ctx,
            &mut session,
            &mut state,
            0.12,
            egui::Modifiers::SHIFT,
            vec![egui::Event::PointerButton {
                pos: rot_90,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::SHIFT,
            }],
        );
        assert!(rot_act.transform_modified);
        let rotated = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
        assert!((rotated[0].vertices[2].point[1] - rotated[0].vertices[3].point[1]).abs() > 200.0);
        assert!((rotated[0].vertices[0].point[0] - (-300.0)).abs() < 1e-3);
    }
}
