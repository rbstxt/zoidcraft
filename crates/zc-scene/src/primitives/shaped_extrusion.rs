use super::*;

/// Splits shared vertices per triangle and assigns exact geometric flat normals.
pub fn apply_flat_normals(mesh: &mut MeshData) {
    mesh.compute_flat_normals();
}

/// Geometry+ `Tube` (`zoidium:geometry-plus/tube`): hollow cylinder along Y centered at origin.
#[must_use]
pub fn build_tube(
    outer_radius: f32,
    inner_radius: f32,
    height: f32,
    radial_segments: u32,
    end_caps: bool,
    smooth: bool,
) -> MeshData {
    let outer_r = outer_radius.max(1e-4);
    let inner_r = inner_radius.clamp(1e-5, (outer_r - 1e-5).max(1e-5));
    let h = height.max(1e-4);
    let half_h = h * 0.5;
    let segs = radial_segments.max(3);
    let stride = segs + 1;

    let mut vertices = Vec::with_capacity((stride * if end_caps { 8 } else { 4 }) as usize);
    let mut indices = Vec::with_capacity((segs * if end_caps { 24 } else { 12 }) as usize);

    let circle_sc: Vec<(f32, f32, f32)> = (0..=segs)
        .map(|i| {
            let u = i as f32 / segs as f32;
            let (sin_t, cos_t) = (u * TAU).sin_cos();
            (u, sin_t, cos_t)
        })
        .collect();

    // Outer wall (outward normal: +[sin, 0, cos])
    let outer_base = vertices.len() as u32;
    for row in 0..2_u32 {
        let v = row as f32;
        let y = if row == 0 { -half_h } else { half_h };
        for &(u, sin_t, cos_t) in &circle_sc {
            vertices.push(Vertex3D::new(
                [outer_r * sin_t, y, outer_r * cos_t],
                [sin_t, 0.0, cos_t],
                [u, v],
                0,
            ));
        }
    }
    for i in 0..segs {
        let b0 = outer_base + i;
        let b1 = outer_base + i + 1;
        let t0 = outer_base + stride + i;
        let t1 = outer_base + stride + i + 1;
        indices.extend_from_slice(&[b0, b1, t1, b0, t1, t0]);
    }

    // Inner wall (inward normal: -[sin, 0, cos])
    let inner_base = vertices.len() as u32;
    for row in 0..2_u32 {
        let v = row as f32;
        let y = if row == 0 { -half_h } else { half_h };
        for &(u, sin_t, cos_t) in &circle_sc {
            vertices.push(Vertex3D::new(
                [inner_r * sin_t, y, inner_r * cos_t],
                [-sin_t, 0.0, -cos_t],
                [1.0 - u, v],
                0,
            ));
        }
    }
    for i in 0..segs {
        let b0 = inner_base + i;
        let b1 = inner_base + i + 1;
        let t0 = inner_base + stride + i;
        let t1 = inner_base + stride + i + 1;
        indices.extend_from_slice(&[b0, t1, b1, b0, t0, t1]);
    }

    if end_caps {
        let ratio = (inner_r / outer_r).clamp(0.0, 1.0);

        // Top annular cap (+Y)
        let top_outer = vertices.len() as u32;
        for &(_, sin_t, cos_t) in &circle_sc {
            vertices.push(Vertex3D::new(
                [outer_r * sin_t, half_h, outer_r * cos_t],
                [0.0, 1.0, 0.0],
                [0.5 + 0.5 * sin_t, 0.5 + 0.5 * cos_t],
                0,
            ));
        }
        let top_inner = vertices.len() as u32;
        for &(_, sin_t, cos_t) in &circle_sc {
            vertices.push(Vertex3D::new(
                [inner_r * sin_t, half_h, inner_r * cos_t],
                [0.0, 1.0, 0.0],
                [0.5 + 0.5 * ratio * sin_t, 0.5 + 0.5 * ratio * cos_t],
                0,
            ));
        }
        for i in 0..segs {
            let ot0 = top_outer + i;
            let ot1 = top_outer + i + 1;
            let it0 = top_inner + i;
            let it1 = top_inner + i + 1;
            indices.extend_from_slice(&[ot0, ot1, it1, ot0, it1, it0]);
        }

        // Bottom annular cap (-Y)
        let bot_outer = vertices.len() as u32;
        for &(_, sin_t, cos_t) in &circle_sc {
            vertices.push(Vertex3D::new(
                [outer_r * sin_t, -half_h, outer_r * cos_t],
                [0.0, -1.0, 0.0],
                [0.5 + 0.5 * sin_t, 0.5 - 0.5 * cos_t],
                0,
            ));
        }
        let bot_inner = vertices.len() as u32;
        for &(_, sin_t, cos_t) in &circle_sc {
            vertices.push(Vertex3D::new(
                [inner_r * sin_t, -half_h, inner_r * cos_t],
                [0.0, -1.0, 0.0],
                [0.5 + 0.5 * ratio * sin_t, 0.5 - 0.5 * ratio * cos_t],
                0,
            ));
        }
        for i in 0..segs {
            let ob0 = bot_outer + i;
            let ob1 = bot_outer + i + 1;
            let ib0 = bot_inner + i;
            let ib1 = bot_inner + i + 1;
            indices.extend_from_slice(&[ob0, ib1, ob1, ob0, ib0, ib1]);
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    if !smooth {
        apply_flat_normals(&mut mesh);
    }
    mesh
}

/// Extrudes a closed CCW star-shaped 2D contour (around origin) along Z with optional front/back
/// bevels, outward CCW winding, clean UVs, and optional smooth or flat shading.
pub(crate) fn extrude_star_contour_z(
    contour: &[Vec2],
    depth: f32,
    bevel_size: f32,
    bevel_segments: u32,
    smooth: bool,
) -> MeshData {
    let n = contour.len();
    if n < 3 {
        return MeshData::empty();
    }

    let d = depth.max(1e-4);
    let half_z = d * 0.5;

    // Ensure CCW order and compute bounds + cumulative perimeter + minimum edge length.
    let mut signed_area = 0.0_f32;
    for i in 0..n {
        let a = contour[i];
        let b = contour[(i + 1) % n];
        signed_area += a.x * b.y - b.x * a.y;
    }
    let pts: Vec<Vec2> = if signed_area < 0.0 {
        contour.iter().rev().copied().collect()
    } else {
        contour.to_vec()
    };

    let mut min_xy = Vec2::splat(f32::INFINITY);
    let mut max_xy = Vec2::splat(f32::NEG_INFINITY);
    let mut min_edge = f32::INFINITY;
    let mut min_r = f32::INFINITY;
    let mut cum_u = Vec::with_capacity(n + 1);
    cum_u.push(0.0_f32);
    let mut total_perim = 0.0_f32;
    let mut edge_normals = Vec::with_capacity(n);

    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        min_xy = min_xy.min(a);
        max_xy = max_xy.max(a);
        min_r = min_r.min(a.length());
        let edge = b - a;
        let len = edge.length();
        total_perim += len;
        cum_u.push(total_perim);
        if len > 1e-6 {
            min_edge = min_edge.min(len);
            edge_normals.push(Vec2::new(edge.y / len, -edge.x / len));
        } else {
            edge_normals.push(a.normalize_or_zero());
        }
    }
    let inv_perim = if total_perim > 1e-6 {
        1.0 / total_perim
    } else {
        1.0
    };
    let span_xy = (max_xy - min_xy).max(Vec2::splat(1e-5));

    // Per-vertex outward miter offset (clamped for sharp/concave vertices so bevels never invert).
    let mut miters = Vec::with_capacity(n);
    for i in 0..n {
        let n_prev = edge_normals[(i + n - 1) % n];
        let n_curr = edge_normals[i];
        let bisector = n_prev + n_curr;
        let b_len = bisector.length();
        if b_len > 1e-5 {
            let dir = bisector / b_len;
            let denom = dir.dot(n_curr).max(0.4);
            let scale = (1.0 / denom).min(1.6);
            miters.push(dir * scale);
        } else {
            miters.push(n_curr);
        }
    }

    let max_bevel = (half_z * 0.98)
        .min((min_r * 0.45).max(0.0))
        .min((min_edge * 0.4).max(0.0));
    let bevel = bevel_size.max(0.0).min(max_bevel);
    let b_segs = if bevel > 1e-5 { bevel_segments } else { 0 };

    // Build profile rings (z, inset) from front cap (+half_z) to back cap (-half_z).
    let mut rings_spec: Vec<(f32, f32)> = Vec::new();
    if b_segs > 0 {
        let straight_half = (half_z - bevel).max(0.0);
        for k in 0..=b_segs {
            let a = FRAC_PI_2 * (k as f32 / b_segs as f32);
            let z = straight_half + bevel * a.cos();
            let inset = bevel * (1.0 - a.sin());
            rings_spec.push((z, inset));
        }
        // Only add separate back-start ring if straight_half > eps (avoid duplicate zero-height ring).
        let back_start = if straight_half > 1e-5 { 0 } else { 1 };
        for k in back_start..=b_segs {
            let a = FRAC_PI_2 * (k as f32 / b_segs as f32);
            let z = -straight_half - bevel * a.sin();
            let inset = bevel * (1.0 - a.cos());
            rings_spec.push((z, inset));
        }
    } else {
        rings_spec.push((half_z, 0.0));
        rings_spec.push((-half_z, 0.0));
    }

    let stride = (n + 1) as u32;
    let ring_count = rings_spec.len() as u32;
    let mut vertices: Vec<Vertex3D> = Vec::with_capacity(rings_spec.len() * (n + 1) + 2 * (n + 1));
    let mut indices: Vec<u32> = Vec::with_capacity(((ring_count - 1) as usize * n + n) * 6);

    // 1. Side + bevel strip rings.
    let strip_vert_start = vertices.len();

    for &(z, inset) in &rings_spec {
        let v_coord = (z + half_z) / d;
        for (j, &u_raw) in cum_u.iter().enumerate() {
            let idx = j % n;
            let p2 = pts[idx] - miters[idx] * inset;
            let u_coord = u_raw * inv_perim;
            let fallback_n = edge_normals[idx];
            vertices.push(Vertex3D::new(
                [p2.x, p2.y, z],
                [fallback_n.x, fallback_n.y, 0.0],
                [u_coord, v_coord],
                1,
            ));
        }
    }

    let strip_idx_start = indices.len();
    for r in 0..(ring_count - 1) {
        let r0 = r * stride;
        let r1 = (r + 1) * stride;
        for j in 0..(n as u32) {
            let a = r0 + j;
            let b = r1 + j;
            let c = r1 + j + 1;
            let d_idx = r0 + j + 1;
            indices.extend_from_slice(&[a, b, c, a, c, d_idx]);
        }
    }
    let strip_vert_end = vertices.len();

    // Compute smooth area-weighted normals for the strip (stitching seam j=0 <-> j=n).
    let strip_count = strip_vert_end - strip_vert_start;
    let mut accum = vec![Vec3::ZERO; strip_count];
    for tri in indices[strip_idx_start..].as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let p0 = Vec3::from_array(vertices[i0].position);
        let p1 = Vec3::from_array(vertices[i1].position);
        let p2 = Vec3::from_array(vertices[i2].position);
        let wn = (p1 - p0).cross(p2 - p0);
        accum[i0 - strip_vert_start] += wn;
        accum[i1 - strip_vert_start] += wn;
        accum[i2 - strip_vert_start] += wn;
    }
    for r in 0..ring_count as usize {
        let first = r * stride as usize;
        let last = first + n;
        let combined = accum[first] + accum[last];
        accum[first] = combined;
        accum[last] = combined;
    }
    for (v, n_vec) in vertices[strip_vert_start..strip_vert_end]
        .iter_mut()
        .zip(accum)
    {
        if n_vec.length_squared() > 1e-12 {
            v.normal = n_vec.normalize().to_array();
        }
    }

    // 2. Front cap (+Z) & Back cap (-Z) using inner cap contour.
    let cap_inset = rings_spec[0].1;
    let mut cap_pts = Vec::with_capacity(n);
    let mut cap_center = Vec2::ZERO;
    for i in 0..n {
        let p = pts[i] - miters[i] * cap_inset;
        cap_pts.push(p);
        cap_center += p;
    }
    cap_center /= n as f32;

    let add_cap = |vertices: &mut Vec<Vertex3D>, indices: &mut Vec<u32>, z: f32, is_front: bool| {
        let normal = [0.0, 0.0, if is_front { 1.0 } else { -1.0 }];
        let c_idx = vertices.len() as u32;
        let c_uv = [
            (cap_center.x - min_xy.x) / span_xy.x,
            (cap_center.y - min_xy.y) / span_xy.y,
        ];
        vertices.push(Vertex3D::new(
            [cap_center.x, cap_center.y, z],
            normal,
            c_uv,
            0,
        ));
        let ring_start = vertices.len() as u32;
        for &p in &cap_pts {
            let uv = [(p.x - min_xy.x) / span_xy.x, (p.y - min_xy.y) / span_xy.y];
            vertices.push(Vertex3D::new([p.x, p.y, z], normal, uv, 0));
        }
        for i in 0..n as u32 {
            let a = ring_start + i;
            let b = ring_start + ((i + 1) % n as u32);
            if is_front {
                indices.extend_from_slice(&[c_idx, a, b]);
            } else {
                indices.extend_from_slice(&[c_idx, b, a]);
            }
        }
    };

    add_cap(&mut vertices, &mut indices, half_z, true);
    add_cap(&mut vertices, &mut indices, -half_z, false);

    let mut mesh = MeshData::new(vertices, indices);
    mesh.center_at_origin();
    if !smooth {
        apply_flat_normals(&mut mesh);
    }
    mesh
}

/// Geometry+ `RoundedBox` (`zoidium:geometry-plus/rounded-box`) with independent XY corner radius,
/// corner segments, Z-edge bevel size, bevel segments, and smooth/flat shading toggle.
///
/// Generates exact analytical normals so flat face interiors have crisp planar normals
/// transitioning smoothly into XY corner fillets and Z bevels without cap-edge seams
/// or pillowy diagonal shading.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn build_rounded_box_ext(
    width: f32,
    height: f32,
    depth: f32,
    corner_radius: f32,
    corner_segments: u32,
    bevel_size: f32,
    bevel_segments: u32,
    smooth: bool,
) -> MeshData {
    let w = width.max(0.1);
    let h = height.max(0.1);
    let d = depth.max(0.1);
    let hw = w * 0.5;
    let hh = h * 0.5;
    let half_z = d * 0.5;
    let radius = corner_radius.max(0.0).min(hw).min(hh);
    let c_segs = corner_segments.max(1);

    let max_bevel = (half_z * 0.98).min(hw * 0.48).min(hh * 0.48);
    let bevel = bevel_size.max(0.0).min(max_bevel);
    let b_segs = if bevel > 1e-5 {
        bevel_segments.max(1)
    } else {
        0
    };

    // Build analytical profile rings: (z, inset, radial_normal_weight, z_normal).
    // At the cap boundaries (front k=0, back k=b_segs), normal is exactly (0, 0, +-1)
    // so the bevel blends seamlessly into the flat caps with zero "square sticker" seam.
    let mut rings_spec: Vec<(f32, f32, f32, f32)> = Vec::new();
    if b_segs > 0 {
        let straight_half = (half_z - bevel).max(0.0);
        for k in 0..=b_segs {
            let a = FRAC_PI_2 * (k as f32 / b_segs as f32);
            let (sin_a, cos_a) = a.sin_cos();
            let z = straight_half + bevel * cos_a;
            let inset = bevel * (1.0 - sin_a);
            rings_spec.push((z, inset, sin_a, cos_a));
        }
        let back_start = if straight_half > 1e-5 { 0 } else { 1 };
        for k in back_start..=b_segs {
            let a = FRAC_PI_2 * (k as f32 / b_segs as f32);
            let (sin_a, cos_a) = a.sin_cos();
            let z = -straight_half - bevel * sin_a;
            let inset = bevel * (1.0 - cos_a);
            rings_spec.push((z, inset, cos_a, -sin_a));
        }
    } else {
        rings_spec.push((half_z, 0.0, 1.0, 0.0));
        rings_spec.push((-half_z, 0.0, 1.0, 0.0));
    }

    let ring_count = rings_spec.len() as u32;
    let est_ring_verts = if radius <= 1e-5 {
        8
    } else {
        4 * (c_segs as usize + 1) + 1
    };
    let mut vertices: Vec<Vertex3D> =
        Vec::with_capacity(rings_spec.len() * est_ring_verts + 2 * (est_ring_verts + 1));
    let mut indices: Vec<u32> =
        Vec::with_capacity((ring_count as usize - 1) * est_ring_verts * 6 + est_ring_verts * 6);

    if radius <= 1e-5 {
        // Sharp 90-degree XY corners: emit 4 independent planar side strips so flat walls
        // never average normals across 90-degree creases (eliminating pillowy diagonals)
        // while each bevel strip curves smoothly from (0,0,+-1) cap normals into (nx,ny,0).
        struct SideStrip {
            s0: [f32; 2],
            s1: [f32; 2],
            side_n: Vec2,
            u0: f32,
            u1: f32,
        }
        let sides = [
            SideStrip {
                s0: [-1.0, -1.0],
                s1: [1.0, -1.0],
                side_n: Vec2::new(0.0, -1.0),
                u0: 0.0,
                u1: 0.25,
            },
            SideStrip {
                s0: [1.0, -1.0],
                s1: [1.0, 1.0],
                side_n: Vec2::new(1.0, 0.0),
                u0: 0.25,
                u1: 0.50,
            },
            SideStrip {
                s0: [1.0, 1.0],
                s1: [-1.0, 1.0],
                side_n: Vec2::new(0.0, 1.0),
                u0: 0.50,
                u1: 0.75,
            },
            SideStrip {
                s0: [-1.0, 1.0],
                s1: [-1.0, -1.0],
                side_n: Vec2::new(-1.0, 0.0),
                u0: 0.75,
                u1: 1.0,
            },
        ];

        for SideStrip {
            s0,
            s1,
            side_n,
            u0,
            u1,
        } in sides
        {
            let base = vertices.len() as u32;
            for &(z, inset, nr, nz) in &rings_spec {
                let ihw = (hw - inset).max(0.0);
                let ihh = (hh - inset).max(0.0);
                let n_vec = Vec3::new(side_n.x * nr, side_n.y * nr, nz).normalize_or_zero();
                let n_arr = if n_vec.length_squared() > 1e-12 {
                    n_vec.to_array()
                } else {
                    [side_n.x, side_n.y, 0.0]
                };
                let v_coord = (z + half_z) / d;
                vertices.push(Vertex3D::new(
                    [s0[0] * ihw, s0[1] * ihh, z],
                    n_arr,
                    [u0, v_coord],
                    1,
                ));
                vertices.push(Vertex3D::new(
                    [s1[0] * ihw, s1[1] * ihh, z],
                    n_arr,
                    [u1, v_coord],
                    1,
                ));
            }
            for r in 0..(ring_count - 1) {
                let r0 = base + r * 2;
                let r1 = base + (r + 1) * 2;
                indices.extend_from_slice(&[r0, r1, r1 + 1, r0, r1 + 1, r0 + 1]);
            }
        }

        // Front (+Z) and Back (-Z) flat rectangular caps matching the inner cap inset.
        let cap_inset = rings_spec[0].1;
        let chw = (hw - cap_inset).max(0.0);
        let chh = (hh - cap_inset).max(0.0);
        let cap_corners = [
            Vec2::new(-chw, -chh),
            Vec2::new(chw, -chh),
            Vec2::new(chw, chh),
            Vec2::new(-chw, chh),
        ];
        for (z, is_front) in [(half_z, true), (-half_z, false)] {
            let normal = [0.0, 0.0, if is_front { 1.0 } else { -1.0 }];
            let base = vertices.len() as u32;
            for p in cap_corners {
                let uv = [(p.x + hw) / w, (p.y + hh) / h];
                vertices.push(Vertex3D::new([p.x, p.y, z], normal, uv, 0));
            }
            if is_front {
                indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            } else {
                indices.extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);
            }
        }
    } else {
        // Rounded XY corners: 4 CCW quarter-circle arcs connected by 4 straight edges.
        // Arc endpoints carry exact cardinal normals ((0,-1), (1,0), (0,1), (-1,0)), so
        // straight faces stay strictly planar and blend C1-smoothly into corners and Z bevels.
        let corners_spec: [(f32, f32, f32, f32); 4] = [
            (1.0, -1.0, -FRAC_PI_2, 0.0),
            (1.0, 1.0, 0.0, FRAC_PI_2),
            (-1.0, 1.0, FRAC_PI_2, PI),
            (-1.0, -1.0, PI, PI + FRAC_PI_2),
        ];

        // Build per-sample parametric template around the closed CCW perimeter (4 * (c_segs + 1) + 1 seam).
        let mut ring_samples: Vec<(f32, f32, Vec2)> =
            Vec::with_capacity((4 * (c_segs + 1) + 1) as usize);
        for (sx, sy, a0, a1) in corners_spec {
            for k in 0..=c_segs {
                let t = k as f32 / c_segs as f32;
                let angle = a0 + (a1 - a0) * t;
                ring_samples.push((sx, sy, Vec2::new(angle.cos(), angle.sin())));
            }
        }
        // Close the loop explicitly at the seam (same as sample 0, u = 1.0).
        ring_samples.push(ring_samples[0]);

        let sample_point = |sx: f32, sy: f32, xy_n: Vec2, inset: f32| -> Vec2 {
            let eff_r = (radius - inset).max(0.0);
            let cx = sx * (hw - radius.max(inset)).max(0.0);
            let cy = sy * (hh - radius.max(inset)).max(0.0);
            Vec2::new(cx, cy) + xy_n * eff_r
        };

        // Compute normalized arc-length U along outer perimeter (inset = 0).
        let outer_pts: Vec<Vec2> = ring_samples
            .iter()
            .map(|&(sx, sy, xy_n)| sample_point(sx, sy, xy_n, 0.0))
            .collect();
        let mut cum_u = Vec::with_capacity(outer_pts.len());
        cum_u.push(0.0_f32);
        let mut perim = 0.0_f32;
        for pair in outer_pts.windows(2) {
            perim += pair[0].distance(pair[1]);
            cum_u.push(perim);
        }
        let inv_perim = if perim > 1e-6 { 1.0 / perim } else { 1.0 };

        let stride = ring_samples.len() as u32;
        let strip_base = vertices.len() as u32;
        for &(z, inset, nr, nz) in &rings_spec {
            let v_coord = (z + half_z) / d;
            for (j, &(sx, sy, xy_n)) in ring_samples.iter().enumerate() {
                let p2 = sample_point(sx, sy, xy_n, inset);
                let n_vec = Vec3::new(xy_n.x * nr, xy_n.y * nr, nz).normalize_or_zero();
                let n_arr = if n_vec.length_squared() > 1e-12 {
                    n_vec.to_array()
                } else {
                    [xy_n.x, xy_n.y, 0.0]
                };
                vertices.push(Vertex3D::new(
                    [p2.x, p2.y, z],
                    n_arr,
                    [cum_u[j] * inv_perim, v_coord],
                    1,
                ));
            }
        }
        for r in 0..(ring_count - 1) {
            let r0 = strip_base + r * stride;
            let r1 = strip_base + (r + 1) * stride;
            for j in 0..(stride - 1) {
                let a = r0 + j;
                let b = r1 + j;
                let c = r1 + j + 1;
                let d_idx = r0 + j + 1;
                indices.extend_from_slice(&[a, b, c, a, c, d_idx]);
            }
        }

        // Front (+Z) & Back (-Z) flat caps matching the inner bevel ring (inset = rings_spec[0].1).
        let cap_inset = rings_spec[0].1;
        let cap_ring: Vec<Vec2> = ring_samples[..ring_samples.len() - 1]
            .iter()
            .map(|&(sx, sy, xy_n)| sample_point(sx, sy, xy_n, cap_inset))
            .collect();
        let cap_n = cap_ring.len() as u32;
        for (z, is_front) in [(half_z, true), (-half_z, false)] {
            let normal = [0.0, 0.0, if is_front { 1.0 } else { -1.0 }];
            let c_idx = vertices.len() as u32;
            vertices.push(Vertex3D::new([0.0, 0.0, z], normal, [0.5, 0.5], 0));
            let ring_start = vertices.len() as u32;
            for &p in &cap_ring {
                let uv = [(p.x + hw) / w, (p.y + hh) / h];
                vertices.push(Vertex3D::new([p.x, p.y, z], normal, uv, 0));
            }
            for i in 0..cap_n {
                let a = ring_start + i;
                let b = ring_start + ((i + 1) % cap_n);
                if is_front {
                    indices.extend_from_slice(&[c_idx, a, b]);
                } else {
                    indices.extend_from_slice(&[c_idx, b, a]);
                }
            }
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    mesh.center_at_origin();
    if !smooth {
        apply_flat_normals(&mut mesh);
    }
    mesh
}

/// Geometry+ `Gear` (`zoidium:geometry-plus/gear`): extruded toothed gear with optional bevels.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn build_gear(
    teeth: u32,
    inner_radius: f32,
    outer_radius: f32,
    thickness: f32,
    tooth_width: f32,
    bevel_size: f32,
    bevel_segments: u32,
    smooth: bool,
) -> MeshData {
    let teeth = teeth.max(3);
    let outer_r = outer_radius.max(0.1);
    let inner_r = inner_radius.clamp(0.05, (outer_r - 0.05).max(0.05));
    let thick = thickness.max(0.05);
    let tw = tooth_width.clamp(0.05, 0.95);

    let step = TAU / teeth as f32;
    let tooth_half = step * tw * 0.5;
    let valley_half = (step * (1.0 - tw) * 0.25).min(step * 0.45);

    let point_at = |angle: f32, r: f32| Vec2::new(angle.cos() * r, angle.sin() * r);

    let mut contour = Vec::with_capacity((teeth * 4) as usize);
    for i in 0..teeth {
        let center = i as f32 * step;
        let p0 = point_at(center - step * 0.5 + valley_half * 0.15, inner_r);
        let p1 = point_at(center - tooth_half, outer_r);
        let p2 = point_at(center + tooth_half, outer_r);
        let p3 = point_at(center + step * 0.5 - valley_half * 0.15, inner_r);
        for p in [p0, p1, p2, p3] {
            if contour
                .last()
                .is_none_or(|prev: &Vec2| prev.distance_squared(p) > 1e-8)
            {
                contour.push(p);
            }
        }
    }
    while contour.len() > 3
        && contour[0].distance_squared(*contour.last().unwrap_or(&contour[0])) <= 1e-8
    {
        contour.pop();
    }

    let bevel = bevel_size
        .max(0.0)
        .min(thick * 0.5)
        .min((outer_r - inner_r) * 0.45);
    extrude_star_contour_z(&contour, thick, bevel, bevel_segments, smooth)
}
