use super::*;

#[test]
pub(super) fn mat4_look_at_rh_collinear_up_is_orthonormal() {
    let view = mat4_look_at_rh([0.0, 10.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    let row0 = [view[0][0], view[1][0], view[2][0]];
    let row1 = [view[0][1], view[1][1], view[2][1]];
    let row2 = [view[0][2], view[1][2], view[2][2]];
    for r in [row0, row1, row2] {
        let len = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-5, "expected unit row, got len={len}");
    }
    assert!(vec3_dot(row0, row1).abs() < 1e-5);
    assert!(vec3_dot(row0, row2).abs() < 1e-5);
    assert!(vec3_dot(row1, row2).abs() < 1e-5);
    let det = mat4_upper3x3_det(view);
    assert!(
        (det - 1.0).abs() < 1e-5,
        "expected right-handed orthonormal det=+1, got {det}"
    );
}

#[test]
pub(super) fn build_scene_uniforms_propagates_light_falloff_penumbra_and_no_double_bias() {
    let cam = CameraParams::perspective_look_at(
        [0.0, 0.0, 5.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        50.0,
        1.0,
        0.1,
        100.0,
    );
    let spot_default_bias = SceneLight {
        kind: LightKind::Spot,
        distance: 42.0,
        decay: 2.5,
        penumbra: 0.25,
        cast_shadow: true,
        shadow_bias: 0.0,
        ..Default::default()
    };
    let spot_custom_bias = SceneLight {
        kind: LightKind::Spot,
        cast_shadow: true,
        shadow_bias: 0.001,
        ..Default::default()
    };
    let point_shadow = SceneLight {
        kind: LightKind::Point,
        position: [0.0, 20.0, 0.0],
        cast_shadow: true,
        shadow_bias: 0.002,
        ..Default::default()
    };
    let lights = [spot_default_bias, spot_custom_bias, point_shadow];
    let assign_cur = assign_shadow_lights(&lights, &[], CompatMode::Current);
    let u_cur = build_scene_uniforms(&cam, &lights, &assign_cur, false, SHADOW_MAP_SIZE);

    assert!((u_cur.lights[0].position_distance[3] - 42.0).abs() < 1e-5);
    assert!((u_cur.lights[0].cos_inner_decay_penumbra[1] - 2.5).abs() < 1e-5);
    assert!((u_cur.lights[0].cos_inner_decay_penumbra[2] - 0.25).abs() < 1e-5);
    // CompatMode::Current must NOT add an invented 0.0025 bias on top of shadow_bias.
    assert!((u_cur.shadow_biases[0] - 0.0).abs() < 1e-6);
    assert!((u_cur.shadow_biases[1] - 0.001).abs() < 1e-6);
    // Slot assignments: 0 & 1 for 2D shadows, 100 for first PointLight shadow.
    assert!((u_cur.lights[0].cos_inner_decay_penumbra[3] - 0.0).abs() < 1e-5);
    assert!((u_cur.lights[1].cos_inner_decay_penumbra[3] - 1.0).abs() < 1e-5);
    assert!((u_cur.lights[2].cos_inner_decay_penumbra[3] - 100.0).abs() < 1e-5);
    assert!((u_cur.point_shadow_params[0][0] - SHADOW_CAMERA_NEAR).abs() < 1e-5);
    assert!((u_cur.point_shadow_params[0][2] - 0.002).abs() < 1e-6);

    let assign_leg = assign_shadow_lights(&lights, &[], CompatMode::Legacy);
    let u_leg = build_scene_uniforms(&cam, &lights, &assign_leg, false, SHADOW_MAP_SIZE);
    assert!((u_leg.shadow_biases[0] - 0.0).abs() < 1e-6);
    assert!((u_leg.shadow_biases[1] - 0.0).abs() < 1e-6);
    assert!((u_leg.point_shadow_params[0][2] - 0.0).abs() < 1e-6);
}

#[test]
pub(super) fn point_light_cube_face_matrices_match_shader_projection() {
    let light_pos = [3.0_f32, -2.0, 5.0];
    let near = SHADOW_CAMERA_NEAR;
    let far = SHADOW_CAMERA_FAR;
    let mats = point_light_cube_face_matrices(light_pos, near, far);

    // One sample point inside each cube face (+X, -X, +Y, -Y, +Z, -Z)
    let deltas: [(usize, [f32; 3]); 6] = [
        (0, [20.0, 4.0, -6.0]),
        (1, [-20.0, 5.0, 3.0]),
        (2, [4.0, 25.0, -7.0]),
        (3, [-5.0, -25.0, 6.0]),
        (4, [3.0, -4.0, 30.0]),
        (5, [-6.0, 5.0, -30.0]),
    ];

    for (face, d) in deltas {
        let world = [
            light_pos[0] + d[0],
            light_pos[1] + d[1],
            light_pos[2] + d[2],
        ];
        let m = mats[face];
        let clip_x = m[0][0] * world[0] + m[1][0] * world[1] + m[2][0] * world[2] + m[3][0];
        let clip_y = m[0][1] * world[0] + m[1][1] * world[1] + m[2][1] * world[2] + m[3][1];
        let clip_z = m[0][2] * world[0] + m[1][2] * world[1] + m[2][2] * world[2] + m[3][2];
        let clip_w = m[0][3] * world[0] + m[1][3] * world[1] + m[2][3] * world[2] + m[3][3];
        let mat_u = (clip_x / clip_w) * 0.5 + 0.5;
        let mat_v = 0.5 - (clip_y / clip_w) * 0.5;
        let mat_z = clip_z / clip_w;

        let (vx, vy, z_fwd) = match face {
            0 => (d[2], d[1], d[0]),
            1 => (-d[2], d[1], -d[0]),
            2 => (d[0], d[2], d[1]),
            3 => (d[0], -d[2], -d[1]),
            4 => (-d[0], d[1], d[2]),
            _ => (d[0], d[1], -d[2]),
        };
        let shader_u = (vx / z_fwd) * 0.5 + 0.5;
        let shader_v = 0.5 - (vy / z_fwd) * 0.5;
        let shader_z = (far * (z_fwd - near)) / (z_fwd * (far - near));

        assert!(
            (mat_u - shader_u).abs() < 1e-5
                && (mat_v - shader_v).abs() < 1e-5
                && (mat_z - shader_z).abs() < 1e-5,
            "face {face} mismatch: mat=({mat_u},{mat_v},{mat_z}) vs shader=({shader_u},{shader_v},{shader_z})"
        );
    }
}

#[test]
pub(super) fn camera_plus_film_gate_and_film_offset_match_zoidium() {
    let aspect = 16.0_f32 / 9.0;
    let proj = mat4_perspective_film_gate(35.0, 36.0, aspect, 1.0, 0.0, 0.0, 0.1, 5000.0);
    // film_height = 36 / (16/9) = 20.25mm -> half_tan = 20.25 / 70 -> f = 70 / 20.25
    let expected_f = 70.0 / (36.0 / aspect);
    assert!((proj[1][1] - expected_f).abs() < 1e-4);
    assert!((proj[0][0] - expected_f / aspect).abs() < 1e-4);
    assert!(proj[2][0].abs() < 1e-6);
    assert!(proj[2][1].abs() < 1e-6);

    // Film offset X & Y shift proj[2][0] and proj[2][1] matching Zoidium camera-class.js.
    let proj_off = mat4_perspective_film_gate(35.0, 36.0, aspect, 1.0, 10.0, 25.0, 0.1, 5000.0);
    assert!(proj_off[2][0] > 0.0);
    assert!((proj_off[2][1] - 0.5).abs() < 1e-5);

    // Orthographic film offset uses sequence resolution (0.05 * seq_w / zoom).
    let ortho = mat4_orthographic_film_offset(1920.0, 1080.0, 2.0, 10.0, -5.0, 0.1, 5000.0);
    // half_w = 0.05 * 1920 / 2 = 48 -> width = 96 -> ortho[0][0] = 2 / 96
    assert!((ortho[0][0] - (2.0 / 96.0)).abs() < 1e-6);
    // half_h = 0.05 * 1080 / 2 = 27 -> height = 54 -> ortho[1][1] = 2 / 54
    assert!((ortho[1][1] - (2.0 / 54.0)).abs() < 1e-6);
    // x = 2 * 48 * 0.1 = 9.6 -> -(right + left) / width = -(-2 * 9.6) / 96 = +0.2
    assert!((ortho[3][0] - 0.2).abs() < 1e-5);
    // y = 2 * 27 * (-0.05) = -2.7 -> -(top + bottom) / height = -(2 * -2.7) / 54 = +0.1
    assert!((ortho[3][1] - 0.1).abs() < 1e-5);
}

#[test]
pub(super) fn dof_blur_amount_and_max_radius_match_zoidium() {
    let dof = DofPassParams {
        enabled: true,
        orthographic: false,
        near: 0.1,
        far: 5000.0,
        aperture: 3.0,
        focus_distance: 80.0,
        focus_area_width: 192.0,
        near_blur_level: 1.0,
        far_blur_level: 2.0,
    };
    // halfWidth = 192 * 80 / 1920 = 8.0 -> depth in [72, 88] is completely sharp.
    assert_eq!(dof.blur_amount(80.0, 1920.0), 0.0);
    assert_eq!(dof.blur_amount(88.0, 1920.0), 0.0);
    // Far side (dist = 40, over = 32): 32 / 80 / 4 * 2.0 = 0.2
    assert!((dof.blur_amount(120.0, 1920.0) - 0.2).abs() < 1e-5);
    // Near side (dist = -40, over = 32): 32 / 80 / 4 * 1.0 = 0.1
    assert!((dof.blur_amount(40.0, 1920.0) - 0.1).abs() < 1e-5);
    // Larger aperture => larger max blur radius, capped at 5% of min(res).
    let r_small = DofPassParams {
        aperture: 1.0,
        ..dof
    }
    .max_blur_radius(1920.0, 1080.0);
    let r_large = DofPassParams {
        aperture: 2.0,
        ..dof
    }
    .max_blur_radius(1920.0, 1080.0);
    let r_cap = DofPassParams {
        aperture: 40.0,
        ..dof
    }
    .max_blur_radius(1920.0, 1080.0);
    assert!(r_large > r_small);
    assert!((r_small - 21.6).abs() < 1e-4);
    assert!((r_large - 43.2).abs() < 1e-4);
    assert!((r_cap - 54.0).abs() < 1e-4);
}
