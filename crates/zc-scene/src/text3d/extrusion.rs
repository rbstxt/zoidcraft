use super::*;

/// Extrudes and optionally bevels a set of closed 2D contours into a `MeshData`.
///
/// Front and back caps are tagged with `material_slot = 0`; extruded side walls and bevels
/// are tagged with `material_slot = 1`.
pub fn extrude_contours(
    raw_contours: &[Vec<Vec2>],
    params: &Text3DParams,
) -> Result<MeshData, Text3DError> {
    extrude_contours_with_options(raw_contours, params, &Text3DExtendedOptions::default())
}

/// Extrudes and optionally bevels closed 2D contours with extended Zoidium Text+ bevel options.
pub fn extrude_contours_with_options(
    raw_contours: &[Vec<Vec2>],
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
) -> Result<MeshData, Text3DError> {
    let cleaned = clean_and_orient_contours(raw_contours);
    let mut tessellator = FillTessellator::new();
    extrude_oriented_contours_with_options(&cleaned, params, options, true, &mut tessellator)
}

pub(super) fn build_loft_rings(
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
) -> (f32, f32, Vec<(f32, f32)>) {
    let thickness = params.thickness.max(0.0);
    let use_bevel =
        params.bevel_enabled && params.bevel_thickness > 1e-5 && params.bevel_size > 1e-5;
    let bevel_t = if use_bevel {
        params.bevel_thickness
    } else {
        0.0
    };
    let bevel_s = if use_bevel { params.bevel_size } else { 0.0 };
    let bevel_front = use_bevel && matches!(options.bevel_side, BevelSide::Both | BevelSide::Front);
    let bevel_back = use_bevel && matches!(options.bevel_side, BevelSide::Both | BevelSide::Back);
    let bevel_round = options.bevel_profile == BevelProfile::Round;
    let bevel_tension = options.bevel_tension.clamp(0.0, 1.0);
    // Smooth curve exponent in [0.5, 2.0] so bevel_tension = 1.0 stays smooth instead of
    // collapsing into a 90° staircase.
    let bevel_profile_pow = 2.0_f32.powf((bevel_tension - 0.5) * 2.0);

    let z_back = if bevel_back { -bevel_t } else { 0.0 };
    let z_front = if bevel_front {
        thickness + bevel_t
    } else {
        thickness
    };

    let mut rings: Vec<(f32, f32)> = Vec::with_capacity(if use_bevel {
        params.bevel_segments.max(1) as usize * 2 + 4
    } else {
        2
    });
    let push_ring = |rings: &mut Vec<(f32, f32)>, ring: (f32, f32)| {
        if let Some(&last) = rings.last()
            && (last.0 - ring.0).abs() < 1e-6
            && (last.1 - ring.1).abs() < 1e-6
        {
            return;
        }
        rings.push(ring);
    };

    if use_bevel {
        let steps = params.bevel_segments.max(1);
        let eval_bevel_step = |r: u32| -> (f32, f32) {
            let w_raw = r as f32 / steps as f32;
            let w = if bevel_round {
                w_raw.powf(bevel_profile_pow)
            } else {
                w_raw
            };
            let fa = if bevel_round {
                bevel_t * (w * FRAC_PI_2).cos()
            } else {
                bevel_t * (1.0 - w)
            };
            let u_out = if bevel_round {
                bevel_s * (w * FRAC_PI_2).sin()
            } else {
                bevel_s * w
            };
            (u_out, fa)
        };

        if bevel_back {
            for r in 0..steps {
                let (u_out, fa) = eval_bevel_step(r);
                push_ring(&mut rings, (u_out, -fa));
            }
        } else {
            push_ring(&mut rings, (0.0, 0.0));
        }

        push_ring(&mut rings, (bevel_s, 0.0));
        if thickness > 1e-6 {
            push_ring(&mut rings, (bevel_s, thickness));
        }

        if bevel_front {
            for r in (0..steps).rev() {
                let (u_out, fa) = eval_bevel_step(r);
                push_ring(&mut rings, (u_out, thickness + fa));
            }
        } else {
            push_ring(&mut rings, (0.0, thickness));
        }
    } else if thickness > 1e-6 {
        rings.push((0.0, 0.0));
        rings.push((0.0, thickness));
    }

    (z_back, z_front, rings)
}

pub(super) fn extrude_cached_glyph_runs(
    runs: &[(Arc<CachedGlyph3D>, Vec2)],
    scale: f32,
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
    apply_alignment: bool,
) -> MeshData {
    if runs.is_empty() {
        return MeshData::empty();
    }

    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut total_cap_verts = 0_usize;
    let mut total_cap_indices = 0_usize;
    let mut total_contour_pts = 0_usize;
    for (glyph, off) in runs {
        if glyph.contours.is_empty() {
            continue;
        }
        min_x = min_x.min(glyph.min_x * scale + off.x);
        max_x = max_x.max(glyph.max_x * scale + off.x);
        min_y = min_y.min(glyph.min_y * scale + off.y);
        max_y = max_y.max(glyph.max_y * scale + off.y);
        total_cap_verts += glyph.cap_vertices.len();
        total_cap_indices += glyph.cap_indices.len();
        total_contour_pts += glyph.contours.iter().map(Vec::len).sum::<usize>();
    }
    if !min_x.is_finite() {
        return MeshData::empty();
    }

    let (z_back, z_front, rings) = build_loft_rings(params, options);
    let height_scale = {
        let span_y = max_y - min_y;
        if span_y > 1e-6 { span_y } else { 1.0 }
    };
    let inv_height_scale = 1.0 / height_scale;
    let wall_ring_pairs = rings.len().saturating_sub(1);
    let mut vertices =
        Vec::with_capacity(total_cap_verts * 2 + total_contour_pts * wall_ring_pairs * 4);
    let mut indices =
        Vec::with_capacity(total_cap_indices * 2 + total_contour_pts * wall_ring_pairs * 6);

    let cap_uv = |x: f32, y: f32| -> [f32; 2] {
        match params.uv_mode {
            UvMode::Current => [
                (x - min_x) * inv_height_scale,
                (y - min_y) * inv_height_scale,
            ],
            UvMode::Legacy => [x, y],
        }
    };

    for (glyph, off) in runs {
        if glyph.cap_vertices.is_empty() || glyph.cap_indices.is_empty() {
            continue;
        }
        let front_base = vertices.len() as u32;
        for &[ux, uy] in &glyph.cap_vertices {
            let x = ux * scale + off.x;
            let y = uy * scale + off.y;
            vertices.push(Vertex3D::new(
                [x, y, z_front],
                [0.0, 0.0, 1.0],
                cap_uv(x, y),
                0,
            ));
        }
        let back_base = vertices.len() as u32;
        for &[ux, uy] in &glyph.cap_vertices {
            let x = ux * scale + off.x;
            let y = uy * scale + off.y;
            vertices.push(Vertex3D::new(
                [x, y, z_back],
                [0.0, 0.0, -1.0],
                cap_uv(x, y),
                0,
            ));
        }
        for tri in glyph.cap_indices.as_chunks::<3>().0 {
            indices.extend_from_slice(&[
                front_base + tri[0],
                front_base + tri[1],
                front_base + tri[2],
                back_base + tri[0],
                back_base + tri[2],
                back_base + tri[1],
            ]);
        }
    }

    if rings.len() >= 2 {
        let mut scratch_contour: Vec<Vec2> = Vec::with_capacity(64);
        for (glyph, off) in runs {
            for contour in &glyph.contours {
                scratch_contour.clear();
                scratch_contour.extend(contour.iter().map(|&p| p * scale + *off));
                emit_contour_walls(
                    &scratch_contour,
                    &rings,
                    z_back,
                    height_scale,
                    params.uv_mode,
                    &mut vertices,
                    &mut indices,
                );
            }
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    if apply_alignment {
        let offset = params
            .align
            .alignment_offset(mesh.bounds.min, mesh.bounds.max);
        mesh.translate(offset);
    }
    mesh
}

pub(super) fn extrude_oriented_contours_with_options(
    cleaned: &[Vec<Vec2>],
    params: &Text3DParams,
    options: &Text3DExtendedOptions,
    apply_alignment: bool,
    tessellator: &mut FillTessellator,
) -> Result<MeshData, Text3DError> {
    if cleaned.is_empty() {
        return Ok(MeshData::empty());
    }

    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for contour in cleaned {
        for &p in contour {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
    }

    let (z_back, z_front, rings) = build_loft_rings(params, options);
    let height_scale = {
        let span_y = max_y - min_y;
        if span_y > 1e-6 { span_y } else { 1.0 }
    };
    let inv_height_scale = 1.0 / height_scale;

    // Always tessellate caps from the clean, un-shifted glyph contours so narrow strokes
    // and inner holes (`A`, `B`, `G`, `&`, `8`, `R`, `O`) never self-intersect or drop cap holes.
    let (cap_verts, cap_indices) = tessellate_contours_ccw(cleaned, 0.01, tessellator)?;

    let wall_ring_pairs = rings.len().saturating_sub(1);
    let total_contour_pts: usize = cleaned.iter().map(Vec::len).sum();
    let mut vertices =
        Vec::with_capacity(cap_verts.len() * 2 + total_contour_pts * wall_ring_pairs * 4);
    let mut indices =
        Vec::with_capacity(cap_indices.len() * 2 + total_contour_pts * wall_ring_pairs * 6);

    let cap_uv = |x: f32, y: f32| -> [f32; 2] {
        match params.uv_mode {
            UvMode::Current => [
                (x - min_x) * inv_height_scale,
                (y - min_y) * inv_height_scale,
            ],
            UvMode::Legacy => [x, y],
        }
    };

    let front_base = vertices.len() as u32;
    for &[x, y] in &cap_verts {
        vertices.push(Vertex3D::new(
            [x, y, z_front],
            [0.0, 0.0, 1.0],
            cap_uv(x, y),
            0,
        ));
    }
    let back_base = vertices.len() as u32;
    for &[x, y] in &cap_verts {
        vertices.push(Vertex3D::new(
            [x, y, z_back],
            [0.0, 0.0, -1.0],
            cap_uv(x, y),
            0,
        ));
    }
    for tri in cap_indices.as_chunks::<3>().0 {
        indices.extend_from_slice(&[
            front_base + tri[0],
            front_base + tri[1],
            front_base + tri[2],
            back_base + tri[0],
            back_base + tri[2],
            back_base + tri[1],
        ]);
    }

    // Side walls & bevel strips (material_slot = 1)
    if rings.len() >= 2 {
        for contour in cleaned {
            emit_contour_walls(
                contour,
                &rings,
                z_back,
                height_scale,
                params.uv_mode,
                &mut vertices,
                &mut indices,
            );
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    if apply_alignment {
        let offset = params
            .align
            .alignment_offset(mesh.bounds.min, mesh.bounds.max);
        mesh.translate(offset);
    }
    Ok(mesh)
}

pub(super) fn emit_contour_walls(
    contour: &[Vec2],
    rings: &[(f32, f32)],
    z_min: f32,
    height_scale: f32,
    uv_mode: UvMode,
    vertices: &mut Vec<Vertex3D>,
    indices: &mut Vec<u32>,
) {
    let n = contour.len();
    if n < 3 {
        return;
    }

    // Outward 2D edge normals, edge lengths, and arc lengths.
    let mut edge_normals = Vec::with_capacity(n);
    let mut edge_lengths = Vec::with_capacity(n);
    let mut arc_lengths = Vec::with_capacity(n + 1);
    arc_lengths.push(0.0_f32);
    let mut acc = 0.0_f32;
    let mut c_min = Vec2::splat(f32::INFINITY);
    let mut c_max = Vec2::splat(f32::NEG_INFINITY);
    for i in 0..n {
        let a = contour[i];
        let b = contour[(i + 1) % n];
        c_min = c_min.min(a);
        c_max = c_max.max(a);
        let d = b - a;
        let len = d.length();
        acc += len;
        arc_lengths.push(acc);
        edge_lengths.push(len);
        let en = if len > 1e-8 {
            Vec2::new(d.y / len, -d.x / len)
        } else {
            Vec2::Y
        };
        edge_normals.push(en);
    }

    // Clamp hole-contour outset safely against narrow glyph counters (`A`, `B`, `O`, `R`, `8`, `&`)
    // so inward-moving hole bevels never invert or cross through the hole center.
    let max_ring_off = rings.iter().map(|r| r.0.abs()).fold(0.0_f32, f32::max);
    let contour_off_scale = if signed_area_2d(contour) < 0.0 && max_ring_off > 1e-6 {
        let c_span = (c_max.x - c_min.x).min(c_max.y - c_min.y).max(0.0);
        let safe_hole_off = c_span * 0.35;
        (safe_hole_off / max_ring_off).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let eff_max_off = max_ring_off * contour_off_scale;

    let mut miters = Vec::with_capacity(n);
    let mut smooth_n2d = Vec::with_capacity(n);
    let mut is_smooth = Vec::with_capacity(n);
    for i in 0..n {
        let prev_idx = (i + n - 1) % n;
        let prev_n = edge_normals[prev_idx];
        let next_n = edge_normals[i];
        let dot = prev_n.dot(next_n).clamp(-1.0, 1.0);
        let cross = prev_n.x * next_n.y - prev_n.y * next_n.x;
        let sum = prev_n + next_n;
        if sum.length_squared() > 1e-6 {
            let avg = sum.normalize();
            let cos_half = avg.dot(next_n).clamp(0.0, 1.0);
            // Clamp miter_limit <= 2.0 and smoothly damp acute tips (< 60°) so `A`/`V`/`W` never spike.
            let mut miter_scale = if cos_half > 0.5 {
                (1.0 / cos_half).min(2.0)
            } else {
                1.0 + (cos_half / 0.5) * 0.5
            };
            // On concave inner corners (`cross < 0`), bound the offset by local radius of curvature
            // so neighboring offset vertices never cross or form dark diagonal cracks.
            if cross < -1e-4 && eff_max_off > 1e-6 {
                let sin_half = (1.0 - cos_half * cos_half).max(0.0).sqrt();
                if sin_half > 1e-4 {
                    let min_edge = edge_lengths[prev_idx].min(edge_lengths[i]);
                    let safe_radius = 0.80 * min_edge / (2.0 * sin_half);
                    let max_scale = safe_radius / eff_max_off;
                    miter_scale = miter_scale.min(max_scale.max(0.0));
                }
            }
            miters.push(avg * miter_scale);
            smooth_n2d.push(avg);
            is_smooth.push(dot > 0.707);
        } else {
            // 180° hairpin vertex: keep bounded unit offset without spiking.
            let perp = Vec2::new(-next_n.y, next_n.x);
            miters.push(if eff_max_off > 1e-6 {
                perp * 0.25
            } else {
                next_n
            });
            smooth_n2d.push(next_n);
            is_smooth.push(false);
        }
    }

    let inv_height_scale = 1.0 / height_scale;
    let ring_pairs = rings.len().saturating_sub(1);
    vertices.reserve(ring_pairs * n * 4);
    indices.reserve(ring_pairs * n * 6);

    for ring_pair in rings.windows(2) {
        let (raw_off0, z0) = ring_pair[0];
        let (raw_off1, z1) = ring_pair[1];
        let off0 = raw_off0 * contour_off_scale;
        let off1 = raw_off1 * contour_off_scale;
        let doff = off1 - off0;
        let dz = z1 - z0;
        let prof_len = (doff * doff + dz * dz).sqrt();
        if prof_len <= 1e-7 {
            continue;
        }
        let prof_out = dz / prof_len;
        let prof_z = -doff / prof_len;
        let cur_v0 = (z0 - z_min) * inv_height_scale;
        let cur_v1 = (z1 - z_min) * inv_height_scale;

        for i in 0..n {
            let i_next = (i + 1) % n;
            let a = contour[i];
            let b = contour[i_next];
            let ma = miters[i];
            let mb = miters[i_next];

            let p00 = Vec3::new(a.x + ma.x * off0, a.y + ma.y * off0, z0);
            let p10 = Vec3::new(b.x + mb.x * off0, b.y + mb.y * off0, z0);
            let p11 = Vec3::new(b.x + mb.x * off1, b.y + mb.y * off1, z1);
            let p01 = Vec3::new(a.x + ma.x * off1, a.y + ma.y * off1, z1);

            let na2 = if is_smooth[i] {
                smooth_n2d[i]
            } else {
                edge_normals[i]
            };
            let nb2 = if is_smooth[i_next] {
                smooth_n2d[i_next]
            } else {
                edge_normals[i]
            };

            let na = Vec3::new(na2.x * prof_out, na2.y * prof_out, prof_z).normalize_or_zero();
            let nb = Vec3::new(nb2.x * prof_out, nb2.y * prof_out, prof_z).normalize_or_zero();
            let na_arr = if na.length_squared() > 1e-12 {
                na.to_array()
            } else {
                [edge_normals[i].x, edge_normals[i].y, 0.0]
            };
            let nb_arr = if nb.length_squared() > 1e-12 {
                nb.to_array()
            } else {
                [edge_normals[i].x, edge_normals[i].y, 0.0]
            };

            let (uv00, uv10, uv11, uv01) = match uv_mode {
                UvMode::Current => {
                    let u0 = arc_lengths[i] * inv_height_scale;
                    let u1 = arc_lengths[i + 1] * inv_height_scale;
                    ([u0, cur_v0], [u1, cur_v0], [u1, cur_v1], [u0, cur_v1])
                }
                UvMode::Legacy => {
                    let vertical = (p00.x - p10.x).abs() < (p00.y - p10.y).abs();
                    let u0 = if vertical { p00.y } else { p00.x };
                    let u1 = if vertical { p10.y } else { p10.x };
                    let v0 = 1.0 - z0;
                    let v1 = 1.0 - z1;
                    ([u0, v0], [u1, v0], [u1, v1], [u0, v1])
                }
            };

            let base = vertices.len() as u32;
            vertices.push(Vertex3D::new(p00.to_array(), na_arr, uv00, 1));
            vertices.push(Vertex3D::new(p10.to_array(), nb_arr, uv10, 1));
            vertices.push(Vertex3D::new(p11.to_array(), nb_arr, uv11, 1));
            vertices.push(Vertex3D::new(p01.to_array(), na_arr, uv01, 1));
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
}

pub(super) fn clean_contour_points_tol(
    raw: &[Vec2],
    dist_sq_eps: f32,
    area_eps: f32,
) -> Option<Vec<Vec2>> {
    let mut pts: Vec<Vec2> = Vec::with_capacity(raw.len());
    for &p in raw {
        if let Some(&last) = pts.last()
            && p.distance_squared(last) <= dist_sq_eps
        {
            continue;
        }
        pts.push(p);
    }
    while pts.len() >= 2 && pts[0].distance_squared(*pts.last().unwrap_or(&pts[0])) <= dist_sq_eps {
        pts.pop();
    }
    if pts.len() >= 3 && signed_area_2d(&pts).abs() > area_eps {
        Some(pts)
    } else {
        None
    }
}

/// Removes degenerate vertices/loops and normalizes winding: outer contours CCW, holes CW.
pub(super) fn clean_and_orient_contours(raw_contours: &[Vec<Vec2>]) -> Vec<Vec<Vec2>> {
    clean_and_orient_contours_tol(raw_contours, 1e-10, 1e-8)
}

pub(super) fn clean_and_orient_contours_tol(
    raw_contours: &[Vec<Vec2>],
    dist_sq_eps: f32,
    area_eps: f32,
) -> Vec<Vec<Vec2>> {
    let mut cleaned: Vec<Vec<Vec2>> = raw_contours
        .iter()
        .filter_map(|raw| clean_contour_points_tol(raw, dist_sq_eps, area_eps))
        .collect();

    let count = cleaned.len();
    if count == 0 {
        return cleaned;
    }
    if count == 1 {
        if signed_area_2d(&cleaned[0]) < 0.0 {
            cleaned[0].reverse();
        }
        return cleaned;
    }

    let areas: Vec<f32> = cleaned.iter().map(|c| signed_area_2d(c)).collect();
    let abs_areas: Vec<f32> = areas.iter().map(|a| a.abs()).collect();
    let aabbs: Vec<(Vec2, Vec2)> = cleaned
        .iter()
        .map(|c| {
            let mut min = Vec2::splat(f32::INFINITY);
            let mut max = Vec2::splat(f32::NEG_INFINITY);
            for &p in c {
                min = min.min(p);
                max = max.max(p);
            }
            (min, max)
        })
        .collect();
    let interior_pts: Vec<Vec2> = cleaned
        .iter()
        .map(|c| strictly_interior_point_2d(c))
        .collect();
    let mut depths = vec![0_usize; count];
    for i in 0..count {
        let pt = interior_pts[i];
        let (min_i, max_i) = aabbs[i];
        let mut depth = 0_usize;
        for (j, other) in cleaned.iter().enumerate() {
            if i != j && abs_areas[j] > abs_areas[i] {
                let (min_j, max_j) = aabbs[j];
                if pt.x < min_j.x
                    || pt.x > max_j.x
                    || pt.y < min_j.y
                    || pt.y > max_j.y
                    || max_i.x < min_j.x
                    || min_i.x > max_j.x
                    || max_i.y < min_j.y
                    || min_i.y > max_j.y
                {
                    continue;
                }
                if point_in_polygon_2d(pt, other) {
                    depth += 1;
                }
            }
        }
        depths[i] = depth;
    }

    for ((contour, area), depth) in cleaned.iter_mut().zip(areas).zip(depths) {
        let should_be_ccw = depth.is_multiple_of(2);
        if (should_be_ccw && area < 0.0) || (!should_be_ccw && area > 0.0) {
            contour.reverse();
        }
    }

    cleaned
}

pub(super) fn cross_2d(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

pub(super) fn point_in_oriented_tri_2d(p: Vec2, a: Vec2, b: Vec2, c: Vec2, sign: f32) -> bool {
    let c1 = cross_2d(a, b, p) * sign;
    let c2 = cross_2d(b, c, p) * sign;
    let c3 = cross_2d(c, a, p) * sign;
    c1 >= -1e-6 && c2 >= -1e-6 && c3 >= -1e-6
}

/// Computes a point guaranteed to lie strictly inside a simple 2D polygon by finding
/// a valid convex ear triangle and returning its centroid (with a best-ear and
/// convex-bisector fallback for thin/degenerate contours).
pub(super) fn strictly_interior_point_2d(poly: &[Vec2]) -> Vec2 {
    let n = poly.len();
    if n < 3 {
        return poly.first().copied().unwrap_or(Vec2::ZERO);
    }

    let area = signed_area_2d(poly);
    let sign = if area >= 0.0 { 1.0_f32 } else { -1.0_f32 };
    let good_ear_area2 = (area.abs() * 1e-3).max(1e-5);

    let mut best_ear: Option<(f32, Vec2)> = None;

    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        let a = poly[prev];
        let b = poly[i];
        let c = poly[next];
        let oriented_area2 = cross_2d(a, b, c) * sign;
        if oriented_area2 <= 1e-8 {
            continue;
        }

        let tri_min_x = a.x.min(b.x).min(c.x) - 1e-5;
        let tri_max_x = a.x.max(b.x).max(c.x) + 1e-5;
        let tri_min_y = a.y.min(b.y).min(c.y) - 1e-5;
        let tri_max_y = a.y.max(b.y).max(c.y) + 1e-5;

        let mut has_intruder = false;
        for (k, &p) in poly.iter().enumerate() {
            if k == prev || k == i || k == next {
                continue;
            }
            if p.x < tri_min_x || p.x > tri_max_x || p.y < tri_min_y || p.y > tri_max_y {
                continue;
            }
            if p.distance_squared(a) <= 1e-10
                || p.distance_squared(b) <= 1e-10
                || p.distance_squared(c) <= 1e-10
            {
                continue;
            }
            if point_in_oriented_tri_2d(p, a, b, c, sign) {
                has_intruder = true;
                break;
            }
        }

        if !has_intruder {
            let centroid = (a + b + c) / 3.0;
            if oriented_area2 >= good_ear_area2 {
                return centroid;
            }
            if best_ear.is_none_or(|(best_a, _)| oriented_area2 > best_a) {
                best_ear = Some((oriented_area2, centroid));
            }
        }
    }

    if let Some((_, pt)) = best_ear {
        return pt;
    }

    // Fallback for degenerate/self-intersecting contours with no valid ear:
    // locate the largest convex corner and return the midpoint to its closest intruder.
    let mut best_convex_fallback: Option<(f32, Vec2)> = None;
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        let a = poly[prev];
        let b = poly[i];
        let c = poly[next];
        let oriented_area2 = cross_2d(a, b, c) * sign;
        if oriented_area2 <= 1e-8 {
            continue;
        }
        let mut closest_intruder: Option<(f32, Vec2)> = None;
        for (k, &p) in poly.iter().enumerate() {
            if k == prev || k == i || k == next {
                continue;
            }
            if p.distance_squared(a) <= 1e-10
                || p.distance_squared(b) <= 1e-10
                || p.distance_squared(c) <= 1e-10
            {
                continue;
            }
            if point_in_oriented_tri_2d(p, a, b, c, sign) {
                let d2 = b.distance_squared(p);
                if closest_intruder.is_none_or(|(best_d2, _)| d2 < best_d2) {
                    closest_intruder = Some((d2, p));
                }
            }
        }
        if let Some((_, q)) = closest_intruder {
            let mid = (b + q) * 0.5;
            if best_convex_fallback.is_none_or(|(best_a, _)| oriented_area2 > best_a) {
                best_convex_fallback = Some((oriented_area2, mid));
            }
        }
    }
    if let Some((_, pt)) = best_convex_fallback {
        return pt;
    }

    let sum = poly.iter().copied().fold(Vec2::ZERO, |acc, p| acc + p);
    sum / n as f32
}

pub(super) fn signed_area_2d(pts: &[Vec2]) -> f32 {
    let n = pts.len();
    let mut sum = 0.0_f32;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        sum += a.x * b.y - b.x * a.y;
    }
    0.5 * sum
}
