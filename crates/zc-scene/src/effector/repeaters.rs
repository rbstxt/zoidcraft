use super::*;

/// Zoidium Repeater mode (`zoidium:repeater/{step,linear,random,echo}`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum RepeaterMode {
    #[default]
    Step,
    Linear,
    Random,
    Echo,
}

/// Per-instance TRS output for a Repeater copy.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct RepeaterTransform {
    pub position: Vec3,
    pub rotation_rad: Vec3,
    pub scale: Vec3,
}

/// Full Zoidium Repeater parameters (`scene-fields.js:51-184`, `scene-values.js:189-229`).
#[derive(Clone, Debug, PartialEq)]
pub struct RepeaterParams {
    pub mode: RepeaterMode,
    /// Instance count clamped to `1..=128` (`MAX_REPEATS`).
    pub count: u32,
    pub euler_order: EulerOrder,
    // Step controls
    pub position_step: Vec3,
    pub rotation_step_rad: Vec3,
    pub scale_step: Vec3,
    // Linear controls
    pub position_end: Vec3,
    pub rotation_end_rad: Vec3,
    pub scale_end: Vec3,
    // Random controls
    pub position_min: Vec3,
    pub position_max: Vec3,
    pub rotation_min_rad: Vec3,
    pub rotation_max_rad: Vec3,
    pub scale_min: Vec3,
    pub scale_max: Vec3,
    pub seed: i32,
    // Echo controls
    pub delay_frames: f64,
}

impl Default for RepeaterParams {
    fn default() -> Self {
        Self {
            mode: RepeaterMode::Step,
            count: 5,
            euler_order: EulerOrder::XYZ,
            position_step: Vec3::new(10.0, 0.0, 0.0),
            rotation_step_rad: Vec3::ZERO,
            scale_step: Vec3::ONE,
            position_end: Vec3::new(40.0, 0.0, 0.0),
            rotation_end_rad: Vec3::new(0.0, 0.0, std::f32::consts::FRAC_PI_2),
            scale_end: Vec3::ONE,
            position_min: Vec3::splat(-10.0),
            position_max: Vec3::splat(10.0),
            rotation_min_rad: Vec3::ZERO,
            rotation_max_rad: Vec3::ZERO,
            scale_min: Vec3::ONE,
            scale_max: Vec3::ONE,
            seed: 1,
            delay_frames: 5.0,
        }
    }
}

/// Computes the exact frame list for an `Echo` repeater (`scene-values.js:78-92`).
#[must_use]
pub fn repeater_echo_frames(frame: f64, count: u32, delay: f64) -> Vec<f64> {
    let copies = count.clamp(1, MAX_REPEATS);
    let current = finite_or(frame, 0.0).max(0.0);
    let frame_delay = finite_or(delay, 0.0).max(0.0);
    (0..copies)
        .map(|index| (current - f64::from(index) * frame_delay).max(0.0))
        .collect()
}

/// Evaluates the exact Zoidium transform for repeater copy `index` (`scene-values.js:189-229`).
#[must_use]
pub fn repeater_instance_transform(params: &RepeaterParams, index: u32) -> RepeaterTransform {
    let count = params.count.clamp(1, MAX_REPEATS);
    match params.mode {
        RepeaterMode::Linear => {
            let amount = if count > 1 {
                index as f32 / (count - 1) as f32
            } else {
                0.0
            };
            RepeaterTransform {
                position: params.position_end * amount,
                rotation_rad: params.rotation_end_rad * amount,
                scale: Vec3::ONE.lerp(params.scale_end, amount),
            }
        }
        RepeaterMode::Random => {
            if index == 0 {
                return RepeaterTransform {
                    position: Vec3::ZERO,
                    rotation_rad: Vec3::ZERO,
                    scale: Vec3::ONE,
                };
            }
            let rand_vec = |a: Vec3, b: Vec3, ch: i32| -> Vec3 {
                let lo = a.min(b);
                let hi = a.max(b);
                let idx = index as i32;
                Vec3::new(
                    lo.x + (hi.x - lo.x) * effector_hash01(params.seed, idx, ch) as f32,
                    lo.y + (hi.y - lo.y) * effector_hash01(params.seed, idx, ch + 1) as f32,
                    lo.z + (hi.z - lo.z) * effector_hash01(params.seed, idx, ch + 2) as f32,
                )
            };
            RepeaterTransform {
                position: rand_vec(params.position_min, params.position_max, 0),
                rotation_rad: rand_vec(params.rotation_min_rad, params.rotation_max_rad, 3),
                scale: rand_vec(params.scale_min, params.scale_max, 6).max(Vec3::splat(0.001)),
            }
        }
        RepeaterMode::Step => {
            let fi = index as f32;
            let sx = params.scale_step.x.max(0.001);
            let sy = params.scale_step.y.max(0.001);
            let sz = params.scale_step.z.max(0.001);
            RepeaterTransform {
                position: params.position_step * fi,
                rotation_rad: params.rotation_step_rad * fi,
                scale: Vec3::new(
                    sx.powi(index as i32),
                    sy.powi(index as i32),
                    sz.powi(index as i32),
                ),
            }
        }
        RepeaterMode::Echo => RepeaterTransform {
            position: Vec3::ZERO,
            rotation_rad: Vec3::ZERO,
            scale: Vec3::ONE,
        },
    }
}

/// Applies a Zoidium Repeater (`Step`, `Linear`, `Random`) with `euler_order`, `count <= 128`,
/// and clamped `scale_step >= 0.001`.
#[must_use]
pub fn apply_repeater_with_params(mesh: &MeshData, params: &RepeaterParams) -> MeshData {
    if params.count == 0 || mesh.vertices.is_empty() {
        return MeshData::empty();
    }
    let count = params.count.clamp(1, MAX_REPEATS);
    let mut out = MeshData::empty();
    out.vertices.reserve(mesh.vertices.len() * count as usize);
    out.indices.reserve(mesh.indices.len() * count as usize);
    if !mesh.colors.is_empty() {
        out.colors.reserve(mesh.colors.len() * count as usize);
    }

    for i in 0..count {
        let tr = repeater_instance_transform(params, i);
        let tf = Transform3D {
            position: tr.position,
            rotation: tr.rotation_rad,
            scale: tr.scale,
            euler_order: params.euler_order,
        };
        let mat = tf.to_matrix();
        if is_approx_identity(mat) {
            out.merge(mesh);
        } else {
            out.merge_transformed(mesh, mat);
        }
    }

    out
}

/// Effector `Repeater` (Step mode, backwards-compatible signature): instances `mesh` `count` times
/// (capped at `MAX_REPEATS = 128`) with cumulative `offset`, intrinsic XYZ Euler `rotation` (radians),
/// and multiplicative `scale` (clamped `>= 0.001` per axis matching Zoidium).
#[must_use]
pub fn apply_repeater(
    mesh: &MeshData,
    count: u32,
    offset: Vec3,
    rotation: Vec3,
    scale: Vec3,
) -> MeshData {
    if count == 0 || mesh.vertices.is_empty() {
        return MeshData::empty();
    }
    let params = RepeaterParams {
        mode: RepeaterMode::Step,
        count: count.clamp(1, MAX_REPEATS),
        euler_order: EulerOrder::XYZ,
        position_step: offset,
        rotation_step_rad: rotation,
        scale_step: scale,
        ..RepeaterParams::default()
    };
    apply_repeater_with_params(mesh, &params)
}
