use super::*;

pub(super) const UV_EPSILON: f32 = 1e-5;

pub(super) const UV_QUANTIZE: f32 = 1e4;

pub(super) fn uv_quantize_key(x: f32, y: f32) -> (i64, i64) {
    (
        (x * UV_QUANTIZE).round() as i64,
        (y * UV_QUANTIZE).round() as i64,
    )
}

pub(super) struct PreparedContour {
    pub(super) points: Vec<Vec2>,
    pub(super) cumulative: Vec<f32>,
    pub(super) total: f32,
}

pub(super) fn reconstruct_xy_contours(mesh: &MeshData) -> Vec<PreparedContour> {
    let mut nodes: HashMap<(i64, i64), Vec2> = HashMap::new();
    let mut adjacency: HashMap<(i64, i64), HashSet<(i64, i64)>> = HashMap::new();
    let mut cap_tris = 0_usize;
    let mut wall_tris = 0_usize;
    let mut z_aligned_wall_tris = 0_usize;

    for tri in mesh.indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= mesh.vertices.len() || i1 >= mesh.vertices.len() || i2 >= mesh.vertices.len() {
            continue;
        }
        let ps = [
            Vec3::from_array(mesh.vertices[i0].position),
            Vec3::from_array(mesh.vertices[i1].position),
            Vec3::from_array(mesh.vertices[i2].position),
        ];
        let min_z = ps[0].z.min(ps[1].z).min(ps[2].z);
        let max_z = ps[0].z.max(ps[1].z).max(ps[2].z);
        if max_z - min_z <= UV_EPSILON {
            cap_tris += 1;
            continue; // cap plane
        }
        wall_tris += 1;

        let mut bottom = Vec::with_capacity(2);
        let mut top_count = 0_usize;
        for p in ps {
            if (p.z - min_z).abs() <= UV_EPSILON {
                bottom.push(Vec2::new(p.x, p.y));
            } else if (p.z - max_z).abs() <= UV_EPSILON {
                top_count += 1;
            }
        }
        if bottom.len() == 2 || top_count == 2 {
            z_aligned_wall_tris += 1;
        }
        if bottom.len() == 2 {
            let ka = uv_quantize_key(bottom[0].x, bottom[0].y);
            let kb = uv_quantize_key(bottom[1].x, bottom[1].y);
            if ka != kb {
                nodes.entry(ka).or_insert(bottom[0]);
                nodes.entry(kb).or_insert(bottom[1]);
                adjacency.entry(ka).or_default().insert(kb);
                adjacency.entry(kb).or_default().insert(ka);
            }
        }
    }

    // Only treat the mesh as XY-extruded when flat Z-caps exist and the vast majority of
    // non-cap triangles are Z-ring extrusion/bevel faces (excluding spheres, tubes, etc.).
    if cap_tris == 0 || wall_tris == 0 || z_aligned_wall_tris * 5 < wall_tris * 4 {
        return Vec::new();
    }

    let mut visited: HashSet<(i64, i64)> = HashSet::new();
    let mut prepared = Vec::new();
    let mut keys: Vec<(i64, i64)> = adjacency.keys().copied().collect();
    keys.sort_unstable();

    for start in keys {
        if visited.contains(&start) {
            continue;
        }
        let mut cycle = Vec::new();
        let mut prev: Option<(i64, i64)> = None;
        let mut curr = Some(start);
        while let Some(c) = curr {
            if !visited.insert(c) {
                break;
            }
            if let Some(&pt) = nodes.get(&c) {
                cycle.push(pt);
            }
            let next = adjacency.get(&c).and_then(|nbrs| {
                let mut sorted: Vec<(i64, i64)> = nbrs.iter().copied().collect();
                sorted.sort_unstable();
                sorted
                    .iter()
                    .copied()
                    .find(|&k| Some(k) != prev && !visited.contains(&k))
            });
            prev = Some(c);
            curr = next;
        }
        if cycle.len() >= 3 {
            let mut cumulative = Vec::with_capacity(cycle.len() + 1);
            cumulative.push(0.0_f32);
            let mut total = 0.0_f32;
            for i in 0..cycle.len() {
                let a = cycle[i];
                let b = cycle[(i + 1) % cycle.len()];
                total += a.distance(b);
                cumulative.push(total);
            }
            if total > 1e-6 {
                prepared.push(PreparedContour {
                    points: cycle,
                    cumulative,
                    total,
                });
            }
        }
    }
    prepared
}

pub(super) const CONTOUR_TIE_EPS: f32 = 1e-8;

pub(super) struct ContourSegment {
    pub(super) a: Vec2,
    pub(super) ab: Vec2,
    pub(super) len2: f32,
    pub(super) len: f32,
    pub(super) arc_start: f32,
    pub(super) denom: f32,
    pub(super) min_x: f32,
    pub(super) min_y: f32,
    pub(super) max_x: f32,
    pub(super) max_y: f32,
}

#[inline]
pub(super) fn eval_contour_segment(seg: &ContourSegment, pt: Vec2) -> (f32, f32) {
    let t = if seg.len2 > 0.0 {
        ((pt - seg.a).dot(seg.ab) / seg.len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let proj = seg.a + seg.ab * t;
    let d2 = pt.distance_squared(proj);
    let arc = seg.arc_start + seg.len * t;
    (d2, arc / seg.denom)
}

/// 2D uniform-grid spatial index over contour segments for O(T + S) exact nearest-segment queries.
pub(super) struct ContourSpatialIndex {
    pub(super) segments: Vec<ContourSegment>,
    pub(super) grid_min: Vec2,
    pub(super) cell_w: f32,
    pub(super) cell_h: f32,
    pub(super) safety_margin: f32,
    pub(super) nx: usize,
    pub(super) ny: usize,
    pub(super) cell_offsets: Vec<u32>,
    pub(super) cell_items: Vec<u32>,
    pub(super) visited_stamp: Vec<u32>,
    pub(super) stamp: u32,
    pub(super) candidates: Vec<(u32, f32, f32)>,
}

impl ContourSpatialIndex {
    pub(super) fn build(contours: &[PreparedContour], scale: f32) -> Self {
        let total_segs: usize = contours.iter().map(|c| c.points.len()).sum();
        let mut segments = Vec::with_capacity(total_segs);
        let mut min_pt = Vec2::splat(f32::INFINITY);
        let mut max_pt = Vec2::splat(f32::NEG_INFINITY);

        for contour in contours {
            let len = contour.points.len();
            let denom = if scale > 0.0 { scale } else { contour.total };
            for i in 0..len {
                let a = contour.points[i];
                let b = contour.points[(i + 1) % len];
                let ab = b - a;
                let len2 = ab.length_squared();
                let seg_min_x = a.x.min(b.x);
                let seg_min_y = a.y.min(b.y);
                let seg_max_x = a.x.max(b.x);
                let seg_max_y = a.y.max(b.y);
                min_pt.x = min_pt.x.min(seg_min_x);
                min_pt.y = min_pt.y.min(seg_min_y);
                max_pt.x = max_pt.x.max(seg_max_x);
                max_pt.y = max_pt.y.max(seg_max_y);
                segments.push(ContourSegment {
                    a,
                    ab,
                    len2,
                    len: len2.sqrt(),
                    arc_start: contour.cumulative[i],
                    denom,
                    min_x: seg_min_x,
                    min_y: seg_min_y,
                    max_x: seg_max_x,
                    max_y: seg_max_y,
                });
            }
        }

        if segments.len() <= 16 {
            return Self {
                segments,
                grid_min: Vec2::ZERO,
                cell_w: 1.0,
                cell_h: 1.0,
                safety_margin: 0.0,
                nx: 0,
                ny: 0,
                cell_offsets: Vec::new(),
                cell_items: Vec::new(),
                visited_stamp: Vec::new(),
                stamp: 0,
                candidates: Vec::new(),
            };
        }

        let span = (max_pt - min_pt).max(Vec2::splat(1e-5));
        let pad = span.x.max(span.y) * 1e-4 + 1e-5;
        let grid_min = min_pt - Vec2::splat(pad);
        let grid_span = (max_pt + Vec2::splat(pad) - grid_min).max(Vec2::splat(1e-5));

        let target_cells = (segments.len() as f32).clamp(16.0, 4096.0);
        let approx_cell = ((grid_span.x * grid_span.y) / target_cells)
            .sqrt()
            .max(1e-5);
        let nx = ((grid_span.x / approx_cell).ceil() as usize).clamp(1, 64);
        let ny = ((grid_span.y / approx_cell).ceil() as usize).clamp(1, 64);
        let cell_w = grid_span.x / nx as f32;
        let cell_h = grid_span.y / ny as f32;
        let safety_margin = grid_span.x.max(grid_span.y) * 1e-5;

        let cell_count = nx * ny;
        let mut counts = vec![0_u32; cell_count];

        let cell_range = |seg: &ContourSegment| -> (usize, usize, usize, usize) {
            let cx0 = (((seg.min_x - grid_min.x) / cell_w).floor() as isize)
                .clamp(0, (nx - 1) as isize) as usize;
            let cx1 = (((seg.max_x - grid_min.x) / cell_w).floor() as isize)
                .clamp(0, (nx - 1) as isize) as usize;
            let cy0 = (((seg.min_y - grid_min.y) / cell_h).floor() as isize)
                .clamp(0, (ny - 1) as isize) as usize;
            let cy1 = (((seg.max_y - grid_min.y) / cell_h).floor() as isize)
                .clamp(0, (ny - 1) as isize) as usize;
            (cx0, cx1, cy0, cy1)
        };

        for seg in &segments {
            let (cx0, cx1, cy0, cy1) = cell_range(seg);
            for cy in cy0..=cy1 {
                let row = cy * nx;
                for cx in cx0..=cx1 {
                    counts[row + cx] += 1;
                }
            }
        }

        let mut cell_offsets = Vec::with_capacity(cell_count + 1);
        let mut total_items = 0_u32;
        cell_offsets.push(0);
        for &c in &counts {
            total_items += c;
            cell_offsets.push(total_items);
        }

        let mut write_cursor = cell_offsets[..cell_count].to_vec();
        let mut cell_items = vec![0_u32; total_items as usize];
        for (seg_idx, seg) in segments.iter().enumerate() {
            let (cx0, cx1, cy0, cy1) = cell_range(seg);
            let id = seg_idx as u32;
            for cy in cy0..=cy1 {
                let row = cy * nx;
                for cx in cx0..=cx1 {
                    let cell = row + cx;
                    let slot = write_cursor[cell] as usize;
                    cell_items[slot] = id;
                    write_cursor[cell] += 1;
                }
            }
        }

        Self {
            visited_stamp: vec![0_u32; segments.len()],
            segments,
            grid_min,
            cell_w,
            cell_h,
            safety_margin,
            nx,
            ny,
            cell_offsets,
            cell_items,
            stamp: 0,
            candidates: Vec::with_capacity(8),
        }
    }

    pub(super) fn query_u_candidates(&mut self, pt: Vec2, out: &mut Vec<f32>) {
        out.clear();
        if self.segments.is_empty() {
            return;
        }

        if self.nx == 0 {
            let mut best_d2 = f32::INFINITY;
            for seg in &self.segments {
                let (d2, u) = eval_contour_segment(seg, pt);
                if d2 < best_d2 - CONTOUR_TIE_EPS {
                    best_d2 = d2;
                    out.clear();
                } else if d2 > best_d2 + CONTOUR_TIE_EPS {
                    continue;
                }
                out.push(u);
            }
            return;
        }

        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.visited_stamp.fill(0);
            self.stamp = 1;
        }
        let stamp = self.stamp;
        self.candidates.clear();

        let qx = (((pt.x - self.grid_min.x) / self.cell_w).floor() as isize)
            .clamp(0, (self.nx - 1) as isize) as usize;
        let qy = (((pt.y - self.grid_min.y) / self.cell_h).floor() as isize)
            .clamp(0, (self.ny - 1) as isize) as usize;
        let max_r = qx.max(self.nx - 1 - qx).max(qy).max(self.ny - 1 - qy);

        let mut best_d2 = f32::INFINITY;
        let keep_eps = 2.0 * CONTOUR_TIE_EPS;

        let visit_cell = |cx: usize,
                          cy: usize,
                          best_d2: &mut f32,
                          visited_stamp: &mut [u32],
                          candidates: &mut Vec<(u32, f32, f32)>| {
            let cell = cy * self.nx + cx;
            let start = self.cell_offsets[cell] as usize;
            let end = self.cell_offsets[cell + 1] as usize;
            for &seg_idx in &self.cell_items[start..end] {
                let idx = seg_idx as usize;
                if visited_stamp[idx] == stamp {
                    continue;
                }
                visited_stamp[idx] = stamp;
                let (d2, u) = eval_contour_segment(&self.segments[idx], pt);
                if d2 < *best_d2 {
                    *best_d2 = d2;
                    let thresh = *best_d2 + keep_eps;
                    candidates.retain(|c| c.1 <= thresh);
                    candidates.push((seg_idx, d2, u));
                } else if d2 <= *best_d2 + keep_eps {
                    candidates.push((seg_idx, d2, u));
                }
            }
        };

        for r in 0..=max_r {
            let x0 = qx.saturating_sub(r);
            let x1 = (qx + r).min(self.nx - 1);
            let y0 = qy.saturating_sub(r);
            let y1 = (qy + r).min(self.ny - 1);

            if r == 0 {
                visit_cell(
                    qx,
                    qy,
                    &mut best_d2,
                    &mut self.visited_stamp,
                    &mut self.candidates,
                );
            } else {
                if qy >= r {
                    let cy = qy - r;
                    for cx in x0..=x1 {
                        visit_cell(
                            cx,
                            cy,
                            &mut best_d2,
                            &mut self.visited_stamp,
                            &mut self.candidates,
                        );
                    }
                }
                if qy + r < self.ny {
                    let cy = qy + r;
                    for cx in x0..=x1 {
                        visit_cell(
                            cx,
                            cy,
                            &mut best_d2,
                            &mut self.visited_stamp,
                            &mut self.candidates,
                        );
                    }
                }
                let inner_y0 = if qy >= r { y0 + 1 } else { y0 };
                let inner_y1 = if qy + r < self.ny {
                    y1.saturating_sub(1)
                } else {
                    y1
                };
                if inner_y0 <= inner_y1 {
                    if qx >= r {
                        let cx = qx - r;
                        for cy in inner_y0..=inner_y1 {
                            visit_cell(
                                cx,
                                cy,
                                &mut best_d2,
                                &mut self.visited_stamp,
                                &mut self.candidates,
                            );
                        }
                    }
                    if qx + r < self.nx {
                        let cx = qx + r;
                        for cy in inner_y0..=inner_y1 {
                            visit_cell(
                                cx,
                                cy,
                                &mut best_d2,
                                &mut self.visited_stamp,
                                &mut self.candidates,
                            );
                        }
                    }
                }
            }

            if best_d2.is_finite() {
                let mut min_out = f32::INFINITY;
                if x0 > 0 {
                    let edge_x = self.grid_min.x + x0 as f32 * self.cell_w;
                    min_out = min_out.min((pt.x - edge_x).max(0.0));
                }
                if x1 + 1 < self.nx {
                    let edge_x = self.grid_min.x + (x1 + 1) as f32 * self.cell_w;
                    min_out = min_out.min((edge_x - pt.x).max(0.0));
                }
                if y0 > 0 {
                    let edge_y = self.grid_min.y + y0 as f32 * self.cell_h;
                    min_out = min_out.min((pt.y - edge_y).max(0.0));
                }
                if y1 + 1 < self.ny {
                    let edge_y = self.grid_min.y + (y1 + 1) as f32 * self.cell_h;
                    min_out = min_out.min((edge_y - pt.y).max(0.0));
                }
                if !min_out.is_finite() {
                    break;
                }
                let safe_out = (min_out - self.safety_margin).max(0.0);
                if safe_out * safe_out > best_d2 + keep_eps {
                    break;
                }
            }
        }

        if self.candidates.len() > 1 {
            self.candidates.sort_unstable_by_key(|c| c.0);
        }
        let mut ref_best = f32::INFINITY;
        for &(_, d2, u) in &self.candidates {
            if d2 < ref_best - CONTOUR_TIE_EPS {
                ref_best = d2;
                out.clear();
            } else if d2 > ref_best + CONTOUR_TIE_EPS {
                continue;
            }
            out.push(u);
        }
    }
}

/// Material+ normalized UV layout matching Zoidium `plugins/material-plus/uv-layout.js`.
///
/// - For extruded/3D-text geometry with reconstructable XY wall contours: unwraps caps into
///   uniform-density bounds `(x - min_x) / scale, (y - min_y) / scale` and unwraps side/bevel
///   walls along contour arc-length `u = arc / scale`, `v = (z - min_z) / scale`.
/// - For general 3D meshes without XY extrusion walls: applies uniform-density triplanar box
///   projection normalized by the dominant extent so texel density stays consistent across faces.
pub fn apply_normalized_uv_layout(mesh: &mut MeshData) {
    apply_normalized_uv_layout_with_reference(mesh, None);
}

/// Variant of [`apply_normalized_uv_layout`] for Text+ glyph meshes carrying the whole-word frame.
pub fn apply_normalized_uv_layout_with_reference(
    mesh: &mut MeshData,
    reference: Option<UvReferenceFrame>,
) {
    if mesh.vertices.is_empty() || mesh.indices.len() < 3 {
        return;
    }

    mesh.recompute_bounds();
    let (b_min, size, uv_offset) = if let Some(reference) = reference
        && !reference.bounds.is_empty()
    {
        (
            reference.bounds.min,
            reference.bounds.max - reference.bounds.min,
            reference.offset,
        )
    } else {
        (mesh.bounds.min, mesh.bounds.size(), Vec2::ZERO)
    };
    let scale = if size.y > 1e-6 {
        size.y
    } else if size.x > 1e-6 {
        size.x
    } else if size.z > 1e-6 {
        size.z
    } else {
        1.0
    };

    let contours = reconstruct_xy_contours(mesh);
    let has_colors = mesh.colors.len() == mesh.vertices.len() && !mesh.colors.is_empty();
    let tri_count = mesh.indices.len() / 3;
    let mut out_verts = Vec::with_capacity(tri_count * 3);
    let mut out_indices = Vec::with_capacity(tri_count * 3);
    let mut out_colors = if has_colors {
        Vec::with_capacity(tri_count * 3)
    } else {
        Vec::new()
    };

    if !contours.is_empty() {
        let mut spatial_index = ContourSpatialIndex::build(&contours, scale);
        let mut scratch_u: Vec<f32> = Vec::with_capacity(8);

        for tri in mesh.indices.as_chunks::<3>().0 {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if i0 >= mesh.vertices.len() || i1 >= mesh.vertices.len() || i2 >= mesh.vertices.len() {
                continue;
            }
            let idxs = [i0, i1, i2];
            let ps = [
                Vec3::from_array(mesh.vertices[i0].position),
                Vec3::from_array(mesh.vertices[i1].position),
                Vec3::from_array(mesh.vertices[i2].position),
            ];
            let min_fz = ps[0].z.min(ps[1].z).min(ps[2].z);
            let max_fz = ps[0].z.max(ps[1].z).max(ps[2].z);
            let is_cap = (max_fz - min_fz) <= UV_EPSILON;

            let anchor_u = if is_cap {
                0.0
            } else {
                let centroid = Vec2::new(
                    (ps[0].x + ps[1].x + ps[2].x) / 3.0,
                    (ps[0].y + ps[1].y + ps[2].y) / 3.0,
                );
                spatial_index.query_u_candidates(centroid, &mut scratch_u);
                scratch_u.first().copied().unwrap_or(0.0)
            };

            let base = out_verts.len() as u32;
            for k in 0..3 {
                let mut v = mesh.vertices[idxs[k]];
                let p = ps[k];
                if is_cap {
                    v.uv = [
                        (p.x + uv_offset.x - b_min.x) / scale,
                        (p.y + uv_offset.y - b_min.y) / scale,
                    ];
                } else {
                    spatial_index.query_u_candidates(Vec2::new(p.x, p.y), &mut scratch_u);
                    let best_u = scratch_u
                        .iter()
                        .copied()
                        .min_by(|a, b| (a - anchor_u).abs().total_cmp(&(b - anchor_u).abs()))
                        .unwrap_or(anchor_u);
                    v.uv = [best_u, (p.z - b_min.z) / scale];
                }
                out_verts.push(v);
                if has_colors {
                    out_colors.push(mesh.colors[idxs[k]]);
                }
            }
            out_indices.extend_from_slice(&[base, base + 1, base + 2]);
        }
    } else {
        // Uniform-density triplanar box projection fallback for general 3D meshes.
        for tri in mesh.indices.as_chunks::<3>().0 {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if i0 >= mesh.vertices.len() || i1 >= mesh.vertices.len() || i2 >= mesh.vertices.len() {
                continue;
            }
            let idxs = [i0, i1, i2];
            let ps = [
                Vec3::from_array(mesh.vertices[i0].position),
                Vec3::from_array(mesh.vertices[i1].position),
                Vec3::from_array(mesh.vertices[i2].position),
            ];
            let face_n = (ps[1] - ps[0]).cross(ps[2] - ps[0]);
            let ax = face_n.x.abs();
            let ay = face_n.y.abs();
            let az = face_n.z.abs();

            let base = out_verts.len() as u32;
            for k in 0..3 {
                let mut v = mesh.vertices[idxs[k]];
                let p = ps[k];
                v.uv = if ax >= ay && ax >= az {
                    [
                        (p.z - b_min.z) / scale,
                        (p.y + uv_offset.y - b_min.y) / scale,
                    ]
                } else if ay >= ax && ay >= az {
                    [
                        (p.x + uv_offset.x - b_min.x) / scale,
                        (p.z - b_min.z) / scale,
                    ]
                } else {
                    [
                        (p.x + uv_offset.x - b_min.x) / scale,
                        (p.y + uv_offset.y - b_min.y) / scale,
                    ]
                };
                out_verts.push(v);
                if has_colors {
                    out_colors.push(mesh.colors[idxs[k]]);
                }
            }
            out_indices.extend_from_slice(&[base, base + 1, base + 2]);
        }
    }

    mesh.vertices = out_verts;
    mesh.indices = out_indices;
    mesh.colors = out_colors;
    mesh.recompute_bounds();
}
