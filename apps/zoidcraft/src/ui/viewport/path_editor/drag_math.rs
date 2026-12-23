use super::*;

pub(crate) fn transform_vertex_screen(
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

pub(crate) fn build_drag_targets(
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
pub(crate) fn apply_drag_to_targets(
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
