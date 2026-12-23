use super::*;

#[test]
pub(crate) fn qa6_twist_warp_rounded_box_and_wire_bounds_regressions() {
    // 1. Twist at 90 deg (FRAC_PI_2) across subdivision = 1..=8 stays watertight & bounded.
    let tall_box = build_box(10.0, 26.0, 10.0);
    for sub in 1..=8_u32 {
        let twisted = apply_twist_with_params(
            &tall_box,
            &TwistParams {
                angle: std::f32::consts::FRAC_PI_2,
                axis: DeformAxis::Y,
                offset: 0.0,
                subdivision: sub,
                field: None,
            },
            None,
            None,
        );
        assert_valid_mesh(&twisted, &format!("twist_sub_{sub}"));
        let sz = twisted.bounds.size();
        // Max diagonal of 10x10 cross-section is 10*sqrt(2) ~= 14.142; height stays 26.
        assert!(
            sz.x > 9.5 && sz.x <= 14.5 && sz.z > 9.5 && sz.z <= 14.5,
            "twist sub={sub} cross-section out of expected bounds: {sz:?}"
        );
        assert!((sz.y - 26.0).abs() < 1e-3);
    }

    // 2. Warp at strength = 5, 10, 20 must NEVER collapse 10x26x10 box to a 1px vertical needle.
    let mut prev_max_y = tall_box.bounds.max.y;
    for strength in [5.0_f32, 10.0, 20.0] {
        let warped = apply_warp_with_params(
            &tall_box,
            &WarpParams {
                strength,
                axis: WarpAxis::IntoY,
                offset: 0.0,
                subdivision: 16,
                field: None,
            },
            None,
            None,
        );
        assert_valid_mesh(&warped, &format!("warp_s_{strength}"));
        let sz = warped.bounds.size();
        assert!(
            sz.x >= 6.0,
            "Warp strength={strength} collapsed box width to {sz:?} (expected >= 6.0)"
        );
        assert!(
            warped.bounds.max.y > prev_max_y + 0.5,
            "Warp strength={strength} should bend progressively deeper (max.y={} vs prev={prev_max_y})",
            warped.bounds.max.y
        );
        prev_max_y = warped.bounds.max.y;
    }

    // 3. RoundedBox normals:
    // (a) radius=0, bevel_size=0, smooth=true -> crisp cardinal face normals (zero pillowy diagonals).
    let sharp_rb = build_rounded_box_ext(20.0, 20.0, 20.0, 0.0, 4, 0.0, 4, true);
    assert_valid_mesh(&sharp_rb, "rounded_box_sharp");
    for v in &sharp_rb.vertices {
        let l1 = v.normal[0].abs() + v.normal[1].abs() + v.normal[2].abs();
        assert!(
            (l1 - 1.0).abs() < 1e-3,
            "sharp RoundedBox vertex must have cardinal planar normal, got {:?}",
            v.normal
        );
    }
    // (b) radius=0, bevel_size=3.5, smooth=true -> cap-edge bevel vertices have exact [0,0,+-1]
    //     matching flat caps (eliminating the "square sticker" seam).
    let beveled_rb = build_rounded_box_ext(20.0, 20.0, 20.0, 0.0, 4, 3.5, 4, true);
    assert_valid_mesh(&beveled_rb, "rounded_box_bevel_only");
    let front_cap_seam_ok = beveled_rb
        .vertices
        .iter()
        .filter(|v| v.material_slot == 1 && (v.position[2] - 10.0).abs() < 1e-3)
        .all(|v| {
            (v.normal[2] - 1.0).abs() < 1e-3 && v.normal[0].abs() < 1e-3 && v.normal[1].abs() < 1e-3
        });
    assert!(
        front_cap_seam_ok,
        "bevel ring meeting front cap must have exact [0, 0, 1] normal to avoid sticker seam"
    );
    // (c) radius=3.0, bevel_size=2.0, smooth=true -> smooth cap transition and valid geometry.
    let full_rb = build_rounded_box_ext(20.0, 20.0, 20.0, 3.0, 4, 2.0, 4, true);
    assert_valid_mesh(&full_rb, "rounded_box_full");
    let full_seam_ok = full_rb
        .vertices
        .iter()
        .filter(|v| v.material_slot == 1 && (v.position[2] - 10.0).abs() < 1e-3)
        .all(|v| (v.normal[2] - 1.0).abs() < 1e-3);
    assert!(
        full_seam_ok,
        "rounded+beveled box cap seam must have normal +Z"
    );

    // 4. Wire fitted to size [20, 20, 20] must fit cleanly inside 20x20x20 bounding box.
    let wire = build_wire_in_bounds(Vec3::splat(20.0), 1.0, 3, 12, 24);
    assert_valid_mesh(&wire, "wire_in_bounds");
    let wsz = wire.bounds.size();
    assert!(
        wsz.x <= 20.1 && wsz.y <= 20.1 && wsz.z <= 20.1,
        "Wire with size [20,20,20] exceeded bounding box: {wsz:?}"
    );
    assert!(
        wsz.x >= 17.0 && wsz.y >= 17.0 && wsz.z >= 17.0,
        "Wire with size [20,20,20] unexpectedly shrunken: {wsz:?}"
    );
}

#[test]
pub(crate) fn mesh_merge_o1_bounds_exactness_including_empty_and_off_origin() {
    // 1. Empty + empty stays zero bounds.
    let mut acc = MeshData::empty();
    acc.merge(&MeshData::empty());
    assert!(acc.vertices.is_empty());
    assert_eq!(acc.bounds.min, Vec3::ZERO);
    assert_eq!(acc.bounds.max, Vec3::ZERO);

    // 2. Empty + off-origin non-empty adopts exact `other.bounds` (must NOT union with ZERO).
    let mut first = build_box(2.0, 4.0, 6.0);
    first.translate(Vec3::new(10.0, 20.0, 30.0));
    acc.merge(&first);
    assert_eq!(acc.bounds, first.bounds);
    assert_eq!(acc.bounds, compute_bounds(&acc.vertices));

    // 3. Non-empty + empty preserves existing bounds unchanged.
    acc.merge(&MeshData::empty());
    assert_eq!(acc.bounds, first.bounds);

    // 4. 128 sequential merges (Repeater-style) produce exact bounds matching full vertex scan.
    let mut repeated = MeshData::empty();
    for i in 0..128 {
        let mut copy = build_box(1.5, 2.5, 3.5);
        copy.translate(Vec3::new(
            (i as f32) * 0.7 - 40.0,
            ((i % 7) as f32) * 3.0 - 9.0,
            -((i as f32) * 0.25),
        ));
        repeated.merge(&copy);
    }
    assert_eq!(repeated.bounds, compute_bounds(&repeated.vertices));
}

#[test]
pub(crate) fn voronoi_optimized_high_cell_anisotropic_and_hollow_parity() {
    // High cell count (48 cells) + anisotropic cell_scale on a watertight cube:
    // verifies sorted-neighbor early-out, AABB rejection, scratch buffers, and O(M) cap stitching.
    let cube = build_box(6.0, 6.0, 6.0);
    let params = VoronoiFractureParams {
        cells: 48,
        seed: 77,
        closed: true,
        cell_scale: Vec3::new(180.0, 75.0, 120.0),
        distance: 0.0,
        ..VoronoiFractureParams::default()
    };
    let frac_a = apply_voronoi_fracture_with_params(&cube, &params, None, None);
    let frac_b = apply_voronoi_fracture_with_params(&cube, &params, None, None);
    assert_valid_mesh(&frac_a, "voronoi_48_aniso");
    assert_eq!(frac_a, frac_b, "Voronoi fracture must remain deterministic");
    let vol = mesh_signed_volume(&frac_a);
    assert!(
        (vol - 216.0).abs() < 0.75,
        "expected watertight 48-cell anisotropic cube volume ~216.0, got {vol}"
    );
    assert!(frac_a.vertices.iter().any(|v| v.material_slot == 0));
    assert!(frac_a.vertices.iter().any(|v| v.material_slot == 1));

    // Multi-hole extruded slab with 20 cells verifies O(M) hashed cap chain stitching on complex cuts.
    let multi_hole_contours = vec![
        vec![
            Vec2::new(-8.0, -5.0),
            Vec2::new(8.0, -5.0),
            Vec2::new(8.0, 5.0),
            Vec2::new(-8.0, 5.0),
        ],
        vec![
            Vec2::new(-5.0, -2.0),
            Vec2::new(-5.0, 2.0),
            Vec2::new(-1.0, 2.0),
            Vec2::new(-1.0, -2.0),
        ],
        vec![
            Vec2::new(1.0, -2.0),
            Vec2::new(1.0, 2.0),
            Vec2::new(5.0, 2.0),
            Vec2::new(5.0, -2.0),
        ],
    ];
    let slab = extrude_contours(
        &multi_hole_contours,
        &Text3DParams {
            thickness: 6.0,
            align: TextAlignMode::Center,
            ..Text3DParams::default()
        },
    )
    .expect("multi-hole slab");
    let slab_vol = mesh_signed_volume(&slab);
    let expected_slab_vol = (16.0 * 10.0 - 2.0 * 16.0) * 6.0;
    assert!((slab_vol - expected_slab_vol).abs() < 0.5);

    let frac_slab = apply_voronoi_fracture(&slab, 20, 314, 0.0);
    assert_valid_mesh(&frac_slab, "voronoi_multi_hole_20");
    let frac_slab_vol = mesh_signed_volume(&frac_slab);
    assert!(
        (frac_slab_vol - slab_vol).abs() < 1.5,
        "multi-hole fracture must preserve volume (expected ~{slab_vol}, got {frac_slab_vol})"
    );
}

#[test]
pub(crate) fn normalized_uv_and_particle_unsorted_gradient_parity() {
    // 1. High-segment extruded beveled text exercises ContourSpatialIndex uniform grid in apply_normalized_uv_layout.
    let mut text_mesh = build_fallback_text_mesh(&Text3DParams {
        text: String::from("ZOID80"),
        height: 8.0,
        thickness: 2.0,
        curve_segments: 8,
        bevel_enabled: true,
        bevel_thickness: 0.3,
        bevel_size: 0.25,
        bevel_segments: 3,
        ..Text3DParams::default()
    });
    apply_normalized_uv_layout(&mut text_mesh);
    assert_valid_mesh(&text_mesh, "normalized_uv_beveled_text");
    assert!(
        text_mesh
            .vertices
            .iter()
            .all(|v| v.uv[0].is_finite() && v.uv[1].is_finite())
    );

    // 2. Particle evaluation and gradient LUT baking with unsorted stops must match pre-sorted stops bit-for-bit.
    let unsorted_color = vec![
        GradientStop {
            position: 1.0,
            color: [0.1, 0.2, 0.3, 0.0],
        },
        GradientStop {
            position: 0.0,
            color: [1.0, 0.5, 0.0, 1.0],
        },
        GradientStop {
            position: 0.4,
            color: [0.2, 0.9, 0.4, 0.8],
        },
    ];
    let mut sorted_color = unsorted_color.clone();
    sorted_color.sort_by(|a, b| a.position.total_cmp(&b.position));

    let unsorted_size = vec![
        GradientStop {
            position: 0.8,
            color: [0.6, 0.6, 0.6, 1.0],
        },
        GradientStop {
            position: 0.2,
            color: [0.1, 0.1, 0.1, 1.0],
        },
    ];
    let mut sorted_size = unsorted_size.clone();
    sorted_size.sort_by(|a, b| a.position.total_cmp(&b.position));

    assert_eq!(
        bake_gradient_lut(&unsorted_color, 64),
        bake_gradient_lut(&sorted_color, 64)
    );
    assert_eq!(
        bake_cm3_gradient_lut_rgba8(&unsorted_color, true),
        bake_cm3_gradient_lut_rgba8(&sorted_color, true)
    );
    assert_eq!(
        bake_cm3_gradient_lut_rgba8(&unsorted_color, false),
        bake_cm3_gradient_lut_rgba8(&sorted_color, false)
    );

    let params_unsorted = ParticleSystemParams {
        count: 250,
        rate: 100.0,
        lifetime: 2.0,
        color_gradient: unsorted_color,
        size_gradient: unsorted_size,
        ..ParticleSystemParams::zoidium_default()
    };
    let params_sorted = ParticleSystemParams {
        color_gradient: sorted_color,
        size_gradient: sorted_size,
        ..params_unsorted.clone()
    };

    let batch_unsorted = evaluate_particles(1.37, &params_unsorted);
    let batch_sorted = evaluate_particles(1.37, &params_sorted);
    assert_eq!(batch_unsorted, batch_sorted);
    for (pid, inst) in batch_unsorted.iter().enumerate() {
        assert_eq!(*inst, evaluate_particle(pid as u32, 1.37, &params_unsorted));
    }
}

#[test]
pub(crate) fn shear_deformer_matches_zoidium_formula_and_field_weight() {
    let box_mesh = build_box(2.0, 4.0, 2.0);

    // Zero amount is an identity clone.
    let identity = apply_shear_with_params(&box_mesh, &ShearParams::default(), None, None);
    assert_eq!(identity.vertices.len(), box_mesh.vertices.len());
    for (a, b) in identity.vertices.iter().zip(&box_mesh.vertices) {
        assert_eq!(a.position, b.position);
    }

    // Standard shear: along Y, displacing X by amount = 0.5 around pivot [0, -1, 0].
    let params = ShearParams {
        amount: 0.5,
        axis: DeformAxis::Y,
        direction: DeformAxis::X,
        pivot: Vec3::new(0.0, -1.0, 0.0),
        subdivision: 2,
        field: None,
    };
    let sheared = apply_shear_with_params(&box_mesh, &params, None, None);
    assert!(sheared.vertices.len() > box_mesh.vertices.len());
    // Top vertices (y = +2) shift X by (2 - (-1)) * 0.5 = +1.5 -> max X becomes 1.0 + 1.5 = 2.5.
    assert!((sheared.bounds.max.x - 2.5).abs() < 1e-3);
    // Bottom vertices (y = -2) shift X by (-2 - (-1)) * 0.5 = -0.5 -> min X becomes -1.0 - 0.5 = -1.5.
    assert!((sheared.bounds.min.x - (-1.5)).abs() < 1e-3);
    for v in &sheared.vertices {
        let n_len = Vec3::from_array(v.normal).length();
        assert!((n_len - 1.0).abs() < 1e-2, "normal should stay unit length");
    }

    // Inverted infinite field (zero weight everywhere) keeps bounds unchanged.
    let zero_field = ShearParams {
        field: Some(EffectorField {
            field_type: EffectorFieldType::Infinite,
            invert: true,
            ..EffectorField::default()
        }),
        ..params
    };
    let unaffected = apply_shear_with_params(&box_mesh, &zero_field, None, None);
    assert!((unaffected.bounds.max.x - box_mesh.bounds.max.x).abs() < 1e-3);
    assert!((unaffected.bounds.min.x - box_mesh.bounds.min.x).abs() < 1e-3);
}

#[test]
pub(crate) fn voronoi_fracture_supports_distributions_caps_colors_and_motion() {
    let box_mesh = build_box(2.0, 2.0, 2.0);
    for dist in [
        FractureDistribution::Uniform,
        FractureDistribution::Surface,
        FractureDistribution::Center,
        FractureDistribution::Edges,
    ] {
        let params = VoronoiFractureParams {
            cells: 12,
            seed: 7,
            closed: true,
            distribution: dist,
            cell_scale: Vec3::new(120.0, 80.0, 100.0),
            distance: 1.5,
            scatter: 0.4,
            offset: 5.0,
            spin_rad: 0.5,
            direction: Vec3::new(0.5, 0.0, -0.25),
            rotation_deg: Vec3::new(15.0, 30.0, 0.0),
            fragment_scale: 95.0,
            gravity: 1.2,
            randomness: 35.0,
            random_colors: true,
            field: None,
        };
        let fractured = apply_voronoi_fracture_with_params(&box_mesh, &params, None, None);
        assert!(
            !fractured.vertices.is_empty() && !fractured.indices.is_empty(),
            "distribution {dist:?} must produce geometry"
        );
        assert_eq!(
            fractured.colors.len(),
            fractured.vertices.len(),
            "random_colors=true must populate per-vertex colors"
        );
        assert!(
            fractured.vertices.iter().any(|v| v.material_slot == 1),
            "closed=true must generate interior cap faces with material_slot == 1"
        );
        assert!(
            fractured.bounds.min.y < box_mesh.bounds.min.y - 0.5,
            "gravity + radial distance should push fragments downward"
        );
    }
}
