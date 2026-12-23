use super::*;

pub(crate) fn mat4_transform_point(m: [[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    ]
}

/// Column-major 4x4 identity matrix.
pub const fn mat4_identity() -> [[f32; 4]; 4] {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// Column-major 4x4 matrix multiplication `a * b`.
pub fn mat4_mul(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut out = [[0.0; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] =
                a[0][r] * b[c][0] + a[1][r] * b[c][1] + a[2][r] * b[c][2] + a[3][r] * b[c][3];
        }
    }
    out
}

/// Right-handed perspective projection matrix for `wgpu` `[0, 1]` NDC depth.
///
/// Guards singular FOV (`1..=175 deg`), non-positive/inverted clip planes (`0 < near < far`),
/// and non-positive/non-finite aspect ratios so degenerate cameras never emit NaN/Inf matrices.
pub fn mat4_perspective_rh(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> [[f32; 4]; 4] {
    let min_fov = 1.0_f32.to_radians();
    let max_fov = 175.0_f32.to_radians();
    let safe_fov = if !fov_y_rad.is_finite() || !(min_fov..=max_fov).contains(&fov_y_rad) {
        tracing::warn!(
            fov_y_deg = fov_y_rad.to_degrees(),
            "clamping singular/invalid perspective camera FOV to 1..=175 deg"
        );
        if fov_y_rad.is_finite() {
            fov_y_rad.clamp(min_fov, max_fov)
        } else {
            45.0_f32.to_radians()
        }
    } else {
        fov_y_rad
    };
    let safe_aspect = if aspect.is_finite() && aspect > 1e-5 {
        aspect
    } else {
        tracing::warn!(aspect, "clamping invalid perspective camera aspect ratio");
        if aspect.is_finite() {
            aspect.max(1e-5)
        } else {
            1.0
        }
    };
    let (safe_near, safe_far) =
        if !near.is_finite() || !far.is_finite() || near <= 0.0 || far <= near {
            tracing::warn!(
                near,
                far,
                "clamping singular/invalid perspective camera near/far clip planes"
            );
            let n = if near.is_finite() {
                near.max(1e-4)
            } else {
                0.1
            };
            let f = if far.is_finite() {
                far.max(n + 1e-2)
            } else {
                (n + 5000.0).max(n + 1.0)
            };
            (n, f)
        } else {
            (near, far)
        };
    let f = 1.0 / (0.5 * safe_fov).tan();
    let nf = 1.0 / (safe_near - safe_far);
    [
        [f / safe_aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, safe_far * nf, -1.0],
        [0.0, 0.0, safe_far * safe_near * nf, 0.0],
    ]
}

/// Right-handed off-axis perspective frustum matrix for `wgpu` `[0, 1]` NDC depth.
pub fn mat4_perspective_frustum_rh(
    left: f32,
    right: f32,
    bottom: f32,
    top: f32,
    near: f32,
    far: f32,
) -> [[f32; 4]; 4] {
    let safe_near = if near.is_finite() {
        near.max(1e-4)
    } else {
        0.1
    };
    let safe_far = if far.is_finite() {
        far.max(safe_near + 1e-2)
    } else {
        (safe_near + 5000.0).max(safe_near + 1.0)
    };
    let dx = if (right - left).is_finite() && (right - left).abs() > 1e-7 {
        right - left
    } else {
        1e-4
    };
    let dy = if (top - bottom).is_finite() && (top - bottom).abs() > 1e-7 {
        top - bottom
    } else {
        1e-4
    };
    let x = (2.0 * safe_near) / dx;
    let y = (2.0 * safe_near) / dy;
    let a = (right + left) / dx;
    let b = (top + bottom) / dy;
    let nf = 1.0 / (safe_near - safe_far);
    [
        [x, 0.0, 0.0, 0.0],
        [0.0, y, 0.0, 0.0],
        [a, b, safe_far * nf, -1.0],
        [0.0, 0.0, safe_far * safe_near * nf, 0.0],
    ]
}

/// Camera+ perspective projection with `filmGate` (horizontal sensor width in mm),
/// `focalLength` (mm), `zoom`, and `filmOffsetX/Y` (percent), matching Zoidium `camera-class.js:252-261`.
#[allow(clippy::too_many_arguments)]
pub fn mat4_perspective_film_gate(
    focal_length_mm: f32,
    film_gate_mm: f32,
    aspect: f32,
    zoom: f32,
    film_offset_x_pct: f32,
    film_offset_y_pct: f32,
    near: f32,
    far: f32,
) -> [[f32; 4]; 4] {
    let aspect = if aspect.is_finite() {
        aspect.max(1e-5)
    } else {
        1.0
    };
    let gate = if film_gate_mm.is_finite() {
        film_gate_mm.max(1e-4)
    } else {
        36.0
    };
    let focal = if focal_length_mm.is_finite() {
        focal_length_mm.max(1e-4)
    } else {
        35.0
    };
    let zoom = if zoom.is_finite() {
        zoom.max(1e-4)
    } else {
        1.0
    };
    let near = if near.is_finite() {
        near.max(1e-4)
    } else {
        0.1
    };
    let far = if far.is_finite() {
        far.max(near + 1e-2)
    } else {
        (near + 5000.0).max(near + 1.0)
    };

    // Three.js PerspectiveCamera: getFilmHeight() = filmGauge / max(aspect, 1),
    // getFilmWidth() = filmGauge * min(aspect, 1).
    let film_height = gate / aspect.max(1.0);
    let film_width = gate * aspect.min(1.0);
    let min_half_tan = (0.5_f32 * 1.0_f32.to_radians()).tan();
    let max_half_tan = (0.5_f32 * 175.0_f32.to_radians()).tan();
    let raw_half_tan = ((film_height * 0.5) / focal) / zoom;
    let half_tan =
        if !raw_half_tan.is_finite() || !(min_half_tan..=max_half_tan).contains(&raw_half_tan) {
            tracing::warn!(
                focal_length_mm,
                film_gate_mm,
                zoom,
                "clamping singular Camera+ effective FOV to 1..=175 deg"
            );
            if raw_half_tan.is_finite() {
                raw_half_tan.clamp(min_half_tan, max_half_tan)
            } else {
                (0.5_f32 * 45.0_f32.to_radians()).tan()
            }
        } else {
            raw_half_tan
        };
    let top = near * half_tan;
    let height = 2.0 * top;
    let width = aspect * height;
    let film_offset = gate * (film_offset_x_pct / 100.0);
    let mut left = -0.5 * width;
    if film_offset != 0.0 {
        left += near * film_offset / film_width;
    }

    let mut proj = mat4_perspective_frustum_rh(left, left + width, top - height, top, near, far);
    if film_offset_y_pct != 0.0 {
        // Matches `camera.projectionMatrix.elements[9] += 2 * (offsetY / 100)` (column 2, row 1).
        proj[2][1] += 2.0 * (film_offset_y_pct / 100.0);
    }
    proj
}

/// Camera+ orthographic projection with sequence resolution `(seq_width, seq_height)`,
/// `zoom`, and `filmOffsetX/Y` (percent), matching Zoidium `camera-class.js:240-250`.
pub fn mat4_orthographic_film_offset(
    seq_width: f32,
    seq_height: f32,
    zoom: f32,
    film_offset_x_pct: f32,
    film_offset_y_pct: f32,
    near: f32,
    far: f32,
) -> [[f32; 4]; 4] {
    let zoom = zoom.max(1e-4);
    let half_w = 0.05 * seq_width.max(1.0) / zoom;
    let half_h = 0.05 * seq_height.max(1.0) / zoom;
    let x = 2.0 * half_w * film_offset_x_pct / 100.0;
    let y = 2.0 * half_h * film_offset_y_pct / 100.0;
    let near = near.max(1e-4);
    let far = far.max(near + 1e-3);
    mat4_orthographic_rh(-half_w - x, half_w - x, -half_h + y, half_h + y, near, far)
}

/// Right-handed orthographic projection matrix for `wgpu` `[0, 1]` NDC depth.
pub fn mat4_orthographic_rh(
    left: f32,
    right: f32,
    bottom: f32,
    top: f32,
    near: f32,
    far: f32,
) -> [[f32; 4]; 4] {
    let rml = 1.0 / (right - left);
    let tmb = 1.0 / (top - bottom);
    let nmf = 1.0 / (near - far);
    [
        [2.0 * rml, 0.0, 0.0, 0.0],
        [0.0, 2.0 * tmb, 0.0, 0.0],
        [0.0, 0.0, nmf, 0.0],
        [
            -(right + left) * rml,
            -(top + bottom) * tmb,
            near * nmf,
            1.0,
        ],
    ]
}

/// Right-handed look-at view matrix.
pub fn mat4_look_at_rh(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let f = vec3_normalize([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let raw_s = vec3_cross(f, up);
    let s = if vec3_dot(raw_s, raw_s) > 1e-12 {
        vec3_normalize(raw_s)
    } else {
        let fallback_up = if f[1].abs() > 0.99 {
            [0.0, 0.0, 1.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        vec3_normalize(vec3_cross(f, fallback_up))
    };
    let u = vec3_cross(s, f);
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-vec3_dot(s, eye), -vec3_dot(u, eye), vec3_dot(f, eye), 1.0],
    ]
}

pub(crate) fn vec3_dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn vec3_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn vec3_normalize(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= 1e-6 {
        [0.0, -1.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

pub(crate) fn mat4_upper3x3_det(m: [[f32; 4]; 4]) -> f32 {
    let c0 = m[0];
    let c1 = m[1];
    let c2 = m[2];
    c0[0] * (c1[1] * c2[2] - c1[2] * c2[1]) - c1[0] * (c0[1] * c2[2] - c0[2] * c2[1])
        + c2[0] * (c0[1] * c1[2] - c0[2] * c1[1])
}

pub(crate) fn effective_cull_side(side: CullSide, neg_scale: bool) -> CullSide {
    if !neg_scale {
        return side;
    }
    match side {
        CullSide::Front => CullSide::Back,
        CullSide::Back => CullSide::Front,
        CullSide::Both => CullSide::Both,
    }
}

pub(crate) fn view_space_z(view: &[[f32; 4]; 4], world_pos: [f32; 3]) -> f32 {
    view[0][2] * world_pos[0] + view[1][2] * world_pos[1] + view[2][2] * world_pos[2] + view[3][2]
}
