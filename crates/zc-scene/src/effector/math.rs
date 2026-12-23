use super::*;

pub(crate) const TINY: f64 = 1e-9;

pub(crate) const SERIES_LIMIT: f64 = 1e-4;

pub(crate) const TWIST_PLANES: [(usize, usize); 3] = [(1, 2), (2, 0), (0, 1)];

/// Maximum repeater instance count matching Zoidium `scene-values.js:MAX_REPEATS`.
pub const MAX_REPEATS: u32 = 128;

/// Default Delay Spring damping (`effector-core.js:SPRING_DAMPING`).
pub const SPRING_DAMPING: f32 = 3.0;

/// Default Delay Spring cycles (`effector-core.js:SPRING_CYCLES`).
pub const SPRING_CYCLES: f32 = 1.0;

/// Minimum net Spring weight ratio (`effector-core.js:SPRING_MIN_TOTAL`).
pub const SPRING_MIN_TOTAL: f64 = 0.02;

/// Primary deformation axis for Twist and Warp effectors.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum DeformAxis {
    X,
    #[default]
    Y,
    Z,
}

/// Bend destination axis for Zoidium `Warp` (`0 = bend along X into +Y`, `1 = bend along X into +Z`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum WarpAxis {
    #[default]
    IntoY = 0,
    IntoZ = 1,
}

impl WarpAxis {
    #[must_use]
    pub const fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::IntoZ,
            _ => Self::IntoY,
        }
    }
}

/// Exact Zoidium `effectorHash01(seed, index, channel)` / `sceneSeededRandom` (`random.js:30-37, 72-79`).
///
/// Deterministic integer xorshift-mul hash returning a value in `[0, 1)`.
#[must_use]
pub fn effector_hash01(seed: i32, index: i32, channel: i32) -> f64 {
    let mut value: u32 = (seed as u32) ^ (index.wrapping_add(1) as u32).wrapping_mul(0x045d_9f3b);
    value ^= (channel.wrapping_add(1) as u32).wrapping_mul(0x27d4_eb2d);
    value = (value ^ (value >> 16)).wrapping_mul(0x045d_9f3b);
    value = (value ^ (value >> 16)).wrapping_mul(0x045d_9f3b);
    value ^= value >> 16;
    f64::from(value) / 4_294_967_296.0
}

/// Exact Zoidium `effectorHashUnitVector(seed, index, channel)` (`random.js:81-88`).
#[must_use]
pub fn effector_hash_unit_vector(seed: i32, index: i32, channel: i32) -> [f64; 3] {
    let x = 2.0 * effector_hash01(seed, index, channel) - 1.0;
    let y = 2.0 * effector_hash01(seed, index, channel + 1) - 1.0;
    let z = 2.0 * effector_hash01(seed, index, channel + 2) - 1.0;
    let len = (x * x + y * y + z * z).sqrt();
    if !len.is_finite() || len <= 1e-9 {
        [0.0, 0.0, 1.0]
    } else {
        [x / len, y / len, z / len]
    }
}

#[inline]
pub(crate) fn rotate_xyz_mat3(degrees: [f64; 3], inverse: bool) -> [f64; 9] {
    let sign = if inverse { -1.0 } else { 1.0 };
    let angle = |d: f64| (if d.is_finite() { d } else { 0.0 }) * (PI / 180.0) * sign;
    let (sx, cx) = angle(degrees[0]).sin_cos();
    let (sy, cy) = angle(degrees[1]).sin_cos();
    let (sz, cz) = angle(degrees[2]).sin_cos();
    if !inverse {
        [
            cz * cy,
            cz * sy * sx - sz * cx,
            cz * sy * cx + sz * sx,
            sz * cy,
            sz * sy * sx + cz * cx,
            sz * sy * cx - cz * sx,
            -sy,
            cy * sx,
            cy * cx,
        ]
    } else {
        [
            cy * cz,
            -cy * sz,
            sy,
            cx * sz + sx * sy * cz,
            cx * cz - sx * sy * sz,
            -sx * cy,
            sx * sz - cx * sy * cz,
            sx * cz + cx * sy * sz,
            cx * cy,
        ]
    }
}

#[inline]
pub(crate) fn mul_mat3_vec3(m: &[f64; 9], v: [f64; 3]) -> [f64; 3] {
    [
        m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
        m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
        m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
    ]
}

/// Exact Zoidium `rotateXYZ(point, degrees, inverse)` (`effector-core.js:111-120`).
#[must_use]
pub fn rotate_xyz_deg(point: [f64; 3], degrees: [f64; 3], inverse: bool) -> [f64; 3] {
    let mut out = point;
    let axes: [usize; 3] = if inverse { [2, 1, 0] } else { [0, 1, 2] };
    let sign = if inverse { -1.0 } else { 1.0 };
    for axis in axes {
        let (a, b) = TWIST_PLANES[axis];
        let deg = if degrees[axis].is_finite() {
            degrees[axis]
        } else {
            0.0
        };
        let (s, c) = (deg * (PI / 180.0) * sign).sin_cos();
        let x = out[a];
        let y = out[b];
        out[a] = c * x - s * y;
        out[b] = s * x + c * y;
    }
    out
}

pub(crate) fn clamp_unit(v: f64) -> f64 {
    if !v.is_finite() {
        0.0
    } else {
        v.clamp(0.0, 1.0)
    }
}

pub(crate) fn finite_or(v: f64, fallback: f64) -> f64 {
    if v.is_finite() { v } else { fallback }
}
