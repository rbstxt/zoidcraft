use super::*;

/// Maps mesh-local vertices into a parent Effector container's local frame and back.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DeformerFrame {
    pub forward: Mat4,
    pub inverse: Mat4,
    pub identity: bool,
}

impl DeformerFrame {
    pub const IDENTITY: Self = Self {
        forward: Mat4::IDENTITY,
        inverse: Mat4::IDENTITY,
        identity: true,
    };
}

pub(super) fn is_approx_identity(m: Mat4) -> bool {
    let a = m.to_cols_array();
    let id = Mat4::IDENTITY.to_cols_array();
    a.iter().zip(id.iter()).all(|(x, y)| (x - y).abs() <= 1e-6)
}

/// Computes `forward = deformer_world^-1 * mesh_world` and its inverse (`effector-core.js:327-336`).
/// Returns `None` if `deformer_world` or `forward` is singular.
#[must_use]
pub fn compute_deformer_frame(deformer_world: Mat4, mesh_world: Mat4) -> Option<DeformerFrame> {
    if deformer_world.determinant().abs() < 1e-9 {
        return None;
    }
    let forward = deformer_world.inverse() * mesh_world;
    if is_approx_identity(forward) {
        return Some(DeformerFrame::IDENTITY);
    }
    if forward.determinant().abs() < 1e-9 {
        return None;
    }
    Some(DeformerFrame {
        forward,
        inverse: forward.inverse(),
        identity: false,
    })
}

/// Computes shared bounding box of child meshes expressed in a parent deformer's local frame.
#[must_use]
pub fn compute_shared_deformer_bounds(
    meshes_and_worlds: &[(&MeshData, Mat4)],
    deformer_world: Mat4,
) -> Option<Aabb3> {
    if deformer_world.determinant().abs() < 1e-9 {
        return None;
    }
    let inv_deformer = deformer_world.inverse();
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut any = false;
    for &(mesh, mesh_world) in meshes_and_worlds {
        let forward = inv_deformer * mesh_world;
        for v in &mesh.vertices {
            let p = forward.transform_point3(Vec3::from_array(v.position));
            if p.is_finite() {
                min = min.min(p);
                max = max.max(p);
                any = true;
            }
        }
    }
    any.then_some(Aabb3 { min, max })
}

/// Welds coincident vertex positions (`extent * 1e-7`) and triangle connectivity via union-find
/// to assign each disconnected mesh island / character a deterministic piece ID (`0..piece_count`).
#[must_use]
pub fn connected_pieces(mesh: &MeshData) -> (Vec<u32>, usize) {
    let count = mesh.vertices.len();
    if count == 0 {
        return (Vec::new(), 0);
    }
    let mut parent: Vec<usize> = (0..count).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }

    let size = mesh.bounds.max - mesh.bounds.min;
    let extent = size.x.max(size.y).max(size.z).max(1.0);
    let eps = extent * 1e-7;

    let mut weld: FxHashMap<(i64, i64, i64), usize> =
        FxHashMap::with_capacity_and_hasher(count, FxBuildHasher);
    let inv_eps = 1.0 / eps;
    for (i, v) in mesh.vertices.iter().enumerate() {
        let key = (
            (v.position[0] * inv_eps).round() as i64,
            (v.position[1] * inv_eps).round() as i64,
            (v.position[2] * inv_eps).round() as i64,
        );
        if let Some(&prev) = weld.get(&key) {
            let ra = find(&mut parent, i);
            let rb = find(&mut parent, prev);
            parent[ra] = rb;
        } else {
            weld.insert(key, i);
        }
    }

    for tri in mesh.indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 < count && i1 < count && i2 < count {
            let r0 = find(&mut parent, i0);
            let r1 = find(&mut parent, i1);
            let r2 = find(&mut parent, i2);
            parent[r1] = r0;
            parent[r2] = r0;
        }
    }

    let mut ids: FxHashMap<usize, u32> = FxHashMap::with_hasher(FxBuildHasher);
    let mut piece_ids = vec![0_u32; count];
    for (i, slot) in piece_ids.iter_mut().enumerate() {
        let r = find(&mut parent, i);
        let next_id = ids.len() as u32;
        *slot = *ids.entry(r).or_insert(next_id);
    }
    (piece_ids, ids.len())
}

/// Recomputes smooth normals welded by rest position, source normal, and material slot
/// (matching `effector-mesh.js:computeSmoothVertexNormals`), preserving hard edges.
pub(super) fn recompute_deformed_normals(mesh: &mut MeshData, rest_vertices: &[Vertex3D]) {
    let count = mesh.vertices.len();
    if count == 0 || rest_vertices.len() != count {
        mesh.compute_smooth_normals();
        return;
    }

    type NormalWeldKey = (i64, i64, i64, i32, i32, i32, u32);
    let mut lookup: FxHashMap<NormalWeldKey, usize> =
        FxHashMap::with_capacity_and_hasher(count, FxBuildHasher);
    let mut slots = vec![0_usize; count];
    for (i, v) in rest_vertices.iter().enumerate() {
        let key = (
            (f64::from(v.position[0]) * 100_000.0).round() as i64,
            (f64::from(v.position[1]) * 100_000.0).round() as i64,
            (f64::from(v.position[2]) * 100_000.0).round() as i64,
            (v.normal[0] * 10_000.0).round() as i32,
            (v.normal[1] * 10_000.0).round() as i32,
            (v.normal[2] * 10_000.0).round() as i32,
            v.material_slot,
        );
        let next_slot = lookup.len();
        slots[i] = *lookup.entry(key).or_insert(next_slot);
    }

    let mut sums = vec![[0.0_f64; 3]; lookup.len()];
    for tri in mesh.indices.as_chunks::<3>().0 {
        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if i0 >= count || i1 >= count || i2 >= count {
            continue;
        }
        let p0 = mesh.vertices[i0].position;
        let p1 = mesh.vertices[i1].position;
        let p2 = mesh.vertices[i2].position;
        let ab = [
            f64::from(p1[0] - p0[0]),
            f64::from(p1[1] - p0[1]),
            f64::from(p1[2] - p0[2]),
        ];
        let ac = [
            f64::from(p2[0] - p0[0]),
            f64::from(p2[1] - p0[1]),
            f64::from(p2[2] - p0[2]),
        ];
        let fx = ab[1] * ac[2] - ab[2] * ac[1];
        let fy = ab[2] * ac[0] - ab[0] * ac[2];
        let fz = ab[0] * ac[1] - ab[1] * ac[0];
        for idx in [i0, i1, i2] {
            let s = slots[idx];
            sums[s][0] += fx;
            sums[s][1] += fy;
            sums[s][2] += fz;
        }
    }

    for sum in &mut sums {
        let len = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
        if len > 1e-12 {
            sum[0] /= len;
            sum[1] /= len;
            sum[2] /= len;
        } else {
            *sum = [0.0, 0.0, 1.0];
        }
    }

    for (v, &slot) in mesh.vertices.iter_mut().zip(&slots) {
        let n = sums[slot];
        v.normal = [n[0] as f32, n[1] as f32, n[2] as f32];
    }
}
