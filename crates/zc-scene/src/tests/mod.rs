mod effector_exactness_tests;
mod effector_geometry_parity_tests;
mod geometry_integrity_tests;
mod glyph_uv_cache_tests;
mod loader_text_tests;
mod mesh_primitive_tests;
mod particle_camera_tests;
mod regression_math_tests;
mod zoidium_parity_tests;
pub(crate) use effector_exactness_tests::*;
pub(crate) use effector_geometry_parity_tests::*;
pub(crate) use geometry_integrity_tests::*;
pub(crate) use glyph_uv_cache_tests::*;
pub(crate) use loader_text_tests::*;
pub(crate) use mesh_primitive_tests::*;
pub(crate) use particle_camera_tests::*;
pub(crate) use regression_math_tests::*;
pub(crate) use zoidium_parity_tests::*;

use super::*;
use zc_geom::{Mat4, Vec2, Vec3};

fn assert_valid_mesh(mesh: &MeshData, label: &str) {
    assert!(!mesh.vertices.is_empty(), "{label}: vertices empty");
    assert!(!mesh.indices.is_empty(), "{label}: indices empty");
    assert!(
        mesh.indices.len().is_multiple_of(3),
        "{label}: index count not multiple of 3"
    );

    let vcount = mesh.vertices.len() as u32;
    for &idx in &mesh.indices {
        assert!(
            idx < vcount,
            "{label}: index {idx} out of bounds ({vcount})"
        );
    }

    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for (vi, v) in mesh.vertices.iter().enumerate() {
        for c in v.position {
            assert!(c.is_finite(), "{label}: non-finite position at {vi}");
        }
        for c in v.normal {
            assert!(c.is_finite(), "{label}: non-finite normal at {vi}");
        }
        for c in v.uv {
            assert!(c.is_finite(), "{label}: non-finite uv at {vi}");
        }
        let n_len = Vec3::from_array(v.normal).length();
        assert!(
            (n_len - 1.0).abs() < 1e-3,
            "{label}: non-unit normal at {vi}: len={n_len}"
        );
        let p = Vec3::from_array(v.position);
        min = min.min(p);
        max = max.max(p);
    }

    assert!(
        (mesh.bounds.min - min).length() < 1e-4 && (mesh.bounds.max - max).length() < 1e-4,
        "{label}: bounds mismatch"
    );

    // Verify outward CCW winding matches vertex normals on non-degenerate triangles
    let mut checked_tris = 0_usize;
    for tri in mesh.indices.as_chunks::<3>().0 {
        let v0 = mesh.vertices[tri[0] as usize];
        let v1 = mesh.vertices[tri[1] as usize];
        let v2 = mesh.vertices[tri[2] as usize];
        let p0 = Vec3::from_array(v0.position);
        let p1 = Vec3::from_array(v1.position);
        let p2 = Vec3::from_array(v2.position);
        let cross = (p1 - p0).cross(p2 - p0);
        if cross.length_squared() > 1e-8 {
            let face_n = cross.normalize();
            let avg_vn = (Vec3::from_array(v0.normal)
                + Vec3::from_array(v1.normal)
                + Vec3::from_array(v2.normal))
            .normalize_or_zero();
            assert!(
                face_n.dot(avg_vn) > -0.1,
                "{label}: inverted winding (dot={})",
                face_n.dot(avg_vn)
            );
            checked_tris += 1;
        }
    }
    assert!(checked_tris > 0, "{label}: all triangles degenerate");
}

// -----------------------------------------------------------------------
// Zoidium Parity Tests (P5 Audit: Text3D, Particles, Presets, Camera+, Effectors)
// -----------------------------------------------------------------------
