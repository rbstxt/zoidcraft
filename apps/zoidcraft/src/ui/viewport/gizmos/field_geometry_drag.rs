use super::*;

pub(crate) fn rotate_field_local_vec(v: Vec3, rotation_deg: Vec3) -> Vec3 {
    let out = zc_scene::rotate_xyz_deg(
        [f64::from(v.x), f64::from(v.y), f64::from(v.z)],
        [
            f64::from(rotation_deg.x),
            f64::from(rotation_deg.y),
            f64::from(rotation_deg.z),
        ],
        false,
    );
    Vec3::new(out[0] as f32, out[1] as f32, out[2] as f32)
}

pub(crate) fn field_local_basis(field: &EvaluatedFalloffField) -> (Vec3, Vec3, Vec3) {
    if field.kind == FieldWireframeKind::Linear
        && let Some(dir) = field.local_direction
    {
        let lx = normalized_or(rotate_field_local_vec(dir, field.rotation_deg), Vec3::X);
        let ref_up = if lx.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let lz = normalized_or(lx.cross(ref_up), Vec3::Z);
        let ly = normalized_or(lz.cross(lx), Vec3::Y);
        return (lx, ly, lz);
    }
    let lx = normalized_or(rotate_field_local_vec(Vec3::X, field.rotation_deg), Vec3::X);
    let ly = normalized_or(rotate_field_local_vec(Vec3::Y, field.rotation_deg), Vec3::Y);
    let lz = normalized_or(rotate_field_local_vec(Vec3::Z, field.rotation_deg), Vec3::Z);
    (lx, ly, lz)
}

/// Builds world-space 3D wireframe segments and interactive drag handle positions for an active
/// Falloff Field (Sphere, Box, Linear, or Cylinder).
#[must_use]
pub(crate) fn build_field_wireframe_geometry(
    field: &EvaluatedFalloffField,
    world: Mat4,
) -> FieldWireframeGeometry {
    let (lx, ly, lz) = field_local_basis(field);
    let to_world = |u: f32, v: f32, w: f32| -> Vec3 {
        let local_pt = field.local_position + lx * u + ly * v + lz * w;
        world.transform_point3(local_pt)
    };
    let center_world = to_world(0.0, 0.0, 0.0);

    let mut primary_segments = Vec::new();
    let mut falloff_segments = Vec::new();
    let mut handles = vec![(FieldEditHandle::Center, center_world)];

    let push_ellipse = |dst: &mut Vec<(Vec3, Vec3)>,
                        a_axis: usize,
                        b_axis: usize,
                        radii: Vec3,
                        fixed: Option<(usize, f32)>| {
        let mut pts = [Vec3::ZERO; FIELD_RING_SEGMENTS + 1];
        for (i, slot) in pts.iter_mut().enumerate() {
            let theta = (i as f32 / FIELD_RING_SEGMENTS as f32) * std::f32::consts::TAU;
            let (s, c) = theta.sin_cos();
            let mut coords = [0.0_f32; 3];
            coords[a_axis] = radii[a_axis] * c;
            coords[b_axis] = radii[b_axis] * s;
            if let Some((fa, fv)) = fixed {
                coords[fa] = fv;
            }
            *slot = to_world(coords[0], coords[1], coords[2]);
        }
        for w in pts.windows(2) {
            dst.push((w[0], w[1]));
        }
    };

    let push_box = |dst: &mut Vec<(Vec3, Vec3)>, half: Vec3| {
        let corners = [
            to_world(-half.x, -half.y, -half.z),
            to_world(half.x, -half.y, -half.z),
            to_world(half.x, half.y, -half.z),
            to_world(-half.x, half.y, -half.z),
            to_world(-half.x, -half.y, half.z),
            to_world(half.x, -half.y, half.z),
            to_world(half.x, half.y, half.z),
            to_world(-half.x, half.y, half.z),
        ];
        const EDGES: [(usize, usize); 12] = [
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 0),
            (4, 5),
            (5, 6),
            (6, 7),
            (7, 4),
            (0, 4),
            (1, 5),
            (2, 6),
            (3, 7),
        ];
        for (i, j) in EDGES {
            dst.push((corners[i], corners[j]));
        }
    };

    match field.kind {
        FieldWireframeKind::Sphere => {
            if let Some(inner) = field.inner_half {
                push_ellipse(&mut primary_segments, 0, 1, inner, None);
                push_ellipse(&mut primary_segments, 0, 2, inner, None);
                push_ellipse(&mut primary_segments, 1, 2, inner, None);
                push_ellipse(&mut falloff_segments, 0, 1, field.outer_half, None);
                push_ellipse(&mut falloff_segments, 0, 2, field.outer_half, None);
                push_ellipse(&mut falloff_segments, 1, 2, field.outer_half, None);
            } else {
                push_ellipse(&mut primary_segments, 0, 1, field.outer_half, None);
                push_ellipse(&mut primary_segments, 0, 2, field.outer_half, None);
                push_ellipse(&mut primary_segments, 1, 2, field.outer_half, None);
            }
            handles.push((
                FieldEditHandle::PosX,
                to_world(field.outer_half.x, 0.0, 0.0),
            ));
            handles.push((
                FieldEditHandle::PosY,
                to_world(0.0, field.outer_half.y, 0.0),
            ));
            handles.push((
                FieldEditHandle::PosZ,
                to_world(0.0, 0.0, field.outer_half.z),
            ));
        }
        FieldWireframeKind::Box => {
            if let Some(inner) = field.inner_half {
                push_box(&mut primary_segments, inner);
                push_box(&mut falloff_segments, field.outer_half);
            } else {
                push_box(&mut primary_segments, field.outer_half);
            }
            handles.push((
                FieldEditHandle::PosX,
                to_world(field.outer_half.x, 0.0, 0.0),
            ));
            handles.push((
                FieldEditHandle::NegX,
                to_world(-field.outer_half.x, 0.0, 0.0),
            ));
            handles.push((
                FieldEditHandle::PosY,
                to_world(0.0, field.outer_half.y, 0.0),
            ));
            handles.push((
                FieldEditHandle::NegY,
                to_world(0.0, -field.outer_half.y, 0.0),
            ));
            handles.push((
                FieldEditHandle::PosZ,
                to_world(0.0, 0.0, field.outer_half.z),
            ));
            handles.push((
                FieldEditHandle::NegZ,
                to_world(0.0, 0.0, -field.outer_half.z),
            ));
        }
        FieldWireframeKind::Cylinder => {
            let push_cylinder = |dst: &mut Vec<(Vec3, Vec3)>, half: Vec3| {
                let r = Vec3::new(half.x.max(half.z), half.y, half.x.max(half.z));
                push_ellipse(dst, 0, 2, r, Some((1, half.y)));
                push_ellipse(dst, 0, 2, r, Some((1, -half.y)));
                for (dx, dz) in [(r.x, 0.0), (-r.x, 0.0), (0.0, r.z), (0.0, -r.z)] {
                    dst.push((to_world(dx, -half.y, dz), to_world(dx, half.y, dz)));
                }
            };
            if let Some(inner) = field.inner_half {
                push_cylinder(&mut primary_segments, inner);
                push_cylinder(&mut falloff_segments, field.outer_half);
            } else {
                push_cylinder(&mut primary_segments, field.outer_half);
            }
            let r = field.outer_half.x.max(field.outer_half.z);
            handles.push((FieldEditHandle::PosX, to_world(r, 0.0, 0.0)));
            handles.push((
                FieldEditHandle::PosY,
                to_world(0.0, field.outer_half.y, 0.0),
            ));
            handles.push((FieldEditHandle::PosZ, to_world(0.0, 0.0, r)));
        }
        FieldWireframeKind::Linear => {
            let span = field.outer_half.x.max(10.0);
            let plane_h = field.outer_half.y.clamp(5.0, 24.0);
            let plane_d = field.outer_half.z.clamp(5.0, 24.0);

            // Direction arrow along local +X from -span to +span with 3D arrowhead.
            let tail = to_world(-span, 0.0, 0.0);
            let tip = to_world(span, 0.0, 0.0);
            primary_segments.push((tail, tip));
            let head_len = (span * 0.18).clamp(2.0, 6.0);
            let head_w = head_len * 0.45;
            for (dy, dz) in [(head_w, 0.0), (-head_w, 0.0), (0.0, head_w), (0.0, -head_w)] {
                primary_segments.push((tip, to_world(span - head_len, dy, dz)));
            }

            let push_plane = |dst: &mut Vec<(Vec3, Vec3)>, x: f32| {
                let c0 = to_world(x, -plane_h, -plane_d);
                let c1 = to_world(x, plane_h, -plane_d);
                let c2 = to_world(x, plane_h, plane_d);
                let c3 = to_world(x, -plane_h, plane_d);
                dst.push((c0, c1));
                dst.push((c1, c2));
                dst.push((c2, c3));
                dst.push((c3, c0));
            };

            if field.falloff_frac > 0.01 {
                let falloff_half = span * field.falloff_frac;
                // Start plane (full weight) + End falloff plane (zero weight).
                push_plane(&mut primary_segments, -falloff_half);
                push_plane(&mut falloff_segments, falloff_half);
            } else {
                // Hard-edge cut plane at center.
                push_plane(&mut primary_segments, 0.0);
            }

            handles.push((FieldEditHandle::PosX, tip));
        }
    }

    FieldWireframeGeometry {
        kind: field.kind,
        primary_segments,
        falloff_segments,
        center_world,
        handles,
    }
}

/// Computes updated effector-local `fieldPosition` when dragging the field center handle on the
/// camera viewing plane (matching `scene-field-edit-math.js:viewPlanePoint` + `localDelta`).
#[allow(clippy::too_many_arguments)]
#[must_use]
pub(crate) fn compute_field_center_drag(
    cam: &ResolvedCamera3D,
    canvas_rect: Rect,
    init_center_world: Vec3,
    init_plane_hit: Option<Vec3>,
    effector_world: Mat4,
    init_local_pos: Vec3,
    start_pointer: Pos2,
    cur_pointer: Pos2,
    snap_unit: bool,
) -> Vec3 {
    let world_delta = init_plane_hit
        .and_then(|start_hit| {
            let (ro, rd) = cam.screen_ray(cur_pointer, canvas_rect)?;
            let cur_hit = ray_plane_intersect(ro, rd, init_center_world, cam.forward)?;
            Some(cur_hit - start_hit)
        })
        .unwrap_or_else(|| {
            cam.unproject_delta_at_depth(
                cur_pointer - start_pointer,
                init_center_world,
                canvas_rect,
            )
        });
    let local_delta = if effector_world.determinant().abs() > 1e-8 {
        effector_world.inverse().transform_vector3(world_delta)
    } else {
        world_delta
    };
    let mut next = init_local_pos + local_delta;
    if snap_unit {
        next = Vec3::new(next.x.round(), next.y.round(), next.z.round());
    }
    next
}

/// Computes updated raw extent (`fieldRadius` splatted, `fieldSize`, or `fieldScale`) when
/// dragging a falloff field extent/radius endpoint handle.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub(crate) fn compute_field_extent_drag(
    cam: &ResolvedCamera3D,
    canvas_rect: Rect,
    kind: FieldWireframeKind,
    handle: FieldEditHandle,
    extent_prop: FieldExtentProperty,
    init_center_world: Vec3,
    init_center_screen: Pos2,
    init_handle_screen: Pos2,
    effector_world: Mat4,
    drag_axis_world: Vec3,
    init_raw_extent: Vec3,
    init_outer_half: Vec3,
    start_pointer: Pos2,
    cur_pointer: Pos2,
    snap_half_unit: bool,
    uniform_mod: bool,
) -> Vec3 {
    let axis_idx = match handle {
        FieldEditHandle::PosX | FieldEditHandle::NegX => 0usize,
        FieldEditHandle::PosY | FieldEditHandle::NegY => 1usize,
        FieldEditHandle::PosZ | FieldEditHandle::NegZ => 2usize,
        FieldEditHandle::Center => return init_raw_extent,
    };
    let init_axis_half = match kind {
        FieldWireframeKind::Cylinder if axis_idx != 1 => {
            init_outer_half.x.max(init_outer_half.z).max(0.5)
        }
        FieldWireframeKind::Linear => init_outer_half.x.max(10.0),
        _ => init_outer_half[axis_idx].max(0.5),
    };

    let delta_screen = cur_pointer - start_pointer;
    let handle_vec = init_handle_screen - init_center_screen;
    let handle_len = handle_vec.length();
    let delta_half_local = if handle_len > 4.0 {
        let px_along = delta_screen.dot(handle_vec / handle_len);
        px_along * (init_axis_half / handle_len)
    } else {
        let w_delta = cam.unproject_delta_at_depth(delta_screen, init_center_world, canvas_rect);
        if effector_world.determinant().abs() > 1e-8 {
            let inv = effector_world.inverse();
            let l_delta = inv.transform_vector3(w_delta);
            let l_axis = normalized_or(inv.transform_vector3(drag_axis_world), Vec3::X);
            l_delta.dot(l_axis)
        } else {
            w_delta.dot(drag_axis_world)
        }
    };

    let mut new_half = (init_axis_half + delta_half_local).clamp(0.5, 10_000.0);
    if snap_half_unit {
        new_half = (new_half * 2.0).round().max(1.0) * 0.5;
    }

    if matches!(extent_prop, FieldExtentProperty::Radius(_)) {
        return Vec3::splat(new_half);
    }

    let base = init_raw_extent.abs().max(Vec3::splat(1.0));
    match kind {
        FieldWireframeKind::Sphere => {
            let factor = (new_half / init_axis_half.max(0.01)).clamp(0.01, 100.0);
            (base * factor).max(Vec3::splat(1.0))
        }
        FieldWireframeKind::Box => {
            if uniform_mod {
                let factor = (new_half / init_axis_half.max(0.01)).clamp(0.01, 100.0);
                (base * factor).max(Vec3::splat(1.0))
            } else {
                let mut next = base;
                next[axis_idx] = (new_half * 2.0).max(1.0);
                next
            }
        }
        FieldWireframeKind::Cylinder => {
            let mut next = base;
            if axis_idx == 1 {
                next.y = (new_half * 2.0).max(1.0);
            } else {
                let d = (new_half * 2.0).max(1.0);
                next.x = d;
                next.z = d;
            }
            next
        }
        FieldWireframeKind::Linear => {
            let mut next = base;
            next.x = (new_half * 2.0).max(1.0);
            next
        }
    }
}
