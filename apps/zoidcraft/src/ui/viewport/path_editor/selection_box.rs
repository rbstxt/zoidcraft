use super::*;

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
