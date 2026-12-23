use super::*;

/// Generates Voronoi sites matching Zoidium `effector-fracture.js:588-613`.
#[must_use]
pub fn generate_voronoi_sites(mesh: &MeshData, params: &VoronoiFractureParams) -> Vec<Vec3> {
    let cells = params.cells.clamp(1, 1000) as usize;
    let b_min = mesh.bounds.min;
    let b_max = mesh.bounds.max;
    let b_size = b_max - b_min;
    let seed = params.seed;

    let mut areas: Vec<f64> = Vec::new();
    let mut total_area = 0.0_f64;
    if params.distribution == FractureDistribution::Surface {
        let tri_count = mesh.indices.len() / 3;
        areas.reserve(tri_count);
        for tri in mesh.indices.as_chunks::<3>().0 {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if i0 < mesh.vertices.len() && i1 < mesh.vertices.len() && i2 < mesh.vertices.len() {
                let p0 = Vec3::from_array(mesh.vertices[i0].position);
                let p1 = Vec3::from_array(mesh.vertices[i1].position);
                let p2 = Vec3::from_array(mesh.vertices[i2].position);
                total_area += f64::from((p1 - p0).cross(p2 - p0).length()) * 0.5;
            }
            areas.push(total_area);
        }
    }

    let mut sites = Vec::with_capacity(cells);
    for cell in 0..cells {
        let ci = cell as i32;
        let mut unit = [
            effector_hash01(seed, ci, 0),
            effector_hash01(seed, ci, 1),
            effector_hash01(seed, ci, 2),
        ];

        if params.distribution == FractureDistribution::Surface
            && total_area > 0.0
            && !areas.is_empty()
        {
            let target = effector_hash01(seed, ci, 3) * total_area;
            let mut lo = 0_usize;
            let mut hi = areas.len() - 1;
            while lo < hi {
                let mid = (lo + hi) >> 1;
                if areas[mid] < target {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            let base = lo * 3;
            let i0 = mesh.indices[base] as usize;
            let i1 = mesh.indices[base + 1] as usize;
            let i2 = mesh.indices[base + 2] as usize;
            let u = unit[0].sqrt();
            let v = unit[1];
            let w0 = (1.0 - u) as f32;
            let w1 = (u * (1.0 - v)) as f32;
            let w2 = (u * v) as f32;
            let p0 = Vec3::from_array(mesh.vertices[i0].position);
            let p1 = Vec3::from_array(mesh.vertices[i1].position);
            let p2 = Vec3::from_array(mesh.vertices[i2].position);
            sites.push(p0 * w0 + p1 * w1 + p2 * w2);
            continue;
        }

        match params.distribution {
            FractureDistribution::Center => {
                for v in &mut unit {
                    let d = *v - 0.5;
                    let sign = if d > 0.0 {
                        1.0
                    } else if d < 0.0 {
                        -1.0
                    } else {
                        0.0
                    };
                    *v = 0.5 + sign * 0.5 * (2.0 * d.abs()).powi(2);
                }
            }
            FractureDistribution::Edges => {
                for v in &mut unit {
                    let d = *v - 0.5;
                    let sign = if d > 0.0 {
                        1.0
                    } else if d < 0.0 {
                        -1.0
                    } else {
                        0.0
                    };
                    *v = 0.5 + sign * 0.5 * (2.0 * d.abs()).sqrt();
                }
            }
            FractureDistribution::Uniform | FractureDistribution::Surface => {}
        }

        sites.push(Vec3::new(
            (f64::from(b_min.x) + f64::from(b_size.x) * unit[0]) as f32,
            (f64::from(b_min.y) + f64::from(b_size.y) * unit[1]) as f32,
            (f64::from(b_min.z) + f64::from(b_size.z) * unit[2]) as f32,
        ));
    }
    sites
}

/// Cached Voronoi fracture topology stage built once per `(source mesh, cells, seed, closed,
/// distribution, cell_scale)` matching Zoidium `effector-fracture.js:buildVoronoiFracture`.
///
/// Per-frame motion (`apply_voronoi_fragment_motion`) transforms this cached stage in O(vertices)
/// without rebuilding cells or clipping polygons.
#[derive(Clone, Debug)]
pub struct VoronoiFractureStage {
    pub rest_mesh: MeshData,
    /// Per-vertex piece index (`0..piece_count`).
    pub piece_ids: Vec<u32>,
    /// Per-piece rest centroid in mesh-local space.
    pub piece_centroids: Vec<Vec3>,
    /// Overall fracture center in mesh-local space.
    pub center: Vec3,
    pub seed: i32,
    pub cells: u32,
    pub closed: bool,
    /// Precomputed per-vertex random HSL piece colors (`voronoi_piece_color`).
    pub random_vertex_colors: Vec<[f32; 4]>,
}

/// Builds the cached Voronoi fracture topology stage for `mesh` (`effector-fracture.js:557-833`).
#[must_use]
pub fn build_voronoi_fracture_stage(
    mesh: &MeshData,
    params: &VoronoiFractureParams,
) -> VoronoiFractureStage {
    let cells = params.cells.clamp(1, 1000) as usize;
    let seed = params.seed;
    let rest_center = 0.5 * (mesh.bounds.min + mesh.bounds.max);
    if mesh.indices.len() < 3 || mesh.vertices.is_empty() {
        return VoronoiFractureStage {
            rest_mesh: MeshData::empty(),
            piece_ids: Vec::new(),
            piece_centroids: Vec::new(),
            center: rest_center,
            seed,
            cells: cells as u32,
            closed: params.closed,
            random_vertex_colors: Vec::new(),
        };
    }

    if cells == 1 {
        let c = voronoi_piece_color(seed, 0);
        let random_vertex_colors = vec![[c[0], c[1], c[2], 1.0]; mesh.vertices.len()];
        let piece_ids = vec![0u32; mesh.vertices.len()];
        return VoronoiFractureStage {
            rest_mesh: mesh.clone(),
            piece_ids,
            piece_centroids: vec![rest_center],
            center: rest_center,
            seed,
            cells: 1,
            closed: params.closed,
            random_vertex_colors,
        };
    }

    let sites = generate_voronoi_sites(mesh, params);
    let metric = [
        1.0 / (f64::from(params.cell_scale.x).abs() / 100.0)
            .max(0.0001)
            .powi(2),
        1.0 / (f64::from(params.cell_scale.y).abs() / 100.0)
            .max(0.0001)
            .powi(2),
        1.0 / (f64::from(params.cell_scale.z).abs() / 100.0)
            .max(0.0001)
            .powi(2),
    ];

    let mut source_tris: Vec<[ClipVert; 3]> = Vec::with_capacity(mesh.indices.len() / 3);
    let mut source_min = Vec3::splat(f32::INFINITY);
    let mut source_max = Vec3::splat(f32::NEG_INFINITY);
    for tri in mesh.indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 < mesh.vertices.len() && i1 < mesh.vertices.len() && i2 < mesh.vertices.len() {
            let v0 = ClipVert::from_vertex(mesh.vertices[i0]);
            let v1 = ClipVert::from_vertex(mesh.vertices[i1]);
            let v2 = ClipVert::from_vertex(mesh.vertices[i2]);
            source_min = source_min.min(v0.pos).min(v1.pos).min(v2.pos);
            source_max = source_max.max(v0.pos).max(v1.pos).max(v2.pos);
            source_tris.push([v0, v1, v2]);
        }
    }

    let extent_v = source_max - source_min;
    let max_extent = extent_v.x.max(extent_v.y).max(extent_v.z).max(1e-4);
    let plane_eps = (max_extent * 1e-6).clamp(1e-6, 1e-4);
    let weld_eps = (max_extent * 1e-5).clamp(1e-6, 5e-3);

    let max_metric_sqrt = metric[0].max(metric[1]).max(metric[2]).sqrt();
    let compute_break_threshold = |c_min: Vec3, c_max: Vec3, site: Vec3| -> f64 {
        let dx = f64::from((c_min.x - site.x).abs().max((c_max.x - site.x).abs()));
        let dy = f64::from((c_min.y - site.y).abs().max((c_max.y - site.y).abs()));
        let dz = f64::from((c_min.z - site.z).abs().max((c_max.z - site.z).abs()));
        let max_r_m = (dx * dx * metric[0] + dy * dy * metric[1] + dz * dz * metric[2]).sqrt();
        let r_safe = max_r_m + 1e-3 * max_metric_sqrt;
        4.0 * r_safe * r_safe * 1.0001
    };

    let mut out_verts: Vec<Vertex3D> = Vec::new();
    let mut out_indices: Vec<u32> = Vec::new();
    let mut out_piece_ids: Vec<u32> = Vec::new();
    let mut out_colors: Vec<[f32; 4]> = Vec::new();
    let mut piece_centroids: Vec<Vec3> = Vec::with_capacity(cells);

    let mut cap_scratch = CapScratch::new();
    let mut dists_scratch: Vec<f32> = Vec::with_capacity(16);
    let mut out_scratch: Vec<ClipVert> = Vec::with_capacity(16);
    let mut cut_segs: Vec<(Vec3, Vec3)> = Vec::new();
    let mut cur_pool =
        PolyPool::with_capacity(source_tris.len().min(1024) * 4, source_tris.len().min(1024));
    let mut next_pool =
        PolyPool::with_capacity(source_tris.len().min(1024) * 4, source_tris.len().min(1024));
    let mut neighbors: Vec<(usize, f64)> = Vec::with_capacity(sites.len());

    for (ci, &site_c) in sites.iter().enumerate() {
        if out_indices.len() / 3 >= MAX_VORONOI_OUTPUT_TRIS || source_tris.is_empty() {
            piece_centroids.push(site_c);
            continue;
        }

        neighbors.clear();
        for (cj, &site_j) in sites.iter().enumerate() {
            if ci == cj {
                continue;
            }
            let dx = f64::from(site_c.x - site_j.x);
            let dy = f64::from(site_c.y - site_j.y);
            let dz = f64::from(site_c.z - site_j.z);
            let dist_m_sq = dx * dx * metric[0] + dy * dy * metric[1] + dz * dz * metric[2];
            neighbors.push((cj, dist_m_sq));
        }
        neighbors.sort_unstable_by(|a, b| a.1.total_cmp(&b.1));

        cur_pool.clear();
        let mut seeded_from_source = false;
        let mut cell_min = source_min;
        let mut cell_max = source_max;
        let mut break_threshold = compute_break_threshold(cell_min, cell_max, site_c);

        for &(cj, dist_m_sq) in &neighbors {
            if (seeded_from_source && cur_pool.is_empty()) || dist_m_sq > break_threshold {
                break;
            }
            let site_j = sites[cj];
            let diff_m = [
                f64::from(site_c.x - site_j.x) * metric[0],
                f64::from(site_c.y - site_j.y) * metric[1],
                f64::from(site_c.z - site_j.z) * metric[2],
            ];
            let len =
                (diff_m[0] * diff_m[0] + diff_m[1] * diff_m[1] + diff_m[2] * diff_m[2]).sqrt();
            if len <= 1e-12 {
                continue;
            }
            let inward_n = Vec3::new(
                (diff_m[0] / len) as f32,
                (diff_m[1] / len) as f32,
                (diff_m[2] / len) as f32,
            );
            let mid = (site_c + site_j) * 0.5;

            let worst = Vec3::new(
                if inward_n.x >= 0.0 {
                    cell_min.x
                } else {
                    cell_max.x
                },
                if inward_n.y >= 0.0 {
                    cell_min.y
                } else {
                    cell_max.y
                },
                if inward_n.z >= 0.0 {
                    cell_min.z
                } else {
                    cell_max.z
                },
            );
            if (worst - mid).dot(inward_n) > plane_eps * 10.0 {
                continue;
            }
            let best = Vec3::new(
                if inward_n.x >= 0.0 {
                    cell_max.x
                } else {
                    cell_min.x
                },
                if inward_n.y >= 0.0 {
                    cell_max.y
                } else {
                    cell_min.y
                },
                if inward_n.z >= 0.0 {
                    cell_max.z
                } else {
                    cell_min.z
                },
            );
            if (best - mid).dot(inward_n) < -plane_eps * 10.0 {
                cur_pool.clear();
                seeded_from_source = true;
                break;
            }

            cut_segs.clear();
            next_pool.clear();
            let mut any_changed = false;
            if !seeded_from_source {
                // Clip directly from `source_tris` on the first active plane, skipping an extra copy.
                seeded_from_source = true;
                for tri in &source_tris {
                    match clip_polygon_halfspace(
                        tri,
                        mid,
                        inward_n,
                        plane_eps,
                        &mut dists_scratch,
                        &mut out_scratch,
                        &mut cut_segs,
                    ) {
                        ClipOutcome::AllIn => {
                            next_pool.push_tri(*tri);
                        }
                        ClipOutcome::AllOut => {
                            any_changed = true;
                        }
                        ClipOutcome::Clipped => {
                            any_changed = true;
                            next_pool.push_slice(&out_scratch);
                        }
                    }
                }
            } else {
                for &(start, end) in &cur_pool.spans {
                    let poly = &cur_pool.verts[start..end];
                    match clip_polygon_halfspace(
                        poly,
                        mid,
                        inward_n,
                        plane_eps,
                        &mut dists_scratch,
                        &mut out_scratch,
                        &mut cut_segs,
                    ) {
                        ClipOutcome::AllIn => {
                            next_pool.push_slice(poly);
                        }
                        ClipOutcome::AllOut => {
                            any_changed = true;
                        }
                        ClipOutcome::Clipped => {
                            any_changed = true;
                            next_pool.push_slice(&out_scratch);
                        }
                    }
                }
            }
            std::mem::swap(&mut cur_pool, &mut next_pool);

            if any_changed {
                if params.closed && !cur_pool.is_empty() && !cut_segs.is_empty() {
                    build_planar_cap_polys(
                        &cut_segs,
                        mid,
                        inward_n,
                        weld_eps,
                        &mut cur_pool,
                        &mut cap_scratch,
                    );
                }
                if cur_pool.is_empty() {
                    break;
                }
                let mut next_min = Vec3::splat(f32::INFINITY);
                let mut next_max = Vec3::splat(f32::NEG_INFINITY);
                for v in &cur_pool.verts {
                    next_min = next_min.min(v.pos);
                    next_max = next_max.max(v.pos);
                }
                cell_min = next_min;
                cell_max = next_max;
                break_threshold = compute_break_threshold(cell_min, cell_max, site_c);
            }
        }

        if !seeded_from_source {
            for tri in &source_tris {
                cur_pool.push_tri(*tri);
            }
        }

        if cur_pool.is_empty() {
            piece_centroids.push(site_c);
            continue;
        }

        let mut outer_sum = [0.0_f64; 3];
        let mut outer_count = 0_usize;
        let mut all_sum = [0.0_f64; 3];
        let mut all_count = 0_usize;
        for v in &cur_pool.verts {
            all_sum[0] += f64::from(v.pos.x);
            all_sum[1] += f64::from(v.pos.y);
            all_sum[2] += f64::from(v.pos.z);
            all_count += 1;
            if v.material_slot != 1 {
                outer_sum[0] += f64::from(v.pos.x);
                outer_sum[1] += f64::from(v.pos.y);
                outer_sum[2] += f64::from(v.pos.z);
                outer_count += 1;
            }
        }
        let rest_centroid = if outer_count > 0 {
            Vec3::new(
                (outer_sum[0] / outer_count as f64) as f32,
                (outer_sum[1] / outer_count as f64) as f32,
                (outer_sum[2] / outer_count as f64) as f32,
            )
        } else if all_count > 0 {
            Vec3::new(
                (all_sum[0] / all_count as f64) as f32,
                (all_sum[1] / all_count as f64) as f32,
                (all_sum[2] / all_count as f64) as f32,
            )
        } else {
            site_c
        };
        piece_centroids.push(rest_centroid);

        let c = voronoi_piece_color(seed, ci as i32);
        let piece_rgba = [c[0], c[1], c[2], 1.0];
        for &(start, end) in &cur_pool.spans {
            if out_indices.len() / 3 >= MAX_VORONOI_OUTPUT_TRIS {
                break;
            }
            let poly = &cur_pool.verts[start..end];
            let base = out_verts.len() as u32;
            for v in poly {
                out_verts.push(Vertex3D::new(
                    v.pos.to_array(),
                    v.normal.to_array(),
                    v.uv,
                    v.material_slot,
                ));
                out_piece_ids.push(ci as u32);
                out_colors.push(piece_rgba);
            }
            for k in 1..(poly.len() - 1) {
                out_indices.push(base);
                out_indices.push(base + k as u32);
                out_indices.push(base + k as u32 + 1);
            }
        }
    }

    VoronoiFractureStage {
        rest_mesh: MeshData::new(out_verts, out_indices),
        piece_ids: out_piece_ids,
        piece_centroids,
        center: rest_center,
        seed,
        cells: cells as u32,
        closed: params.closed,
        random_vertex_colors: out_colors,
    }
}

/// Applies per-frame Voronoi fragment motion (`effector-fracture.js:841-921`) to a cached
/// [`VoronoiFractureStage`] without rebuilding cell topology.
#[must_use]
pub fn apply_voronoi_fragment_motion(
    stage: &VoronoiFractureStage,
    params: &VoronoiFractureParams,
    shared_bounds: Option<Aabb3>,
    deformer_frame: Option<&DeformerFrame>,
) -> MeshData {
    if stage.rest_mesh.vertices.is_empty() || stage.rest_mesh.indices.is_empty() {
        return MeshData::empty();
    }

    let has_motion = params.distance.abs() > 1e-8
        || params.scatter.abs() > 1e-8
        || params.offset.abs() > 1e-8
        || params.spin_rad.abs() > 1e-8
        || params.direction.length_squared() > 1e-12
        || params.rotation_deg.length_squared() > 1e-12
        || (params.fragment_scale - 100.0).abs() > 1e-6
        || params.gravity.abs() > 1e-8;
    if !has_motion {
        let mut out = stage.rest_mesh.clone();
        if params.random_colors {
            out.colors = stage.random_vertex_colors.clone();
        }
        return out;
    }

    let use_frame = deformer_frame.is_some_and(|f| !f.identity);
    let forward = deformer_frame.map(|f| f.forward);
    let center = match (forward, use_frame) {
        (Some(m), true) => m.transform_point3(stage.center),
        _ => stage.center,
    };

    let prepared_field = params.field.as_ref().map(|f| {
        if let Some(sb) = shared_bounds {
            prepare_field_for_bounds(f, sb)
        } else {
            prepare_field_from_vertices(
                f,
                &stage.rest_mesh.vertices,
                if use_frame { forward } else { None },
            )
        }
    });

    let seed = stage.seed;
    let distance = finite_or(f64::from(params.distance), 0.0);
    let scatter = finite_or(f64::from(params.scatter), 0.0);
    let shrink_offset = finite_or(f64::from(params.offset), 0.0);
    let spin_rad = finite_or(f64::from(params.spin_rad), 0.0);
    let explicit_dir = [
        finite_or(f64::from(params.direction.x), 0.0),
        finite_or(f64::from(params.direction.y), 0.0),
        finite_or(f64::from(params.direction.z), 0.0),
    ];
    let explicit_rot = [
        finite_or(f64::from(params.rotation_deg.x), 0.0),
        finite_or(f64::from(params.rotation_deg.y), 0.0),
        finite_or(f64::from(params.rotation_deg.z), 0.0),
    ];
    let fragment_scale = finite_or(f64::from(params.fragment_scale), 100.0);
    let gravity = finite_or(f64::from(params.gravity), 0.0);
    let randomness = clamp_unit(finite_or(f64::from(params.randomness), 0.0) / 100.0);

    let piece_count = stage.piece_centroids.len();
    let mut local_centroids = Vec::with_capacity(piece_count);
    let mut shifts = Vec::with_capacity(piece_count);
    let mut scales = Vec::with_capacity(piece_count);
    let mut rots = Vec::with_capacity(piece_count);

    for (ci, &rest_centroid) in stage.piece_centroids.iter().enumerate() {
        let local_centroid = match (forward, use_frame) {
            (Some(m), true) => m.transform_point3(rest_centroid),
            _ => rest_centroid,
        };
        let piece = ci as i32;
        let field_weight = prepared_field
            .as_ref()
            .map_or(1.0, |pf| evaluate_field(local_centroid, pf));
        let variation = 1.0 - randomness * effector_hash01(seed, piece, 40);
        let weight = field_weight * variation;

        let raw_out = [
            f64::from(local_centroid.x - center.x),
            f64::from(local_centroid.y - center.y),
            f64::from(local_centroid.z - center.z),
        ];
        let out_len =
            (raw_out[0] * raw_out[0] + raw_out[1] * raw_out[1] + raw_out[2] * raw_out[2]).sqrt();
        let outward = if out_len > 1e-12 {
            [
                raw_out[0] / out_len,
                raw_out[1] / out_len,
                raw_out[2] / out_len,
            ]
        } else {
            effector_hash_unit_vector(seed, piece, 10)
        };

        let scatter_dir = effector_hash_unit_vector(seed, piece, 21);
        let scatter_mag = 0.5 + effector_hash01(seed, piece, 24);
        let spin_sign = 2.0 * effector_hash01(seed, piece, 30) - 1.0;
        let axis = effector_hash_unit_vector(seed, piece, 31);
        let angle = spin_rad * spin_sign * weight;
        let (sine, cosine) = angle.sin_cos();
        let one_minus = 1.0 - cosine;
        let [ax, ay, az] = axis;

        let shift = [
            (outward[0] * distance + scatter_dir[0] * scatter_mag * scatter + explicit_dir[0])
                * weight,
            (outward[1] * distance + scatter_dir[1] * scatter_mag * scatter + explicit_dir[1])
                * weight
                - gravity * field_weight * field_weight * variation,
            (outward[2] * distance + scatter_dir[2] * scatter_mag * scatter + explicit_dir[2])
                * weight,
        ];
        let scale = (1.0 - (shrink_offset / 100.0) * weight).max(0.0)
            * (1.0 + (fragment_scale / 100.0 - 1.0) * field_weight).max(0.0);

        let mut rot = [
            cosine + ax * ax * one_minus,
            ax * ay * one_minus - az * sine,
            ax * az * one_minus + ay * sine,
            ay * ax * one_minus + az * sine,
            cosine + ay * ay * one_minus,
            ay * az * one_minus - ax * sine,
            az * ax * one_minus - ay * sine,
            az * ay * one_minus + ax * sine,
            cosine + az * az * one_minus,
        ];
        let deg = [
            explicit_rot[0] * weight,
            explicit_rot[1] * weight,
            explicit_rot[2] * weight,
        ];
        if deg[0].abs() > 1e-12 || deg[1].abs() > 1e-12 || deg[2].abs() > 1e-12 {
            for col in 0..3 {
                let rotated = rotate_xyz_deg([rot[col], rot[3 + col], rot[6 + col]], deg, false);
                rot[col] = rotated[0];
                rot[3 + col] = rotated[1];
                rot[6 + col] = rotated[2];
            }
        }
        local_centroids.push(local_centroid);
        shifts.push(shift);
        scales.push(scale);
        rots.push(rot);
    }

    let mut out_verts = Vec::with_capacity(stage.rest_mesh.vertices.len());
    for (vi, v) in stage.rest_mesh.vertices.iter().enumerate() {
        let piece = stage.piece_ids.get(vi).copied().unwrap_or(0) as usize;
        if piece >= piece_count {
            out_verts.push(*v);
            continue;
        }
        let lc = local_centroids[piece];
        let shift = shifts[piece];
        let scale = scales[piece];
        let rot = rots[piece];
        let pos = Vec3::from_array(v.position);
        let p_def = match (forward, use_frame) {
            (Some(m), true) => m.transform_point3(pos),
            _ => pos,
        };
        let cx = f64::from(lc.x);
        let cy = f64::from(lc.y);
        let cz = f64::from(lc.z);
        let qx = (f64::from(p_def.x) - cx) * scale;
        let qy = (f64::from(p_def.y) - cy) * scale;
        let qz = (f64::from(p_def.z) - cz) * scale;
        let moved_def = Vec3::new(
            (cx + rot[0] * qx + rot[1] * qy + rot[2] * qz + shift[0]) as f32,
            (cy + rot[3] * qx + rot[4] * qy + rot[5] * qz + shift[1]) as f32,
            (cz + rot[6] * qx + rot[7] * qy + rot[8] * qz + shift[2]) as f32,
        );
        let final_pos = match (deformer_frame, use_frame) {
            (Some(frame), true) => frame.inverse.transform_point3(moved_def),
            _ => moved_def,
        };
        // Transform normal into deformer space, rotate with piece, then back to mesh-local space.
        let n_rest = Vec3::from_array(v.normal);
        let n_def = match (forward, use_frame) {
            (Some(m), true) => m.transform_vector3(n_rest).normalize_or_zero(),
            _ => n_rest,
        };
        let nx = f64::from(n_def.x);
        let ny = f64::from(n_def.y);
        let nz = f64::from(n_def.z);
        let rn_def = Vec3::new(
            (rot[0] * nx + rot[1] * ny + rot[2] * nz) as f32,
            (rot[3] * nx + rot[4] * ny + rot[5] * nz) as f32,
            (rot[6] * nx + rot[7] * ny + rot[8] * nz) as f32,
        );
        let rn_local = match (deformer_frame, use_frame) {
            (Some(frame), true) => frame.inverse.transform_vector3(rn_def).normalize_or_zero(),
            _ => rn_def.normalize_or_zero(),
        };
        let final_n = if rn_local.length_squared() > 1e-12 {
            rn_local
        } else {
            n_rest
        };
        out_verts.push(Vertex3D::new(
            final_pos.to_array(),
            final_n.to_array(),
            v.uv,
            v.material_slot,
        ));
    }

    let out_colors = if params.random_colors {
        stage.random_vertex_colors.clone()
    } else {
        Vec::new()
    };
    MeshData::with_colors(out_verts, stage.rest_mesh.indices.clone(), out_colors)
}
