//! Shared path coordinate mapping, snapping with guide lines, and session commit helpers
//! used by [`super::path_editor`] and [`super::shape_tools`].

use super::*;
use zc_render::shape_plus::{MAT_IDENTITY, Mat2D, mat_inv, mat_transform_pt};
use zc_session::path_model::{
    EditablePath, PathTarget, PathVertex, flatten_path_vertices, mask_outline_color, split_segment,
    visit_shape_paths,
};

/// Describes whether a contour edit modifies geometry only or changes vertex topology
/// (which must be synchronized across all keyframes on animated paths).
#[derive(Debug, Clone)]
pub(crate) enum PathTopologyOp {
    GeometryOnly,
    InsertSplit { seg_idx: usize, t: f64 },
    DeleteVertices { indices: Vec<usize> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathCoordSpace {
    ShapePlusLocal,
    LayerMaskPixel,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct CanvasPathMapper {
    pub(crate) pos: GeomVec2,
    pub(crate) scale: GeomVec2,
    pub(crate) anchor: GeomVec2,
    pub(crate) rotation: f32,
    pub(crate) seq_w: f32,
    pub(crate) seq_h: f32,
    pub(crate) canvas_rect: Rect,
    pub(crate) group_affine: Mat2D,
    pub(crate) space: PathCoordSpace,
}

impl CanvasPathMapper {
    pub(crate) fn from_clip(
        tf: &ActiveVideoClipTransform,
        seq_w: f32,
        seq_h: f32,
        canvas_rect: Rect,
        space: PathCoordSpace,
        group_affine: Mat2D,
    ) -> Self {
        Self {
            pos: tf.pos_2d,
            scale: tf.scale_2d,
            anchor: tf.anchor_2d,
            rotation: tf.rotation,
            seq_w: seq_w.max(1.0),
            seq_h: seq_h.max(1.0),
            canvas_rect,
            group_affine,
            space,
        }
    }

    /// Identity composition-space mapper used when creating a new Shape+ layer with nothing selected.
    pub(crate) fn comp_space(seq_w: f32, seq_h: f32, canvas_rect: Rect) -> Self {
        Self {
            pos: GeomVec2::ZERO,
            scale: GeomVec2::ONE,
            anchor: GeomVec2::ZERO,
            rotation: 0.0,
            seq_w: seq_w.max(1.0),
            seq_h: seq_h.max(1.0),
            canvas_rect,
            group_affine: MAT_IDENTITY,
            space: PathCoordSpace::ShapePlusLocal,
        }
    }

    pub(crate) fn ratio(&self) -> f32 {
        self.canvas_rect.width() / self.seq_w
    }

    pub(crate) fn source_to_layer_q(&self, pt: [f64; 2]) -> GeomVec2 {
        match self.space {
            PathCoordSpace::ShapePlusLocal => {
                let g = mat_transform_pt(pt, self.group_affine);
                GeomVec2::new(g[0] as f32, g[1] as f32)
            }
            PathCoordSpace::LayerMaskPixel => GeomVec2::new(
                pt[0] as f32 - self.seq_w * 0.5,
                self.seq_h * 0.5 - pt[1] as f32,
            ),
        }
    }

    pub(crate) fn layer_q_to_source(&self, q: GeomVec2) -> [f64; 2] {
        match self.space {
            PathCoordSpace::ShapePlusLocal => {
                let inv = mat_inv(self.group_affine).unwrap_or(MAT_IDENTITY);
                mat_transform_pt([f64::from(q.x), f64::from(q.y)], inv)
            }
            PathCoordSpace::LayerMaskPixel => [
                f64::from(q.x + self.seq_w * 0.5),
                f64::from(self.seq_h * 0.5 - q.y),
            ],
        }
    }

    pub(crate) fn source_to_screen(&self, pt: [f64; 2]) -> Pos2 {
        let q = self.source_to_layer_q(pt);
        let d_scaled = GeomVec2::new(
            (q.x - self.anchor.x) * self.scale.x,
            (q.y - self.anchor.y) * self.scale.y,
        );
        let (sr, cr) = self.rotation.sin_cos();
        let world_2d = GeomVec2::new(
            self.pos.x + d_scaled.x * cr - d_scaled.y * sr,
            self.pos.y + d_scaled.x * sr + d_scaled.y * cr,
        );
        layer_2d_to_screen(world_2d, self.canvas_rect, self.ratio())
    }

    pub(crate) fn screen_to_source(&self, sp: Pos2) -> [f64; 2] {
        let ratio = self.ratio().max(1e-4);
        let world_2d = GeomVec2::new(
            (sp.x - self.canvas_rect.center().x) / ratio,
            -(sp.y - self.canvas_rect.center().y) / ratio,
        );
        let d = GeomVec2::new(world_2d.x - self.pos.x, world_2d.y - self.pos.y);
        let (sr, cr) = (-self.rotation).sin_cos();
        let d_rot = GeomVec2::new(d.x * cr - d.y * sr, d.x * sr + d.y * cr);
        let sx = if self.scale.x.abs() > 1e-4 {
            self.scale.x
        } else {
            1.0
        };
        let sy = if self.scale.y.abs() > 1e-4 {
            self.scale.y
        } else {
            1.0
        };
        let q = GeomVec2::new(d_rot.x / sx + self.anchor.x, d_rot.y / sy + self.anchor.y);
        self.layer_q_to_source(q)
    }
}

pub(crate) struct EditableBezierContour {
    pub(crate) source: PathContourSource,
    pub(crate) space: PathCoordSpace,
    pub(crate) group_affine: Mat2D,
    pub(crate) vertices: Vec<BezierVertex2D>,
    pub(crate) vertex_ids: Vec<String>,
    pub(crate) vertex_modes: Vec<String>,
    pub(crate) closed: bool,
    pub(crate) locked: bool,
    pub(crate) color: Color32,
}

pub(crate) fn to_path_target(source: &PathContourSource) -> PathTarget {
    match source {
        PathContourSource::ShapePlus { item_id } => PathTarget::ShapePlus {
            item_id: item_id.clone(),
        },
        PathContourSource::LayerMask { mask_id } => PathTarget::LayerMask {
            mask_id: mask_id.clone(),
        },
    }
}

pub(crate) fn to_model_vertex(v: &BezierVertex2D) -> PathVertex {
    PathVertex {
        point: v.point,
        in_h: v.in_h,
        out_h: v.out_h,
    }
}

pub(crate) fn from_model_vertex(v: PathVertex) -> BezierVertex2D {
    BezierVertex2D {
        point: v.point,
        in_h: v.in_h,
        out_h: v.out_h,
    }
}

pub(crate) fn parse_hex_color_or(hex: &str, fallback: Color32) -> Color32 {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6
        && s.is_ascii()
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        )
    {
        return Color32::from_rgb(r, g, b);
    }
    fallback
}

pub(crate) fn mask_palette_color(index: usize) -> Color32 {
    parse_hex_color_or(mask_outline_color(index), COLOR_SHAPE_PATH)
}

pub(crate) fn is_clip_shape_plus(session: &Session, clip_id_str: &str) -> bool {
    find_project_video_clip(session, clip_id_str).is_some_and(|vc| {
        matches!(
            &vc.layer.kind,
            LayerKind::Plugin { plugin_type, .. } if plugin_type.contains("shape-plus")
        )
    })
}

/// Resolves what a drawing tool targets for the current selection:
/// `(Some(tf), true)` for a Shape+ layer, `(Some(tf), false)` for any other video layer
/// (draws a mask), or `(None, true)` when nothing is selected (creates a new Shape+ layer).
pub(crate) fn resolve_draw_target(session: &Session) -> (Option<ActiveVideoClipTransform>, bool) {
    match active_single_video_clip_transform(session) {
        Some(tf) => {
            let is_sp = is_clip_shape_plus(session, &tf.clip_id);
            (Some(tf), is_sp)
        }
        None => (None, true),
    }
}

pub(crate) fn mapper_for_target(
    clip_tf: Option<&ActiveVideoClipTransform>,
    is_shape_plus: bool,
    seq_w: f32,
    seq_h: f32,
    canvas_rect: Rect,
) -> CanvasPathMapper {
    match clip_tf {
        Some(tf) => CanvasPathMapper::from_clip(
            tf,
            seq_w,
            seq_h,
            canvas_rect,
            if is_shape_plus {
                PathCoordSpace::ShapePlusLocal
            } else {
                PathCoordSpace::LayerMaskPixel
            },
            MAT_IDENTITY,
        ),
        None => CanvasPathMapper::comp_space(seq_w, seq_h, canvas_rect),
    }
}

pub(crate) fn collect_editable_contours_for_clip(
    session: &Session,
    clip_id_str: &str,
    local_frame: f64,
) -> Vec<EditableBezierContour> {
    let Some(vc) = find_project_video_clip(session, clip_id_str) else {
        return Vec::new();
    };
    let mut contours = Vec::new();

    if let LayerKind::Plugin {
        plugin_type,
        payload,
    } = &vc.layer.kind
        && plugin_type.contains("shape-plus")
    {
        visit_shape_paths(payload, local_frame, &mut |item, group_affine| {
            let Some(item_id) = item.get("id").and_then(Value::as_str) else {
                return;
            };
            let path = EditablePath::from_shape_item(item);
            let vertices: Vec<BezierVertex2D> = path
                .vertices_at(local_frame)
                .into_iter()
                .map(from_model_vertex)
                .collect();
            if vertices.is_empty() {
                return;
            }
            contours.push(EditableBezierContour {
                source: PathContourSource::ShapePlus {
                    item_id: item_id.to_owned(),
                },
                space: PathCoordSpace::ShapePlusLocal,
                group_affine,
                vertices,
                vertex_ids: path.vertex_ids,
                vertex_modes: path.vertex_modes,
                closed: path.closed,
                locked: path.locked,
                color: COLOR_SHAPE_PATH,
            });
        });
    }

    if let Some(masks) = session.active_sequence().layer_masks.get(&vc.layer.id) {
        for (idx, mask) in masks.iter().enumerate() {
            if !mask.enabled {
                continue;
            }
            let path = EditablePath::from_mask(mask);
            let vertices: Vec<BezierVertex2D> = path
                .vertices_at(local_frame)
                .into_iter()
                .map(from_model_vertex)
                .collect();
            if vertices.is_empty() {
                continue;
            }
            contours.push(EditableBezierContour {
                source: PathContourSource::LayerMask {
                    mask_id: mask.id.clone(),
                },
                space: PathCoordSpace::LayerMaskPixel,
                group_affine: MAT_IDENTITY,
                vertices,
                vertex_ids: path.vertex_ids,
                vertex_modes: path.vertex_modes,
                closed: path.closed,
                locked: path.locked,
                color: parse_hex_color_or(&mask.outline_color, mask_palette_color(idx)),
            });
        }
    }

    contours
}

/// Exact De Casteljau cubic Bezier subdivision at `t in (0, 1)`, delegating to `zc_session::path_model`.
#[must_use]
pub(crate) fn subdivide_cubic_bezier(
    v0: &BezierVertex2D,
    v1: &BezierVertex2D,
    t: f64,
) -> (BezierVertex2D, BezierVertex2D, BezierVertex2D) {
    let (a, mid, b) = split_segment(&to_model_vertex(v0), &to_model_vertex(v1), t);
    (
        from_model_vertex(a),
        from_model_vertex(mid),
        from_model_vertex(b),
    )
}

pub(crate) fn eval_cubic_point_2d(v0: &BezierVertex2D, v1: &BezierVertex2D, t: f64) -> [f64; 2] {
    let u = 1.0 - t;
    let p0 = v0.point;
    let p1 = [v0.point[0] + v0.out_h[0], v0.point[1] + v0.out_h[1]];
    let p2 = [v1.point[0] + v1.in_h[0], v1.point[1] + v1.in_h[1]];
    let p3 = v1.point;
    let (b0, b1, b2, b3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    [
        b0 * p0[0] + b1 * p1[0] + b2 * p2[0] + b3 * p3[0],
        b0 * p0[1] + b1 * p1[1] + b2 * p2[1] + b3 * p3[1],
    ]
}

pub(crate) fn sample_contour_screen_segments(
    vertices: &[BezierVertex2D],
    closed: bool,
    mapper: &CanvasPathMapper,
    steps_per_seg: usize,
) -> Vec<(usize, Vec<Pos2>)> {
    if vertices.len() < 2 {
        return Vec::new();
    }
    let seg_count = if closed {
        vertices.len()
    } else {
        vertices.len() - 1
    };
    let steps = steps_per_seg.max(4);
    let mut out = Vec::with_capacity(seg_count);
    for seg_idx in 0..seg_count {
        let v0 = &vertices[seg_idx];
        let v1 = &vertices[(seg_idx + 1) % vertices.len()];
        let pts = (0..=steps)
            .map(|s| mapper.source_to_screen(eval_cubic_point_2d(v0, v1, s as f64 / steps as f64)))
            .collect();
        out.push((seg_idx, pts));
    }
    out
}

fn midpoint_pos2(a: Pos2, b: Pos2) -> Pos2 {
    Pos2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5)
}

fn point_line_distance_px(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let abx = b.x - a.x;
    let aby = b.y - a.y;
    let len = (abx * abx + aby * aby).sqrt();
    if len <= 1e-6 {
        p.distance(a)
    } else {
        ((p.x - a.x) * aby - (p.y - a.y) * abx).abs() / len
    }
}

#[allow(clippy::too_many_arguments)]
fn flatten_screen_cubic(
    out: &mut Vec<Pos2>,
    p0: Pos2,
    p1: Pos2,
    p2: Pos2,
    p3: Pos2,
    tolerance_px: f32,
    depth: usize,
) {
    let flatness = point_line_distance_px(p1, p0, p3).max(point_line_distance_px(p2, p0, p3));
    if flatness <= tolerance_px || depth >= 12 {
        out.push(p3);
        return;
    }
    let p01 = midpoint_pos2(p0, p1);
    let p12 = midpoint_pos2(p1, p2);
    let p23 = midpoint_pos2(p2, p3);
    let p012 = midpoint_pos2(p01, p12);
    let p123 = midpoint_pos2(p12, p23);
    let pm = midpoint_pos2(p012, p123);
    flatten_screen_cubic(out, p0, p01, p012, pm, tolerance_px, depth + 1);
    flatten_screen_cubic(out, pm, p123, p23, p3, tolerance_px, depth + 1);
}

pub(crate) fn flatten_contour_screen_segments(
    vertices: &[BezierVertex2D],
    closed: bool,
    mapper: &CanvasPathMapper,
    tolerance_px: f32,
) -> Vec<(usize, Vec<Pos2>)> {
    if vertices.len() < 2 {
        return Vec::new();
    }
    let seg_count = if closed {
        vertices.len()
    } else {
        vertices.len() - 1
    };
    let mut out = Vec::with_capacity(seg_count);
    for seg_idx in 0..seg_count {
        let v0 = &vertices[seg_idx];
        let v1 = &vertices[(seg_idx + 1) % vertices.len()];
        let c0 = mapper.source_to_screen(v0.point);
        let c1 = mapper.source_to_screen([v0.point[0] + v0.out_h[0], v0.point[1] + v0.out_h[1]]);
        let c2 = mapper.source_to_screen([v1.point[0] + v1.in_h[0], v1.point[1] + v1.in_h[1]]);
        let c3 = mapper.source_to_screen(v1.point);
        let mut pts = vec![c0];
        flatten_screen_cubic(&mut pts, c0, c1, c2, c3, tolerance_px.max(0.05), 0);
        out.push((seg_idx, pts));
    }
    out
}

pub(crate) fn hit_test_contour_segment(
    pointer: Pos2,
    vertices: &[BezierVertex2D],
    closed: bool,
    mapper: &CanvasPathMapper,
    max_dist_px: f32,
) -> Option<(usize, f64, f32)> {
    let steps = 24usize;
    let mut best: Option<(usize, f64, f32)> = None;
    for (seg_idx, pts) in sample_contour_screen_segments(vertices, closed, mapper, steps) {
        for (k, win) in pts.windows(2).enumerate() {
            let (a, b) = (win[0], win[1]);
            let ab = b - a;
            let l2 = ab.length_sq();
            let u = if l2 > 1e-6 {
                ((pointer - a).dot(ab) / l2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let d = pointer.distance(a + ab * u);
            if d <= max_dist_px && best.is_none_or(|(_, _, bd)| d < bd) {
                let t = ((k as f64 + f64::from(u)) / steps as f64).clamp(0.02, 0.98);
                best = Some((seg_idx, t, d));
            }
        }
    }
    best
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn commit_contour_edit(
    session: &mut Session,
    clip_id_str: &str,
    source: &PathContourSource,
    vertices: &[BezierVertex2D],
    vertex_ids: &[String],
    vertex_modes: &[String],
    closed: bool,
    local_frame: f64,
) -> bool {
    commit_contour_edit_with_op(
        session,
        clip_id_str,
        source,
        vertices,
        vertex_ids,
        vertex_modes,
        closed,
        local_frame,
        &PathTopologyOp::GeometryOnly,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn commit_contour_edit_with_op(
    session: &mut Session,
    clip_id_str: &str,
    source: &PathContourSource,
    vertices: &[BezierVertex2D],
    vertex_ids: &[String],
    vertex_modes: &[String],
    closed: bool,
    local_frame: f64,
    op: &PathTopologyOp,
) -> bool {
    let Ok(clip_uuid) = Uuid::parse_str(clip_id_str) else {
        return false;
    };
    let target = to_path_target(source);
    let model_vertices: Vec<PathVertex> = vertices.iter().map(to_model_vertex).collect();
    let frame = local_frame.round();
    session
        .edit_path(clip_uuid, &target, |path| {
            path.closed = closed;
            match op {
                PathTopologyOp::GeometryOnly => path.set_vertices(frame, &model_vertices)?,
                PathTopologyOp::InsertSplit { seg_idx, t } => {
                    path.insert_on_segment(*seg_idx, *t)?;
                }
                PathTopologyOp::DeleteVertices { indices } => {
                    path.delete_vertices(&indices.iter().copied().collect())?;
                }
            }
            if path.vertex_ids.len() == vertex_ids.len() {
                path.vertex_ids = vertex_ids.to_vec();
            }
            if path.vertex_modes.len() == vertex_modes.len() {
                path.vertex_modes = vertex_modes.to_vec();
            }
            Ok(())
        })
        .is_ok()
}

pub(crate) fn commit_new_contour(
    session: &mut Session,
    clip_id_str: &str,
    is_shape_plus: bool,
    vertices: &[BezierVertex2D],
    vertex_modes: &[String],
    closed: bool,
) -> Option<PathContourSource> {
    if vertices.len() < 2 {
        return None;
    }
    let clip_uuid = Uuid::parse_str(clip_id_str).ok()?;
    let model_vertices: Vec<PathVertex> = vertices.iter().map(to_model_vertex).collect();
    let vertex_ids: Vec<String> = (1..=vertices.len()).map(|i| format!("v{i}")).collect();
    let modes: Vec<String> = (0..vertices.len())
        .map(|i| {
            vertex_modes
                .get(i)
                .cloned()
                .unwrap_or_else(|| "corner".to_owned())
        })
        .collect();
    let path = EditablePath {
        name: if is_shape_plus {
            "Drawn Path".to_owned()
        } else {
            "Mask".to_owned()
        },
        track: PropertyTrack::constant(PropertyValue::Json(json!(flatten_path_vertices(
            &model_vertices
        )))),
        closed,
        locked: false,
        vertex_ids,
        vertex_modes: modes,
    };
    session
        .add_path(clip_uuid, &path, closed)
        .ok()
        .map(|target| match target {
            PathTarget::ShapePlus { item_id } => PathContourSource::ShapePlus { item_id },
            PathTarget::LayerMask { mask_id } => PathContourSource::LayerMask { mask_id },
        })
}

pub(crate) fn snap_angle_45_deg(v: [f64; 2]) -> [f64; 2] {
    let len = v[0].hypot(v[1]);
    if len <= 1e-6 {
        return v;
    }
    let step = std::f64::consts::FRAC_PI_4;
    let ang = (v[1].atan2(v[0]) / step).round() * step;
    [len * ang.cos(), len * ang.sin()]
}

// ---------------------------------------------------------------------------
// Axis Snapping & Visible Guide Lines (Cmd/Ctrl disables snapping)
// ---------------------------------------------------------------------------

pub(crate) const PATH_SNAP_THRESHOLD_PX: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SnapGuideKind {
    FrameEdge,
    FrameCenter,
    PointAxis,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PathSnapGuide {
    pub(crate) vertical: bool,
    pub(crate) coord: f32,
    pub(crate) kind: SnapGuideKind,
    pub(crate) ref_point: Option<Pos2>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PathSnapResult {
    pub(crate) snapped: Pos2,
    pub(crate) guides: Vec<PathSnapGuide>,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct PathSnapTargets {
    pub(crate) x_lines: Vec<(f32, SnapGuideKind, Option<Pos2>)>,
    pub(crate) y_lines: Vec<(f32, SnapGuideKind, Option<Pos2>)>,
}

/// Collects screen-space snap targets: frame edges, centre lines, and other vertices' X/Y axes.
pub(crate) fn collect_snap_targets(
    canvas_rect: Rect,
    clip_tf: Option<&ActiveVideoClipTransform>,
    contours: &[EditableBezierContour],
    seq_w: f32,
    seq_h: f32,
    exclude: &dyn Fn(&PathContourSource, usize) -> bool,
) -> PathSnapTargets {
    let mut targets = PathSnapTargets {
        x_lines: vec![
            (canvas_rect.left(), SnapGuideKind::FrameEdge, None),
            (canvas_rect.center().x, SnapGuideKind::FrameCenter, None),
            (canvas_rect.right(), SnapGuideKind::FrameEdge, None),
        ],
        y_lines: vec![
            (canvas_rect.top(), SnapGuideKind::FrameEdge, None),
            (canvas_rect.center().y, SnapGuideKind::FrameCenter, None),
            (canvas_rect.bottom(), SnapGuideKind::FrameEdge, None),
        ],
    };
    let Some(tf) = clip_tf else {
        return targets;
    };
    for contour in contours {
        let mapper = CanvasPathMapper::from_clip(
            tf,
            seq_w,
            seq_h,
            canvas_rect,
            contour.space,
            contour.group_affine,
        );
        for (v_idx, v) in contour.vertices.iter().enumerate() {
            if exclude(&contour.source, v_idx) {
                continue;
            }
            let sp = mapper.source_to_screen(v.point);
            targets
                .x_lines
                .push((sp.x, SnapGuideKind::PointAxis, Some(sp)));
            targets
                .y_lines
                .push((sp.y, SnapGuideKind::PointAxis, Some(sp)));
        }
    }
    targets
}

/// Snaps `pos` independently on X and Y against frame edges, centre lines, and point axes.
/// Returns `pos` unchanged with no guides when `disabled` is true (Cmd/Ctrl held).
#[must_use]
pub(crate) fn snap_screen_point_with_guides(
    pos: Pos2,
    targets: &PathSnapTargets,
    threshold_px: f32,
    disabled: bool,
) -> PathSnapResult {
    if disabled {
        return PathSnapResult {
            snapped: pos,
            guides: Vec::new(),
        };
    }
    let pick = |coord: f32, lines: &[(f32, SnapGuideKind, Option<Pos2>)]| {
        let mut best: Option<(f32, f32, SnapGuideKind, Option<Pos2>)> = None;
        for &(target, kind, ref_pt) in lines {
            let d = (coord - target).abs();
            if d <= threshold_px && best.is_none_or(|(bd, _, _, _)| d < bd - 1e-4) {
                best = Some((d, target, kind, ref_pt));
            }
        }
        best
    };

    let mut snapped = pos;
    let mut guides = Vec::new();
    if let Some((_, x, kind, ref_point)) = pick(pos.x, &targets.x_lines) {
        snapped.x = x;
        guides.push(PathSnapGuide {
            vertical: true,
            coord: x,
            kind,
            ref_point,
        });
    }
    if let Some((_, y, kind, ref_point)) = pick(pos.y, &targets.y_lines) {
        snapped.y = y;
        guides.push(PathSnapGuide {
            vertical: false,
            coord: y,
            kind,
            ref_point,
        });
    }
    PathSnapResult { snapped, guides }
}

pub(crate) fn paint_path_snap_guides(
    painter: &egui::Painter,
    canvas_rect: Rect,
    guides: &[PathSnapGuide],
) {
    for g in guides {
        let color = match g.kind {
            SnapGuideKind::FrameCenter => COLOR_SNAP_CENTER,
            SnapGuideKind::FrameEdge => COLOR_SNAP_THIRDS,
            SnapGuideKind::PointAxis => Color32::from_rgb(0xf5, 0x9e, 0x0b),
        };
        let stroke = Stroke::new(1.0, color);
        if g.vertical {
            painter.line_segment(
                [
                    pos2(g.coord, canvas_rect.top()),
                    pos2(g.coord, canvas_rect.bottom()),
                ],
                stroke,
            );
        } else {
            painter.line_segment(
                [
                    pos2(canvas_rect.left(), g.coord),
                    pos2(canvas_rect.right(), g.coord),
                ],
                stroke,
            );
        }
        if let Some(pt) = g.ref_point {
            painter.circle_stroke(pt, 5.5, stroke);
        }
    }
}

/// Paints a compact floating label pill near the cursor (e.g., `"Mask"`, `"Shape"`, `"+"`, `"−"`).
pub(crate) fn paint_tool_cursor_badge(
    painter: &egui::Painter,
    cursor_pos: Pos2,
    text: &str,
    accent: Color32,
) {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::monospace(10.0), Color32::WHITE);
    let pad = vec2(5.0, 2.5);
    let size = galley.size() + pad * 2.0;
    let origin = pos2(cursor_pos.x + 14.0, cursor_pos.y + 14.0);
    let rect = Rect::from_min_size(origin, size);
    painter.rect(
        rect,
        CornerRadius::same(2),
        Color32::from_rgba_unmultiplied(0x18, 0x18, 0x1b, 228),
        Stroke::new(1.0, accent),
        StrokeKind::Inside,
    );
    painter.galley(origin + pad, galley, Color32::WHITE);
}
