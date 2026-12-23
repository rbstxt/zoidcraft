use super::*;

pub(crate) fn is_area_light_sentinel(light: &SceneLight) -> bool {
    light.penumbra.is_finite() && light.penumbra <= -1000.0 && light.penumbra > -2000.0
}

pub(crate) fn is_ies_light_sentinel(light: &SceneLight) -> bool {
    light.penumbra.is_finite() && light.penumbra <= -2000.0 && light.penumbra > -3000.0
}

pub(crate) fn is_portal_light_sentinel(light: &SceneLight) -> bool {
    light.penumbra.is_finite() && light.penumbra <= -3000.0 && light.penumbra > -4000.0
}

#[allow(dead_code)]
pub(crate) fn assign_shadow_lights(
    lights: &[SceneLight],
    meshes: &[MeshDrawCall<'_>],
    compat_mode: CompatMode,
) -> ShadowAssignment {
    assign_shadow_lights_with_aabbs(lights, meshes, &[], compat_mode)
}

pub(crate) fn assign_shadow_lights_with_aabbs(
    lights: &[SceneLight],
    meshes: &[MeshDrawCall<'_>],
    mesh_world_aabbs: &[([f32; 3], [f32; 3])],
    compat_mode: CompatMode,
) -> ShadowAssignment {
    let mut light_slots = [-1.0_f32; MAX_SCENE_LIGHTS];
    let mut spot_dir_casters = Vec::new();
    let mut point_casters = Vec::new();

    for (idx, light) in lights.iter().take(MAX_SCENE_LIGHTS).enumerate() {
        if !light.cast_shadow {
            continue;
        }
        // In CompatMode::Current, hardware depth-pass slope bias handles acne so
        // receiver bias is strictly `light.shadow_bias` (0.0 by default — no double bias).
        // In CompatMode::Legacy, both hardware polygon offset and receiver bias are 0.0.
        let receiver_bias = match compat_mode {
            CompatMode::Current => {
                if light.shadow_bias.is_finite() {
                    light.shadow_bias
                } else {
                    0.0
                }
            }
            CompatMode::Legacy => 0.0,
        };

        // Three.js r91 RectAreaLight has no shadow support. Portal lights use
        // the same rectangular emitter, so neither rectangular kind casts one.
        if is_area_light_sentinel(light) || is_portal_light_sentinel(light) {
            continue;
        }

        if is_ies_light_sentinel(light) {
            if spot_dir_casters.len() < MAX_SHADOW_MAPS_2D {
                let slot = spot_dir_casters.len();
                let vp = compute_light_view_proj_with_aabbs(
                    light,
                    meshes,
                    mesh_world_aabbs,
                    compat_mode,
                );
                spot_dir_casters.push((slot, vp, receiver_bias));
                light_slots[idx] = slot as f32;
            }
            continue;
        }

        match light.kind {
            LightKind::Spot | LightKind::Directional => {
                if spot_dir_casters.len() < MAX_SHADOW_MAPS_2D {
                    let slot = spot_dir_casters.len();
                    let vp = compute_light_view_proj_with_aabbs(
                        light,
                        meshes,
                        mesh_world_aabbs,
                        compat_mode,
                    );
                    spot_dir_casters.push((slot, vp, receiver_bias));
                    light_slots[idx] = slot as f32;
                }
            }
            LightKind::Point => {
                if point_casters.len() < MAX_POINT_SHADOW_LIGHTS {
                    let pslot = point_casters.len();
                    let near = SHADOW_CAMERA_NEAR;
                    let far = if light.distance.is_finite() && light.distance > near + 1.0 {
                        light.distance
                    } else {
                        SHADOW_CAMERA_FAR
                    };
                    point_casters.push((pslot, light.position, near, far, receiver_bias));
                    light_slots[idx] = 100.0 + (pslot as f32);
                }
            }
            LightKind::Hemisphere | LightKind::Ambient => {}
        }
    }

    ShadowAssignment {
        light_slots,
        spot_dir_casters,
        point_casters,
    }
}

#[allow(dead_code)]
pub(crate) fn compute_light_view_proj(
    light: &SceneLight,
    meshes: &[MeshDrawCall<'_>],
    compat_mode: CompatMode,
) -> [[f32; 4]; 4] {
    compute_light_view_proj_with_aabbs(light, meshes, &[], compat_mode)
}

pub(crate) fn compute_light_view_proj_with_aabbs(
    light: &SceneLight,
    meshes: &[MeshDrawCall<'_>],
    mesh_world_aabbs: &[([f32; 3], [f32; 3])],
    compat_mode: CompatMode,
) -> [[f32; 4]; 4] {
    let dir = vec3_normalize([
        light.target[0] - light.position[0],
        light.target[1] - light.position[1],
        light.target[2] - light.position[2],
    ]);
    let up = if dir[1].abs() > 0.99 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let view = mat4_look_at_rh(light.position, light.target, up);
    let is_spot_like = light.kind == LightKind::Spot
        || is_area_light_sentinel(light)
        || is_ies_light_sentinel(light);
    let proj = if is_spot_like {
        let fov_deg = if is_area_light_sentinel(light) || is_ies_light_sentinel(light) {
            115.0
        } else {
            (2.0 * light.angle_deg).clamp(1.0, 175.0)
        };
        let (near, far) = fit_spot_shadow_depth_range(light, view, meshes, mesh_world_aabbs);
        mat4_perspective_rh(fov_deg.to_radians(), 1.0, near, far)
    } else {
        match compat_mode {
            CompatMode::Legacy => {
                mat4_orthographic_rh(-5.0, 5.0, -5.0, 5.0, SHADOW_CAMERA_NEAR, SHADOW_CAMERA_FAR)
            }
            CompatMode::Current => {
                let (left, right, bottom, top, near, far) =
                    fit_directional_shadow_bounds_with_aabbs(view, meshes, mesh_world_aabbs);
                mat4_orthographic_rh(left, right, bottom, top, near, far)
            }
        }
    };
    mat4_mul(proj, view)
}

pub(super) fn fit_spot_shadow_depth_range(
    light: &SceneLight,
    light_view: [[f32; 4]; 4],
    meshes: &[MeshDrawCall<'_>],
    mesh_world_aabbs: &[([f32; 3], [f32; 3])],
) -> (f32, f32) {
    let max_far = if light.distance.is_finite() && light.distance > SHADOW_CAMERA_NEAR + 1.0 {
        light.distance.min(SHADOW_CAMERA_FAR)
    } else {
        SHADOW_CAMERA_FAR
    };
    if mesh_world_aabbs.len() != meshes.len() || meshes.is_empty() {
        return (SHADOW_CAMERA_NEAR, max_far);
    }
    let mut min_fwd = f32::INFINITY;
    let mut max_fwd = f32::NEG_INFINITY;
    let mut any = false;
    for (draw, &(bmin, bmax)) in meshes.iter().zip(mesh_world_aabbs.iter()) {
        if !draw.cast_shadow || draw.mesh.index_count == 0 {
            continue;
        }
        if !bmin[0].is_finite() || !bmax[0].is_finite() {
            continue;
        }
        for x in [bmin[0], bmax[0]] {
            for y in [bmin[1], bmax[1]] {
                for z in [bmin[2], bmax[2]] {
                    let vp = mat4_transform_point(light_view, [x, y, z]);
                    let fwd = -vp[2];
                    if fwd.is_finite() {
                        min_fwd = min_fwd.min(fwd);
                        max_fwd = max_fwd.max(fwd);
                        any = true;
                    }
                }
            }
        }
    }
    if !any || !max_fwd.is_finite() || max_fwd <= 0.5 {
        return (SHADOW_CAMERA_NEAR, max_far);
    }
    let pad = ((max_fwd - min_fwd).abs() * 0.05).max(1.0);
    let near = (min_fwd - pad).clamp(0.5, SHADOW_CAMERA_NEAR);
    let far = (max_fwd + pad).clamp(near + 2.0, max_far.max(near + 2.0));
    (near, far)
}

#[allow(dead_code)]
pub(crate) fn fit_directional_shadow_bounds(
    light_view: [[f32; 4]; 4],
    meshes: &[MeshDrawCall<'_>],
) -> (f32, f32, f32, f32, f32, f32) {
    fit_directional_shadow_bounds_with_aabbs(light_view, meshes, &[])
}

pub(crate) fn fit_directional_shadow_bounds_with_aabbs(
    light_view: [[f32; 4]; 4],
    meshes: &[MeshDrawCall<'_>],
    mesh_world_aabbs: &[([f32; 3], [f32; 3])],
) -> (f32, f32, f32, f32, f32, f32) {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut min_fwd = f32::INFINITY;
    let mut max_fwd = f32::NEG_INFINITY;
    let mut any = false;
    let have_aabbs = mesh_world_aabbs.len() == meshes.len();

    for (idx, draw) in meshes.iter().enumerate() {
        if !draw.cast_shadow || draw.mesh.index_count == 0 {
            continue;
        }
        if have_aabbs {
            let (bmin, bmax) = mesh_world_aabbs[idx];
            if bmin[0].is_finite()
                && bmin[1].is_finite()
                && bmin[2].is_finite()
                && bmax[0].is_finite()
                && bmax[1].is_finite()
                && bmax[2].is_finite()
            {
                for x in [bmin[0], bmax[0]] {
                    for y in [bmin[1], bmax[1]] {
                        for z in [bmin[2], bmax[2]] {
                            let vp = mat4_transform_point(light_view, [x, y, z]);
                            min_x = min_x.min(vp[0]);
                            max_x = max_x.max(vp[0]);
                            min_y = min_y.min(vp[1]);
                            max_y = max_y.max(vp[1]);
                            let fwd = -vp[2];
                            min_fwd = min_fwd.min(fwd);
                            max_fwd = max_fwd.max(fwd);
                        }
                    }
                }
                any = true;
                continue;
            }
        }
        let origin = [draw.model[3][0], draw.model[3][1], draw.model[3][2]];
        let vp = mat4_transform_point(light_view, origin);
        let sx = (draw.model[0][0] * draw.model[0][0]
            + draw.model[0][1] * draw.model[0][1]
            + draw.model[0][2] * draw.model[0][2])
            .sqrt();
        let sy = (draw.model[1][0] * draw.model[1][0]
            + draw.model[1][1] * draw.model[1][1]
            + draw.model[1][2] * draw.model[1][2])
            .sqrt();
        let sz = (draw.model[2][0] * draw.model[2][0]
            + draw.model[2][1] * draw.model[2][1]
            + draw.model[2][2] * draw.model[2][2])
            .sqrt();
        let radius = (sx.max(sy).max(sz) * 12.0).max(15.0);

        min_x = min_x.min(vp[0] - radius);
        max_x = max_x.max(vp[0] + radius);
        min_y = min_y.min(vp[1] - radius);
        max_y = max_y.max(vp[1] + radius);
        min_fwd = min_fwd.min(-vp[2] - radius);
        max_fwd = max_fwd.max(-vp[2] + radius);
        any = true;
    }

    if !any || !min_x.is_finite() || !max_x.is_finite() {
        return (
            -50.0,
            50.0,
            -50.0,
            50.0,
            SHADOW_CAMERA_NEAR,
            SHADOW_CAMERA_FAR,
        );
    }

    let cx = 0.5 * (min_x + max_x);
    let cy = 0.5 * (min_y + max_y);
    let span = (0.5 * (max_x - min_x)).max(0.5 * (max_y - min_y));
    let pad = (span * 0.04).max(1.0);
    let half = (span + pad).clamp(2.0, 500.0);
    let depth_pad = ((max_fwd - min_fwd).abs() * 0.05).max(2.0);
    let near = (min_fwd - depth_pad).clamp(0.5, SHADOW_CAMERA_NEAR);
    let far = if have_aabbs && max_fwd.is_finite() {
        (max_fwd + depth_pad).clamp(near + 10.0, SHADOW_CAMERA_FAR.max(max_fwd + depth_pad))
    } else {
        SHADOW_CAMERA_FAR
    };
    (cx - half, cx + half, cy - half, cy + half, near, far)
}

/// Builds the 6 right-handed 90-degree cube-face view-projection matrices for an omni PointLight.
///
/// Face order matches `sample_point_shadow_pcf` in `SCENE3D_WGSL`:
/// `0 = +X, 1 = -X, 2 = +Y, 3 = -Y, 4 = +Z, 5 = -Z`.
pub(crate) fn point_light_cube_face_matrices(
    pos: [f32; 3],
    near: f32,
    far: f32,
) -> [[[f32; 4]; 4]; 6] {
    let proj = mat4_perspective_rh(PI * 0.5, 1.0, near, far);
    let specs: [([f32; 3], [f32; 3]); 6] = [
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),   // 0: +X (s=+Z, u=+Y)
        ([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),  // 1: -X (s=-Z, u=+Y)
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),   // 2: +Y (s=+X, u=+Z)
        ([0.0, -1.0, 0.0], [0.0, 0.0, -1.0]), // 3: -Y (s=+X, u=-Z)
        ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),   // 4: +Z (s=-X, u=+Y)
        ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),  // 5: -Z (s=+X, u=+Y)
    ];
    let mut out = [mat4_identity(); 6];
    for (i, (dir, up)) in specs.iter().enumerate() {
        let target = [pos[0] + dir[0], pos[1] + dir[1], pos[2] + dir[2]];
        let view = mat4_look_at_rh(pos, target, *up);
        out[i] = mat4_mul(proj, view);
    }
    out
}
