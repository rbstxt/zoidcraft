use super::*;

pub(crate) fn ray_aabb_intersect(origin: Vec3, dir: Vec3, min_b: Vec3, max_b: Vec3) -> Option<f32> {
    let mut t_min = 0.0_f32;
    let mut t_max = f32::INFINITY;
    for i in 0..3 {
        let o = origin[i];
        let d = dir[i];
        if d.abs() <= 1e-7 {
            if o < min_b[i] || o > max_b[i] {
                return None;
            }
        } else {
            let inv_d = 1.0 / d;
            let mut t1 = (min_b[i] - o) * inv_d;
            let mut t2 = (max_b[i] - o) * inv_d;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
            if t_min > t_max {
                return None;
            }
        }
    }
    if t_max >= 0.0 { Some(t_min) } else { None }
}

pub(crate) fn ray_sphere_intersect(
    origin: Vec3,
    dir: Vec3,
    center: Vec3,
    radius: f32,
) -> Option<f32> {
    let oc = origin - center;
    let b = oc.dot(dir);
    let c = oc.length_squared() - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let sqrt_d = disc.sqrt();
    let t0 = -b - sqrt_d;
    if t0 >= 0.0 {
        Some(t0)
    } else {
        let t1 = -b + sqrt_d;
        (t1 >= 0.0).then_some(t1)
    }
}

pub(crate) fn estimate_object_3d_local_half_extents(
    obj: &SessionObject3D,
    local_frame: f64,
) -> Vec3 {
    let kind_low = obj.kind.to_ascii_lowercase();
    if let Some(p) = obj.properties.get("size") {
        let s = eval_prop_vec3(p, local_frame, Vec3::splat(10.0)).abs() * 0.5;
        if s.length_squared() > 1e-3 {
            return s.max(Vec3::splat(1.0));
        }
    }
    if let Some(p) = obj.properties.get("radius") {
        let r = (eval_prop_scalar(p, local_frame, 5.0) as f32)
            .abs()
            .max(1.0);
        let h = obj.properties.get("height").map_or(r * 2.0, |hp| {
            (eval_prop_scalar(hp, local_frame, f64::from(r * 2.0)) as f32).abs()
        });
        return Vec3::new(r, (h * 0.5).max(1.0), r);
    }
    if kind_low.contains("text") {
        let height = obj.properties.get("height").map_or(8.0, |p| {
            (eval_prop_scalar(p, local_frame, 8.0) as f32)
                .abs()
                .max(2.0)
        });
        return Vec3::new(height * 2.2, height * 0.7, 3.0);
    }
    if is_camera_3d_kind(&obj.kind) || kind_low.contains("light") {
        return Vec3::splat(4.5);
    }
    Vec3::splat(5.0)
}

pub(crate) fn raycast_pick_3d_object(
    session: &Session,
    state: &ViewportState,
    click_pos: Pos2,
    canvas_rect: Rect,
    seq_w: f32,
    seq_h: f32,
) -> Option<(String, String)> {
    let (clip, local_frame, _) = active_scene_3d_clip(session)?;
    let cam =
        resolve_active_3d_camera(session, state, clip, local_frame, canvas_rect, seq_w, seq_h);
    let (ray_origin, ray_dir) = cam.screen_ray(click_pos, canvas_rect)?;

    let obj_index = build_object_3d_index(&clip.objects_3d);
    let mut closest: Option<(f32, String, String)> = None;
    for obj in &clip.objects_3d {
        if !is_object_3d_enabled_indexed(&clip.objects_3d, &obj_index, &obj.id, local_frame) {
            continue;
        }
        // Do not pick the active camera we are currently viewing through.
        if cam.camera_object_id.as_deref() == Some(obj.id.as_str()) {
            continue;
        }
        let world = compute_object_3d_world_matrix_indexed(
            &clip.objects_3d,
            &obj_index,
            &obj.id,
            local_frame,
        );
        let half = estimate_object_3d_local_half_extents(obj, local_frame);

        let hit_t = if world.determinant().abs() > 1e-8 {
            let inv = world.inverse();
            let lo = inv.transform_point3(ray_origin);
            let ld = inv.transform_vector3(ray_dir);
            ray_aabb_intersect(lo, ld, -half, half).map(|t_local| {
                let hit_world = world.transform_point3(lo + ld * t_local);
                (hit_world - ray_origin).dot(ray_dir).max(0.0)
            })
        } else {
            let center = world.w_axis.truncate();
            let max_s = world
                .x_axis
                .truncate()
                .length()
                .max(world.y_axis.truncate().length())
                .max(world.z_axis.truncate().length())
                .max(0.5);
            ray_sphere_intersect(ray_origin, ray_dir, center, half.length() * max_s)
        };

        if let Some(t) = hit_t
            && closest.as_ref().is_none_or(|(best_t, _, _)| t < *best_t)
        {
            closest = Some((t, obj.id.clone(), obj.kind.clone()));
        }
    }
    closest.map(|(_, id, kind)| (id, kind))
}
