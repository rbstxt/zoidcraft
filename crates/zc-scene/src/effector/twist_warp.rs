use super::*;

/// Full Zoidium `Twist` effector parameters.
#[derive(Clone, Debug, PartialEq)]
pub struct TwistParams {
    /// Total twist angle across bounds in **radians**.
    pub angle: f32,
    pub axis: DeformAxis,
    /// Pivot offset along `axis` (in deformer local units).
    pub offset: f32,
    /// Subdivision triangles per source triangle (`1, 4, 16, 64, 256`).
    pub subdivision: u32,
    pub field: Option<EffectorField>,
}

impl Default for TwistParams {
    fn default() -> Self {
        Self {
            angle: 0.0,
            axis: DeformAxis::Y,
            offset: 0.0,
            subdivision: 1,
            field: None,
        }
    }
}

/// Evaluates Zoidium `Twist` with optional subdivision, deformer frame, shared bounds, offset, and 6-type Field.
#[must_use]
pub fn apply_twist_with_params(
    mesh: &MeshData,
    params: &TwistParams,
    shared_bounds: Option<Aabb3>,
    deformer_frame: Option<&DeformerFrame>,
) -> MeshData {
    if mesh.vertices.is_empty() || !params.angle.is_finite() || params.angle.abs() <= 1e-8 {
        return mesh.clone();
    }

    let mut out = if params.subdivision > 1 {
        let mut effective_sub = params.subdivision;
        // When twisting past 180 deg with subdivision enabled, ensure enough levels
        // so individual vertical segments stay well below 60 deg and never pinch/shred.
        let abs_angle = f64::from(params.angle).abs();
        if abs_angle > PI {
            let needed_steps = (abs_angle / (PI / 3.0)).ceil().max(2.0);
            let min_level = (needed_steps.log2().ceil() as u32).clamp(1, 4);
            effective_sub = effective_sub.max(4_u32.pow(min_level));
        }
        subdivide_mesh(mesh, effective_sub)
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

    let bounds = shared_bounds.unwrap_or(out.bounds);
    let along = match params.axis {
        DeformAxis::X => 0_usize,
        DeformAxis::Y => 1_usize,
        DeformAxis::Z => 2_usize,
    };
    let min_a = f64::from(bounds.min.to_array()[along]);
    let max_a = f64::from(bounds.max.to_array()[along]);
    let size = max_a - min_a;
    if !size.is_finite() || size <= 1e-6 {
        return mesh.clone();
    }
    let pivot = 0.5 * (min_a + max_a) + finite_or(f64::from(params.offset), 0.0);

    let prepared_field = params.field.as_ref().map(|f| {
        if let Some(sb) = shared_bounds {
            prepare_field_for_bounds(f, sb)
        } else {
            prepare_field_from_vertices(f, &out.vertices, None)
        }
    });

    let (first, second) = TWIST_PLANES[along];
    let angle = f64::from(params.angle);

    for v in &mut out.vertices {
        let p = v.position;
        let w = prepared_field
            .as_ref()
            .map_or(1.0, |pf| evaluate_field(Vec3::from_array(p), pf));
        let theta = angle * ((f64::from(p[along]) - pivot) / size) * w;
        let (sin_t, cos_t) = theta.sin_cos();
        let fv = f64::from(p[first]);
        let sv = f64::from(p[second]);
        let mut next = p;
        next[first] = (fv * cos_t - sv * sin_t) as f32;
        next[second] = (fv * sin_t + sv * cos_t) as f32;
        v.position = next;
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

/// Effector `Twist` (backwards-compatible signature): twists vertices linearly by `angle` radians
/// around `axis` over `bounds`.
#[must_use]
pub fn apply_twist(mesh: &MeshData, angle: f32, axis: DeformAxis, bounds: Aabb3) -> MeshData {
    let params = TwistParams {
        angle,
        axis,
        offset: 0.0,
        subdivision: 1,
        field: None,
    };
    apply_twist_with_params(mesh, &params, Some(bounds), None)
}

pub(crate) fn sinc_series(theta: f64) -> f64 {
    if theta.abs() < SERIES_LIMIT {
        1.0 - (theta * theta) / 6.0
    } else {
        theta.sin() / theta
    }
}

pub(crate) fn one_minus_cos_over_series(theta: f64) -> f64 {
    if theta.abs() < SERIES_LIMIT {
        theta * 0.5
    } else {
        (1.0 - theta.cos()) / theta
    }
}

/// Full Zoidium `Warp` effector parameters (`effector-core.js:253-274`).
#[derive(Clone, Debug, PartialEq)]
pub struct WarpParams {
    /// Bend strength across X extent in **radians**.
    pub strength: f32,
    /// Bend destination axis (`IntoY` for `axis = 0`, `IntoZ` for `axis = 1`).
    pub axis: WarpAxis,
    /// Pivot offset along X.
    pub offset: f32,
    /// Subdivision triangles per source triangle (`1, 4, 16, 64, 256`).
    pub subdivision: u32,
    pub field: Option<EffectorField>,
}

impl Default for WarpParams {
    fn default() -> Self {
        Self {
            strength: 0.0,
            axis: WarpAxis::IntoY,
            offset: 0.0,
            subdivision: 1,
            field: None,
        }
    }
}

/// Exact Zoidium `warpPositions` (`effector-core.js:253-274`):
/// always bends along X (`alongAxis = 0`) into `+Y` (`WarpAxis::IntoY`) or `+Z` (`WarpAxis::IntoZ`)
/// using `x' = pivot + s * sinc(theta)` and `bend' = bend + s * (1 - cos(theta)) / theta`.
#[must_use]
pub fn apply_warp_with_params(
    mesh: &MeshData,
    params: &WarpParams,
    shared_bounds: Option<Aabb3>,
    deformer_frame: Option<&DeformerFrame>,
) -> MeshData {
    if mesh.vertices.is_empty() || !params.strength.is_finite() || params.strength.abs() <= 1e-8 {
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

    let bounds = shared_bounds.unwrap_or(out.bounds);
    let along_axis = 0_usize;
    let bend_axis = match params.axis {
        WarpAxis::IntoY => 1_usize,
        WarpAxis::IntoZ => 2_usize,
    };

    let min_x = f64::from(bounds.min.x);
    let max_x = f64::from(bounds.max.x);
    let size = max_x - min_x;
    if !size.is_finite() || size <= 1e-6 {
        return mesh.clone();
    }
    let pivot = 0.5 * (min_x + max_x) + finite_or(f64::from(params.offset), 0.0);
    let raw_strength = f64::from(params.strength);
    let abs_strength = raw_strength.abs();
    // Preserve exact Zoidium sinc / (1-cos)/theta formula for |strength| <= PI.
    // For |strength| > PI (e.g., strength = 5..20), clamp the horizontal contraction arc
    // half-angle at +-PI/2 so the mesh never folds back onto x = pivot (1px vertical needle
    // collapse) while smoothly continuing the bend displacement along `bend_axis`.
    let (arc_strength, bend_boost) = if abs_strength <= PI {
        (raw_strength, 1.0)
    } else {
        (raw_strength.signum() * PI, 1.0 + 0.18 * (abs_strength - PI))
    };
    let curvature = arc_strength / size;

    let prepared_field = params.field.as_ref().map(|f| {
        if let Some(sb) = shared_bounds {
            prepare_field_for_bounds(f, sb)
        } else {
            prepare_field_from_vertices(f, &out.vertices, None)
        }
    });

    for v in &mut out.vertices {
        let p = v.position;
        let weight = prepared_field
            .as_ref()
            .map_or(1.0, |pf| evaluate_field(Vec3::from_array(p), pf));
        let effective = curvature * weight;
        if effective.abs() <= 1e-12 {
            continue;
        }
        let along = f64::from(p[along_axis]) - pivot;
        let theta = effective * along;
        let mut next = p;
        next[along_axis] = (pivot + along * sinc_series(theta)) as f32;
        next[bend_axis] = (f64::from(p[bend_axis])
            + along * one_minus_cos_over_series(theta) * bend_boost)
            as f32;
        v.position = next;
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

/// Effector `Warp` (backwards-compatible signature): uses Zoidium's exact `warpPositions` formula
/// (bends along X into `+Y` for `DeformAxis::X | DeformAxis::Y` and into `+Z` for `DeformAxis::Z`;
/// `_bulge` is retained solely for caller signature compatibility).
#[must_use]
pub fn apply_warp(mesh: &MeshData, bend: f32, _bulge: f32, axis: DeformAxis) -> MeshData {
    let params = WarpParams {
        strength: bend,
        axis: match axis {
            DeformAxis::Z => WarpAxis::IntoZ,
            DeformAxis::X | DeformAxis::Y => WarpAxis::IntoY,
        },
        offset: 0.0,
        subdivision: 1,
        field: None,
    };
    apply_warp_with_params(mesh, &params, None, None)
}
