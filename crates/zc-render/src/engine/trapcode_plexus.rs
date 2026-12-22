use super::*;

/// Maximum source points accepted by the reference Plexus geometry object.
pub(super) const PLEXUS_MAX_POINTS: u32 = zc_plugin::trapcode::TRAPCODE_PLEXUS_MAX_POINTS;
/// Links are evaluated for the first 12,000 points, matching Zoidium's renderer cap.
pub(super) const PLEXUS_MAX_LINK_POINTS: usize =
    zc_plugin::trapcode::TRAPCODE_PLEXUS_MAX_LINK_POINTS;
pub(super) const PLEXUS_MAX_CONNECTIONS: u32 = zc_plugin::trapcode::TRAPCODE_PLEXUS_MAX_CONNECTIONS;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PlexusEdge {
    pub a: usize,
    pub b: usize,
    pub distance_squared: f32,
}

/// Reusable CPU buffers for Plexus primitive points, the spatial hash, and links.
///
/// The vectors only grow. Rebuilding another frame therefore does not allocate in
/// the steady state, including when the animated noise moves every point.
#[derive(Default)]
pub(super) struct PlexusWorkspace {
    pub points: Vec<Vec3>,
    pub edges: Vec<PlexusEdge>,
    grid_head: Vec<i32>,
    grid_next: Vec<i32>,
    grid_cells: Vec<[i64; 3]>,
    grid_mask: usize,
    base_points: Vec<Vec3>,
    primitive_signature: Option<u64>,
    primitive_rebuilds: usize,
}

impl PlexusWorkspace {
    /// Loads the reference primitive source exactly up to `PLEXUS_MAX_POINTS`.
    /// Indexes are `0 = box`, `1 = sphere`, `2 = cylinder`, `3 = plane`, `4 = ring`.
    /// The static primitive is generated only when its inputs change; animated
    /// displacement starts from this cached base and writes into `points`.
    pub fn set_primitive_points(&mut self, count: u32, shape: u32, size: [f32; 3]) {
        let count = count.min(PLEXUS_MAX_POINTS);
        let mut signature = fnv1a_hash64(b"plexus_primitive_v1");
        signature = hash_u64(signature, u64::from(count) ^ (u64::from(shape) << 32));
        for component in size {
            signature = hash_u64(signature, u64::from(component.to_bits()));
        }
        if self.primitive_signature != Some(signature) || self.base_points.len() != count as usize {
            self.generate_primitive_points(count, shape, size);
            self.base_points.clone_from(&self.points);
            self.primitive_signature = Some(signature);
            self.primitive_rebuilds += 1;
        } else if self.points.len() != self.base_points.len() {
            self.points.resize(self.base_points.len(), Vec3::ZERO);
            self.points.copy_from_slice(&self.base_points);
        } else {
            self.points.copy_from_slice(&self.base_points);
        }
    }

    fn generate_primitive_points(&mut self, count: u32, shape: u32, size: [f32; 3]) {
        self.points.clear();
        let count = count.min(PLEXUS_MAX_POINTS) as usize;
        if count == 0 {
            return;
        }
        self.points.reserve(count);
        match shape {
            0 => {
                // Structured lattice filling the full Size volume.
                let per_axis = ((count as f32).cbrt().round() as usize).max(1);
                'box_lattice: for iz in 0..per_axis {
                    for iy in 0..per_axis {
                        for ix in 0..per_axis {
                            if self.points.len() >= count {
                                break 'box_lattice;
                            }
                            let coord = |i: usize, extent: f32| {
                                if per_axis > 1 {
                                    (i as f32 / (per_axis - 1) as f32 - 0.5) * extent
                                } else {
                                    0.0
                                }
                            };
                            self.points.push(Vec3::new(
                                coord(ix, size[0]),
                                coord(iy, size[1]),
                                coord(iz, size[2]),
                            ));
                        }
                    }
                }
            }
            1 => {
                // Fibonacci sphere shell. `size` is the full volume extent.
                let radius = (size[0] + size[1] + size[2]) / 6.0;
                let golden = PI * (1.0 + 5.0_f32.sqrt());
                for i in 0..count {
                    let phi = (1.0 - (2.0 * (i as f32 + 0.5)) / count as f32).acos();
                    let theta = golden * i as f32;
                    let (sphi, cphi) = phi.sin_cos();
                    let (stheta, ctheta) = theta.sin_cos();
                    self.points.push(Vec3::new(
                        sphi * ctheta * radius,
                        cphi * radius,
                        sphi * stheta * radius,
                    ));
                }
            }
            2 => {
                // Stacked rings around Y.
                let radius = size[0] * 0.5;
                let height = size[1];
                let rings = ((count as f32 / 3.0).sqrt().round() as usize).max(1);
                let per_ring = count.div_ceil(rings).max(1);
                for i in 0..count {
                    let ring = i / per_ring;
                    let seg = i % per_ring;
                    let angle = (seg as f32 / per_ring as f32) * TAU;
                    let y = if rings > 1 {
                        (ring as f32 / (rings - 1) as f32 - 0.5) * height
                    } else {
                        0.0
                    };
                    let (s, c) = angle.sin_cos();
                    self.points.push(Vec3::new(c * radius, y, s * radius));
                }
            }
            3 => {
                // Horizontal X/Z plane grid.
                let cols = ((count as f32).sqrt().round() as usize).max(1);
                let rows = count.div_ceil(cols).max(1);
                for i in 0..count {
                    let cx = i % cols;
                    let cy = i / cols;
                    self.points.push(Vec3::new(
                        if cols > 1 {
                            (cx as f32 / (cols - 1) as f32 - 0.5) * size[0]
                        } else {
                            0.0
                        },
                        0.0,
                        if rows > 1 {
                            (cy as f32 / (rows - 1) as f32 - 0.5) * size[2]
                        } else {
                            0.0
                        },
                    ));
                }
            }
            _ => {
                // Concentric circles in the X/Z plane.
                let outer = size[0] * 0.5;
                let inner = outer * 0.65;
                let spokes = ((count as f32 * 2.0).sqrt().round() as usize).max(3);
                let circles = count.div_ceil(spokes).max(1);
                for i in 0..count {
                    let ci = i / spokes;
                    let si = i % spokes;
                    let r = if circles > 1 {
                        inner + (outer - inner) * (ci as f32 / (circles - 1) as f32)
                    } else {
                        outer
                    };
                    let angle = (si as f32 / spokes as f32) * TAU;
                    let (s, c) = angle.sin_cos();
                    self.points.push(Vec3::new(c * r, 0.0, s * r));
                }
            }
        }
    }

    /// Builds distance links through the same chained uniform spatial hash as
    /// Zoidium. Links go only from lower to higher point indexes and each source
    /// point emits at most `max_connections` links.
    pub fn build_distance_edges(&mut self, max_distance: f32, max_connections: u32) {
        self.edges.clear();
        let max_connections = max_connections.min(PLEXUS_MAX_CONNECTIONS) as usize;
        if max_distance <= 0.0 || max_connections == 0 {
            return;
        }
        let n = self.points.len().min(PLEXUS_MAX_LINK_POINTS);
        if n < 2 {
            return;
        }
        self.rebuild_grid(n, max_distance.max(0.0001));
        let max_d2 = max_distance * max_distance;
        for i in 0..n {
            let a = self.points[i];
            let [cx, cy, cz] = self.grid_cells[i];
            let mut connections = 0usize;
            'cells: for ox in -1i64..=1 {
                for oy in -1i64..=1 {
                    for oz in -1i64..=1 {
                        let tx = cx.wrapping_add(ox);
                        let ty = cy.wrapping_add(oy);
                        let tz = cz.wrapping_add(oz);
                        let mut j = self.grid_head[self.bucket(tx, ty, tz)];
                        while j >= 0 {
                            let ju = j as usize;
                            // Each bucket chain is in descending insertion order.
                            if ju <= i {
                                break;
                            }
                            if self.grid_cells[ju] == [tx, ty, tz] {
                                let d2 = (self.points[ju] - a).length_squared();
                                if d2 < max_d2 {
                                    self.edges.push(PlexusEdge {
                                        a: i,
                                        b: ju,
                                        distance_squared: d2,
                                    });
                                    connections += 1;
                                    if connections >= max_connections {
                                        break 'cells;
                                    }
                                }
                            }
                            j = self.grid_next[ju];
                        }
                    }
                }
            }
        }
    }

    fn rebuild_grid(&mut self, count: usize, cell_size: f32) {
        let mut table_size = 16usize;
        while table_size < count.saturating_mul(2) {
            table_size <<= 1;
        }
        if self.grid_head.len() < table_size {
            self.grid_head.resize(table_size, -1);
        }
        self.grid_head[..table_size].fill(-1);
        self.grid_mask = table_size - 1;
        if self.grid_next.len() < count {
            let new_len = count.max(self.grid_next.len().saturating_mul(2)).max(16);
            self.grid_next.resize(new_len, -1);
        }
        if self.grid_cells.len() < self.grid_next.len() {
            self.grid_cells.resize(self.grid_next.len(), [0; 3]);
        }
        for i in 0..count {
            let p = self.points[i];
            let cell = [
                (p.x / cell_size).floor() as i64,
                (p.y / cell_size).floor() as i64,
                (p.z / cell_size).floor() as i64,
            ];
            self.grid_cells[i] = cell;
            let b = self.bucket(cell[0], cell[1], cell[2]);
            self.grid_next[i] = self.grid_head[b];
            self.grid_head[b] = i as i32;
        }
    }

    fn bucket(&self, cx: i64, cy: i64, cz: i64) -> usize {
        let x = (cx as i32).wrapping_mul(73_856_093);
        let y = (cy as i32).wrapping_mul(19_349_663);
        let z = (cz as i32).wrapping_mul(83_492_791);
        ((x ^ y ^ z) as usize) & self.grid_mask
    }

    #[cfg(test)]
    pub fn primitive_rebuilds(&self) -> usize {
        self.primitive_rebuilds
    }

    #[cfg(test)]
    pub fn grid_storage_lengths(&self) -> (usize, usize, usize) {
        (
            self.grid_head.len(),
            self.grid_next.len(),
            self.grid_cells.len(),
        )
    }
}

/// Extended Trapcode Plexus configuration matching Zoidium `plexus-object.js` / `plexus-config.js`.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(super) struct TrapcodePlexusConfig {
    pub count: u32,
    pub radius: f32,
    /// Full primitive extents. `radius * 2` is used for legacy scalar-radius projects.
    pub size: [f32; 3],
    /// `0 = box`, `1 = sphere`, `2 = cylinder`, `3 = plane`, `4 = ring`.
    pub primitive_shape: u32,
    pub max_distance: f32,
    pub max_connections: u32,
    pub noise_amplitude: f32,
    pub noise_frequency: f32,
    pub point_size: f32,
    pub line_width: f32,
    pub time: f32,
    pub seed: i32,
}

pub(super) fn displace_plexus_point(
    point: &mut Vec3,
    noise_freq: f32,
    evol: f32,
    seed_f: f32,
    noise_amplitude: f32,
) {
    let nx = form_fbm(
        point.x * noise_freq,
        point.y * noise_freq,
        point.z * noise_freq,
        2,
        evol,
        seed_f,
    );
    let ny = form_fbm(
        point.x * noise_freq + 19.3,
        point.y * noise_freq + 7.1,
        point.z * noise_freq + 13.7,
        2,
        evol,
        seed_f + 4.3,
    );
    let nz = form_fbm(
        point.x * noise_freq + 37.9,
        point.y * noise_freq + 29.3,
        point.z * noise_freq + 5.9,
        2,
        evol,
        seed_f + 8.9,
    );
    *point += Vec3::new(nx, ny, nz) * noise_amplitude;
}

pub(super) fn displace_plexus_points(
    points: &mut [Vec3],
    noise_freq: f32,
    evol: f32,
    seed_f: f32,
    noise_amplitude: f32,
) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let workers = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8);
        if points.len() >= 2048 && workers > 1 {
            let chunk_len = points.len().div_ceil(workers);
            std::thread::scope(|scope| {
                for chunk in points.chunks_mut(chunk_len) {
                    scope.spawn(move || {
                        for point in chunk {
                            displace_plexus_point(point, noise_freq, evol, seed_f, noise_amplitude);
                        }
                    });
                }
            });
            return;
        }
    }
    for point in points {
        displace_plexus_point(point, noise_freq, evol, seed_f, noise_amplitude);
    }
}

/// Builds a Trapcode Plexus 3D proximity network. Primitive points and the
/// uniform-grid link search reuse `workspace`; only the final render mesh is
/// freshly encoded when the evaluated geometry changes.
pub(super) fn build_trapcode_plexus_mesh_ex(
    cfg: &TrapcodePlexusConfig,
    workspace: &mut PlexusWorkspace,
) -> MeshData {
    workspace.set_primitive_points(cfg.count, cfg.primitive_shape, cfg.size);
    let n = workspace.points.len();
    if n == 0 {
        return MeshData::empty();
    }
    let max_dist = cfg.max_distance.max(0.0);
    let beam_r = cfg.line_width.clamp(0.04, 4.0);
    let node_r = cfg.point_size.clamp(0.08, 6.0);
    let seed_f = cfg.seed as f32 * 0.917;
    let noise_freq = cfg.noise_frequency.max(0.005);
    let evol = cfg.time * 0.7;

    if cfg.noise_amplitude.abs() > 1e-5 {
        displace_plexus_points(
            &mut workspace.points,
            noise_freq,
            evol,
            seed_f,
            cfg.noise_amplitude,
        );
    }

    workspace.build_distance_edges(max_dist, cfg.max_connections);

    let unit_node = build_octahedron(node_r, 0);
    let mut vertices = Vec::with_capacity(n * unit_node.vertices.len());
    let mut colors = Vec::with_capacity(n * unit_node.vertices.len());
    let mut indices = Vec::with_capacity(n * unit_node.indices.len());

    // Emit octahedral point nodes at every source point, including points beyond
    // the reference renderer's 12,000-point link cap.
    for &pt in &workspace.points {
        let base_v = vertices.len() as u32;
        for v in &unit_node.vertices {
            let mut nv = *v;
            nv.position[0] += pt.x;
            nv.position[1] += pt.y;
            nv.position[2] += pt.z;
            vertices.push(nv);
            colors.push([1.0, 1.0, 1.0, 1.0]);
        }
        for &idx in &unit_node.indices {
            indices.push(base_v + idx);
        }
    }

    for edge in &workspace.edges {
        let dist_frac = (edge.distance_squared.sqrt() / max_dist.max(0.0001)).clamp(0.0, 1.0);
        let falloff = (1.0 - dist_frac * 0.62).clamp(0.38, 1.0);
        let w = beam_r * (0.65 + 0.35 * falloff);
        let beam_col = [falloff, falloff, (falloff * 1.05).min(1.0), 1.0];
        push_crossed_beam(
            &mut vertices,
            &mut colors,
            &mut indices,
            workspace.points[edge.a],
            workspace.points[edge.b],
            w,
            beam_col,
            beam_col,
        );
    }

    MeshData::with_colors(vertices, indices, colors)
}

#[allow(dead_code)]
pub(super) fn build_trapcode_plexus_mesh(
    count: u32,
    radius: f32,
    max_dist: f32,
    beam_r: f32,
    time: f32,
    seed: i32,
) -> MeshData {
    let mut workspace = PlexusWorkspace::default();
    build_trapcode_plexus_mesh_ex(
        &TrapcodePlexusConfig {
            count,
            radius,
            primitive_shape: 0,
            size: [radius * 2.0, radius * 2.0, radius * 2.0],
            max_distance: max_dist,
            max_connections: 6,
            noise_amplitude: radius * 0.14,
            noise_frequency: 0.08,
            point_size: (beam_r * 2.2).clamp(0.25, 3.0),
            line_width: beam_r,
            time,
            seed,
        },
        &mut workspace,
    )
}
