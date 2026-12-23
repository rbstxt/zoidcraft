use super::*;

/// Computes parallel-transport (Bishop) frames `(tangents, normals, binormals)` along a 3D path
/// without Frenet inflection flips.
pub(crate) fn compute_parallel_transport_frames(
    centerline: &[Vec3],
    closed_loop: bool,
) -> (Vec<Vec3>, Vec<Vec3>, Vec<Vec3>) {
    let count = centerline.len();
    let mut diffs = Vec::with_capacity(count.saturating_sub(1));
    for i in 0..count.saturating_sub(1) {
        let d = centerline[i + 1] - centerline[i];
        diffs.push(if d.length_squared() > 1e-12 {
            d.normalize()
        } else {
            Vec3::ZERO
        });
    }

    let mut tangents = Vec::with_capacity(count);
    for i in 0..count {
        let t = if i == 0 {
            if !diffs.is_empty() && diffs[0].length_squared() > 1e-12 {
                diffs[0]
            } else {
                Vec3::X
            }
        } else if i == count - 1 {
            if diffs[i - 1].length_squared() > 1e-12 {
                diffs[i - 1]
            } else {
                tangents[i - 1]
            }
        } else {
            let sum = diffs[i - 1] + diffs[i];
            if sum.length_squared() > 1e-12 {
                sum.normalize()
            } else if diffs[i].length_squared() > 1e-12 {
                diffs[i]
            } else if diffs[i - 1].length_squared() > 1e-12 {
                diffs[i - 1]
            } else {
                tangents[i - 1]
            }
        };
        tangents.push(t);
    }

    if closed_loop && count >= 3 {
        let avg = tangents[0] + tangents[count - 1];
        if avg.length_squared() > 1e-12 {
            let unit = avg.normalize();
            tangents[0] = unit;
            tangents[count - 1] = unit;
        }
    }

    let mut normals = Vec::with_capacity(count);
    let mut binormals = Vec::with_capacity(count);

    let t0 = tangents[0];
    let reference = if t0.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let mut prev_n = t0.cross(reference).normalize_or_zero();
    if prev_n.length_squared() < 1e-12 {
        prev_n = Vec3::X;
    }
    normals.push(prev_n);
    binormals.push(t0.cross(prev_n).normalize_or_zero());

    for i in 1..count {
        let prev_t = tangents[i - 1];
        let curr_t = tangents[i];
        let rot_axis = prev_t.cross(curr_t);
        let rotated = if rot_axis.length_squared() > 1e-10 {
            let axis = rot_axis.normalize();
            let angle = prev_t.dot(curr_t).clamp(-1.0, 1.0).acos();
            Mat4::from_axis_angle(axis, angle)
                .transform_vector3(prev_n)
                .normalize_or_zero()
        } else {
            prev_n
        };
        let ortho = rotated - curr_t * rotated.dot(curr_t);
        let n = if ortho.length_squared() > 1e-12 {
            ortho.normalize()
        } else {
            prev_n
        };
        let b = curr_t.cross(n).normalize_or_zero();
        normals.push(n);
        binormals.push(b);
        prev_n = n;
    }

    // Distribute closing twist evenly around a full closed loop so the seam matches smoothly.
    if closed_loop && count >= 3 {
        let n_start = normals[0];
        let n_end = normals[count - 1];
        let b_start = binormals[0];
        let twist = n_end.dot(b_start).atan2(n_end.dot(n_start));
        if twist.abs() > 1e-5 {
            let denom = (count - 1) as f32;
            for i in 0..count {
                let frac = i as f32 / denom;
                let angle = -twist * frac;
                let (s, c) = angle.sin_cos();
                let n = (normals[i] * c + binormals[i] * s).normalize_or_zero();
                let b = tangents[i].cross(n).normalize_or_zero();
                normals[i] = n;
                binormals[i] = b;
            }
        }
    }

    (tangents, normals, binormals)
}

/// Sweeps a circular tube along `centerline` with per-ring `radii`, parallel-transport frames,
/// and optional flat or hemispherical end caps.
pub(crate) fn sweep_tube_mesh(
    centerline: &[Vec3],
    radii: &[f32],
    radial_segments: u32,
    closed_loop: bool,
    caps: SplineCaps,
    cap_style: u32,
    smooth: bool,
) -> MeshData {
    let ring_count = centerline.len();
    if ring_count < 2 || radii.len() != ring_count {
        return MeshData::empty();
    }

    let r_segs = radial_segments.max(3);
    let stride = r_segs + 1;
    let (tangents, normals, binormals) = compute_parallel_transport_frames(centerline, closed_loop);

    let radial_sc: Vec<(f32, f32, f32)> = (0..=r_segs)
        .map(|j| {
            let v = j as f32 / r_segs as f32;
            let (sin_t, cos_t) = (v * TAU).sin_cos();
            (v, sin_t, cos_t)
        })
        .collect();

    let mut vertices = Vec::with_capacity(ring_count * stride as usize);
    let mut indices = Vec::with_capacity((ring_count - 1) * r_segs as usize * 6);

    let denom_u = (ring_count - 1) as f32;
    for i in 0..ring_count {
        let u = i as f32 / denom_u;
        let center = centerline[i];
        let r = radii[i].max(1e-4);
        let n_vec = normals[i];
        let b_vec = binormals[i];
        for &(v, sin_t, cos_t) in &radial_sc {
            let radial = (cos_t * n_vec + sin_t * b_vec).normalize_or_zero();
            let pos = center + radial * r;
            vertices.push(Vertex3D::new(pos.to_array(), radial.to_array(), [u, v], 0));
        }
    }

    for i in 0..(ring_count as u32 - 1) {
        let r0 = i * stride;
        let r1 = (i + 1) * stride;
        for j in 0..r_segs {
            let a = r0 + j;
            let b = r0 + j + 1;
            let c = r1 + j + 1;
            let d = r1 + j;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }

    let tube_vert_end = vertices.len();
    let tube_idx_end = indices.len();

    // Compute smooth area-weighted normals for the swept tube wall (stitching the UV seam
    // j = 0 <-> j = r_segs) so tapered splines with `thickness_stops` have accurate tilted normals.
    let mut accum = vec![Vec3::ZERO; tube_vert_end];
    for tri in indices[..tube_idx_end].as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let p0 = Vec3::from_array(vertices[i0].position);
        let p1 = Vec3::from_array(vertices[i1].position);
        let p2 = Vec3::from_array(vertices[i2].position);
        let wn = (p1 - p0).cross(p2 - p0);
        accum[i0] += wn;
        accum[i1] += wn;
        accum[i2] += wn;
    }
    for i in 0..ring_count {
        let first = i * stride as usize;
        let last = first + r_segs as usize;
        let combined = accum[first] + accum[last];
        accum[first] = combined;
        accum[last] = combined;
    }
    if closed_loop && ring_count >= 2 {
        let last_ring = (ring_count - 1) * stride as usize;
        for j in 0..stride as usize {
            let combined = accum[j] + accum[last_ring + j];
            accum[j] = combined;
            accum[last_ring + j] = combined;
        }
    }
    for (v, n_vec) in vertices[..tube_vert_end].iter_mut().zip(accum) {
        if n_vec.length_squared() > 1e-12 {
            v.normal = n_vec.normalize().to_array();
        }
    }

    let cap_start = matches!(caps, SplineCaps::Both | SplineCaps::Start) && !closed_loop;
    let cap_end = matches!(caps, SplineCaps::Both | SplineCaps::End) && !closed_loop;
    if cap_start || cap_end {
        let add_flat_cap = |vertices: &mut Vec<Vertex3D>,
                            indices: &mut Vec<u32>,
                            ring_idx: usize,
                            is_end: bool| {
            let center = centerline[ring_idx];
            let r = radii[ring_idx].max(1e-4);
            let n_vec = normals[ring_idx];
            let b_vec = binormals[ring_idx];
            let cap_n = if is_end {
                tangents[ring_idx]
            } else {
                -tangents[ring_idx]
            };
            let n_arr = cap_n.to_array();
            let c_idx = vertices.len() as u32;
            vertices.push(Vertex3D::new(center.to_array(), n_arr, [0.5, 0.5], 0));
            let ring_start = vertices.len() as u32;
            for &(_, sin_t, cos_t) in &radial_sc {
                let radial = (cos_t * n_vec + sin_t * b_vec).normalize_or_zero();
                let pos = center + radial * r;
                vertices.push(Vertex3D::new(
                    pos.to_array(),
                    n_arr,
                    [0.5 + 0.5 * cos_t, 0.5 + 0.5 * sin_t],
                    0,
                ));
            }
            for j in 0..r_segs {
                let r0 = ring_start + j;
                let r1 = ring_start + j + 1;
                if is_end {
                    indices.extend_from_slice(&[c_idx, r0, r1]);
                } else {
                    indices.extend_from_slice(&[c_idx, r1, r0]);
                }
            }
        };

        let add_round_cap = |vertices: &mut Vec<Vertex3D>,
                             indices: &mut Vec<u32>,
                             ring_idx: usize,
                             direction: f32| {
            let base_center = centerline[ring_idx];
            let cap_r = radii[ring_idx].max(1e-4);
            let t_vec = tangents[ring_idx];
            let n_vec = normals[ring_idx];
            let b_vec = binormals[ring_idx];
            let steps: u32 = 6;

            // Emit ring 0 (base) through ring `steps - 1`, then apex pole.
            let cap_base = vertices.len() as u32;
            for step in 0..steps {
                let alpha = FRAC_PI_2 * (step as f32 / steps as f32);
                let (sin_a, cos_a) = alpha.sin_cos();
                let ring_r = cap_r * cos_a;
                let offset = cap_r * sin_a * direction;
                let ring_center = base_center + t_vec * offset;
                let u_coord = if direction < 0.0 { 0.0 } else { 1.0 };
                for &(v_coord, sin_t, cos_t) in &radial_sc {
                    let radial = (cos_t * n_vec + sin_t * b_vec).normalize_or_zero();
                    let pos = ring_center + radial * ring_r;
                    let normal = (radial * cos_a + t_vec * (sin_a * direction)).normalize_or_zero();
                    vertices.push(Vertex3D::new(
                        pos.to_array(),
                        normal.to_array(),
                        [u_coord, v_coord],
                        0,
                    ));
                }
            }

            for step in 0..(steps - 1) {
                let prev = cap_base + step * stride;
                let curr = cap_base + (step + 1) * stride;
                for j in 0..r_segs {
                    if direction < 0.0 {
                        let a = prev + j;
                        let b = curr + j;
                        let c = curr + j + 1;
                        let d = prev + j + 1;
                        indices.extend_from_slice(&[a, b, c, a, c, d]);
                    } else {
                        let a = prev + j;
                        let b = prev + j + 1;
                        let c = curr + j + 1;
                        let d = curr + j;
                        indices.extend_from_slice(&[a, b, c, a, c, d]);
                    }
                }
            }

            let pole_idx = vertices.len() as u32;
            let pole_pos = base_center + t_vec * (cap_r * direction);
            let pole_n = (t_vec * direction).normalize_or_zero();
            vertices.push(Vertex3D::new(
                pole_pos.to_array(),
                pole_n.to_array(),
                [0.5, 0.5],
                0,
            ));
            let last_ring = cap_base + (steps - 1) * stride;
            for j in 0..r_segs {
                let r0 = last_ring + j;
                let r1 = last_ring + j + 1;
                if direction < 0.0 {
                    indices.extend_from_slice(&[pole_idx, r1, r0]);
                } else {
                    indices.extend_from_slice(&[pole_idx, r0, r1]);
                }
            }
        };

        if cap_style != 0 {
            if cap_start {
                add_round_cap(&mut vertices, &mut indices, 0, -1.0);
            }
            if cap_end {
                add_round_cap(&mut vertices, &mut indices, ring_count - 1, 1.0);
            }
        } else {
            if cap_start {
                add_flat_cap(&mut vertices, &mut indices, 0, false);
            }
            if cap_end {
                add_flat_cap(&mut vertices, &mut indices, ring_count - 1, true);
            }
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    if !smooth {
        apply_flat_normals(&mut mesh);
    }
    mesh
}

/// Geometry+ `Helix` (`zoidium:geometry-plus/helix`): helical tube centered around Y.
#[must_use]
pub fn build_helix(
    radius: f32,
    height: f32,
    turns: f32,
    tube_radius: f32,
    path_segments: u32,
    radial_segments: u32,
    smooth: bool,
) -> MeshData {
    let r = radius.max(0.1);
    let h = height.max(0.1);
    let turns = turns.max(0.25);
    let tr = tube_radius.max(0.01);
    let p_segs = path_segments.max(8) as usize;
    let r_segs = radial_segments.max(3);

    let mut centerline = Vec::with_capacity(p_segs + 1);
    let mut radii = Vec::with_capacity(p_segs + 1);
    for k in 0..=p_segs {
        let t = k as f32 / p_segs as f32;
        let angle = TAU * turns * t;
        centerline.push(Vec3::new(r * angle.cos(), h * (t - 0.5), r * angle.sin()));
        radii.push(tr);
    }

    sweep_tube_mesh(
        &centerline,
        &radii,
        r_segs,
        false,
        SplineCaps::None,
        0,
        smooth,
    )
}

pub(crate) fn sample_linear_spline(points: &[Vec3], amount: f32, closed: bool) -> Vec3 {
    let count = points.len();
    let spans = if closed { count } else { count - 1 };
    let scaled = amount.clamp(0.0, 1.0) * spans as f32;
    let index = (scaled.floor() as usize).min(spans - 1);
    let t = scaled - index as f32;
    let a = points[index % count];
    let b = points[(index + 1) % count];
    a.lerp(b, t)
}

pub(crate) fn sample_hermite_span(
    p0: Vec3,
    p1: Vec3,
    p2: Vec3,
    p3: Vec3,
    t: f32,
    tension: f32,
) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h10 = t3 - 2.0 * t2 + t;
    let h01 = -2.0 * t3 + 3.0 * t2;
    let h11 = t3 - t2;
    let m1 = (p2 - p0) * (tension * 0.5);
    let m2 = (p3 - p1) * (tension * 0.5);
    p1 * h00 + m1 * h10 + p2 * h01 + m2 * h11
}

pub(crate) fn sample_catmull_rom_spline(
    points: &[Vec3],
    amount: f32,
    closed: bool,
    tension: f32,
) -> Vec3 {
    let count = points.len();
    let spans = if closed { count } else { count - 1 };
    let scaled = amount.clamp(0.0, 1.0) * spans as f32;
    let index = (scaled.floor() as usize).min(spans - 1);
    let t = scaled - index as f32;
    let p1 = points[index % count];
    let p2 = points[(index + 1) % count];
    let p0 = if closed {
        points[(index + count - 1) % count]
    } else {
        points[index.saturating_sub(1)]
    };
    let p3 = if closed {
        points[(index + 2) % count]
    } else {
        points[(index + 2).min(count - 1)]
    };
    sample_hermite_span(p0, p1, p2, p3, t, tension)
}

pub(crate) fn compute_akima_tangents(points: &[Vec3], closed: bool) -> Vec<Vec3> {
    let count = points.len();
    let mut tangents = vec![Vec3::ZERO; count];
    if closed {
        let mut slopes = Vec::with_capacity(count);
        for k in 0..count {
            slopes.push(points[(k + 1) % count] - points[k]);
        }
        for k in 0..count {
            let s0 = slopes[(k + count - 2) % count];
            let s1 = slopes[(k + count - 1) % count];
            let s2 = slopes[k];
            let s3 = slopes[(k + 1) % count];
            let mut m = [0.0_f32; 3];
            for axis in 0..3 {
                let w1 = (s3[axis] - s2[axis]).abs();
                let w2 = (s1[axis] - s0[axis]).abs();
                m[axis] = if w1 + w2 < 1e-12 {
                    0.5 * (s1[axis] + s2[axis])
                } else {
                    (w1 * s1[axis] + w2 * s2[axis]) / (w1 + w2)
                };
            }
            tangents[k] = Vec3::from_array(m);
        }
    } else {
        let mut slopes = vec![Vec3::ZERO; count + 4];
        for k in 0..(count - 1) {
            slopes[k + 2] = points[k + 1] - points[k];
        }
        slopes[1] = 2.0 * slopes[2] - slopes[3];
        slopes[0] = 2.0 * slopes[1] - slopes[2];
        slopes[count + 1] = 2.0 * slopes[count] - slopes[count - 1];
        slopes[count + 2] = 2.0 * slopes[count + 1] - slopes[count];
        for k in 0..count {
            let s0 = slopes[k];
            let s1 = slopes[k + 1];
            let s2 = slopes[k + 2];
            let s3 = slopes[k + 3];
            let mut m = [0.0_f32; 3];
            for axis in 0..3 {
                let w1 = (s3[axis] - s2[axis]).abs();
                let w2 = (s1[axis] - s0[axis]).abs();
                m[axis] = if w1 + w2 < 1e-12 {
                    0.5 * (s1[axis] + s2[axis])
                } else {
                    (w1 * s1[axis] + w2 * s2[axis]) / (w1 + w2)
                };
            }
            tangents[k] = Vec3::from_array(m);
        }
    }
    tangents
}

pub(crate) fn sample_akima_spline_prepared(
    points: &[Vec3],
    tangents: &[Vec3],
    amount: f32,
    closed: bool,
) -> Vec3 {
    let count = points.len();
    let spans = if closed { count } else { count - 1 };
    let scaled = amount.clamp(0.0, 1.0) * spans as f32;
    let index = (scaled.floor() as usize).min(spans - 1);
    let t = scaled - index as f32;
    let t2 = t * t;
    let t3 = t2 * t;
    let next = (index + 1) % count;
    let y0 = points[index];
    let y1 = points[next];
    let m0 = tangents[index];
    let m1 = tangents[next];
    y0 * (2.0 * t3 - 3.0 * t2 + 1.0)
        + m0 * (t3 - 2.0 * t2 + t)
        + y1 * (-2.0 * t3 + 3.0 * t2)
        + m1 * (t3 - t2)
}

pub(crate) fn sample_bspline_spline(points: &[Vec3], amount: f32, closed: bool) -> Vec3 {
    let count = points.len();
    if closed {
        let spans = count;
        let scaled = amount.clamp(0.0, 1.0) * spans as f32;
        let index = (scaled.floor() as usize).min(spans - 1);
        let t = scaled - index as f32;
        let t2 = t * t;
        let t3 = t2 * t;
        let p0 = points[index % count];
        let p1 = points[(index + 1) % count];
        let p2 = points[(index + 2) % count];
        let p3 = points[(index + 3) % count];
        let omt = 1.0 - t;
        let b0 = omt * omt * omt;
        let b1 = 3.0 * t3 - 6.0 * t2 + 4.0;
        let b2 = -3.0 * t3 + 3.0 * t2 + 3.0 * t + 1.0;
        let b3 = t3;
        return (p0 * b0 + p1 * b1 + p2 * b2 + p3 * b3) / 6.0;
    }

    let degree = 3.min(count - 1);
    let spans = count - degree;
    let knot = |j: usize| -> f32 {
        if j <= degree {
            0.0
        } else if j >= count {
            spans as f32
        } else {
            (j - degree) as f32
        }
    };
    let mut t = amount.clamp(0.0, 1.0) * spans as f32;
    if t >= spans as f32 {
        t = spans as f32 - 1e-6;
    }
    let span = ((t.floor() as usize) + degree).min(count - 1);
    let mut d = [Vec3::ZERO; 4];
    for j in 0..=degree {
        d[j] = points[j + span - degree];
    }
    for r in 1..=degree {
        for j in (r..=degree).rev() {
            let i = j + span - degree;
            let denom = knot(j + 1 + span - r) - knot(i);
            let alpha = if denom > 1e-12 {
                (t - knot(i)) / denom
            } else {
                0.0
            };
            d[j] = d[j - 1] * (1.0 - alpha) + d[j] * alpha;
        }
    }
    d[degree]
}

pub(crate) fn prepare_thickness_stops(stops: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut sorted: Vec<(f32, f32)> = stops
        .iter()
        .map(|&(p, v)| (p.clamp(0.0, 1.0), v.max(0.0)))
        .collect();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    sorted
}

pub(crate) fn sample_sorted_thickness_stops(sorted: &[(f32, f32)], position: f32) -> f32 {
    if sorted.is_empty() {
        return 1.0;
    }
    let u = position.clamp(0.0, 1.0);
    if u <= sorted[0].0 {
        return sorted[0].1;
    }
    let last = sorted[sorted.len() - 1];
    if u >= last.0 {
        return last.1;
    }
    let idx = sorted.partition_point(|&(p, _)| p < u);
    if idx == 0 {
        return sorted[0].1;
    }
    let (p0, v0) = sorted[idx - 1];
    let (p1, v1) = sorted[idx];
    let span = p1 - p0;
    let frac = if span > 1e-6 { (u - p0) / span } else { 0.0 };
    v0 + (v1 - v0) * frac
}

/// Geometry+ spline end-cap selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplineCaps {
    None,
    Both,
    Start,
    End,
}

/// Coordinate space used by the spline thickness gradient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplineGradientSpace {
    Curve,
    Trimmed,
}

/// Geometry+ `Spline` (`zoidium:geometry-plus/spline`): swept variable-radius tube along a 3D
/// curve supporting Linear (`0`), Cubic/Catmull-Rom (`1`), Akima (`2`), and B-Spline (`3`)
/// interpolation, parallel-transport Frenet frames, and Flat (`0`) or Round/Hemispherical (`1`)
/// end caps.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn build_spline(
    points: &[[f32; 3]],
    interpolation: u32,
    closed: bool,
    start: f32,
    end: f32,
    thickness: f32,
    thickness_stops: &[(f32, f32)],
    gradient_space: SplineGradientSpace,
    tension: f32,
    path_segments: u32,
    radial_segments: u32,
    caps: SplineCaps,
    cap_style: u32,
    smooth: bool,
) -> MeshData {
    if points.len() < 2 {
        return MeshData::empty();
    }

    let mut s = start.clamp(0.0, 1.0);
    let mut e = end.clamp(0.0, 1.0);
    if e < s {
        std::mem::swap(&mut s, &mut e);
    }
    if e - s < 1e-4 {
        return MeshData::empty();
    }

    let pts: Vec<Vec3> = points.iter().map(|&p| Vec3::from_array(p)).collect();
    let tension = tension.clamp(0.0, 2.0);
    let base_radius = (thickness.max(0.0) * 0.5).max(1e-4);
    let p_segs = path_segments.max(1) as usize;
    let r_segs = radial_segments.max(3);

    let spans = if closed {
        pts.len()
    } else if interpolation == 3 && pts.len() >= 3 {
        pts.len() - 3.min(pts.len() - 1)
    } else {
        pts.len() - 1
    };
    let total_segments = (spans * p_segs).max(1);
    let sorted_stops = prepare_thickness_stops(thickness_stops);
    let linear_fallback = !closed && pts.len() == 2;
    let akima_tangents =
        (!linear_fallback && interpolation == 2).then(|| compute_akima_tangents(&pts, closed));

    let mut centerline = Vec::with_capacity(total_segments + 1);
    let mut radii = Vec::with_capacity(total_segments + 1);
    for k in 0..=total_segments {
        let amount = s + (e - s) * (k as f32 / total_segments as f32);
        let sample = if linear_fallback || interpolation == 0 {
            sample_linear_spline(&pts, amount, closed)
        } else if let Some(ref tangents) = akima_tangents {
            sample_akima_spline_prepared(&pts, tangents, amount, closed)
        } else if interpolation == 3 {
            sample_bspline_spline(&pts, amount, closed)
        } else {
            sample_catmull_rom_spline(&pts, amount, closed, tension)
        };
        centerline.push(sample);
        let gradient_position = match gradient_space {
            SplineGradientSpace::Curve => amount,
            SplineGradientSpace::Trimmed => (amount - s) / (e - s).max(1e-9),
        };
        let mult = sample_sorted_thickness_stops(&sorted_stops, gradient_position);
        radii.push((base_radius * mult).max(1e-4));
    }

    let full_closed_loop = closed && (e - s) >= 1.0 - 1e-4;
    sweep_tube_mesh(
        &centerline,
        &radii,
        r_segs,
        full_closed_loop,
        caps,
        cap_style,
        smooth,
    )
}
