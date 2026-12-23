#![cfg(test)]

use super::*;

pub(crate) fn brute_force_u_candidates(
    contours: &[PreparedContour],
    pt: Vec2,
    scale: f32,
) -> Vec<f32> {
    let mut best_d2 = f32::INFINITY;
    let mut out = Vec::new();
    for contour in contours {
        let len = contour.points.len();
        for i in 0..len {
            let a = contour.points[i];
            let b = contour.points[(i + 1) % len];
            let ab = b - a;
            let len2 = ab.length_squared();
            let t = if len2 > 0.0 {
                ((pt - a).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let proj = a + ab * t;
            let d2 = pt.distance_squared(proj);
            if d2 < best_d2 - CONTOUR_TIE_EPS {
                best_d2 = d2;
                out.clear();
            } else if d2 > best_d2 + CONTOUR_TIE_EPS {
                continue;
            }
            let arc = contour.cumulative[i] + len2.sqrt() * t;
            let u = if scale > 0.0 {
                arc / scale
            } else {
                arc / contour.total
            };
            out.push(u);
        }
    }
    out
}

#[test]
pub(crate) fn contour_spatial_index_matches_brute_force_exactly() {
    // Build two multi-segment circular contours (96 + 48 = 144 segments > 16 threshold)
    // so the 2D uniform-grid expanding-ring search is exercised thoroughly.
    let make_ring = |cx: f32, cy: f32, r: f32, n: usize| -> PreparedContour {
        let mut points = Vec::with_capacity(n);
        for i in 0..n {
            let theta = TAU * (i as f32) / (n as f32);
            points.push(Vec2::new(cx + r * theta.cos(), cy + r * theta.sin()));
        }
        let mut cumulative = Vec::with_capacity(n + 1);
        cumulative.push(0.0);
        let mut total = 0.0;
        for i in 0..n {
            total += points[i].distance(points[(i + 1) % n]);
            cumulative.push(total);
        }
        PreparedContour {
            points,
            cumulative,
            total,
        }
    };

    let contours = vec![make_ring(0.0, 0.0, 10.0, 96), make_ring(2.5, -1.5, 3.0, 48)];
    let scale = 20.0_f32;
    let mut index = ContourSpatialIndex::build(&contours, scale);
    assert!(index.nx > 0 && index.ny > 0, "expected uniform grid path");

    let mut scratch = Vec::new();
    let mut queries = Vec::new();
    // Exact contour vertices (guaranteed 2-segment ties), midpoints, beveled offsets, and out-of-bounds points.
    for c in &contours {
        for i in 0..c.points.len() {
            let a = c.points[i];
            let b = c.points[(i + 1) % c.points.len()];
            queries.push(a);
            queries.push((a + b) * 0.5);
            let perp = Vec2::new(-(b.y - a.y), b.x - a.x).normalize_or_zero();
            queries.push((a + b) * 0.5 + perp * 0.45);
        }
    }
    queries.push(Vec2::new(-25.0, -25.0));
    queries.push(Vec2::new(30.0, 18.0));
    queries.push(Vec2::new(0.0, 0.0));

    for pt in queries {
        index.query_u_candidates(pt, &mut scratch);
        let expected = brute_force_u_candidates(&contours, pt, scale);
        assert_eq!(
            scratch, expected,
            "spatial index diverged from brute-force at query point {pt:?}"
        );
    }
}

pub(crate) fn assert_valid_primitive_mesh(mesh: &MeshData, label: &str) {
    assert!(!mesh.vertices.is_empty(), "{label}: empty vertices");
    assert!(!mesh.indices.is_empty(), "{label}: empty indices");
    assert!(
        mesh.indices.len().is_multiple_of(3),
        "{label}: index count not multiple of 3"
    );
    let vcount = mesh.vertices.len() as u32;
    for &idx in &mesh.indices {
        assert!(idx < vcount, "{label}: index out of bounds");
    }
    for (vi, v) in mesh.vertices.iter().enumerate() {
        assert!(
            v.position.iter().all(|c| c.is_finite()),
            "{label}: non-finite pos {vi}"
        );
        assert!(
            v.normal.iter().all(|c| c.is_finite()),
            "{label}: non-finite norm {vi}"
        );
        assert!(
            v.uv.iter().all(|c| c.is_finite()),
            "{label}: non-finite uv {vi}"
        );
        let n_len = Vec3::from_array(v.normal).length();
        assert!(
            (n_len - 1.0).abs() < 1e-3,
            "{label}: non-unit normal at {vi}: {n_len}"
        );
    }
    let mut checked = 0usize;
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
                "{label}: inverted winding dot={}",
                face_n.dot(avg_vn)
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "{label}: no non-degenerate triangles");
}

#[test]
pub(crate) fn lathe_superquadric_and_closed_wire_meshes_are_valid() {
    // 1. Lathe vase (with pole point r=0 at bottom) and partial arc
    let vase = build_lathe_mesh(
        &[[0.0, -5.0], [3.0, -4.0], [2.0, 0.0], [4.0, 4.0], [3.0, 6.0]],
        24,
        0.0,
        TAU,
    );
    assert_valid_primitive_mesh(&vase, "lathe_vase");
    assert!((vase.bounds.min.y - (-5.0)).abs() < 1e-3);
    assert!((vase.bounds.max.y - 6.0).abs() < 1e-3);

    let arc = build_lathe_mesh(&[[2.0, -2.0], [4.0, 0.0], [2.0, 2.0]], 12, 0.25, PI);
    assert_valid_primitive_mesh(&arc, "lathe_partial_arc");

    // 2. Superquadric: sphere (1,1), rounded box (0.2,0.2), pinched star (2.4,2.4)
    let sq_sphere = build_superquadric_mesh(5.0, 5.0, 5.0, 1.0, 1.0, 24, 16);
    assert_valid_primitive_mesh(&sq_sphere, "superquadric_sphere");
    assert!((sq_sphere.bounds.max.x - 5.0).abs() < 1e-2);

    let sq_box = build_superquadric_mesh(4.0, 6.0, 3.0, 0.2, 0.2, 24, 16);
    assert_valid_primitive_mesh(&sq_box, "superquadric_rounded_box");
    assert!((sq_box.bounds.max.y - 6.0).abs() < 1e-2);

    let sq_star = build_superquadric_mesh(4.0, 4.0, 4.0, 2.4, 2.4, 24, 16);
    assert_valid_primitive_mesh(&sq_star, "superquadric_star");

    // 3. 3D Wire open vs closed loop
    let wire_open = build_wire_mesh_closed(Vec3::new(8.0, 8.0, 4.0), 1.0, 2, 8, 12, false);
    let wire_closed = build_wire_mesh_closed(Vec3::new(8.0, 8.0, 4.0), 1.0, 2, 8, 12, true);
    assert_valid_primitive_mesh(&wire_open, "wire_open");
    assert_valid_primitive_mesh(&wire_closed, "wire_closed");
    // Verify first and last rings of closed wire coincide at the closing seam.
    let stride = 9usize; // inner_segs + 1
    let last_ring = wire_closed.vertices.len() - stride;
    for j in 0..stride {
        let p0 = Vec3::from_array(wire_closed.vertices[j].position);
        let p1 = Vec3::from_array(wire_closed.vertices[last_ring + j].position);
        assert!(
            (p0 - p1).length() < 1e-3,
            "closed wire seam ring mismatch at {j}: {p0:?} vs {p1:?}"
        );
    }

    // 4. Akima & B-Spline with unsorted thickness stops produce valid meshes & match stops
    let open_pts = [
        [-6.0, 0.0, 0.0],
        [-2.0, 3.0, 1.0],
        [2.0, -2.0, 2.0],
        [6.0, 1.0, -1.0],
        [9.0, 4.0, 0.0],
    ];
    let loop_pts = [
        [0.0, 5.0, 0.0],
        [4.5, 1.5, 1.0],
        [3.0, -4.0, -1.0],
        [-3.0, -4.0, 1.0],
        [-4.5, 1.5, -1.0],
    ];
    let unsorted_stops = [(1.0, 0.5), (0.0, 1.5), (0.5, 2.0)];
    for interp in [0_u32, 1, 2, 3] {
        for (pts, closed) in [(&open_pts[..], false), (&loop_pts[..], true)] {
            let m = build_spline(
                pts,
                interp,
                closed,
                0.0,
                1.0,
                0.8,
                &unsorted_stops,
                SplineGradientSpace::Curve,
                0.5,
                6,
                8,
                SplineCaps::Both,
                1,
                true,
            );
            assert_valid_primitive_mesh(&m, "spline_interp");
        }
    }
}
#[test]
pub(crate) fn spline_caps_can_be_independent() {
    let pts = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
    let has_point = |mesh: &MeshData, point: [f32; 3]| {
        mesh.vertices
            .iter()
            .any(|v| Vec3::from_array(v.position).distance(Vec3::from_array(point)) < 1e-4)
    };

    for (caps, want_start, want_end) in [
        (SplineCaps::None, false, false),
        (SplineCaps::Both, true, true),
        (SplineCaps::Start, true, false),
        (SplineCaps::End, false, true),
    ] {
        let mesh = build_spline(
            &pts,
            0,
            false,
            0.0,
            1.0,
            2.0,
            &[],
            SplineGradientSpace::Curve,
            1.0,
            1,
            8,
            caps,
            0,
            true,
        );
        assert_eq!(has_point(&mesh, pts[0]), want_start, "{caps:?} start cap");
        assert_eq!(has_point(&mesh, pts[1]), want_end, "{caps:?} end cap");
    }
}

#[test]
pub(crate) fn trimmed_gradient_space_remaps_spline_radii() {
    let pts = [[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]];
    let stops = [(0.0, 0.5), (1.0, 1.5)];
    let radius_at_first_ring = |mesh: &MeshData| {
        let p = mesh.vertices[0].position;
        (p[1] * p[1] + p[2] * p[2]).sqrt()
    };
    let build = |space| {
        build_spline(
            &pts,
            0,
            false,
            0.25,
            0.75,
            2.0,
            &stops,
            space,
            1.0,
            4,
            8,
            SplineCaps::None,
            0,
            true,
        )
    };

    let curve = build(SplineGradientSpace::Curve);
    let trimmed = build(SplineGradientSpace::Trimmed);
    assert!((radius_at_first_ring(&curve) - 0.75).abs() < 1e-3);
    assert!((radius_at_first_ring(&trimmed) - 0.5).abs() < 1e-3);
}
