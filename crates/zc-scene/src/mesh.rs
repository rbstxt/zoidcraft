use std::f32::consts::{FRAC_PI_2, PI, TAU};

use bytemuck::{Pod, Zeroable};
use zc_geom::{Aabb3, Mat4, Vec2, Vec3, Vec4};

/// GPU-ready 3D mesh vertex with material slot tagging (e.g. cap vs. wall/bevel).
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct Vertex3D {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub material_slot: u32,
}

impl Vertex3D {
    #[must_use]
    pub const fn new(
        position: [f32; 3],
        normal: [f32; 3],
        uv: [f32; 2],
        material_slot: u32,
    ) -> Self {
        Self {
            position,
            normal,
            uv,
            material_slot,
        }
    }
}

/// Computes the tight axis-aligned bounding box of a vertex slice.
#[must_use]
pub fn compute_bounds(vertices: &[Vertex3D]) -> Aabb3 {
    let Some(first) = vertices.first() else {
        return Aabb3 {
            min: Vec3::ZERO,
            max: Vec3::ZERO,
        };
    };

    let mut min = Vec3::from_array(first.position);
    let mut max = min;
    for v in &vertices[1..] {
        let p = Vec3::from_array(v.position);
        min = min.min(p);
        max = max.max(p);
    }
    Aabb3 { min, max }
}

/// Whole-text UV frame for a mesh built as one glyph at the local origin.
///
/// `offset` is the glyph pen position in the unsplit text layout. `bounds` is the unsplit
/// text geometry bounds in the same space. Material+ uses both so split Text+ glyphs keep
/// the texture scale and placement of the whole word.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct UvReferenceFrame {
    pub offset: Vec2,
    pub bounds: Aabb3,
}

/// Indexed triangle mesh with axis-aligned bounds and optional per-vertex RGBA colors.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshData {
    pub vertices: Vec<Vertex3D>,
    pub indices: Vec<u32>,
    pub bounds: Aabb3,
    /// Optional linear RGBA vertex colors (1:1 with `vertices` when populated, empty when unused).
    pub colors: Vec<[f32; 4]>,
}

impl MeshData {
    /// Creates a mesh and computes its bounding box from `vertices`.
    #[must_use]
    pub fn new(vertices: Vec<Vertex3D>, indices: Vec<u32>) -> Self {
        let bounds = compute_bounds(&vertices);
        Self {
            vertices,
            indices,
            bounds,
            colors: Vec::new(),
        }
    }

    /// Creates a mesh with explicit per-vertex RGBA colors and computes its bounding box.
    #[must_use]
    pub fn with_colors(vertices: Vec<Vertex3D>, indices: Vec<u32>, colors: Vec<[f32; 4]>) -> Self {
        let bounds = compute_bounds(&vertices);
        Self {
            vertices,
            indices,
            bounds,
            colors,
        }
    }

    /// Creates an empty mesh with zero bounds.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            bounds: Aabb3 {
                min: Vec3::ZERO,
                max: Vec3::ZERO,
            },
            colors: Vec::new(),
        }
    }

    /// Returns the number of triangles in this mesh.
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Recomputes `self.bounds` from current vertex positions.
    pub fn recompute_bounds(&mut self) {
        self.bounds = compute_bounds(&self.vertices);
    }

    /// Translates every vertex by `offset` and updates `self.bounds`.
    pub fn translate(&mut self, offset: Vec3) {
        if self.vertices.is_empty() {
            return;
        }
        for v in &mut self.vertices {
            let p = Vec3::from_array(v.position) + offset;
            v.position = p.to_array();
        }
        self.bounds = Aabb3 {
            min: self.bounds.min + offset,
            max: self.bounds.max + offset,
        };
    }

    /// Centers the mesh around the origin using its current AABB midpoint.
    pub fn center_at_origin(&mut self) {
        if self.vertices.is_empty() {
            return;
        }
        self.recompute_bounds();
        let center = (self.bounds.min + self.bounds.max) * 0.5;
        if center != Vec3::ZERO {
            self.translate(-center);
        }
    }

    /// Splits shared vertices per triangle and assigns exact geometric flat normals.
    pub fn compute_flat_normals(&mut self) {
        let tri_count = self.indices.len() / 3;
        let has_colors = self.colors.len() == self.vertices.len() && !self.colors.is_empty();
        let mut out_verts = Vec::with_capacity(tri_count * 3);
        let mut out_indices = Vec::with_capacity(tri_count * 3);
        let mut out_colors = if has_colors {
            Vec::with_capacity(tri_count * 3)
        } else {
            Vec::new()
        };

        for tri in self.indices.as_chunks::<3>().0 {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if i0 >= self.vertices.len() || i1 >= self.vertices.len() || i2 >= self.vertices.len() {
                continue;
            }
            let mut v0 = self.vertices[i0];
            let mut v1 = self.vertices[i1];
            let mut v2 = self.vertices[i2];

            let p0 = Vec3::from_array(v0.position);
            let p1 = Vec3::from_array(v1.position);
            let p2 = Vec3::from_array(v2.position);
            let cross = (p1 - p0).cross(p2 - p0);
            let n = if cross.length_squared() > 1e-12 {
                cross.normalize()
            } else {
                Vec3::Z
            };
            let n_arr = n.to_array();
            v0.normal = n_arr;
            v1.normal = n_arr;
            v2.normal = n_arr;

            let base = out_verts.len() as u32;
            out_verts.push(v0);
            out_verts.push(v1);
            out_verts.push(v2);
            if has_colors {
                out_colors.push(self.colors[i0]);
                out_colors.push(self.colors[i1]);
                out_colors.push(self.colors[i2]);
            }
            out_indices.push(base);
            out_indices.push(base + 1);
            out_indices.push(base + 2);
        }

        self.vertices = out_verts;
        self.indices = out_indices;
        self.colors = out_colors;
        self.recompute_bounds();
    }

    /// Computes area-weighted smooth vertex normals from incident triangles.
    pub fn compute_smooth_normals(&mut self) {
        let mut accum = vec![Vec3::ZERO; self.vertices.len()];
        for tri in self.indices.as_chunks::<3>().0 {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if i0 >= self.vertices.len() || i1 >= self.vertices.len() || i2 >= self.vertices.len() {
                continue;
            }
            let p0 = Vec3::from_array(self.vertices[i0].position);
            let p1 = Vec3::from_array(self.vertices[i1].position);
            let p2 = Vec3::from_array(self.vertices[i2].position);
            let weighted_n = (p1 - p0).cross(p2 - p0);
            accum[i0] += weighted_n;
            accum[i1] += weighted_n;
            accum[i2] += weighted_n;
        }

        for (v, n) in self.vertices.iter_mut().zip(accum) {
            let unit = if n.length_squared() > 1e-12 {
                n.normalize()
            } else {
                Vec3::Z
            };
            v.normal = unit.to_array();
        }
    }

    /// Transforms vertex positions and normals by a 4x4 affine matrix.
    ///
    /// Uses the inverse-transpose of the upper-left 3x3 for normals and flips triangle
    /// winding when the matrix has negative determinant (mirroring).
    pub fn apply_matrix(&mut self, matrix: Mat4) {
        let linear = Mat4::from_cols(
            matrix.x_axis.truncate().extend(0.0),
            matrix.y_axis.truncate().extend(0.0),
            matrix.z_axis.truncate().extend(0.0),
            Vec4::W,
        );
        let det = linear.determinant();
        let normal_mat = if det.abs() > 1e-12 {
            linear.inverse().transpose()
        } else {
            linear
        };

        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for v in &mut self.vertices {
            let p = matrix.transform_point3(Vec3::from_array(v.position));
            v.position = p.to_array();
            min = min.min(p);
            max = max.max(p);

            let n = normal_mat.transform_vector3(Vec3::from_array(v.normal));
            let unit = if n.length_squared() > 1e-12 {
                n.normalize()
            } else {
                Vec3::Z
            };
            v.normal = unit.to_array();
        }

        if det < 0.0 {
            for tri in self.indices.as_chunks_mut::<3>().0 {
                tri.swap(1, 2);
            }
        }

        self.bounds = if self.vertices.is_empty() {
            Aabb3 {
                min: Vec3::ZERO,
                max: Vec3::ZERO,
            }
        } else {
            Aabb3 { min, max }
        };
    }

    /// Uniform 4-way barycentric triangle subdivision (`1, 4, 16, 64, 256` triangles per source
    /// triangle), matching Zoidium `effector-core.js:subdivideStage`.
    #[must_use]
    pub fn subdivide_quadrisect(&self, polygon_count: u32) -> Self {
        subdivide_mesh(self, polygon_count)
    }

    /// Appends another mesh into `self`, offsetting indices and updating bounds in O(1).
    pub fn merge(&mut self, other: &MeshData) {
        if other.vertices.is_empty() {
            return;
        }
        let prev_len = self.vertices.len();
        let base = prev_len as u32;
        let self_has = self.colors.len() == prev_len && !self.colors.is_empty();
        let other_has = other.colors.len() == other.vertices.len() && !other.colors.is_empty();
        if self_has || other_has {
            if !self_has {
                self.colors.resize(prev_len, [1.0, 1.0, 1.0, 1.0]);
            }
            if other_has {
                self.colors.extend_from_slice(&other.colors);
            } else {
                self.colors
                    .resize(prev_len + other.vertices.len(), [1.0, 1.0, 1.0, 1.0]);
            }
        }
        self.vertices.extend_from_slice(&other.vertices);
        self.indices.extend(other.indices.iter().map(|&i| i + base));
        if prev_len == 0 {
            self.bounds = other.bounds;
        } else {
            self.bounds = Aabb3 {
                min: self.bounds.min.min(other.bounds.min),
                max: self.bounds.max.max(other.bounds.max),
            };
        }
    }

    /// Appends a matrix-transformed copy of `other` into `self` without intermediate cloning.
    pub(crate) fn merge_transformed(&mut self, other: &MeshData, matrix: Mat4) {
        if other.vertices.is_empty() {
            return;
        }
        let prev_len = self.vertices.len();
        let base = prev_len as u32;
        let self_has = self.colors.len() == prev_len && !self.colors.is_empty();
        let other_has = other.colors.len() == other.vertices.len() && !other.colors.is_empty();
        if self_has || other_has {
            if !self_has {
                self.colors.resize(prev_len, [1.0, 1.0, 1.0, 1.0]);
            }
            if other_has {
                self.colors.extend_from_slice(&other.colors);
            } else {
                self.colors
                    .resize(prev_len + other.vertices.len(), [1.0, 1.0, 1.0, 1.0]);
            }
        }

        let linear = Mat4::from_cols(
            matrix.x_axis.truncate().extend(0.0),
            matrix.y_axis.truncate().extend(0.0),
            matrix.z_axis.truncate().extend(0.0),
            Vec4::W,
        );
        let det = linear.determinant();
        let normal_mat = if det.abs() > 1e-12 {
            linear.inverse().transpose()
        } else {
            linear
        };

        let mut min = if prev_len == 0 {
            Vec3::splat(f32::INFINITY)
        } else {
            self.bounds.min
        };
        let mut max = if prev_len == 0 {
            Vec3::splat(f32::NEG_INFINITY)
        } else {
            self.bounds.max
        };

        self.vertices.reserve(other.vertices.len());
        for v in &other.vertices {
            let p = matrix.transform_point3(Vec3::from_array(v.position));
            min = min.min(p);
            max = max.max(p);
            let n = normal_mat.transform_vector3(Vec3::from_array(v.normal));
            let unit = if n.length_squared() > 1e-12 {
                n.normalize()
            } else {
                Vec3::Z
            };
            self.vertices.push(Vertex3D::new(
                p.to_array(),
                unit.to_array(),
                v.uv,
                v.material_slot,
            ));
        }

        self.indices.reserve(other.indices.len());
        if det < 0.0 {
            let (chunks, rem) = other.indices.as_chunks::<3>();
            for tri in chunks {
                self.indices
                    .extend_from_slice(&[tri[0] + base, tri[2] + base, tri[1] + base]);
            }
            for &i in rem {
                self.indices.push(i + base);
            }
        } else {
            self.indices.extend(other.indices.iter().map(|&i| i + base));
        }
        self.bounds = Aabb3 { min, max };
    }
}

/// Maximum triangle budget for smooth effector subdivision (`effector-core.js:8`).
pub const MAX_SMOOTH_TRIANGLES: usize = 400_000;

/// Snaps a requested per-triangle polygon count to the nearest power of 4 in `[1, 256]`
/// (`4^0..=4^4`), matching Zoidium `subdivisionPolygons`.
#[must_use]
pub fn subdivision_polygons(value: u32) -> u32 {
    let v = value.max(1) as f64;
    let level = (v.ln() / 4.0_f64.ln()).round().clamp(0.0, 4.0) as u32;
    4_u32.pow(level)
}

/// Caps subdivision so `source_triangles * polygons <= MAX_SMOOTH_TRIANGLES`
/// (`effector-core.js:366-371` & `effector-mesh.js:315-318`).
#[must_use]
pub fn budget_subdivision(requested: u32, source_triangles: usize) -> u32 {
    let budget = (MAX_SMOOTH_TRIANGLES / source_triangles.max(1)) as u32;
    let mut count = subdivision_polygons(requested);
    while count > budget && count > 1 {
        count /= 4;
    }
    if count < 4 { 1 } else { count }
}

/// Refines every triangle in `mesh` into `subdivision_polygons(polygon_count)` smaller triangles
/// via uniform 4-way midpoint quadrisection (up to `4^4 = 256x`), linearly interpolating vertex
/// positions, normals, and UVs while preserving `material_slot`.
#[must_use]
pub fn subdivide_mesh(mesh: &MeshData, polygon_count: u32) -> MeshData {
    let source_tris = mesh.indices.len() / 3;
    let target = budget_subdivision(polygon_count, source_tris);
    if target <= 1 || source_tris == 0 || mesh.vertices.is_empty() {
        return mesh.clone();
    }

    // Build barycentric template by repeated 4-way midpoint splitting.
    let mut template: Vec<[[f32; 3]; 3]> =
        vec![[[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]];
    while template.len() * 4 <= target as usize {
        let mut next = Vec::with_capacity(template.len() * 4);
        for [a, b, c] in template {
            let ab = [
                0.5 * (a[0] + b[0]),
                0.5 * (a[1] + b[1]),
                0.5 * (a[2] + b[2]),
            ];
            let bc = [
                0.5 * (b[0] + c[0]),
                0.5 * (b[1] + c[1]),
                0.5 * (b[2] + c[2]),
            ];
            let ca = [
                0.5 * (c[0] + a[0]),
                0.5 * (c[1] + a[1]),
                0.5 * (c[2] + a[2]),
            ];
            next.push([a, ab, ca]);
            next.push([ab, b, bc]);
            next.push([ca, bc, c]);
            next.push([ab, bc, ca]);
        }
        template = next;
    }

    let out_vert_count = source_tris * template.len() * 3;
    let has_colors = mesh.colors.len() == mesh.vertices.len() && !mesh.colors.is_empty();
    let mut vertices = Vec::with_capacity(out_vert_count);
    let mut indices = Vec::with_capacity(out_vert_count);
    let mut colors = if has_colors {
        Vec::with_capacity(out_vert_count)
    } else {
        Vec::new()
    };

    for tri in mesh.indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= mesh.vertices.len() || i1 >= mesh.vertices.len() || i2 >= mesh.vertices.len() {
            continue;
        }
        let v0 = mesh.vertices[i0];
        let v1 = mesh.vertices[i1];
        let v2 = mesh.vertices[i2];
        let slot = v0.material_slot;
        let c0 = if has_colors {
            mesh.colors[i0]
        } else {
            [1.0; 4]
        };
        let c1 = if has_colors {
            mesh.colors[i1]
        } else {
            [1.0; 4]
        };
        let c2 = if has_colors {
            mesh.colors[i2]
        } else {
            [1.0; 4]
        };

        let flat_normal = v0.normal == v1.normal && v0.normal == v2.normal;
        for sub in &template {
            let base = vertices.len() as u32;
            for w in sub {
                let pos = [
                    w[0] * v0.position[0] + w[1] * v1.position[0] + w[2] * v2.position[0],
                    w[0] * v0.position[1] + w[1] * v1.position[1] + w[2] * v2.position[1],
                    w[0] * v0.position[2] + w[1] * v1.position[2] + w[2] * v2.position[2],
                ];
                let n = if flat_normal {
                    v0.normal
                } else {
                    let raw_n = Vec3::new(
                        w[0] * v0.normal[0] + w[1] * v1.normal[0] + w[2] * v2.normal[0],
                        w[0] * v0.normal[1] + w[1] * v1.normal[1] + w[2] * v2.normal[1],
                        w[0] * v0.normal[2] + w[1] * v1.normal[2] + w[2] * v2.normal[2],
                    );
                    if raw_n.length_squared() > 1e-12 {
                        raw_n.normalize().to_array()
                    } else {
                        v0.normal
                    }
                };
                let uv = [
                    w[0] * v0.uv[0] + w[1] * v1.uv[0] + w[2] * v2.uv[0],
                    w[0] * v0.uv[1] + w[1] * v1.uv[1] + w[2] * v2.uv[1],
                ];
                vertices.push(Vertex3D::new(pos, n, uv, slot));
                if has_colors {
                    colors.push([
                        w[0] * c0[0] + w[1] * c1[0] + w[2] * c2[0],
                        w[0] * c0[1] + w[1] * c1[1] + w[2] * c2[1],
                        w[0] * c0[2] + w[1] * c1[2] + w[2] * c2[2],
                        w[0] * c0[3] + w[1] * c1[3] + w[2] * c2[3],
                    ]);
                }
            }
            indices.push(base);
            indices.push(base + 1);
            indices.push(base + 2);
        }
    }

    MeshData::with_colors(vertices, indices, colors)
}

/// CM3 `Box` (`objectType = 1`): axis-aligned box centered at the origin.
#[must_use]
pub fn build_box(width: f32, height: f32, depth: f32) -> MeshData {
    let hx = width.max(0.0) * 0.5;
    let hy = height.max(0.0) * 0.5;
    let hz = depth.max(0.0) * 0.5;

    let faces: [(Vec3, Vec3, Vec3, f32, f32, f32); 6] = [
        (Vec3::Z, Vec3::X, Vec3::Y, hx, hy, hz),
        (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y, hx, hy, hz),
        (Vec3::X, Vec3::NEG_Z, Vec3::Y, hz, hy, hx),
        (Vec3::NEG_X, Vec3::Z, Vec3::Y, hz, hy, hx),
        (Vec3::Y, Vec3::X, Vec3::NEG_Z, hx, hz, hy),
        (Vec3::NEG_Y, Vec3::X, Vec3::Z, hx, hz, hy),
    ];

    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);

    for (normal, right, up, half_u, half_v, half_n) in faces {
        let base = vertices.len() as u32;
        let center = normal * half_n;
        let r = right * half_u;
        let u = up * half_v;
        let n_arr = normal.to_array();

        vertices.push(Vertex3D::new(
            (center - r - u).to_array(),
            n_arr,
            [0.0, 0.0],
            0,
        ));
        vertices.push(Vertex3D::new(
            (center + r - u).to_array(),
            n_arr,
            [1.0, 0.0],
            0,
        ));
        vertices.push(Vertex3D::new(
            (center + r + u).to_array(),
            n_arr,
            [1.0, 1.0],
            0,
        ));
        vertices.push(Vertex3D::new(
            (center - r + u).to_array(),
            n_arr,
            [0.0, 1.0],
            0,
        ));

        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    MeshData::new(vertices, indices)
}

/// CM3 `Cylinder` (`objectType = 2`): cylinder, frustum, or cone along Y centered at the origin.
#[must_use]
pub fn build_cylinder(
    top_radius: f32,
    bottom_radius: f32,
    height: f32,
    radial_segments: u32,
    open_ended: bool,
) -> MeshData {
    let r_top = top_radius.max(0.0);
    let r_bot = bottom_radius.max(0.0);
    let h = height.max(0.0);
    let half_h = h * 0.5;
    let segs = radial_segments.max(3);

    let stride = segs + 1;
    let cap_count =
        usize::from(!open_ended && r_top > 1e-6) + usize::from(!open_ended && r_bot > 1e-6);
    let mut vertices =
        Vec::with_capacity((2 * stride) as usize + cap_count * (stride as usize + 1));
    let mut indices = Vec::with_capacity((segs * (6 + cap_count as u32 * 3)) as usize);

    let circle_sc: Vec<(f32, f32, f32)> = (0..=segs)
        .map(|i| {
            let u_coord = i as f32 / segs as f32;
            let (sin_t, cos_t) = (u_coord * TAU).sin_cos();
            (u_coord, sin_t, cos_t)
        })
        .collect();

    let slope = if h > 1e-6 { (r_bot - r_top) / h } else { 0.0 };
    let inv_n_len = 1.0 / (1.0 + slope * slope).sqrt();
    let ny = slope * inv_n_len;

    // Side wall: two rows (bottom = 0, top = 1)
    let side_base = vertices.len() as u32;
    for row in 0..2_u32 {
        let v_coord = row as f32;
        let y = if row == 0 { -half_h } else { half_h };
        let r = if row == 0 { r_bot } else { r_top };
        for &(u_coord, sin_t, cos_t) in &circle_sc {
            let pos = [r * sin_t, y, r * cos_t];
            let n_arr = [sin_t * inv_n_len, ny, cos_t * inv_n_len];
            vertices.push(Vertex3D::new(pos, n_arr, [u_coord, v_coord], 0));
        }
    }

    for i in 0..segs {
        let b0 = side_base + i;
        let b1 = side_base + i + 1;
        let t0 = side_base + stride + i;
        let t1 = side_base + stride + i + 1;
        if r_bot > 1e-6 {
            indices.extend_from_slice(&[b0, b1, t1]);
        }
        if r_top > 1e-6 {
            indices.extend_from_slice(&[b0, t1, t0]);
        }
    }

    if !open_ended {
        if r_top > 1e-6 {
            add_cylinder_cap(&mut vertices, &mut indices, r_top, half_h, &circle_sc, true);
        }
        if r_bot > 1e-6 {
            add_cylinder_cap(
                &mut vertices,
                &mut indices,
                r_bot,
                -half_h,
                &circle_sc,
                false,
            );
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    mesh.center_at_origin();
    mesh
}

fn add_cylinder_cap(
    vertices: &mut Vec<Vertex3D>,
    indices: &mut Vec<u32>,
    radius: f32,
    y: f32,
    circle_sc: &[(f32, f32, f32)],
    is_top: bool,
) {
    let normal = if is_top {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, -1.0, 0.0]
    };
    let center_idx = vertices.len() as u32;
    vertices.push(Vertex3D::new([0.0, y, 0.0], normal, [0.5, 0.5], 0));

    let ring_start = vertices.len() as u32;
    for &(_, sin_t, cos_t) in circle_sc {
        let u = 0.5 + 0.5 * sin_t;
        let v = if is_top {
            0.5 + 0.5 * cos_t
        } else {
            0.5 - 0.5 * cos_t
        };
        vertices.push(Vertex3D::new(
            [radius * sin_t, y, radius * cos_t],
            normal,
            [u, v],
            0,
        ));
    }

    let segs = (circle_sc.len() - 1) as u32;
    for i in 0..segs {
        let r0 = ring_start + i;
        let r1 = ring_start + i + 1;
        if is_top {
            indices.extend_from_slice(&[center_idx, r0, r1]);
        } else {
            indices.extend_from_slice(&[center_idx, r1, r0]);
        }
    }
}

/// CM3 `Rectangle` (`objectType = 3`): 1x1 quad in the XY plane facing `+Z`.
#[must_use]
pub fn build_rectangle(width: f32, height: f32) -> MeshData {
    let hx = width.max(0.0) * 0.5;
    let hy = height.max(0.0) * 0.5;
    let n = [0.0, 0.0, 1.0];

    let vertices = vec![
        Vertex3D::new([-hx, -hy, 0.0], n, [0.0, 0.0], 0),
        Vertex3D::new([hx, -hy, 0.0], n, [1.0, 0.0], 0),
        Vertex3D::new([hx, hy, 0.0], n, [1.0, 1.0], 0),
        Vertex3D::new([-hx, hy, 0.0], n, [0.0, 1.0], 0),
    ];
    let indices = vec![0, 1, 2, 0, 2, 3];
    MeshData::new(vertices, indices)
}

/// CM3 `Circle` (`objectType = 4`): disk in the XY plane facing `+Z`.
#[must_use]
pub fn build_circle(radius: f32, segments: u32) -> MeshData {
    let r = radius.max(0.0);
    let segs = segments.max(3);
    let n = [0.0, 0.0, 1.0];

    let mut vertices = Vec::with_capacity((segs + 2) as usize);
    let mut indices = Vec::with_capacity((segs * 3) as usize);

    vertices.push(Vertex3D::new([0.0, 0.0, 0.0], n, [0.5, 0.5], 0));
    for i in 0..=segs {
        let theta = (i as f32 / segs as f32) * TAU;
        let cos_t = theta.cos();
        let sin_t = theta.sin();
        vertices.push(Vertex3D::new(
            [r * cos_t, r * sin_t, 0.0],
            n,
            [0.5 + 0.5 * cos_t, 0.5 + 0.5 * sin_t],
            0,
        ));
    }

    for i in 0..segs {
        indices.extend_from_slice(&[0, 1 + i, 2 + i]);
    }

    let mut mesh = MeshData::new(vertices, indices);
    mesh.center_at_origin();
    mesh
}

/// CM3 `Sphere` (`objectType = 5`): UV sphere centered at the origin.
#[must_use]
pub fn build_sphere(radius: f32, width_segments: u32, height_segments: u32) -> MeshData {
    let r = radius.max(0.0);
    let w_segs = width_segments.max(3);
    let h_segs = height_segments.max(2);

    let mut vertices = Vec::with_capacity(((w_segs + 1) * (h_segs + 1)) as usize);
    let mut indices = Vec::with_capacity((w_segs * h_segs * 6) as usize);

    let phi_sc: Vec<(f32, f32, f32)> = (0..=w_segs)
        .map(|ix| {
            let u = ix as f32 / w_segs as f32;
            let (sin_p, cos_p) = (u * TAU).sin_cos();
            (u, sin_p, cos_p)
        })
        .collect();

    for iy in 0..=h_segs {
        let v = iy as f32 / h_segs as f32;
        let (sin_t, cos_t) = (v * PI).sin_cos();
        let v_inv = 1.0 - v;

        for &(u, sin_p, cos_p) in &phi_sc {
            let nx = sin_t * sin_p;
            let ny = cos_t;
            let nz = sin_t * cos_p;
            vertices.push(Vertex3D::new(
                [r * nx, r * ny, r * nz],
                [nx, ny, nz],
                [u, v_inv],
                0,
            ));
        }
    }

    let stride = w_segs + 1;
    for iy in 0..h_segs {
        for ix in 0..w_segs {
            let a = iy * stride + ix;
            let b = (iy + 1) * stride + ix;
            let c = (iy + 1) * stride + ix + 1;
            let d = iy * stride + ix + 1;
            if iy != h_segs - 1 {
                indices.extend_from_slice(&[a, b, c]);
            }
            if iy != 0 {
                indices.extend_from_slice(&[a, c, d]);
            }
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    mesh.center_at_origin();
    mesh
}

/// CM3 `Donut` (`objectType = 6`): torus in the XY plane centered at the origin.
#[must_use]
pub fn build_donut(
    major_radius: f32,
    tube_radius: f32,
    radial_segments: u32,
    tubular_segments: u32,
) -> MeshData {
    let big_r = major_radius.max(0.0);
    let small_r = tube_radius.max(0.0);
    let r_segs = radial_segments.max(3);
    let t_segs = tubular_segments.max(3);

    let mut vertices = Vec::with_capacity(((t_segs + 1) * (r_segs + 1)) as usize);
    let mut indices = Vec::with_capacity((t_segs * r_segs * 6) as usize);

    let v_sc: Vec<(f32, f32, f32)> = (0..=r_segs)
        .map(|iv| {
            let v_frac = iv as f32 / r_segs as f32;
            let (sin_v, cos_v) = (v_frac * TAU).sin_cos();
            (v_frac, sin_v, cos_v)
        })
        .collect();

    for iu in 0..=t_segs {
        let u_frac = iu as f32 / t_segs as f32;
        let (sin_u, cos_u) = (u_frac * TAU).sin_cos();

        for &(v_frac, sin_v, cos_v) in &v_sc {
            let radial = big_r + small_r * cos_v;
            let pos = [radial * cos_u, radial * sin_u, small_r * sin_v];
            let normal = [cos_v * cos_u, cos_v * sin_u, sin_v];
            vertices.push(Vertex3D::new(pos, normal, [u_frac, v_frac], 0));
        }
    }

    let stride = r_segs + 1;
    for iu in 0..t_segs {
        for iv in 0..r_segs {
            let a = iu * stride + iv;
            let b = (iu + 1) * stride + iv;
            let c = (iu + 1) * stride + iv + 1;
            let d = iu * stride + iv + 1;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    mesh.center_at_origin();
    mesh
}

/// Evaluates a uniform Catmull-Rom spline segment for `t in [0, 1]`.
#[must_use]
fn catmull_rom_vec3(p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, t: f32) -> Vec3 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

/// Evaluates an open Catmull-Rom spline over `control_points` at normalized parameter `u in [0, 1]`.
fn sample_catmull_rom_chain(control_points: &[Vec3], u: f32) -> Vec3 {
    let n = control_points.len();
    debug_assert!(n >= 2);
    let seg_count = (n - 1) as f32;
    let scaled = u.clamp(0.0, 1.0) * seg_count;
    let idx = (scaled.floor() as usize).min(n - 2);
    let local_t = (scaled - idx as f32).clamp(0.0, 1.0);

    let p1 = control_points[idx];
    let p2 = control_points[idx + 1];
    let p0 = if idx == 0 {
        p1 + (p1 - p2)
    } else {
        control_points[idx - 1]
    };
    let p3 = if idx + 2 >= n {
        p2 + (p2 - p1)
    } else {
        control_points[idx + 2]
    };
    catmull_rom_vec3(p0, p1, p2, p3, local_t)
}

/// CM3 `Wire` (`objectType = 7`): circular tube along a Catmull-Rom helix, auto-centered.
#[must_use]
pub fn build_wire(
    size: Vec3,
    thickness: f32,
    loops: u32,
    inner_segs: u32,
    outer_segs: u32,
) -> MeshData {
    let loops = loops.max(1);
    let inner = inner_segs.max(3);
    let outer = outer_segs.max(3);
    let radius = thickness.max(1e-4);

    // Exact CM3 `PZ.object3d.shape.generatePresetGeometry` case 7:
    // `for (let e = 0; e < loops * outer; e++)` (NOT `loops * outer + 1`).
    let point_count = ((loops * outer) as usize).max(2);
    let mut control_points = Vec::with_capacity(point_count);
    for k in 0..point_count {
        let frac = k as f32 / outer as f32;
        let angle = TAU * frac;
        control_points.push(Vec3::new(
            size.x * angle.cos(),
            size.y * angle.sin(),
            size.z * frac,
        ));
    }

    let steps = (10 * outer).max(4) as usize;
    let mut spine = Vec::with_capacity(steps + 1);
    for s in 0..=steps {
        let u = s as f32 / steps as f32;
        spine.push(sample_catmull_rom_chain(&control_points, u));
    }

    // Parallel-transport frames along the spline so the cross-section never twists wildly.
    let mut tangents = Vec::with_capacity(spine.len());
    for i in 0..spine.len() {
        let raw = if i == 0 {
            spine[1] - spine[0]
        } else if i == spine.len() - 1 {
            spine[i] - spine[i - 1]
        } else {
            spine[i + 1] - spine[i - 1]
        };
        let t = if raw.length_squared() > 1e-12 {
            raw.normalize()
        } else {
            Vec3::Z
        };
        tangents.push(t);
    }

    let mut normals = Vec::with_capacity(spine.len());
    let mut binormals = Vec::with_capacity(spine.len());

    let t0 = tangents[0];
    let ref_axis = if t0.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let mut prev_n = t0.cross(ref_axis).normalize_or_zero();
    if prev_n.length_squared() < 1e-12 {
        prev_n = Vec3::Y;
    }
    normals.push(prev_n);
    binormals.push(t0.cross(prev_n).normalize_or_zero());

    for i in 1..spine.len() {
        let prev_t = tangents[i - 1];
        let curr_t = tangents[i];
        let rot_axis = prev_t.cross(curr_t);
        let n = if rot_axis.length_squared() > 1e-10 {
            let axis = rot_axis.normalize();
            let angle = prev_t.dot(curr_t).clamp(-1.0, 1.0).acos();
            let rot = Mat4::from_axis_angle(axis, angle);
            rot.transform_vector3(prev_n).normalize_or_zero()
        } else {
            prev_n
        };
        // Re-orthogonalize against curr_t
        let n = (n - curr_t * n.dot(curr_t)).normalize_or_zero();
        let n = if n.length_squared() > 1e-12 {
            n
        } else {
            prev_n
        };
        let b = curr_t.cross(n).normalize_or_zero();
        normals.push(n);
        binormals.push(b);
        prev_n = n;
    }

    let inner_sc: Vec<(f32, f32, f32)> = (0..=inner)
        .map(|j| {
            let v = j as f32 / inner as f32;
            let (sin_t, cos_t) = (v * TAU).sin_cos();
            (v, sin_t, cos_t)
        })
        .collect();

    let mut vertices = Vec::with_capacity(spine.len() * (inner as usize + 1));
    let mut indices = Vec::with_capacity(steps * inner as usize * 6);

    for i in 0..spine.len() {
        let u = i as f32 / steps as f32;
        let center = spine[i];
        let n_vec = normals[i];
        let b_vec = binormals[i];
        for &(v, sin_t, cos_t) in &inner_sc {
            let radial_dir = (cos_t * n_vec + sin_t * b_vec).normalize_or_zero();
            let pos = center + radial_dir * radius;
            vertices.push(Vertex3D::new(
                pos.to_array(),
                radial_dir.to_array(),
                [u, v],
                0,
            ));
        }
    }

    let stride = inner + 1;
    for i in 0..steps as u32 {
        for j in 0..inner {
            let a = i * stride + j;
            let b = i * stride + j + 1;
            let c = (i + 1) * stride + j + 1;
            let d = (i + 1) * stride + j;
            indices.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }

    let mut mesh = MeshData::new(vertices, indices);
    mesh.center_at_origin();
    mesh
}

/// Builds a CM3 `Wire` helix fitted cleanly inside a bounding box of dimensions `size`
/// (`[-size/2, +size/2]` on all three axes, accounting for tube `thickness` and `loops`).
#[must_use]
pub fn build_wire_in_bounds(
    size: Vec3,
    thickness: f32,
    loops: u32,
    inner_segs: u32,
    outer_segs: u32,
) -> MeshData {
    let loops = loops.max(1);
    let outer = outer_segs.max(3);
    let radius = thickness.max(1e-4);
    let rx = (size.x.abs() * 0.5 - radius).max(0.0);
    let ry = (size.y.abs() * 0.5 - radius).max(0.0);
    let total_spine_z = (size.z.abs() - 2.0 * radius).max(0.0);
    let max_frac = ((loops * outer - 1) as f32 / outer as f32).max(1e-4);
    let pitch_z = total_spine_z / max_frac;
    build_wire(Vec3::new(rx, ry, pitch_z), radius, loops, inner_segs, outer)
}

/// Geometry+ `RoundedBox`: axis-aligned box with smooth filleted edges and corners.
#[must_use]
pub fn build_rounded_box(
    width: f32,
    height: f32,
    depth: f32,
    radius: f32,
    segments: u32,
) -> MeshData {
    let w = width.max(0.0);
    let h = height.max(0.0);
    let d = depth.max(0.0);
    let max_r = 0.5 * w.min(h).min(d);
    let r = radius.clamp(0.0, max_r);

    if r <= 1e-5 || segments == 0 {
        return build_box(w, h, d);
    }

    let hx = w * 0.5;
    let hy = h * 0.5;
    let hz = d * 0.5;
    let inner = Vec3::new((hx - r).max(0.0), (hy - r).max(0.0), (hz - r).max(0.0));

    let axis_samples = |half_ext: f32, inner_ext: f32| -> Vec<f32> {
        let s = segments as usize;
        let mut coords = Vec::with_capacity(2 * s + 2);
        for i in 0..=s {
            let t = i as f32 / s as f32;
            coords.push(-half_ext + t * (half_ext - inner_ext));
        }
        for i in 0..=s {
            let t = i as f32 / s as f32;
            coords.push(inner_ext + t * (half_ext - inner_ext));
        }
        coords
    };

    let xs = axis_samples(hx, inner.x);
    let ys = axis_samples(hy, inner.y);
    let zs = axis_samples(hz, inner.z);

    type RoundedBoxFace<'a> = (Vec3, Vec3, Vec3, &'a [f32], &'a [f32], f32);
    let faces: [RoundedBoxFace<'_>; 6] = [
        (Vec3::Z, Vec3::X, Vec3::Y, &xs, &ys, hz),
        (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y, &xs, &ys, hz),
        (Vec3::X, Vec3::NEG_Z, Vec3::Y, &zs, &ys, hx),
        (Vec3::NEG_X, Vec3::Z, Vec3::Y, &zs, &ys, hx),
        (Vec3::Y, Vec3::X, Vec3::NEG_Z, &xs, &zs, hy),
        (Vec3::NEG_Y, Vec3::X, Vec3::Z, &xs, &zs, hy),
    ];

    let axis_len = 2 * segments as usize + 2;
    let mut vertices = Vec::with_capacity(6 * axis_len * axis_len);
    let mut indices = Vec::with_capacity(6 * (axis_len - 1) * (axis_len - 1) * 6);

    for (face_n, right, up, u_coords, v_coords, half_n) in faces {
        let cols = u_coords.len();
        let rows = v_coords.len();
        let base = vertices.len() as u32;
        let u_min = u_coords[0];
        let u_span = (u_coords[cols - 1] - u_min).max(1e-6);
        let v_min = v_coords[0];
        let v_span = (v_coords[rows - 1] - v_min).max(1e-6);

        for &vc in v_coords {
            for &uc in u_coords {
                let q = face_n * half_n + right * uc + up * vc;
                let clamped = q.clamp(-inner, inner);
                let delta = q - clamped;
                let (pos, normal) = if delta.length_squared() > 1e-12 {
                    let dir = delta.normalize();
                    (clamped + dir * r, dir)
                } else {
                    (q, face_n)
                };
                let uv = [(uc - u_min) / u_span, (vc - v_min) / v_span];
                vertices.push(Vertex3D::new(pos.to_array(), normal.to_array(), uv, 0));
            }
        }

        let stride = cols as u32;
        for row in 0..(rows as u32 - 1) {
            for col in 0..(cols as u32 - 1) {
                let a = base + row * stride + col;
                let b = base + row * stride + col + 1;
                let c = base + (row + 1) * stride + col + 1;
                let d_idx = base + (row + 1) * stride + col;
                indices.extend_from_slice(&[a, b, c, a, c, d_idx]);
            }
        }
    }

    MeshData::new(vertices, indices)
}

/// Builds a spherical/geodesic polyhedron from base vertices and triangular face indices.
fn build_polyhedron(
    base_verts: &[Vec3],
    base_faces: &[[usize; 3]],
    radius: f32,
    detail: u32,
) -> MeshData {
    let r = radius.max(0.0);
    let levels = detail.min(5);

    let mut triangles: Vec<[Vec3; 3]> = base_faces
        .iter()
        .map(|&[i0, i1, i2]| {
            let a = base_verts[i0].normalize();
            let b = base_verts[i1].normalize();
            let c = base_verts[i2].normalize();
            let centroid = a + b + c;
            if (b - a).cross(c - a).dot(centroid) >= 0.0 {
                [a, b, c]
            } else {
                [a, c, b]
            }
        })
        .collect();

    for _ in 0..levels {
        let mut next = Vec::with_capacity(triangles.len() * 4);
        for [a, b, c] in triangles {
            let ab = (a + b).normalize();
            let bc = (b + c).normalize();
            let ca = (c + a).normalize();
            next.push([a, ab, ca]);
            next.push([ab, b, bc]);
            next.push([ca, bc, c]);
            next.push([ab, bc, ca]);
        }
        triangles = next;
    }

    let mut vertices = Vec::with_capacity(triangles.len() * 3);
    let mut indices = Vec::with_capacity(triangles.len() * 3);

    for [a, b, c] in triangles {
        let face_n = (b - a).cross(c - a).normalize_or_zero();
        let base = vertices.len() as u32;
        let dirs = [a, b, c];
        let mut us = [0.0_f32; 3];
        let mut vs = [0.0_f32; 3];
        let mut is_pole = [false; 3];

        for k in 0..3 {
            let dir = dirs[k];
            is_pole[k] = dir.x.hypot(dir.z) < 1e-5;
            us[k] = 0.5 + dir.x.atan2(dir.z) / TAU;
            vs[k] = 0.5 + dir.y.clamp(-1.0, 1.0).asin() / PI;
        }

        // Unwrap triangles straddling the -Z meridian seam so U spans <= 0.5.
        let mut min_u = f32::INFINITY;
        let mut max_u = f32::NEG_INFINITY;
        for k in 0..3 {
            if !is_pole[k] {
                min_u = min_u.min(us[k]);
                max_u = max_u.max(us[k]);
            }
        }
        if max_u - min_u > 0.5 {
            for k in 0..3 {
                if !is_pole[k] && us[k] < 0.5 {
                    us[k] += 1.0;
                }
            }
        }

        // Assign polar vertices the midpoint U of the non-polar vertices in the triangle.
        for k in 0..3 {
            if is_pole[k] {
                let mut sum = 0.0_f32;
                let mut count = 0_u32;
                for m in 0..3 {
                    if m != k && !is_pole[m] {
                        sum += us[m];
                        count += 1;
                    }
                }
                if count > 0 {
                    us[k] = sum / count as f32;
                }
            }
        }

        for k in 0..3 {
            let dir = dirs[k];
            let pos = dir * r;
            let normal = if levels == 0 { face_n } else { dir };
            vertices.push(Vertex3D::new(
                pos.to_array(),
                normal.to_array(),
                [us[k], vs[k]],
                0,
            ));
        }
        indices.extend_from_slice(&[base, base + 1, base + 2]);
    }

    MeshData::new(vertices, indices)
}

/// Geometry+ `Tetrahedron`: regular tetrahedron with optional geodesic subdivision.
#[must_use]
pub fn build_tetrahedron(radius: f32, detail: u32) -> MeshData {
    let verts = [
        Vec3::new(1.0, 1.0, 1.0),
        Vec3::new(-1.0, -1.0, 1.0),
        Vec3::new(-1.0, 1.0, -1.0),
        Vec3::new(1.0, -1.0, -1.0),
    ];
    let faces = [[2, 1, 0], [0, 3, 2], [1, 3, 0], [2, 3, 1]];
    build_polyhedron(&verts, &faces, radius, detail)
}

/// Geometry+ `Octahedron`: regular octahedron with optional geodesic subdivision.
#[must_use]
pub fn build_octahedron(radius: f32, detail: u32) -> MeshData {
    let verts = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ];
    let faces = [
        [0, 2, 4],
        [0, 4, 3],
        [0, 3, 5],
        [0, 5, 2],
        [1, 2, 5],
        [1, 5, 3],
        [1, 3, 4],
        [1, 4, 2],
    ];
    build_polyhedron(&verts, &faces, radius, detail)
}

/// Geometry+ `Icosahedron`: regular icosahedron with optional geodesic subdivision.
#[must_use]
pub fn build_icosahedron(radius: f32, detail: u32) -> MeshData {
    let t = (1.0 + 5.0_f32.sqrt()) * 0.5;
    let verts = [
        Vec3::new(-1.0, t, 0.0),
        Vec3::new(1.0, t, 0.0),
        Vec3::new(-1.0, -t, 0.0),
        Vec3::new(1.0, -t, 0.0),
        Vec3::new(0.0, -1.0, t),
        Vec3::new(0.0, 1.0, t),
        Vec3::new(0.0, -1.0, -t),
        Vec3::new(0.0, 1.0, -t),
        Vec3::new(t, 0.0, -1.0),
        Vec3::new(t, 0.0, 1.0),
        Vec3::new(-t, 0.0, -1.0),
        Vec3::new(-t, 0.0, 1.0),
    ];
    let faces = [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    build_polyhedron(&verts, &faces, radius, detail)
}

/// Geometry+ `Dodecahedron`: regular dodecahedron with optional geodesic subdivision.
#[must_use]
pub fn build_dodecahedron(radius: f32, detail: u32) -> MeshData {
    let t = (1.0 + 5.0_f32.sqrt()) * 0.5;
    let r = 1.0 / t;
    let verts = [
        // Cube vertices (0..8)
        Vec3::new(-1.0, -1.0, -1.0),
        Vec3::new(-1.0, -1.0, 1.0),
        Vec3::new(-1.0, 1.0, -1.0),
        Vec3::new(-1.0, 1.0, 1.0),
        Vec3::new(1.0, -1.0, -1.0),
        Vec3::new(1.0, -1.0, 1.0),
        Vec3::new(1.0, 1.0, -1.0),
        Vec3::new(1.0, 1.0, 1.0),
        // (0, ±1/t, ±t) (8..12)
        Vec3::new(0.0, -r, -t),
        Vec3::new(0.0, -r, t),
        Vec3::new(0.0, r, -t),
        Vec3::new(0.0, r, t),
        // (±1/t, ±t, 0) (12..16)
        Vec3::new(-r, -t, 0.0),
        Vec3::new(-r, t, 0.0),
        Vec3::new(r, -t, 0.0),
        Vec3::new(r, t, 0.0),
        // (±t, 0, ±1/t) (16..20)
        Vec3::new(-t, 0.0, -r),
        Vec3::new(t, 0.0, -r),
        Vec3::new(-t, 0.0, r),
        Vec3::new(t, 0.0, r),
    ];

    // 12 pentagonal faces triangulated into 36 triangles
    let pentagons: [[usize; 5]; 12] = [
        [3, 11, 7, 15, 13],
        [7, 19, 17, 6, 15],
        [17, 4, 8, 10, 6],
        [8, 0, 16, 2, 10],
        [0, 12, 1, 18, 16],
        [6, 10, 2, 13, 15],
        [2, 16, 18, 3, 13],
        [18, 1, 9, 11, 3],
        [4, 14, 12, 0, 8],
        [11, 9, 5, 19, 7],
        [19, 5, 14, 4, 17],
        [1, 12, 14, 5, 9],
    ];

    let mut faces = Vec::with_capacity(36);
    for p in pentagons {
        faces.push([p[0], p[1], p[2]]);
        faces.push([p[0], p[2], p[3]]);
        faces.push([p[0], p[3], p[4]]);
    }

    build_polyhedron(&verts, &faces, radius, detail)
}

/// Geometry+ `Capsule`: cylindrical barrel of `length` capped by hemispheres of `radius` along Y.
#[must_use]
pub fn build_capsule(
    radius: f32,
    length: f32,
    cap_segments: u32,
    radial_segments: u32,
) -> MeshData {
    let r = radius.max(0.0);
    let barrel = length.max(0.0);
    let half_l = barrel * 0.5;
    let cap_segs = cap_segments.max(2);
    let rad_segs = radial_segments.max(3);

    // Build latitude rings: north pole -> top equator -> bottom equator -> south pole
    let mut rings: Vec<(f32, f32, f32, f32)> = Vec::with_capacity((cap_segs * 2 + 2) as usize);
    let total_h = (barrel + 2.0 * r).max(1e-6);

    for i in 0..=cap_segs {
        let theta = (i as f32 / cap_segs as f32) * FRAC_PI_2;
        let ring_r = r * theta.sin();
        let y = half_l + r * theta.cos();
        let v = (y + half_l + r) / total_h;
        rings.push((ring_r, y, theta.sin(), theta.cos().max(0.0) + 0.0 * v));
    }
    for i in 0..=cap_segs {
        let theta = FRAC_PI_2 + (i as f32 / cap_segs as f32) * FRAC_PI_2;
        let ring_r = r * theta.sin();
        let y = -half_l + r * theta.cos();
        rings.push((ring_r, y, theta.sin(), theta.cos()));
    }

    let ring_count = rings.len() as u32;
    let mut vertices = Vec::with_capacity((ring_count * (rad_segs + 1)) as usize);
    let mut indices = Vec::with_capacity(((ring_count - 1) * rad_segs * 6) as usize);

    let phi_sc: Vec<(f32, f32, f32)> = (0..=rad_segs)
        .map(|ix| {
            let u = ix as f32 / rad_segs as f32;
            let (sin_p, cos_p) = (u * TAU).sin_cos();
            (u, sin_p, cos_p)
        })
        .collect();

    for &(ring_r, y, sin_t, cos_t) in &rings {
        let v = ((y + half_l + r) / total_h).clamp(0.0, 1.0);
        for &(u, sin_p, cos_p) in &phi_sc {
            let nx = sin_t * sin_p;
            let ny = cos_t;
            let nz = sin_t * cos_p;
            vertices.push(Vertex3D::new(
                [ring_r * sin_p, y, ring_r * cos_p],
                [nx, ny, nz],
                [u, v],
                0,
            ));
        }
    }

    let stride = rad_segs + 1;
    for iy in 0..(ring_count - 1) {
        for ix in 0..rad_segs {
            let a = iy * stride + ix;
            let b = (iy + 1) * stride + ix;
            let c = (iy + 1) * stride + ix + 1;
            let d = iy * stride + ix + 1;
            if iy != ring_count - 2 {
                indices.extend_from_slice(&[a, b, c]);
            }
            if iy != 0 {
                indices.extend_from_slice(&[a, c, d]);
            }
        }
    }

    MeshData::new(vertices, indices)
}
