use super::*;

#[inline]
pub(crate) fn is_hold_tween(tween: u16) -> bool {
    InterpolationMode::from_cm3_tween_code(tween).0 == InterpolationMode::Discrete
}

#[inline]
pub(crate) fn is_bezier_tween(tween: u16) -> bool {
    InterpolationMode::from_cm3_tween_code(tween).0 == InterpolationMode::Bezier
}

#[inline]
pub(crate) fn to_bezier_tween(tween: u16) -> u16 {
    (1 << 8) | (tween & 0xFF).max(1)
}

#[inline]
pub(crate) fn clean_json_f64(v: f32) -> f64 {
    if v == 0.0 || !v.is_finite() {
        0.0
    } else {
        f64::from(v)
    }
}

pub(crate) fn eval_motion_path_segment(
    k0: &MotionPathKeyframe,
    k1: &MotionPathKeyframe,
    sample_frame: f64,
) -> Vec3 {
    Vec3::new(
        eval_segment_scalar(
            k0.frame,
            f64::from(k0.value.x),
            k0.control_points[1],
            k1.frame,
            f64::from(k1.value.x),
            k1.control_points[0],
            k1.tween,
            sample_frame,
        ) as f32,
        eval_segment_scalar(
            k0.frame,
            f64::from(k0.value.y),
            k0.control_points[1],
            k1.frame,
            f64::from(k1.value.y),
            k1.control_points[0],
            k1.tween,
            sample_frame,
        ) as f32,
        eval_segment_scalar(
            k0.frame,
            f64::from(k0.value.z),
            k0.control_points[1],
            k1.frame,
            f64::from(k1.value.z),
            k1.control_points[0],
            k1.tween,
            sample_frame,
        ) as f32,
    )
}

pub(crate) fn eval_motion_path_at(
    keyframes: &[MotionPathKeyframe],
    local_frame: f64,
) -> Option<Vec3> {
    if keyframes.is_empty() {
        return None;
    }
    if keyframes.len() == 1 || local_frame <= keyframes[0].frame {
        return Some(keyframes[0].value);
    }
    let last = &keyframes[keyframes.len() - 1];
    if local_frame >= last.frame {
        return Some(last.value);
    }
    let idx = keyframes
        .partition_point(|k| k.frame <= local_frame)
        .clamp(1, keyframes.len() - 1);
    Some(eval_motion_path_segment(
        &keyframes[idx - 1],
        &keyframes[idx],
        local_frame,
    ))
}

#[inline]
pub(crate) fn clip_homogeneous_halfspace(d0: f32, d1: f32, t0: &mut f32, t1: &mut f32) -> bool {
    let delta = d1 - d0;
    if delta.abs() <= 1e-12 {
        return d0 >= 0.0;
    }
    let t_hit = -d0 / delta;
    if delta > 0.0 {
        *t0 = (*t0).max(t_hit);
    } else {
        *t1 = (*t1).min(t_hit);
    }
    *t0 <= *t1
}

/// Clips a 3D world-space segment `[a, b]` against the camera's wgpu depth frustum
/// (`clip.w >= 1e-4`, `0 <= clip.z <= clip.w`) and wide XY guard planes before projecting
/// into `canvas_rect`. Prevents NaN/Inf explosions and wrap-around lines when a path crosses
/// behind the 3D camera (`clip_z <= 0`).
pub(crate) fn clip_and_project_3d_segment(
    vp: Mat4,
    a: Vec3,
    b: Vec3,
    canvas_rect: Rect,
) -> Option<[Pos2; 2]> {
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let ca = vp * Vec4::new(a.x, a.y, a.z, 1.0);
    let cb = vp * Vec4::new(b.x, b.y, b.z, 1.0);
    if !ca.is_finite() || !cb.is_finite() {
        return None;
    }

    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;

    // 1. Positive W guard (strictly in front of eye singularity).
    if !clip_homogeneous_halfspace(
        ca.w - MOTION_PATH_CLIP_NEAR_W_EPS,
        cb.w - MOTION_PATH_CLIP_NEAR_W_EPS,
        &mut t0,
        &mut t1,
    ) {
        return None;
    }
    // 2. Near plane: clip.z >= 0 (wgpu NDC Z in [0, 1]).
    if !clip_homogeneous_halfspace(ca.z, cb.z, &mut t0, &mut t1) {
        return None;
    }
    // 3. Far plane: clip.w - clip.z >= 0.
    if !clip_homogeneous_halfspace(ca.w - ca.z, cb.w - cb.z, &mut t0, &mut t1) {
        return None;
    }
    // 4. Wide XY guard planes (+/- 8w) so near-plane intersections stay finite & tessellator-safe.
    let g = MOTION_PATH_CLIP_XY_GUARD;
    if !clip_homogeneous_halfspace(ca.w * g - ca.x, cb.w * g - cb.x, &mut t0, &mut t1)
        || !clip_homogeneous_halfspace(ca.w * g + ca.x, cb.w * g + cb.x, &mut t0, &mut t1)
        || !clip_homogeneous_halfspace(ca.w * g - ca.y, cb.w * g - cb.y, &mut t0, &mut t1)
        || !clip_homogeneous_halfspace(ca.w * g + ca.y, cb.w * g + cb.y, &mut t0, &mut t1)
    {
        return None;
    }

    let p0 = ca + (cb - ca) * t0;
    let p1 = ca + (cb - ca) * t1;
    if p0.w <= 1e-6 || p1.w <= 1e-6 {
        return None;
    }
    let ndc0 = p0.truncate() / p0.w;
    let ndc1 = p1.truncate() / p1.w;
    if !ndc0.is_finite() || !ndc1.is_finite() {
        return None;
    }

    let to_screen = |ndc: Vec3| -> Pos2 {
        pos2(
            canvas_rect.left() + (ndc.x * 0.5 + 0.5) * canvas_rect.width(),
            canvas_rect.top() + (0.5 - ndc.y * 0.5) * canvas_rect.height(),
        )
    };
    Some([to_screen(ndc0), to_screen(ndc1)])
}

/// Computes sample frame timestamps across a single segment `[start, end]` inside a motion path
/// of total span `total_span`, maintaining per-frame fidelity while bounding total curve samples
/// to [`MOTION_PATH_MAX_SAMPLES`] (matching Zoidium `motion-path`).
pub(crate) fn motion_path_sample_frames(start: f64, end: f64, total_span: f64) -> Vec<f64> {
    if !start.is_finite() || !end.is_finite() || end <= start + 1e-9 {
        return Vec::new();
    }
    let span = end - start;
    let safe_total = total_span.max(span).max(1e-6);
    let max_budget = ((MOTION_PATH_MAX_SAMPLES as f64) * (span / safe_total))
        .ceil()
        .max(2.0) as usize;
    let desired = if span <= 24.0 {
        (span * 2.0).ceil() as usize
    } else {
        span.ceil() as usize
    };
    let steps = desired.clamp(2, max_budget.min(MOTION_PATH_MAX_SAMPLES));
    let mut out = Vec::with_capacity(steps + 1);
    for s in 0..=steps {
        let u = s as f64 / steps as f64;
        out.push(if s == steps { end } else { start + span * u });
    }
    out
}

/// Computes integer-aligned speed-density tick frames strictly inside `(start, end)`.
/// Emits 1 dot per frame when `total_span <= 900`, or evenly thinned integer frames beyond 900.
pub(crate) fn motion_path_tick_frames(start: f64, end: f64, total_span: f64) -> Vec<f64> {
    if !start.is_finite() || !end.is_finite() || end <= start + 0.3 {
        return Vec::new();
    }
    let safe_total = total_span.max(end - start).max(1.0);
    let step = if safe_total <= MOTION_PATH_MAX_TICKS as f64 {
        1.0
    } else {
        (safe_total / MOTION_PATH_MAX_TICKS as f64).ceil().max(1.0)
    };
    let mut f = (start + 0.15).ceil();
    if f <= start + 0.15 {
        f += 1.0;
    }
    let limit = end - 0.15;
    let mut out = Vec::new();
    while f <= limit && out.len() < MOTION_PATH_MAX_TICKS {
        out.push(f);
        f += step;
    }
    out
}

/// Unprojects a 3D keyframe screen drag `(press_screen -> current_screen)` onto the plane through
/// `parent_world * orig_local` perpendicular to the camera's view direction, then returns the
/// resulting displacement in the object's parent-local coordinate space.
pub(crate) fn unproject_motion_path_drag_3d(
    cam: &ResolvedCamera3D,
    parent_world: Mat4,
    orig_local: Vec3,
    press_screen: Pos2,
    current_screen: Pos2,
    canvas_rect: Rect,
) -> Option<Vec3> {
    if !orig_local.is_finite() || parent_world.determinant().abs() <= 1e-8 {
        return None;
    }
    let orig_world = parent_world.transform_point3(orig_local);
    if !orig_world.is_finite() {
        return None;
    }

    let plane_hit = |screen_pt: Pos2| -> Option<Vec3> {
        let (ray_o, ray_d) = cam.screen_ray(screen_pt, canvas_rect)?;
        let denom = ray_d.dot(cam.forward);
        if denom.abs() <= 1e-6 {
            return None;
        }
        let t = (orig_world - ray_o).dot(cam.forward) / denom;
        if !t.is_finite() {
            return None;
        }
        let hit = ray_o + ray_d * t;
        hit.is_finite().then_some(hit)
    };

    let world_delta = if let (Some(hit_start), Some(hit_cur)) =
        (plane_hit(press_screen), plane_hit(current_screen))
    {
        hit_cur - hit_start
    } else {
        cam.unproject_delta_at_depth(current_screen - press_screen, orig_world, canvas_rect)
    };

    let local_delta = parent_world.inverse().transform_vector3(world_delta);
    local_delta.is_finite().then_some(local_delta)
}

/// Constrains a keyframe drag displacement to the dominant axis when `shift` is held.
/// Returns `(constrained_delta, locked_axis_index)` where `0 = X`, `1 = Y`, `2 = Z`.
pub(crate) fn constrain_motion_path_delta(
    delta: Vec3,
    is_3d: bool,
    shift: bool,
) -> (Vec3, Option<u8>) {
    if !shift {
        return (delta, None);
    }
    let ax = delta.x.abs();
    let ay = delta.y.abs();
    if !is_3d {
        if ax >= ay {
            (Vec3::new(delta.x, 0.0, 0.0), Some(0))
        } else {
            (Vec3::new(0.0, delta.y, 0.0), Some(1))
        }
    } else {
        let az = delta.z.abs();
        if ax >= ay && ax >= az {
            (Vec3::new(delta.x, 0.0, 0.0), Some(0))
        } else if ay >= az {
            (Vec3::new(0.0, delta.y, 0.0), Some(1))
        } else {
            (Vec3::new(0.0, 0.0, delta.z), Some(2))
        }
    }
}

pub(crate) fn format_motion_path_frame_label(timeline_frame: f64) -> String {
    let rounded = timeline_frame.round();
    if (timeline_frame - rounded).abs() < 0.05 {
        format!("F{}", rounded as i64)
    } else {
        format!("F{timeline_frame:.1}")
    }
}

pub(crate) fn paint_motion_path_diamond(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    fill: Color32,
    stroke: Stroke,
) {
    let outer_r = radius + 1.4;
    let outer = vec![
        pos2(center.x, center.y - outer_r),
        pos2(center.x + outer_r, center.y),
        pos2(center.x, center.y + outer_r),
        pos2(center.x - outer_r, center.y),
    ];
    painter.add(Shape::convex_polygon(
        outer,
        COLOR_MOTION_PATH_OUTLINE,
        Stroke::NONE,
    ));
    let inner = vec![
        pos2(center.x, center.y - radius),
        pos2(center.x + radius, center.y),
        pos2(center.x, center.y + radius),
        pos2(center.x - radius, center.y),
    ];
    painter.add(Shape::convex_polygon(inner, fill, stroke));
}

pub(crate) fn paint_motion_path_tooltip(
    painter: &egui::Painter,
    anchor: Pos2,
    text: &str,
    bounds: Rect,
) {
    let pad_x = 5.0;
    let pill_w = (text.chars().count() as f32 * 6.4 + pad_x * 2.0).max(28.0);
    let pill_h = 18.0;
    let min_x = bounds.left() + 4.0;
    let max_x = (bounds.right() - pill_w - 4.0).max(min_x);
    let min_y = bounds.top() + 4.0;
    let max_y = (bounds.bottom() - pill_h - 4.0).max(min_y);
    let left = (anchor.x - pill_w * 0.5).clamp(min_x, max_x);
    let preferred_top = anchor.y - pill_h - 11.0;
    let top = if preferred_top >= min_y {
        preferred_top
    } else {
        (anchor.y + 11.0).clamp(min_y, max_y)
    };
    let rect = Rect::from_min_size(pos2(left, top), vec2(pill_w, pill_h));
    painter.rect(
        rect,
        CornerRadius::same(3),
        Color32::from_rgba_unmultiplied(0x16, 0x18, 0x1e, 232),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(0x9f, 0xd8, 0xff, 165)),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        FontId::monospace(10.0),
        Color32::from_rgb(0xf0, 0xf4, 0xff),
    );
}
