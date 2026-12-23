use super::*;

pub(crate) fn write_object_3d_vec3(
    session: &mut Session,
    object_id: &str,
    property: &str,
    local_frame: f64,
    value: Vec3,
) {
    let is_animated = session
        .document()
        .video_tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .flat_map(|c| c.objects_3d.iter())
        .find(|o| o.id == object_id)
        .and_then(|o| o.properties.get(property))
        .is_some_and(|p| p.animated);

    let clean_zero = |v: f32| if v == 0.0 { 0.0_f64 } else { f64::from(v) };
    let json_val = json!([
        clean_zero(value.x),
        clean_zero(value.y),
        clean_zero(value.z)
    ]);
    if is_animated {
        let _ = session.execute(Command::SetKeyframe {
            target_id: object_id.to_owned(),
            property: property.to_owned(),
            frame: local_frame.round(),
            value: json_val,
            tween: None,
        });
    } else {
        let _ = session.execute(Command::SetPropertyValue {
            target_id: object_id.to_owned(),
            property: property.to_owned(),
            value: json_val,
        });
    }
}

pub(crate) fn write_object_3d_scalar(
    session: &mut Session,
    object_id: &str,
    property: &str,
    local_frame: f64,
    value: f32,
) {
    let is_animated = session
        .document()
        .video_tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .flat_map(|c| c.objects_3d.iter())
        .find(|o| o.id == object_id)
        .and_then(|o| o.properties.get(property))
        .is_some_and(|p| p.animated);

    let clean_zero = |v: f32| if v == 0.0 { 0.0_f64 } else { f64::from(v) };
    let json_val = json!(clean_zero(value));
    if is_animated {
        let _ = session.execute(Command::SetKeyframe {
            target_id: object_id.to_owned(),
            property: property.to_owned(),
            frame: local_frame.round(),
            value: json_val,
            tween: None,
        });
    } else {
        let _ = session.execute(Command::SetPropertyValue {
            target_id: object_id.to_owned(),
            property: property.to_owned(),
            value: json_val,
        });
    }
}

pub(crate) fn ray_plane_intersect(
    ray_origin: Vec3,
    ray_dir: Vec3,
    plane_point: Vec3,
    plane_normal: Vec3,
) -> Option<Vec3> {
    let denom = ray_dir.dot(plane_normal);
    if denom.abs() <= 1e-5 {
        return None;
    }
    let t = (plane_point - ray_origin).dot(plane_normal) / denom;
    if t < 0.0 || !t.is_finite() {
        return None;
    }
    Some(ray_origin + ray_dir * t)
}

pub(crate) fn dist_point_to_segment_2d(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let l2 = ab.length_sq();
    if l2 <= 1e-6 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

pub(crate) fn point_in_quad_2d(p: Pos2, quad: [Pos2; 4]) -> bool {
    let mut pos_sign = 0;
    let mut neg_sign = 0;
    for i in 0..4 {
        let a = quad[i];
        let b = quad[(i + 1) % 4];
        let cross = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if cross > 0.0 {
            pos_sign += 1;
        } else if cross < 0.0 {
            neg_sign += 1;
        }
    }
    pos_sign == 0 || neg_sign == 0
}

pub(crate) fn gizmo_3d_axes_for_space(world: Mat4, space: Gizmo3DSpace) -> (Vec3, Vec3, Vec3) {
    match space {
        Gizmo3DSpace::World => (Vec3::X, Vec3::Y, Vec3::Z),
        Gizmo3DSpace::Local => (
            normalized_or(world.x_axis.truncate(), Vec3::X),
            normalized_or(world.y_axis.truncate(), Vec3::Y),
            normalized_or(world.z_axis.truncate(), Vec3::Z),
        ),
    }
}
