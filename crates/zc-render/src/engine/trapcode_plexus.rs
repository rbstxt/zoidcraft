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

/// Geometry-source inputs for one Plexus evaluation. Asset references are used
/// only when the cached source signature changes.
#[derive(Clone, Copy)]
pub(super) struct PlexusGeometrySpec<'a> {
    pub count: u32,
    /// `0 layers; 1 paths; 2 obj; 3 primitives; 4 instances; 5 slicer`.
    pub geometry_type: u32,
    pub primitive_shape: u32,
    pub size: [f32; 3],
    pub path_turns: f32,
    pub offset: [f32; 3],
    pub project: Option<&'a Project>,
    pub image_asset: Option<&'a str>,
    pub obj_asset: Option<&'a str>,
}

impl Default for PlexusGeometrySpec<'_> {
    fn default() -> Self {
        Self {
            count: 0,
            geometry_type: 3,
            primitive_shape: 0,
            size: [500.0, 500.0, 500.0],
            path_turns: 3.0,
            offset: [0.0; 3],
            project: None,
            image_asset: None,
            obj_asset: None,
        }
    }
}

/// Reusable CPU buffers for Plexus primitive points, the spatial hash, and links.
///
/// The vectors only grow. Rebuilding another frame therefore does not allocate in
/// the steady state, including when the animated noise moves every point.
#[derive(Default)]
pub(crate) struct PlexusWorkspace {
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
    #[cfg(test)]
    pub fn set_primitive_points(&mut self, count: u32, shape: u32, size: [f32; 3]) {
        self.set_geometry_points(PlexusGeometrySpec {
            count,
            primitive_shape: shape,
            size,
            ..PlexusGeometrySpec::default()
        });
    }

    /// Loads any reference Plexus geometry source. Procedural types are generated
    /// directly; image and OBJ sources decode only when the content-hashed input
    /// signature changes, then reuse the same cached base-point buffers as primitives.
    pub fn set_geometry_points(&mut self, inputs: PlexusGeometrySpec<'_>) {
        let count = inputs.count.min(PLEXUS_MAX_POINTS);
        let mut signature = fnv1a_hash64(b"plexus_geometry_v2");
        signature = hash_u64(
            signature,
            u64::from(count)
                ^ (u64::from(inputs.geometry_type) << 20)
                ^ (u64::from(inputs.primitive_shape) << 32),
        );
        for component in inputs.size {
            signature = hash_u64(signature, u64::from(component.to_bits()));
        }
        for component in inputs.offset {
            signature = hash_u64(signature, u64::from(component.to_bits()));
        }
        signature = hash_u64(signature, u64::from(inputs.path_turns.to_bits()));
        let mut hash_asset = |asset: Option<&str>| {
            if let Some(id) = asset.filter(|id| !id.is_empty()) {
                signature = hash_u64(signature, fnv1a_hash64(id.as_bytes()));
                let content = inputs
                    .project
                    .and_then(|project| project.assets.get(id))
                    .map_or(0, hash_asset_record);
                signature = hash_u64(signature, content);
            }
        };
        if inputs.geometry_type == 0 {
            hash_asset(inputs.image_asset);
        } else if inputs.geometry_type == 2 {
            hash_asset(inputs.obj_asset);
        }
        if self.primitive_signature != Some(signature) {
            self.generate_geometry_points(count, inputs);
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

    fn generate_geometry_points(&mut self, count: u32, inputs: PlexusGeometrySpec<'_>) {
        if count == 0 {
            self.points.clear();
            return;
        }
        match inputs.geometry_type {
            0 => {
                let sample = inputs.project.and_then(|project| {
                    inputs
                        .image_asset
                        .filter(|id| !id.is_empty())
                        .and_then(|id| decode_trapcode_image_sample(project, id, 256))
                });
                if let Some(sample) = sample {
                    let sampled =
                        sample_trapcode_image_positions(count as usize, inputs.size, &sample);
                    self.points.clear();
                    self.points.extend(sampled);
                } else {
                    // Unsettled/missing image sources fall back to the reference sphere.
                    self.generate_primitive_points(count, 1, inputs.size);
                }
            }
            1 => {
                self.points.clear();
                self.points.reserve(count as usize);
                let turns = inputs.path_turns.round().max(0.0);
                let sx = inputs.size[0].abs();
                let sy = inputs.size[1];
                let sz = inputs.size[2].abs();
                let mut radius = (sx + sz) * 0.25;
                if radius <= 0.001 {
                    radius = 100.0;
                }
                for i in 0..count as usize {
                    let t = if count > 1 {
                        i as f32 / (count - 1) as f32
                    } else {
                        0.0
                    };
                    let angle = t * TAU * turns;
                    let r = radius * (0.4 + 0.6 * t);
                    let (s, c) = angle.sin_cos();
                    self.points.push(Vec3::new(c * r, (t - 0.5) * sy, s * r));
                }
            }
            2 => {
                let vertices = inputs.project.and_then(|project| {
                    inputs
                        .obj_asset
                        .filter(|id| !id.is_empty())
                        .and_then(|id| load_trapcode_geometry_positions(project, id))
                });
                if let Some(vertices) = vertices.filter(|v| !v.is_empty()) {
                    let mut min = vertices[0];
                    let mut max = vertices[0];
                    for &v in &vertices[1..] {
                        min = min.min(v);
                        max = max.max(v);
                    }
                    let center = (min + max) * 0.5;
                    let span = (max - min).max(Vec3::splat(0.0001));
                    self.points.clear();
                    self.points.reserve(count as usize);
                    for i in 0..count as usize {
                        let vi = (i * 7919) % vertices.len();
                        let v = vertices[vi];
                        self.points.push(Vec3::new(
                            ((v.x - center.x) / span.x) * inputs.size[0],
                            ((v.y - center.y) / span.y) * inputs.size[1],
                            ((v.z - center.z) / span.z) * inputs.size[2],
                        ));
                    }
                } else {
                    // Unsettled/missing OBJ sources fall back to the reference sphere.
                    self.generate_primitive_points(count, 1, inputs.size);
                }
            }
            4 => {
                self.points.clear();
                self.points.reserve(count as usize);
                let per_axis = ((count as f32).cbrt().round() as usize).max(1);
                for i in 0..count as usize {
                    let ix = i % per_axis;
                    let iy = (i / per_axis) % per_axis;
                    let iz = i / (per_axis * per_axis);
                    let coord = |index: usize, extent: f32| {
                        if per_axis > 1 {
                            (index as f32 / (per_axis - 1) as f32 - 0.5) * extent
                        } else {
                            0.0
                        }
                    };
                    self.points.push(Vec3::new(
                        coord(ix, inputs.size[0]),
                        coord(iy, inputs.size[1]),
                        coord(iz, inputs.size[2]),
                    ));
                }
            }
            5 => {
                self.points.clear();
                let bands = ((count as f32).sqrt().round() as usize).max(1);
                let per_band = (count as usize / bands).max(1);
                self.points.reserve(bands * per_band);
                for i in 0..bands {
                    let y = (i as f32 / if bands > 1 { (bands - 1) as f32 } else { 1.0 } - 0.5)
                        * inputs.size[1];
                    for j in 0..per_band {
                        let x = (j as f32
                            / if per_band > 1 {
                                (per_band - 1) as f32
                            } else {
                                1.0
                            }
                            - 0.5)
                            * inputs.size[0];
                        let z = (trapcode_rand((i * 31 + j) as f32) - 0.5) * inputs.size[2];
                        self.points.push(Vec3::new(x, y, z));
                    }
                }
            }
            _ => self.generate_primitive_points(count, inputs.primitive_shape, inputs.size),
        }
        let offset = Vec3::from_array(inputs.offset);
        for point in &mut self.points {
            *point += offset;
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

/// Builds Trapcode Plexus point and beam instances. Primitive points and the
/// uniform-grid link search reuse `workspace`; the returned instance list is
/// uploaded through the renderer's GPU-instanced particle path.
#[cfg(test)]
pub(super) fn build_trapcode_plexus_instances_ex(
    cfg: &TrapcodePlexusConfig,
    workspace: &mut PlexusWorkspace,
) -> Vec<RenderParticleInstance> {
    build_trapcode_plexus_instances_with_geometry(
        cfg,
        workspace,
        PlexusGeometrySpec {
            count: cfg.count,
            primitive_shape: cfg.primitive_shape,
            size: cfg.size,
            ..PlexusGeometrySpec::default()
        },
    )
}

/// Builds Plexus instances from the full reference geometry-source set.
pub(super) fn build_trapcode_plexus_instances_with_geometry(
    cfg: &TrapcodePlexusConfig,
    workspace: &mut PlexusWorkspace,
    geometry: PlexusGeometrySpec<'_>,
) -> Vec<RenderParticleInstance> {
    workspace.set_geometry_points(geometry);
    let n = workspace.points.len();
    if n == 0 {
        return Vec::new();
    }
    let max_dist = cfg.max_distance.max(0.0);
    let beam_r = cfg.line_width.max(0.0);
    let node_size = cfg.point_size.clamp(0.0, 10.0);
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

    let node_count = if node_size > 1e-5 { n } else { 0 };
    let beam_count = if beam_r > 1e-5 {
        workspace.edges.len()
    } else {
        0
    };
    let mut instances = Vec::with_capacity(node_count + beam_count);

    // Emit point nodes at every source point, including points beyond the
    // reference renderer's 12,000-point link cap.
    if node_count > 0 {
        for &pt in &workspace.points {
            instances.push(RenderParticleInstance {
                position: pt.to_array(),
                size: node_size,
                rotation: 0.0,
                color: [1.0, 1.0, 1.0, 1.0],
                end_position: [0.0; 3],
                params: [0.0; 4],
            });
        }
    }

    if beam_count > 0 {
        for edge in &workspace.edges {
            let dist_frac = (edge.distance_squared.sqrt() / max_dist.max(0.0001)).clamp(0.0, 1.0);
            let falloff = (1.0 - dist_frac * 0.62).clamp(0.38, 1.0);
            let width = beam_r * (0.65 + 0.35 * falloff);
            instances.push(RenderParticleInstance {
                position: workspace.points[edge.a].to_array(),
                size: width,
                rotation: 0.0,
                color: [falloff, falloff, (falloff * 1.05).min(1.0), 1.0],
                end_position: workspace.points[edge.b].to_array(),
                params: [1.0, 0.0, 0.0, 0.0],
            });
        }
    }

    instances
}
