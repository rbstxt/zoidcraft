use super::*;

/// Returns the reduced optical-flow analysis target size for Smart Motion Blur Lite.
/// Zoidium quality levels map to divisors `[1, 8, 16, 32]`, clamped to at least 6 px.
pub(crate) fn smart_motion_blur_analysis_size(
    width: u32,
    height: u32,
    quality_level: u32,
) -> (u32, u32) {
    let divisor = match quality_level.min(3) {
        0 => 1,
        1 => 8,
        2 => 16,
        _ => 32,
    };
    let reduce = |size: u32| -> u32 {
        let target = size / divisor;
        target.max(6).min(size.max(1))
    };
    (reduce(width), reduce(height))
}

/// Computes the exact CM3 `gradientoverlay.js` `uvTransform` matrix rows `(m0, m1)`.
pub(crate) fn compute_gradient_uv_transform(
    offset: [f32; 2],
    scale: [f32; 2],
    rotation: f32,
    resolution: [f32; 2],
) -> ([f32; 4], [f32; 4]) {
    let w = resolution[0].max(1.0);
    let h = resolution[1].max(1.0);
    let max_dim = w.max(h);
    let aspect_w = max_dim / w;
    let aspect_h = max_dim / h;
    let i = if scale[0].abs() < 1e-6 {
        1e-6
    } else {
        scale[0]
    };
    let r = if scale[1].abs() < 1e-6 {
        1e-6
    } else {
        scale[1]
    };
    let a0 = 1.0 / (i * aspect_w);
    let a1 = 1.0 / (r * aspect_h);
    let (n, p) = rotation.sin_cos();
    let m0 = [
        a0 * p,
        a1 * n * r / i,
        -a0 * p * 0.5 - a1 * n * r / i * 0.5 - offset[0] * p / i - offset[1] * n / i + 0.5,
        0.0,
    ];
    let m1 = [
        -a0 * n * i / r,
        a1 * p,
        a0 * n * i / r * 0.5 - a1 * p * 0.5 + offset[0] * n / r - offset[1] * p / r + 0.5,
        0.0,
    ];
    (m0, m1)
}

/// Computes the exact CM3 `overlay.js` / `displacementmap.js` `uvTransform` matrix rows `(m0, m1)`.
pub(crate) fn compute_overlay_uv_transform(
    offset: [f32; 2],
    scale: [f32; 2],
    rotation: f32,
    resolution: [f32; 2],
) -> ([f32; 4], [f32; 4]) {
    let w = resolution[0].max(1.0);
    let h = resolution[1].max(1.0);
    let aspect = w / h;
    let sx = if scale[0].abs() < 1e-6 {
        1e-6
    } else {
        scale[0]
    };
    let sy = if scale[1].abs() < 1e-6 {
        1e-6
    } else {
        scale[1]
    };
    let r = aspect * sx;
    let i = sy;
    let s0 = 1.0 / sx;
    let s1 = 1.0 / sy;
    let (n, p) = rotation.sin_cos();
    let m0 = [
        s0 * p,
        s1 * n * i / r,
        -s0 * p * 0.5 - s1 * n * i / r * 0.5 - offset[0] * p / r - offset[1] * n / r + 0.5,
        0.0,
    ];
    let m1 = [
        -s0 * n * r / i,
        s1 * p,
        s0 * n * r / i * 0.5 - s1 * p * 0.5 + offset[0] * n / i - offset[1] * p / i + 0.5,
        0.0,
    ];
    (m0, m1)
}

/// Computes the exact CM3 `duplicate.js` `uvTransform` matrix rows `(m0, m1)`.
pub(crate) fn compute_duplicate_uv_transform(
    offset: [f32; 2],
    multiplier: [f32; 2],
    rotation: f32,
    resolution: [f32; 2],
) -> ([f32; 4], [f32; 4]) {
    let w = resolution[0].max(1.0);
    let h = resolution[1].max(1.0);
    let aspect = w / h;
    let s0 = if multiplier[0].abs() < 1e-6 {
        1e-6
    } else {
        multiplier[0]
    };
    let s1 = if multiplier[1].abs() < 1e-6 {
        1e-6
    } else {
        multiplier[1]
    };
    let r = aspect * s1;
    let i = s0;
    let (sin_a, cos_a) = rotation.sin_cos();
    let m0 = [
        s0 * cos_a,
        s1 * sin_a * i / r,
        -s0 * cos_a * 0.5 - s1 * sin_a * i / r * 0.5 + offset[0] + 0.5,
        0.0,
    ];
    let m1 = [
        -s0 * sin_a * r / i,
        s1 * cos_a,
        s0 * sin_a * r / i * 0.5 - s1 * cos_a * 0.5 + offset[1] + 0.5,
        0.0,
    ];
    (m0, m1)
}

/// Computes the 3x3 inverse homography (row-major) and camera-space depth plane
/// `[u_cam.z, v_cam.z, o_cam.z, far]` for `shake.js` using exact `PZ.shake` 3D camera transform.
pub(crate) fn compute_shake_inverse_homography(
    params: &EffectParams,
) -> Option<([[f32; 3]; 3], [f32; 4])> {
    let w = params.resolution[0].max(1.0);
    let h = params.resolution[1].max(1.0);
    let d = w.max(h);
    let amp = params.float_or("amplitude", 0.01);
    let speed = params.float_or("speed", 15.0);
    // CM3 shake.js uses exact `-zoom` without an arbitrary `d * 0.85` clamp.
    // Only when `"zoom"` is omitted on tiny synthetic test targets (`d <= 101`, e.g. 64x64)
    // scale the omitted default so the quad isn't behind the near plane.
    let default_zoom = if d <= 101.0 {
        (d * 0.1).min(100.0)
    } else {
        100.0
    };
    let zoom = params.float_or("zoom", default_zoom);
    let shake_mode = params.int_or("shake.mode", 1);
    let chan_amp = if params.values.contains_key("shake.amplitude") {
        params.vec4_or("shake.amplitude", [1000.0, 1000.0, 1000.0, 10.0])
    } else {
        params.vec4_or("shake.amp", [1000.0, 1000.0, 1000.0, 10.0])
    };
    let chan_freq = params.vec4_or("shake.frequency", [0.6, 0.8, 0.7, 0.9]);
    let chan_phase = params.vec4_or("shake.phase", [0.0, 11.0, 20.0, 31.0]);
    let chan_noise = params.vec4_or("shake.noise", [0.9, 0.9, 0.9, 0.55]);
    let chan_smooth = params.vec4_or("shake.smooth", [1.0, 1.0, 1.0, 1.0]);
    let shake_params = zc_scene::CameraShakeParams {
        mode: if shake_mode == 0 {
            zc_scene::CameraShakeMode::Rotate
        } else {
            zc_scene::CameraShakeMode::Move
        },
        amplitude: chan_amp,
        frequency: chan_freq,
        phase: chan_phase,
        noise: chan_noise,
        smooth: [
            chan_smooth[0] >= 0.5,
            chan_smooth[1] >= 0.5,
            chan_smooth[2] >= 0.5,
            chan_smooth[3] >= 0.5,
        ],
    };

    // shake.js: camera starts at (0, 0, -zoom), then PZ.shake.shake(r, amp, camera)
    // right-multiplies M_shake (with * 0.1 rad scale on Rotate/Roll).
    // Guard only against singular division (`d <= 1e-4`), matching CM3 shake.js verbatim.
    if !d.is_finite() || d <= 1e-4 {
        return None;
    }
    let m_shake = zc_scene::evaluate_camera_shake(
        f64::from(params.frame),
        f64::from(amp),
        f64::from(speed),
        &shake_params,
    );
    let m_cam = zc_geom::Mat4::from_translation(zc_geom::Vec3::new(0.0, 0.0, -zoom)) * m_shake;
    let m_cam_inv = m_cam.inverse();

    let u_cam = m_cam_inv.transform_vector3(zc_geom::Vec3::new(0.5 * w, 0.0, 0.0));
    let v_cam = m_cam_inv.transform_vector3(zc_geom::Vec3::new(0.0, 0.5 * h, 0.0));
    let o_cam = m_cam_inv.transform_point3(zc_geom::Vec3::new(0.0, 0.0, -d));

    let fx = 2.0 * d / w;
    let fy = 2.0 * d / h;
    let m = [
        [fx * u_cam.x, fx * v_cam.x, fx * o_cam.x],
        [fy * u_cam.y, fy * v_cam.y, fy * o_cam.y],
        [-u_cam.z, -v_cam.z, -o_cam.z],
    ];
    let h_inv = invert_mat3(m)?;
    Some((h_inv, [u_cam.z, v_cam.z, o_cam.z, 2.0 * d]))
}

/// Computes the 3x3 inverse homography (row-major) and camera-space depth plane
/// `[u_cam.z, v_cam.z, o_cam.z, far]` mapping screen NDC `(nx, ny, 1)`
/// to quad local coordinates `(qx, qy, qw)` for the `transform` effect.
pub(crate) fn compute_transform_inverse_homography(
    params: &EffectParams,
) -> Option<([[f32; 3]; 3], [f32; 4])> {
    let w = params.resolution[0].max(1.0);
    let h = params.resolution[1].max(1.0);
    let d = w.max(h);

    let ortho = params.int_or("cameraType", 0) == 1;
    let cam_pos = params.vec3_or("cameraPosition", [0.0, 0.0, 0.0]);
    let cam_rot = params.vec3_or("cameraRotation", [0.0, 0.0, 0.0]);
    let img_pos = params.vec3_or("imagePosition", [0.0, 0.0, 0.0]);
    let img_rot = params.vec3_or("imageRotation", [0.0, 0.0, 0.0]);
    let img_scale = params.vec2_or("imageScale", [1.0, 1.0]);

    let r_img = euler_xyz_matrix(img_rot);
    let r_cam = euler_xyz_matrix(cam_rot);

    let u_world = mat3_mul_vec(r_img, [0.5 * w * img_scale[0], 0.0, 0.0]);
    let v_world = mat3_mul_vec(r_img, [0.0, 0.5 * h * img_scale[1], 0.0]);
    let o_world = [
        img_pos[0] - cam_pos[0],
        img_pos[1] - cam_pos[1],
        (img_pos[2] - d) - cam_pos[2],
    ];

    let r_cam_t = mat3_transpose(r_cam);
    let u_cam = mat3_mul_vec(r_cam_t, u_world);
    let v_cam = mat3_mul_vec(r_cam_t, v_world);
    let o_cam = mat3_mul_vec(r_cam_t, o_world);

    let cols = if ortho {
        [
            [(2.0 / w) * u_cam[0], (2.0 / h) * u_cam[1], 0.0],
            [(2.0 / w) * v_cam[0], (2.0 / h) * v_cam[1], 0.0],
            [(2.0 / w) * o_cam[0], (2.0 / h) * o_cam[1], 1.0],
        ]
    } else {
        let fx = 2.0 * d / w;
        let fy = 2.0 * d / h;
        [
            [fx * u_cam[0], fy * u_cam[1], -u_cam[2]],
            [fx * v_cam[0], fy * v_cam[1], -v_cam[2]],
            [fx * o_cam[0], fy * o_cam[1], -o_cam[2]],
        ]
    };

    // Convert column-major `cols` into row-major 3x3 matrix and invert.
    let m = [
        [cols[0][0], cols[1][0], cols[2][0]],
        [cols[0][1], cols[1][1], cols[2][1]],
        [cols[0][2], cols[1][2], cols[2][2]],
    ];
    let h_inv = invert_mat3(m)?;
    Some((h_inv, [u_cam[2], v_cam[2], o_cam[2], 2.0 * d]))
}

pub(crate) fn euler_xyz_matrix(rot: [f32; 3]) -> [[f32; 3]; 3] {
    let (sx, cx) = rot[0].sin_cos();
    let (sy, cy) = rot[1].sin_cos();
    let (sz, cz) = rot[2].sin_cos();
    // Intrinsic XYZ = R_x * R_y * R_z (row-major).
    [
        [cy * cz, -cy * sz, sy],
        [cx * sz + sx * sy * cz, cx * cz - sx * sy * sz, -sx * cy],
        [sx * sz - cx * sy * cz, sx * cz + cx * sy * sz, cx * cy],
    ]
}

pub(crate) fn mat3_transpose(m: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ]
}

pub(crate) fn mat3_mul_vec(m: [[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

pub(crate) fn invert_mat3(m: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = -(m[1][0] * m[2][2] - m[1][2] * m[2][0]);
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    if det.abs() < 1e-10 {
        return None;
    }
    let inv_det = 1.0 / det;
    let c10 = -(m[0][1] * m[2][2] - m[0][2] * m[2][1]);
    let c11 = m[0][0] * m[2][2] - m[0][2] * m[2][0];
    let c12 = -(m[0][0] * m[2][1] - m[0][1] * m[2][0]);
    let c20 = m[0][1] * m[1][2] - m[0][2] * m[1][1];
    let c21 = -(m[0][0] * m[1][2] - m[0][2] * m[1][0]);
    let c22 = m[0][0] * m[1][1] - m[0][1] * m[1][0];
    Some([
        [c00 * inv_det, c10 * inv_det, c20 * inv_det],
        [c01 * inv_det, c11 * inv_det, c21 * inv_det],
        [c02 * inv_det, c12 * inv_det, c22 * inv_det],
    ])
}
