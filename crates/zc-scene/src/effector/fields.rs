use super::*;

/// Zoidium 6-type spatial field (`scene-fields.js:227`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum EffectorFieldType {
    #[default]
    Infinite = 0,
    Linear = 1,
    Box = 2,
    Sphere = 3,
    Cylinder = 4,
    Noise = 5,
}

impl EffectorFieldType {
    #[must_use]
    pub const fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::Linear,
            2 => Self::Box,
            3 => Self::Sphere,
            4 => Self::Cylinder,
            5 => Self::Noise,
            _ => Self::Infinite,
        }
    }
}

/// Zoidium field falloff easing curve (`scene-fields.js:232`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum FieldFalloffCurve {
    #[default]
    Linear = 0,
    Smooth = 1,
    EaseIn = 2,
    EaseOut = 3,
}

impl FieldFalloffCurve {
    #[must_use]
    pub const fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::Smooth,
            2 => Self::EaseIn,
            3 => Self::EaseOut,
            _ => Self::Linear,
        }
    }
}

/// Zoidium Effector+ spatial field parameters (`scene-fields.js:205-238`).
#[derive(Clone, Debug, PartialEq)]
pub struct EffectorField {
    pub field_type: EffectorFieldType,
    pub position: Vec3,
    /// Rotation in degrees (`XYZ`).
    pub rotation_deg: Vec3,
    /// Scale in percent of object extent (default `[100, 100, 100]`, or raw world units in `legacy` mode).
    pub scale: Vec3,
    /// Falloff percentage (`0..100`, default `100`).
    pub falloff: f32,
    pub curve: FieldFalloffCurve,
    pub invert: bool,
    /// Linear field sweep percentage (`0..100`, default `100`).
    pub sweep: f32,
    /// Noise field scale percentage (`default 100`).
    pub noise_scale: f32,
    /// Noise field evolution offset (`default 0`).
    pub evolution: f32,
    pub seed: i32,
    pub legacy: bool,
}

impl Default for EffectorField {
    fn default() -> Self {
        Self {
            field_type: EffectorFieldType::Infinite,
            position: Vec3::ZERO,
            rotation_deg: Vec3::ZERO,
            scale: Vec3::splat(100.0),
            falloff: 100.0,
            curve: FieldFalloffCurve::Linear,
            invert: false,
            sweep: 100.0,
            noise_scale: 100.0,
            evolution: 0.0,
            seed: 1,
            legacy: false,
        }
    }
}

/// Precomputed field bounds and world-space scale for evaluating vertex weights.
#[derive(Clone, Debug)]
pub struct PreparedEffectorField {
    pub field: EffectorField,
    pub world_scale: [f64; 3],
    pub low: f64,
    pub high: f64,
    pub(super) pos: [f64; 3],
    pub(super) inv_rot: [f64; 9],
    pub(super) has_rotation: bool,
    pub(super) is_legacy_fast: bool,
    pub(super) inv_half_scale: [f64; 3],
    pub(super) falloff: f64,
    pub(super) inv_falloff: f64,
    pub(super) linear_sweep: f64,
    pub(super) linear_width: f64,
    pub(super) linear_plane: f64,
    pub(super) noise_inv_scale: [f64; 3],
    pub(super) noise_evo: [f64; 3],
    pub(super) noise_seed: i32,
}

impl PartialEq for PreparedEffectorField {
    fn eq(&self, other: &Self) -> bool {
        self.field == other.field
            && self.world_scale == other.world_scale
            && self.low == other.low
            && self.high == other.high
    }
}

impl PreparedEffectorField {
    pub(super) fn from_parts(
        field: EffectorField,
        world_scale: [f64; 3],
        low: f64,
        high: f64,
    ) -> Self {
        let rot_deg = [
            f64::from(field.rotation_deg.x),
            f64::from(field.rotation_deg.y),
            f64::from(field.rotation_deg.z),
        ];
        let has_rotation = rot_deg.iter().any(|&v| v.is_finite() && v != 0.0);
        let inv_rot = if has_rotation {
            rotate_xyz_mat3(rot_deg, true)
        } else {
            [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]
        };
        let is_legacy_fast = field.legacy
            && !has_rotation
            && rot_deg.iter().all(|&v| v == 0.0)
            && (f64::from(field.sweep) - 100.0).abs() <= 1e-6
            && (f64::from(field.falloff) - 100.0).abs() <= 1e-6
            && field.curve == FieldFalloffCurve::Linear
            && !field.invert
            && matches!(
                field.field_type,
                EffectorFieldType::Linear | EffectorFieldType::Box | EffectorFieldType::Sphere
            );
        let sx = world_scale[0].abs().max(TINY);
        let sy = world_scale[1].abs().max(TINY);
        let sz = world_scale[2].abs().max(TINY);
        let falloff = clamp_unit(finite_or(f64::from(field.falloff), 100.0) / 100.0);
        let inv_falloff = if falloff > 0.0 { 1.0 / falloff } else { 0.0 };
        let linear_sweep = clamp_unit(finite_or(f64::from(field.sweep), 100.0) / 100.0);
        let low_f = finite_or(low, -sx * 0.5);
        let high_f = finite_or(high, sx * 0.5);
        let linear_width = ((high_f - low_f) * falloff).max(TINY);
        let linear_plane = low_f - linear_width + (high_f - low_f + linear_width) * linear_sweep;
        let ns = (finite_or(f64::from(field.noise_scale), 100.0).abs() / 100.0).max(TINY);
        let evo = finite_or(f64::from(field.evolution), 0.0);
        let pos = [
            f64::from(field.position.x),
            f64::from(field.position.y),
            f64::from(field.position.z),
        ];
        Self {
            noise_seed: if field.seed == 0 { 1 } else { field.seed },
            field,
            world_scale,
            low,
            high,
            pos,
            inv_rot,
            has_rotation,
            is_legacy_fast,
            inv_half_scale: [2.0 / sx, 2.0 / sy, 2.0 / sz],
            falloff,
            inv_falloff,
            linear_sweep,
            linear_width,
            linear_plane,
            noise_inv_scale: [1.0 / (sx * ns), 1.0 / (sy * ns), 1.0 / (sz * ns)],
            noise_evo: [evo, evo * 0.73, evo * 0.37],
        }
    }
}

pub(super) fn value_noise_3d(x: f64, y: f64, z: f64, seed: i32) -> f64 {
    let fx = x.floor();
    let fy = y.floor();
    let fz = z.floor();
    let ix = fx as i32;
    let iy = fy as i32;
    let iz = fz as i32;
    let smooth = |t: f64| t * t * (3.0 - 2.0 * t);
    let tx = smooth(x - fx);
    let ty = smooth(y - fy);
    let tz = smooth(z - fz);
    let mut value = 0.0;
    for a in 0..2_i32 {
        let wa = if a != 0 { tx } else { 1.0 - tx };
        let hx = ix.wrapping_add(a).wrapping_mul(73_856_093);
        for b in 0..2_i32 {
            let wab = wa * if b != 0 { ty } else { 1.0 - ty };
            let hxy = hx ^ iy.wrapping_add(b).wrapping_mul(19_349_663);
            for c in 0..2_i32 {
                let index = hxy ^ iz.wrapping_add(c).wrapping_mul(83_492_791);
                let wc = if c != 0 { tz } else { 1.0 - tz };
                value += effector_hash01(seed, index, 91) * wab * wc;
            }
        }
    }
    value
}

pub(super) fn prepare_field_from_iter(
    field: &EffectorField,
    positions: impl Iterator<Item = [f32; 3]>,
    matrix: Option<Mat4>,
) -> PreparedEffectorField {
    if field.field_type == EffectorFieldType::Infinite {
        return PreparedEffectorField::from_parts(
            field.clone(),
            [
                f64::from(field.scale.x).abs().max(TINY),
                f64::from(field.scale.y).abs().max(TINY),
                f64::from(field.scale.z).abs().max(TINY),
            ],
            -0.5,
            0.5,
        );
    }

    let rot_deg = [
        f64::from(field.rotation_deg.x),
        f64::from(field.rotation_deg.y),
        f64::from(field.rotation_deg.z),
    ];
    let direction = rotate_xyz_deg([1.0, 0.0, 0.0], rot_deg, false);

    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;

    for raw_p in positions {
        let p = match matrix {
            Some(m) => m.transform_point3(Vec3::from_array(raw_p)).to_array(),
            None => raw_p,
        };
        let (x, y, z) = (f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
        min[0] = min[0].min(x);
        max[0] = max[0].max(x);
        min[1] = min[1].min(y);
        max[1] = max[1].max(y);
        min[2] = min[2].min(z);
        max[2] = max[2].max(z);
        let projected = x * direction[0] + y * direction[1] + z * direction[2];
        low = low.min(projected);
        high = high.max(projected);
    }

    if !min[0].is_finite() {
        min = [0.0; 3];
        max = [0.0; 3];
        low = 0.0;
        high = 0.0;
    }

    let raw_scale = [
        f64::from(field.scale.x),
        f64::from(field.scale.y),
        f64::from(field.scale.z),
    ];
    let world_scale = [
        (raw_scale[0].abs() * (max[0] - min[0]).max(TINY) / 100.0).max(TINY),
        (raw_scale[1].abs() * (max[1] - min[1]).max(TINY) / 100.0).max(TINY),
        (raw_scale[2].abs() * (max[2] - min[2]).max(TINY) / 100.0).max(TINY),
    ];

    PreparedEffectorField::from_parts(field.clone(), world_scale, low, high)
}

/// Prepares an [`EffectorField`] from raw vertex positions (matching `effector-core.js:prepareField`).
#[must_use]
pub fn prepare_field_from_positions(
    field: &EffectorField,
    positions: &[[f32; 3]],
    matrix: Option<Mat4>,
) -> PreparedEffectorField {
    prepare_field_from_iter(field, positions.iter().copied(), matrix)
}

pub(super) fn prepare_field_from_vertices(
    field: &EffectorField,
    vertices: &[Vertex3D],
    matrix: Option<Mat4>,
) -> PreparedEffectorField {
    prepare_field_from_iter(field, vertices.iter().map(|v| v.position), matrix)
}

/// Prepares an [`EffectorField`] from shared AABB bounds (matching `effector-core.js:fieldForBounds`).
#[must_use]
pub fn prepare_field_for_bounds(field: &EffectorField, bounds: Aabb3) -> PreparedEffectorField {
    let mut corners = [[0.0_f32; 3]; 8];
    let mut idx = 0;
    for x in 0..2 {
        for y in 0..2 {
            for z in 0..2 {
                corners[idx] = [
                    if x != 0 { bounds.max.x } else { bounds.min.x },
                    if y != 0 { bounds.max.y } else { bounds.min.y },
                    if z != 0 { bounds.max.z } else { bounds.min.z },
                ];
                idx += 1;
            }
        }
    }
    prepare_field_from_positions(field, &corners, None)
}

pub(super) fn legacy_field_weight(x: f64, y: f64, z: f64, field: &EffectorField) -> f64 {
    let sx = f64::from(field.scale.x).abs().max(TINY);
    let sy = f64::from(field.scale.y).abs().max(TINY);
    let sz = f64::from(field.scale.z).abs().max(TINY);
    let px = f64::from(field.position.x);
    let py = f64::from(field.position.y);
    let pz = f64::from(field.position.z);
    let weight = match field.field_type {
        EffectorFieldType::Infinite => 1.0,
        EffectorFieldType::Linear => 1.0 - (x - px).max(0.0) / sx,
        EffectorFieldType::Box => {
            let dx = (x - px).abs() / (0.5 * sx);
            let dy = (y - py).abs() / (0.5 * sy);
            let dz = (z - pz).abs() / (0.5 * sz);
            let d = dx.max(dy).max(dz);
            if d <= 1.0 { 1.0 } else { 1.0 - (d - 1.0) }
        }
        EffectorFieldType::Sphere => {
            let dx = x - px;
            let dy = y - py;
            let dz = z - pz;
            1.0 - (dx * dx + dy * dy + dz * dz).sqrt() / sx
        }
        EffectorFieldType::Cylinder | EffectorFieldType::Noise => 1.0,
    };
    clamp_unit(weight)
}

/// Evaluates field weight in `[0, 1]` at `(x, y, z)` (`effector-core.js:164-200`).
#[must_use]
pub fn evaluate_field(point: Vec3, prepared: &PreparedEffectorField) -> f64 {
    let field = &prepared.field;
    if field.field_type == EffectorFieldType::Infinite {
        return if field.invert { 0.0 } else { 1.0 };
    }

    let (x, y, z) = (f64::from(point.x), f64::from(point.y), f64::from(point.z));
    if prepared.is_legacy_fast {
        return legacy_field_weight(x, y, z, field);
    }

    let rel = [
        x - prepared.pos[0],
        y - prepared.pos[1],
        z - prepared.pos[2],
    ];
    let q = if prepared.has_rotation {
        mul_mat3_vec3(&prepared.inv_rot, rel)
    } else {
        rel
    };

    let mut weight = match field.field_type {
        EffectorFieldType::Infinite => 1.0,
        EffectorFieldType::Linear => {
            if prepared.linear_sweep == 0.0 {
                0.0
            } else if prepared.linear_sweep == 1.0 {
                1.0
            } else if prepared.falloff > 0.0 {
                clamp_unit(
                    (prepared.linear_plane + prepared.linear_width - q[0]) / prepared.linear_width,
                )
            } else if q[0] <= prepared.linear_plane {
                1.0
            } else {
                0.0
            }
        }
        EffectorFieldType::Box | EffectorFieldType::Sphere | EffectorFieldType::Cylinder => {
            let dx = q[0] * prepared.inv_half_scale[0];
            let dy = q[1] * prepared.inv_half_scale[1];
            let dz = q[2] * prepared.inv_half_scale[2];
            let dist = match field.field_type {
                EffectorFieldType::Box => dx.abs().max(dy.abs()).max(dz.abs()),
                EffectorFieldType::Sphere => (dx * dx + dy * dy + dz * dz).sqrt(),
                EffectorFieldType::Cylinder => dx.hypot(dz).max(dy.abs()),
                _ => 0.0,
            };
            if prepared.falloff > 0.0 {
                clamp_unit((1.0 - dist) * prepared.inv_falloff)
            } else if dist <= 1.0 {
                1.0
            } else {
                0.0
            }
        }
        EffectorFieldType::Noise => {
            let n = value_noise_3d(
                q[0] * prepared.noise_inv_scale[0] + prepared.noise_evo[0],
                q[1] * prepared.noise_inv_scale[1] + prepared.noise_evo[1],
                q[2] * prepared.noise_inv_scale[2] + prepared.noise_evo[2],
                prepared.noise_seed,
            );
            if prepared.falloff > 0.0 {
                clamp_unit((n - 0.5) * prepared.inv_falloff + 0.5)
            } else if n >= 0.5 {
                1.0
            } else {
                0.0
            }
        }
    };

    weight = match field.curve {
        FieldFalloffCurve::Linear => weight,
        FieldFalloffCurve::Smooth => weight * weight * (3.0 - 2.0 * weight),
        FieldFalloffCurve::EaseIn => weight * weight,
        FieldFalloffCurve::EaseOut => 1.0 - (1.0 - weight) * (1.0 - weight),
    };
    if field.invert { 1.0 - weight } else { weight }
}
