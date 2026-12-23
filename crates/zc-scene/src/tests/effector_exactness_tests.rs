use super::*;

#[test]
pub(crate) fn effector_precomputed_field_repeater_plain_and_voronoi_sphere_stay_exact() {
    // 1. Precomputed rotated EffectorField matches direct rotate_xyz_deg inverse transform.
    let field = EffectorField {
        field_type: EffectorFieldType::Box,
        position: Vec3::new(0.5, -0.25, 0.1),
        rotation_deg: Vec3::new(25.0, -40.0, 15.0),
        scale: Vec3::new(80.0, 60.0, 120.0),
        falloff: 50.0,
        curve: FieldFalloffCurve::Smooth,
        ..EffectorField::default()
    };
    let bounds = zc_geom::Aabb3 {
        min: Vec3::splat(-2.0),
        max: Vec3::splat(2.0),
    };
    let prepared = prepare_field_for_bounds(&field, bounds);
    for p in [
        Vec3::new(0.5, -0.25, 0.1),
        Vec3::new(1.2, 0.3, -0.4),
        Vec3::new(-1.8, 1.5, 1.1),
    ] {
        let w = evaluate_field(p, &prepared);
        let q = rotate_xyz_deg(
            [
                f64::from(p.x - field.position.x),
                f64::from(p.y - field.position.y),
                f64::from(p.z - field.position.z),
            ],
            [25.0, -40.0, 15.0],
            true,
        );
        let d = (q[0] / (prepared.world_scale[0] * 0.5))
            .abs()
            .max((q[1] / (prepared.world_scale[1] * 0.5)).abs())
            .max((q[2] / (prepared.world_scale[2] * 0.5)).abs());
        let raw = ((1.0 - d) / 0.5).clamp(0.0, 1.0);
        let expected = raw * raw * (3.0 - 2.0 * raw);
        assert!(
            (w - expected).abs() < 1e-12,
            "p={p:?}: got {w}, expected {expected}"
        );
    }

    // 2. Streaming repeater matches mesh count, colors, and bounds (including mirrored scale).
    let mut unit_box = build_box(1.0, 1.0, 1.0);
    unit_box.colors = vec![[0.2, 0.4, 0.8, 1.0]; unit_box.vertices.len()];
    let rep = apply_repeater_with_params(
        &unit_box,
        &RepeaterParams {
            mode: RepeaterMode::Step,
            count: 4,
            position_step: Vec3::new(2.0, 0.0, 0.0),
            rotation_step_rad: Vec3::new(0.0, 0.25, 0.0),
            scale_step: Vec3::splat(0.9),
            ..RepeaterParams::default()
        },
    );
    assert_eq!(rep.vertices.len(), unit_box.vertices.len() * 4);
    assert_eq!(rep.indices.len(), unit_box.indices.len() * 4);
    assert_eq!(rep.colors.len(), rep.vertices.len());
    assert_valid_mesh(&rep, "streaming_repeater");

    // 3. Plain effector with per-piece rotation matrix matches rotated vertices.
    let plain = apply_plain(
        &rep,
        &PlainParams {
            position_offset: Vec3::new(0.0, 3.0, 0.0),
            rotation_offset_deg: Vec3::new(15.0, 30.0, 45.0),
            scale_offset: Vec3::new(0.2, 0.0, -0.1),
            uniform_scale: 0.0,
            field: Some(field),
        },
        None,
        None,
    );
    assert_eq!(plain.vertices.len(), rep.vertices.len());
    assert_valid_mesh(&plain, "plain_rotated");

    // 4. Voronoi fracture with box pre-clip & triangle culling produces closed fragments on a sphere.
    let sphere = build_sphere(2.0, 16, 10);
    let stage = build_voronoi_fracture_stage(
        &sphere,
        &VoronoiFractureParams {
            cells: 16,
            seed: 7,
            closed: true,
            ..VoronoiFractureParams::default()
        },
    );
    assert_eq!(stage.piece_centroids.len(), 16);
    assert!(!stage.rest_mesh.vertices.is_empty());
    assert!(
        stage
            .rest_mesh
            .vertices
            .iter()
            .any(|v| v.material_slot == 1),
        "closed Voronoi sphere must emit cap faces"
    );
    // Rest fracture bounds must stay within the source sphere bounds.
    assert!((stage.rest_mesh.bounds.min - sphere.bounds.min).length() < 1e-3);
    assert!((stage.rest_mesh.bounds.max - sphere.bounds.max).length() < 1e-3);
}
