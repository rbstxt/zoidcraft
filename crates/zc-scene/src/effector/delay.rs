use super::*;

/// Zoidium `Delay` filter mode (`scene-effectors.js:344`).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum DelayMode {
    /// Exponential blend (`exp(-4 * age)`).
    #[default]
    Blend = 0,
    /// Uniform moving average (`1.0`).
    Average = 1,
    /// Damped sinusoid (`exp(-damping * age) * sin(2 * pi * cycles * age)`).
    Spring = 2,
}

impl DelayMode {
    #[must_use]
    pub const fn from_u32(value: u32) -> Self {
        match value {
            1 => Self::Average,
            2 => Self::Spring,
            _ => Self::Blend,
        }
    }
}

/// Zoidium `Delay` effector parameters (`scene-effectors.js:338-368`).
#[derive(Clone, Debug, PartialEq)]
pub struct DelayParams {
    pub mode: DelayMode,
    /// Blend strength in `[0.0, 1.0]` (UI `0..100` divided by `100`, default `0.75`).
    pub strength: f32,
    /// History window in frames (`1..=120`, default `12`).
    pub window: u32,
    /// Spring damping (`0.25..=12.0`, default `3.0`).
    pub spring_damping: f32,
    /// Spring cycles (`0.25..=8.0`, default `1.0`).
    pub spring_cycles: f32,
}

impl Default for DelayParams {
    fn default() -> Self {
        Self {
            mode: DelayMode::Blend,
            strength: 0.75,
            window: 12,
            spring_damping: SPRING_DAMPING,
            spring_cycles: SPRING_CYCLES,
        }
    }
}

/// Evaluates the exact Zoidium Delay history kernel weight for normalized `age = (i + 1) / history_len`
/// (`effector-evaluate.js:217`).
#[must_use]
pub fn delay_weight(mode: DelayMode, age: f64, damping: f64, cycles: f64) -> f64 {
    match mode {
        DelayMode::Blend => (-4.0 * age).exp(),
        DelayMode::Average => 1.0,
        DelayMode::Spring => (-damping * age).exp() * (age * TAU * cycles).sin(),
    }
}

#[derive(Clone, Debug)]
pub(super) struct FittedPieceTransform {
    pub(super) center: [f64; 3],
    pub(super) scale: [f64; 3],
    pub(super) rotation: [f64; 4], // [x, y, z, w]
}

pub(super) struct PieceTransformBasis {
    pub(super) count: usize,
    pub(super) piece_ids: Vec<u32>,
    pub(super) centers: Vec<[f64; 3]>,
    pub(super) sizes: Vec<u32>,
    pub(super) inverses: Vec<Option<[f64; 9]>>,
}

pub(super) fn invert_3x3(g: [f64; 9]) -> Option<[f64; 9]> {
    let largest = g.iter().fold(TINY, |acc, &v| acc.max(v.abs()));
    let a = g[0] / largest;
    let b = g[1] / largest;
    let c = g[2] / largest;
    let d = g[3] / largest;
    let e = g[4] / largest;
    let f = g[5] / largest;
    let h = g[6] / largest;
    let i = g[7] / largest;
    let j = g[8] / largest;

    let c00 = e * j - f * i;
    let c01 = -(d * j - f * h);
    let c02 = d * i - e * h;
    let c10 = -(b * j - c * i);
    let c11 = a * j - c * h;
    let c12 = -(a * i - b * h);
    let c20 = b * f - c * e;
    let c21 = -(a * f - c * d);
    let c22 = a * e - b * d;

    let det = a * c00 + b * c01 + c * c02;
    if !det.is_finite() || det.abs() < TINY {
        return None;
    }
    let inv_scale = 1.0 / (det * largest);
    Some([
        c00 * inv_scale,
        c10 * inv_scale,
        c20 * inv_scale,
        c01 * inv_scale,
        c11 * inv_scale,
        c21 * inv_scale,
        c02 * inv_scale,
        c12 * inv_scale,
        c22 * inv_scale,
    ])
}

pub(super) fn quaternion_of_mat3(m: [f64; 9]) -> [f64; 4] {
    let trace = m[0] + m[4] + m[8];
    if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        return [
            (m[7] - m[5]) / s,
            (m[2] - m[6]) / s,
            (m[3] - m[1]) / s,
            s * 0.25,
        ];
    }
    let i = if m[0] > m[4] && m[0] > m[8] {
        0
    } else if m[4] > m[8] {
        1
    } else {
        2
    };
    let j = (i + 1) % 3;
    let k = (i + 2) % 3;
    let mut q = [0.0_f64; 4];
    let raw_s = (1.0 + m[i * 3 + i] - m[j * 3 + j] - m[k * 3 + k])
        .max(0.0)
        .sqrt()
        * 2.0;
    let s = if raw_s > 0.0 { raw_s } else { 1.0 };
    q[i] = s * 0.25;
    q[j] = (m[j * 3 + i] + m[i * 3 + j]) / s;
    q[k] = (m[k * 3 + i] + m[i * 3 + k]) / s;
    q[3] = (m[k * 3 + j] - m[j * 3 + k]) / s;
    q
}

pub(super) fn build_piece_transform_basis(rest: &MeshData) -> PieceTransformBasis {
    let (piece_ids, piece_count) = connected_pieces(rest);
    let count = piece_count.max(1);
    let mut centers = vec![[0.0_f64; 3]; count];
    let mut sizes = vec![0_u32; count];
    for (v, vert) in rest.vertices.iter().enumerate() {
        let id = piece_ids[v] as usize;
        sizes[id] += 1;
        centers[id][0] += f64::from(vert.position[0]);
        centers[id][1] += f64::from(vert.position[1]);
        centers[id][2] += f64::from(vert.position[2]);
    }
    for id in 0..count {
        let denom = f64::from(sizes[id].max(1));
        centers[id][0] /= denom;
        centers[id][1] /= denom;
        centers[id][2] /= denom;
    }

    let mut covariance = vec![[0.0_f64; 9]; count];
    for (v, vert) in rest.vertices.iter().enumerate() {
        let id = piece_ids[v] as usize;
        let d = [
            f64::from(vert.position[0]) - centers[id][0],
            f64::from(vert.position[1]) - centers[id][1],
            f64::from(vert.position[2]) - centers[id][2],
        ];
        for a in 0..3 {
            for b in 0..3 {
                covariance[id][a * 3 + b] += d[a] * d[b];
            }
        }
    }

    let inverses = covariance.into_iter().map(invert_3x3).collect();
    PieceTransformBasis {
        count,
        piece_ids,
        centers,
        sizes,
        inverses,
    }
}

pub(super) fn fit_piece_transforms_into(
    rest: &MeshData,
    deformed: &MeshData,
    basis: &PieceTransformBasis,
    centers: &mut [[f64; 3]],
    cross: &mut [[f64; 9]],
    out: &mut [Option<FittedPieceTransform>],
) {
    centers.fill([0.0; 3]);
    for (v, vert) in deformed.vertices.iter().enumerate() {
        let id = basis.piece_ids[v] as usize;
        centers[id][0] += f64::from(vert.position[0]);
        centers[id][1] += f64::from(vert.position[1]);
        centers[id][2] += f64::from(vert.position[2]);
    }
    for (id, center) in centers.iter_mut().enumerate().take(basis.count) {
        let denom = f64::from(basis.sizes[id].max(1));
        center[0] /= denom;
        center[1] /= denom;
        center[2] /= denom;
    }

    cross.fill([0.0; 9]);
    for (v, (rv, dv)) in rest.vertices.iter().zip(&deformed.vertices).enumerate() {
        let id = basis.piece_ids[v] as usize;
        let dr = [
            f64::from(rv.position[0]) - basis.centers[id][0],
            f64::from(rv.position[1]) - basis.centers[id][1],
            f64::from(rv.position[2]) - basis.centers[id][2],
        ];
        let dd = [
            f64::from(dv.position[0]) - centers[id][0],
            f64::from(dv.position[1]) - centers[id][1],
            f64::from(dv.position[2]) - centers[id][2],
        ];
        for a in 0..3 {
            for b in 0..3 {
                cross[id][a * 3 + b] += dd[a] * dr[b];
            }
        }
    }

    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let norm = |a: [f64; 3]| (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();

    for (id, (inv_opt, slot)) in basis.inverses.iter().zip(out.iter_mut()).enumerate() {
        *slot = (|| {
            let inv = (*inv_opt)?;
            let h = cross[id];
            let mut m = [0.0_f64; 9];
            for a in 0..3 {
                for b in 0..3 {
                    for k in 0..3 {
                        m[a * 3 + b] += h[a * 3 + k] * inv[k * 3 + b];
                    }
                }
            }
            let cols = [[m[0], m[3], m[6]], [m[1], m[4], m[7]], [m[2], m[5], m[8]]];
            let mut scale = [norm(cols[0]), norm(cols[1]), norm(cols[2])];
            if scale.iter().any(|&v| v < TINY) {
                return None;
            }
            // Reject sheared transforms so vertex filtering preserves them (`effector-core.js:632-633`).
            for a in 0..3 {
                for b in (a + 1)..3 {
                    if dot(cols[a], cols[b]).abs() > scale[a] * scale[b] * 1e-4 {
                        return None;
                    }
                }
            }
            let x = [
                cols[0][0] / scale[0],
                cols[0][1] / scale[0],
                cols[0][2] / scale[0],
            ];
            let proj = dot(cols[1], x);
            let mut y = [
                cols[1][0] - proj * x[0],
                cols[1][1] - proj * x[1],
                cols[1][2] - proj * x[2],
            ];
            let ylen = norm(y);
            if ylen < TINY {
                return None;
            }
            y[0] /= ylen;
            y[1] /= ylen;
            y[2] /= ylen;
            let z = [
                x[1] * y[2] - x[2] * y[1],
                x[2] * y[0] - x[0] * y[2],
                x[0] * y[1] - x[1] * y[0],
            ];
            if dot(z, cols[2]) < 0.0 {
                scale[2] = -scale[2];
            }
            let rot = quaternion_of_mat3([x[0], y[0], z[0], x[1], y[1], z[1], x[2], y[2], z[2]]);
            Some(FittedPieceTransform {
                center: centers[id],
                scale,
                rotation: rot,
            })
        })();
    }
}

/// Applies Zoidium `Delay` (`effector-evaluate.js:205-252`) over `history_meshes` ordered from
/// newest history frame (`t - 1`) to oldest (`t - window`).
///
/// When `curved == false` (no upstream Twist/Warp), uses least-squares rigid piece transform
/// filtering (`effector-core.js:572-653`) so piece rotations stay rigid without shrinking.
#[must_use]
pub fn apply_delay(
    rest_mesh: &MeshData,
    current_mesh: &MeshData,
    history_meshes: &[&MeshData],
    params: &DelayParams,
    curved: bool,
) -> MeshData {
    let strength = clamp_unit(f64::from(params.strength));
    if history_meshes.is_empty()
        || strength <= 0.0
        || current_mesh.vertices.is_empty()
        || rest_mesh.vertices.len() != current_mesh.vertices.len()
    {
        return current_mesh.clone();
    }

    let window = (params.window.clamp(1, 120) as usize).min(history_meshes.len());
    let damping = f64::from(params.spring_damping.clamp(0.25, 12.0));
    let cycles = f64::from(params.spring_cycles.clamp(0.25, 8.0));

    let vcount = current_mesh.vertices.len();
    let mut sum = vec![[0.0_f64; 3]; vcount];
    let basis = (!curved).then(|| build_piece_transform_basis(rest_mesh));
    let mut fit_centers = basis
        .as_ref()
        .map_or_else(Vec::new, |b| vec![[0.0_f64; 3]; b.count]);
    let mut fit_cross = basis
        .as_ref()
        .map_or_else(Vec::new, |b| vec![[0.0_f64; 9]; b.count]);
    let mut sample_transforms: Vec<Option<FittedPieceTransform>> = basis
        .as_ref()
        .map_or_else(Vec::new, |b| vec![None; b.count]);
    let current_transforms = basis.as_ref().map(|b| {
        let mut cur = vec![None; b.count];
        fit_piece_transforms_into(
            rest_mesh,
            current_mesh,
            b,
            &mut fit_centers,
            &mut fit_cross,
            &mut cur,
        );
        cur
    });
    let mut filtered: Option<Vec<Option<FittedPieceTransform>>> =
        current_transforms.as_ref().map(|ct| {
            ct.iter()
                .map(|opt| {
                    opt.as_ref().map(|_| FittedPieceTransform {
                        center: [0.0; 3],
                        scale: [0.0; 3],
                        rotation: [0.0; 4],
                    })
                })
                .collect()
        });

    let mut total = 0.0_f64;
    let mut peak = 0.0_f64;
    for (i, sample) in history_meshes.iter().take(window).enumerate() {
        if sample.vertices.len() != vcount {
            continue;
        }
        let age = (i + 1) as f64 / window as f64;
        let weight = delay_weight(params.mode, age, damping, cycles);
        total += weight;
        peak = peak.max(weight.abs());

        if let (Some(b), Some(cur), Some(filt)) = (
            basis.as_ref(),
            current_transforms.as_ref(),
            filtered.as_mut(),
        ) {
            fit_piece_transforms_into(
                rest_mesh,
                sample,
                b,
                &mut fit_centers,
                &mut fit_cross,
                &mut sample_transforms,
            );
            for (id, t_opt) in sample_transforms.iter().enumerate() {
                match (t_opt, &cur[id], &mut filt[id]) {
                    (Some(t), Some(c), Some(acc)) => {
                        let qdot = t.rotation[0] * c.rotation[0]
                            + t.rotation[1] * c.rotation[1]
                            + t.rotation[2] * c.rotation[2]
                            + t.rotation[3] * c.rotation[3];
                        let sign = if qdot < 0.0 { -1.0 } else { 1.0 };
                        for a in 0..3 {
                            acc.center[a] += t.center[a] * weight;
                            acc.scale[a] += t.scale[a] * weight;
                        }
                        for a in 0..4 {
                            acc.rotation[a] += t.rotation[a] * weight * sign;
                        }
                    }
                    _ => {
                        filt[id] = None;
                    }
                }
            }
        }

        for (v, vert) in sample.vertices.iter().enumerate() {
            sum[v][0] += f64::from(vert.position[0]) * weight;
            sum[v][1] += f64::from(vert.position[1]) * weight;
            sum[v][2] += f64::from(vert.position[2]) * weight;
        }
    }

    let tuned = params.mode == DelayMode::Spring
        && ((params.spring_damping - SPRING_DAMPING).abs() > 1e-6
            || (params.spring_cycles - SPRING_CYCLES).abs() > 1e-6);
    let min_total = if tuned {
        (peak * SPRING_MIN_TOTAL).max(1e-6)
    } else {
        1e-6
    };
    if total.abs() <= min_total {
        return current_mesh.clone();
    }

    let inv_total = 1.0 / total;
    let one_minus_strength = 1.0 - strength;
    let mut out = current_mesh.clone();

    if let (Some(b), Some(cur), Some(mut filt)) = (basis, current_transforms, filtered) {
        for id in 0..b.count {
            if let (Some(c), Some(t)) = (&cur[id], &mut filt[id]) {
                for a in 0..3 {
                    t.center[a] =
                        c.center[a] * one_minus_strength + (t.center[a] * inv_total) * strength;
                    t.scale[a] =
                        c.scale[a] * one_minus_strength + (t.scale[a] * inv_total) * strength;
                }
                for a in 0..4 {
                    t.rotation[a] =
                        c.rotation[a] * one_minus_strength + (t.rotation[a] * inv_total) * strength;
                }
                let qlen = (t.rotation[0] * t.rotation[0]
                    + t.rotation[1] * t.rotation[1]
                    + t.rotation[2] * t.rotation[2]
                    + t.rotation[3] * t.rotation[3])
                    .sqrt();
                if qlen < 1e-8 {
                    t.rotation = c.rotation;
                } else {
                    let inv_qlen = 1.0 / qlen;
                    for r in &mut t.rotation {
                        *r *= inv_qlen;
                    }
                }
            }
        }

        for (v, (vert, avg)) in out.vertices.iter_mut().zip(&sum).enumerate() {
            let id = b.piece_ids[v] as usize;
            if let Some(t) = &filt[id] {
                let [qx, qy, qz, qw] = t.rotation;
                let p = [
                    (f64::from(rest_mesh.vertices[v].position[0]) - b.centers[id][0]) * t.scale[0],
                    (f64::from(rest_mesh.vertices[v].position[1]) - b.centers[id][1]) * t.scale[1],
                    (f64::from(rest_mesh.vertices[v].position[2]) - b.centers[id][2]) * t.scale[2],
                ];
                let uv = [
                    qy * p[2] - qz * p[1],
                    qz * p[0] - qx * p[2],
                    qx * p[1] - qy * p[0],
                ];
                let uuv = [
                    qy * uv[2] - qz * uv[1],
                    qz * uv[0] - qx * uv[2],
                    qx * uv[1] - qy * uv[0],
                ];
                vert.position = [
                    (t.center[0] + p[0] + 2.0 * (qw * uv[0] + uuv[0])) as f32,
                    (t.center[1] + p[1] + 2.0 * (qw * uv[1] + uuv[1])) as f32,
                    (t.center[2] + p[2] + 2.0 * (qw * uv[2] + uuv[2])) as f32,
                ];
            } else {
                for (coord, &acc) in vert.position.iter_mut().zip(avg.iter()) {
                    let cur_v = f64::from(*coord);
                    *coord = (cur_v + (acc * inv_total - cur_v) * strength) as f32;
                }
            }
        }
    } else {
        for (vert, avg) in out.vertices.iter_mut().zip(&sum) {
            for (coord, &acc) in vert.position.iter_mut().zip(avg.iter()) {
                let cur_v = f64::from(*coord);
                *coord = (cur_v + (acc * inv_total - cur_v) * strength) as f32;
            }
        }
    }

    recompute_deformed_normals(&mut out, &rest_mesh.vertices);
    out.recompute_bounds();
    out
}
