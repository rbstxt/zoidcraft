use super::*;

#[test]
pub(crate) fn all_cm3_and_geometry_plus_primitives_are_valid() {
    let cases: Vec<(&str, MeshData)> = vec![
        ("box", build_box(10.0, 12.0, 8.0)),
        ("cylinder_closed", build_cylinder(5.0, 5.0, 10.0, 12, false)),
        ("cylinder_open", build_cylinder(5.0, 5.0, 10.0, 12, true)),
        ("cone", build_cylinder(0.0, 6.0, 10.0, 12, false)),
        ("rectangle", build_rectangle(10.0, 6.0)),
        ("circle", build_circle(8.0, 16)),
        ("sphere", build_sphere(10.0, 12, 10)),
        ("donut", build_donut(10.0, 3.0, 10, 16)),
        ("wire", build_wire(Vec3::new(8.0, 8.0, 6.0), 1.5, 3, 8, 10)),
        ("rounded_box", build_rounded_box(10.0, 10.0, 10.0, 2.0, 3)),
        ("tetrahedron_0", build_tetrahedron(5.0, 0)),
        ("tetrahedron_1", build_tetrahedron(5.0, 1)),
        ("octahedron_0", build_octahedron(5.0, 0)),
        ("icosahedron_0", build_icosahedron(5.0, 0)),
        ("icosahedron_2", build_icosahedron(5.0, 2)),
        ("dodecahedron_0", build_dodecahedron(5.0, 0)),
        ("capsule", build_capsule(3.0, 8.0, 6, 12)),
    ];

    for (name, mesh) in cases {
        assert_valid_mesh(&mesh, name);
    }

    // Cylinder open vs closed triangle count sanity
    let open_cyl = build_cylinder(5.0, 5.0, 10.0, 10, true);
    let closed_cyl = build_cylinder(5.0, 5.0, 10.0, 10, false);
    assert!(closed_cyl.triangle_count() > open_cyl.triangle_count());
}

#[test]
pub(crate) fn mesh_utilities_center_normals_and_matrix() {
    let mut m = build_box(2.0, 4.0, 6.0);
    m.apply_matrix(Mat4::from_translation(Vec3::new(10.0, -5.0, 3.0)));
    let center_after = (m.bounds.min + m.bounds.max) * 0.5;
    assert!((center_after - Vec3::new(10.0, -5.0, 3.0)).length() < 1e-4);

    m.center_at_origin();
    let center_zero = (m.bounds.min + m.bounds.max) * 0.5;
    assert!(center_zero.length() < 1e-4);

    // Non-uniform scale + negative mirror determinant preserves unit outward normals
    m.apply_matrix(Mat4::from_scale(Vec3::new(-2.0, 1.0, 0.5)));
    assert_valid_mesh(&m, "mirrored_scaled_box");

    m.compute_flat_normals();
    assert_valid_mesh(&m, "flat_box");

    m.compute_smooth_normals();
    assert_valid_mesh(&m, "smooth_box");
}
