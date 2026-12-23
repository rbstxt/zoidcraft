use super::*;

/// Zoidium `Shear` deformer parameters (`zoidium:repeater/shear`).
#[derive(Clone, Debug, PartialEq)]
pub struct ShearParams {
    /// Shear amount (offset per unit of extent along `axis`, measured from `pivot`).
    pub amount: f32,
    /// Axis measured along (`0 = X, 1 = Y, 2 = Z`, default `Y`).
    pub axis: DeformAxis,
    /// Direction axis displaced (`0 = X, 1 = Y, 2 = Z`, default `X`).
    pub direction: DeformAxis,
    /// Reference pivot in deformer space.
    pub pivot: Vec3,
    /// Subdivision level (`1`, `2`, `4`, `8`, `16`).
    pub subdivision: u32,
    pub field: Option<EffectorField>,
}

impl Default for ShearParams {
    fn default() -> Self {
        Self {
            amount: 0.0,
            axis: DeformAxis::Y,
            direction: DeformAxis::X,
            pivot: Vec3::ZERO,
            subdivision: 1,
            field: None,
        }
    }
}

/// Exact Zoidium `shearPositions` (`effector-core.js:284-296`) with optional subdivision,
/// deformer-relative frame, and 6-type spatial falloff field.
#[must_use]
pub fn apply_shear_with_params(
    mesh: &MeshData,
    params: &ShearParams,
    shared_bounds: Option<Aabb3>,
    deformer_frame: Option<&DeformerFrame>,
) -> MeshData {
    if mesh.vertices.is_empty() || !params.amount.is_finite() || params.amount.abs() <= 1e-9 {
        return mesh.clone();
    }

    let mut out = if params.subdivision > 1 {
        subdivide_mesh(mesh, params.subdivision)
    } else {
        mesh.clone()
    };
    let rest_vertices = out.vertices.clone();

    let use_frame = deformer_frame.is_some_and(|f| !f.identity);
    if let Some(frame) = deformer_frame
        && use_frame
    {
        for v in &mut out.vertices {
            v.position = frame
                .forward
                .transform_point3(Vec3::from_array(v.position))
                .to_array();
        }
        out.recompute_bounds();
    }

    let prepared_field = params.field.as_ref().map(|f| {
        if let Some(sb) = shared_bounds {
            prepare_field_for_bounds(f, sb)
        } else {
            prepare_field_from_vertices(f, &out.vertices, None)
        }
    });

    let along_axis = match params.axis {
        DeformAxis::X => 0usize,
        DeformAxis::Y => 1usize,
        DeformAxis::Z => 2usize,
    };
    let move_axis = match params.direction {
        DeformAxis::X => 0usize,
        DeformAxis::Y => 1usize,
        DeformAxis::Z => 2usize,
    };
    let pivot_val = f64::from(params.pivot.to_array()[along_axis]);
    let amount = f64::from(params.amount);

    for v in &mut out.vertices {
        let p = v.position;
        let weight = prepared_field
            .as_ref()
            .map_or(1.0, |pf| evaluate_field(Vec3::from_array(p), pf));
        if weight.abs() <= 1e-12 {
            continue;
        }
        let delta = amount * (f64::from(p[along_axis]) - pivot_val) * weight;
        v.position[move_axis] = (f64::from(p[move_axis]) + delta) as f32;
    }

    if let Some(frame) = deformer_frame
        && use_frame
    {
        for v in &mut out.vertices {
            v.position = frame
                .inverse
                .transform_point3(Vec3::from_array(v.position))
                .to_array();
        }
    }

    recompute_deformed_normals(&mut out, &rest_vertices);
    out.recompute_bounds();
    out
}

/// Zoidium `Plain` effector parameters (`scene-effectors.js:307-336`).
#[derive(Clone, Debug, PartialEq)]
pub struct PlainParams {
    pub position_offset: Vec3,
    /// Rotation offset in **degrees** (`XYZ`).
    pub rotation_offset_deg: Vec3,
    /// Additive per-axis scale offset (final target scale = `1 + scale_offset + uniform_scale`).
    pub scale_offset: Vec3,
    /// Additive uniform scale offset (default `0.0`).
    pub uniform_scale: f32,
    pub field: Option<EffectorField>,
}

impl Default for PlainParams {
    fn default() -> Self {
        Self {
            position_offset: Vec3::ZERO,
            rotation_offset_deg: Vec3::ZERO,
            scale_offset: Vec3::ZERO,
            uniform_scale: 0.0,
            field: None,
        }
    }
}

/// Exact Zoidium `plainPositions` (`effector-core.js:532-567`): per-connected-piece TRS weighted by field.
#[must_use]
pub fn apply_plain(
    mesh: &MeshData,
    params: &PlainParams,
    shared_bounds: Option<Aabb3>,
    deformer_frame: Option<&DeformerFrame>,
) -> MeshData {
    if mesh.vertices.is_empty() {
        return mesh.clone();
    }

    let mut out = mesh.clone();
    let rest_vertices = out.vertices.clone();
    let (piece_ids, piece_count) = connected_pieces(&out);
    let count = piece_count.max(1);

    let use_frame = deformer_frame.is_some_and(|f| !f.identity);
    if let Some(frame) = deformer_frame
        && use_frame
    {
        for v in &mut out.vertices {
            v.position = frame
                .forward
                .transform_point3(Vec3::from_array(v.position))
                .to_array();
        }
        out.recompute_bounds();
    }

    let mut sums = vec![[0.0_f64; 3]; count];
    let mut sizes = vec![0_u32; count];
    for (i, v) in out.vertices.iter().enumerate() {
        let id = piece_ids[i] as usize;
        sizes[id] += 1;
        sums[id][0] += f64::from(v.position[0]);
        sums[id][1] += f64::from(v.position[1]);
        sums[id][2] += f64::from(v.position[2]);
    }

    let prepared_field = params.field.as_ref().map(|f| {
        if let Some(sb) = shared_bounds {
            prepare_field_for_bounds(f, sb)
        } else {
            prepare_field_from_vertices(f, &out.vertices, None)
        }
    });

    let target_scale = [
        1.0 + f64::from(params.scale_offset.x) + f64::from(params.uniform_scale),
        1.0 + f64::from(params.scale_offset.y) + f64::from(params.uniform_scale),
        1.0 + f64::from(params.scale_offset.z) + f64::from(params.uniform_scale),
    ];
    let pos_off = [
        f64::from(params.position_offset.x),
        f64::from(params.position_offset.y),
        f64::from(params.position_offset.z),
    ];
    let rot_deg = [
        f64::from(params.rotation_offset_deg.x),
        f64::from(params.rotation_offset_deg.y),
        f64::from(params.rotation_offset_deg.z),
    ];

    let has_rot = rot_deg.iter().any(|&v| v.is_finite() && v != 0.0);

    let mut centers = Vec::with_capacity(count);
    let mut weights = Vec::with_capacity(count);
    let mut scales = Vec::with_capacity(count);
    let mut rot_mats = Vec::with_capacity(if has_rot { count } else { 0 });

    for id in 0..count {
        let denom = f64::from(sizes[id].max(1));
        let c = [
            sums[id][0] / denom,
            sums[id][1] / denom,
            sums[id][2] / denom,
        ];
        let w = prepared_field.as_ref().map_or(1.0, |pf| {
            evaluate_field(Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32), pf)
        });
        centers.push(c);
        weights.push(w);
        scales.push([
            1.0 + (target_scale[0] - 1.0) * w,
            1.0 + (target_scale[1] - 1.0) * w,
            1.0 + (target_scale[2] - 1.0) * w,
        ]);
        if has_rot {
            rot_mats.push(rotate_xyz_mat3(
                [rot_deg[0] * w, rot_deg[1] * w, rot_deg[2] * w],
                false,
            ));
        }
    }

    for (i, v) in out.vertices.iter_mut().enumerate() {
        let id = piece_ids[i] as usize;
        let c = centers[id];
        let s = scales[id];
        let w = weights[id];
        let q = [
            (f64::from(v.position[0]) - c[0]) * s[0],
            (f64::from(v.position[1]) - c[1]) * s[1],
            (f64::from(v.position[2]) - c[2]) * s[2],
        ];
        let r = if has_rot {
            mul_mat3_vec3(&rot_mats[id], q)
        } else {
            q
        };
        v.position = [
            (c[0] + r[0] + pos_off[0] * w) as f32,
            (c[1] + r[1] + pos_off[1] * w) as f32,
            (c[2] + r[2] + pos_off[2] * w) as f32,
        ];
    }

    if let Some(frame) = deformer_frame
        && use_frame
    {
        for v in &mut out.vertices {
            v.position = frame
                .inverse
                .transform_point3(Vec3::from_array(v.position))
                .to_array();
        }
    }

    recompute_deformed_normals(&mut out, &rest_vertices);
    out.recompute_bounds();
    out
}
