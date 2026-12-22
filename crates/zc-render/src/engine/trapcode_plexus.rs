use super::*;

/// Maximum source points accepted by the reference Plexus geometry object.
pub(super) const PLEXUS_MAX_POINTS: u32 = 60_000;
/// Links are evaluated for the first 12,000 points, matching Zoidium's renderer cap.
pub(super) const PLEXUS_MAX_LINK_POINTS: usize = 12_000;
pub(super) const PLEXUS_MAX_CONNECTIONS: u32 = 10;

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
}

impl PlexusWorkspace {
    /// Generates the reference primitive source exactly up to `PLEXUS_MAX_POINTS`.
    /// Indexes are `0 = box`, `1 = sphere`, `2 = cylinder`, `3 = plane`, `4 = ring`.
    pub fn set_primitive_points(&mut self, count: u32, shape: u32, size: [f32; 3]) {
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
    pub fn grid_storage_lengths(&self) -> (usize, usize, usize) {
        (
            self.grid_head.len(),
            self.grid_next.len(),
            self.grid_cells.len(),
        )
    }
}
