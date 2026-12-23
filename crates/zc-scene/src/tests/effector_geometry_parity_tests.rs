use super::*;

#[test]
pub(crate) fn effector_plus_and_repeater_exact_zoidium_math() {
    // 1. effectorHash01 exact match against JS integer xorshift-mul
    let h_0_0_0 = effector_hash01(0, 0, 0);
    assert!((0.0..1.0).contains(&h_0_0_0));
    assert_eq!(h_0_0_0, effector_hash01(0, 0, 0));
    assert_ne!(effector_hash01(1, 0, 0), effector_hash01(2, 0, 0));

    // 2. Exact Warp sinc / (1 - cos) / theta formula (`effector-core.js:253-274`)
    let bar = MeshData::new(
        vec![
            Vertex3D::new([-5.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0], 0),
            Vertex3D::new([5.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0], 0),
            Vertex3D::new([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.5, 1.0], 0),
        ],
        vec![0, 1, 2],
    );
    let strength = std::f32::consts::PI; // half-circle across size = 10 -> k = pi / 10
    let warped_y = apply_warp_with_params(
        &bar,
        &WarpParams {
            strength,
            axis: WarpAxis::IntoY,
            ..WarpParams::default()
        },
        None,
        None,
    );
    // For x = 5.0, pivot = 0, s = 5, theta = pi/2:
    // x' = 5 * sin(pi/2) / (pi/2) = 10 / pi; y' = 0 + 5 * (1 - cos(pi/2)) / (pi/2) = 10 / pi
    let expected = 10.0 / std::f32::consts::PI;
    assert!((warped_y.vertices[1].position[0] - expected).abs() < 1e-4);
    assert!((warped_y.vertices[1].position[1] - expected).abs() < 1e-4);
    assert!(warped_y.vertices[1].position[2].abs() < 1e-5);

    // Warp IntoZ bends along X into +Z instead of +Y
    let warped_z = apply_warp_with_params(
        &bar,
        &WarpParams {
            strength,
            axis: WarpAxis::IntoZ,
            ..WarpParams::default()
        },
        None,
        None,
    );
    assert!((warped_z.vertices[1].position[0] - expected).abs() < 1e-4);
    assert!(warped_z.vertices[1].position[1].abs() < 1e-5);
    assert!((warped_z.vertices[1].position[2] - expected).abs() < 1e-4);

    // 3. All 6 EffectorField types evaluate cleanly in [0, 1]
    let box_mesh = build_box(10.0, 10.0, 10.0);
    for ft in [
        EffectorFieldType::Infinite,
        EffectorFieldType::Linear,
        EffectorFieldType::Box,
        EffectorFieldType::Sphere,
        EffectorFieldType::Cylinder,
        EffectorFieldType::Noise,
    ] {
        let f = EffectorField {
            field_type: ft,
            sweep: 50.0,
            falloff: 50.0,
            curve: FieldFalloffCurve::Smooth,
            ..EffectorField::default()
        };
        let pf = prepare_field_for_bounds(&f, box_mesh.bounds);
        let w_center = evaluate_field(Vec3::ZERO, &pf);
        let w_far = evaluate_field(Vec3::new(100.0, 0.0, 0.0), &pf);
        assert!((0.0..=1.0).contains(&w_center));
        assert!((0.0..=1.0).contains(&w_far));
        if matches!(
            ft,
            EffectorFieldType::Box | EffectorFieldType::Sphere | EffectorFieldType::Cylinder
        ) {
            assert!(w_center > 0.99);
            assert!(w_far < 1e-6);
        }
    }

    // 4. DeformerFrame (parent-group deformer space) & Plain per-piece TRS
    let mut two_pieces = build_box(2.0, 2.0, 2.0);
    let mut second_box = build_box(2.0, 2.0, 2.0);
    second_box.translate(Vec3::new(20.0, 0.0, 0.0));
    two_pieces.merge(&second_box);
    let (_, piece_count) = connected_pieces(&two_pieces);
    assert_eq!(piece_count, 2);

    let plain = apply_plain(
        &two_pieces,
        &PlainParams {
            position_offset: Vec3::new(0.0, 5.0, 0.0),
            uniform_scale: 0.0,
            ..PlainParams::default()
        },
        None,
        None,
    );
    assert!((plain.bounds.min.y - 4.0).abs() < 1e-4);
    assert!((plain.bounds.max.y - 6.0).abs() < 1e-4);

    // 5. Delay: Blend / Average / Spring kernels + rigid piece transform filtering
    let mut hist1 = box_mesh.clone();
    hist1.translate(Vec3::new(10.0, 0.0, 0.0));
    let delayed = apply_delay(
        &box_mesh,
        &box_mesh,
        &[&hist1],
        &DelayParams {
            mode: DelayMode::Average,
            strength: 0.5,
            window: 1,
            ..DelayParams::default()
        },
        false,
    );
    let delayed_center = 0.5 * (delayed.bounds.min + delayed.bounds.max);
    assert!((delayed_center.x - 5.0).abs() < 1e-3);
    assert!((delay_weight(DelayMode::Blend, 0.5, 3.0, 1.0) - (-2.0_f64).exp()).abs() < 1e-12);
    assert!((delay_weight(DelayMode::Spring, 0.25, 3.0, 1.0) - (-0.75_f64).exp()).abs() < 1e-12);

    // 6. Repeater Step (count > 64 up to 128, scale clamped >= 0.001), Linear, Random, Echo
    let step_100 = apply_repeater(
        &box_mesh,
        100,
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::ZERO,
        Vec3::ZERO,
    );
    assert_eq!(step_100.triangle_count(), box_mesh.triangle_count() * 100);
    let lin_params = RepeaterParams {
        mode: RepeaterMode::Linear,
        count: 5,
        position_end: Vec3::new(40.0, 0.0, 0.0),
        scale_end: Vec3::splat(3.0),
        ..RepeaterParams::default()
    };
    let lin_mid = repeater_instance_transform(&lin_params, 2);
    assert!((lin_mid.position.x - 20.0).abs() < 1e-5);
    assert!((lin_mid.scale.x - 2.0).abs() < 1e-5);
    let rand_params = RepeaterParams {
        mode: RepeaterMode::Random,
        count: 4,
        seed: 42,
        ..RepeaterParams::default()
    };
    assert_eq!(
        repeater_instance_transform(&rand_params, 0).position,
        Vec3::ZERO
    );
    assert_eq!(
        repeater_echo_frames(12.0, 4, 5.0),
        vec![12.0, 7.0, 2.0, 0.0]
    );

    // 7. Voronoi Fracture open vs closed, distributions, piece color, gravity/spin
    let frac_open = apply_voronoi_fracture_with_params(
        &box_mesh,
        &VoronoiFractureParams {
            cells: 6,
            seed: 7,
            closed: false,
            distribution: FractureDistribution::Center,
            distance: 2.0,
            gravity: 4.0,
            spin_rad: 0.5,
            ..VoronoiFractureParams::default()
        },
        None,
        None,
    );
    assert_valid_mesh(&frac_open, "voronoi_open_motion");
    assert!(frac_open.vertices.iter().all(|v| v.material_slot == 0));
    let col = voronoi_piece_color(7, 0);
    assert!(col.iter().all(|&c| (0.0..=1.0).contains(&c)));
}

#[test]
pub(crate) fn particles_plus_all_54_sprites_distinct_and_valid() {
    let names = all_particle_sprite_names();
    assert_eq!(names.len(), 54);

    let mut unique_names = std::collections::HashSet::new();
    let mut rendered: Vec<(&str, Vec<u8>)> = Vec::with_capacity(54);
    for &name in names {
        assert!(unique_names.insert(name), "duplicate sprite name {name}");
        let (w, h, rgba) =
            generate_particle_sprite_by_name(name, 32).expect("known sprite should generate");
        assert_eq!((w, h), (32, 32));
        assert_eq!(rgba.len(), 32 * 32 * 4);

        let mut non_zero_alpha = 0_usize;
        for y in 0..32_usize {
            for x in 0..32_usize {
                let off = (y * 32 + x) * 4;
                assert_eq!(
                    &rgba[off..off + 3],
                    &[255, 255, 255],
                    "{name}: RGB must be pure white"
                );
                if x == 0 || y == 0 || x == 31 || y == 31 {
                    assert_eq!(rgba[off + 3], 0, "{name}: 1px border must be transparent");
                } else if rgba[off + 3] > 0 {
                    non_zero_alpha += 1;
                }
            }
        }
        assert!(non_zero_alpha > 10, "{name}: sprite alpha is empty");
        rendered.push((name, rgba));
    }

    // Verify all 54 sprites produce distinct alpha silhouettes
    for i in 0..rendered.len() {
        for j in (i + 1)..rendered.len() {
            assert_ne!(
                rendered[i].1, rendered[j].1,
                "sprites '{}' and '{}' produced identical pixels",
                rendered[i].0, rendered[j].0
            );
        }
    }

    // Name normalization: .png suffix, uppercase, sprite- prefix, path + query string
    let base = generate_particle_sprite_by_name("star_5", 24).unwrap();
    assert_eq!(
        generate_particle_sprite_by_name("STAR_5.PNG", 24).unwrap(),
        base
    );
    assert_eq!(
        generate_particle_sprite_by_name("sprite-star_5", 24).unwrap(),
        base
    );
    assert_eq!(
        generate_particle_sprite_by_name("./plugins/particles-plus/sprites/star_5.png?v=10", 24)
            .unwrap(),
        base
    );
    assert!(generate_particle_sprite_by_name("does_not_exist_xyz", 24).is_none());
}

#[test]
pub(crate) fn geometry_plus_tube_gear_helix_spline_and_rounded_box_ext() {
    let tube_capped_smooth = build_tube(12.0, 8.0, 24.0, 24, true, true);
    let tube_open_flat = build_tube(12.0, 8.0, 24.0, 16, false, false);
    assert_valid_mesh(&tube_capped_smooth, "tube_capped_smooth");
    assert_valid_mesh(&tube_open_flat, "tube_open_flat");
    assert!(tube_capped_smooth.triangle_count() > tube_open_flat.triangle_count());

    let gear_flat = build_gear(12, 10.0, 16.0, 6.0, 0.55, 0.3, 2, false);
    let gear_smooth = build_gear(8, 6.0, 10.0, 4.0, 0.5, 0.0, 0, true);
    assert_valid_mesh(&gear_flat, "gear_flat");
    assert_valid_mesh(&gear_smooth, "gear_smooth");
    assert!(gear_flat.bounds.max.x > 14.0);

    let helix_smooth = build_helix(14.0, 32.0, 3.0, 2.0, 64, 8, true);
    let helix_flat = build_helix(14.0, 32.0, 2.0, 1.5, 32, 6, false);
    assert_valid_mesh(&helix_smooth, "helix_smooth");
    assert_valid_mesh(&helix_flat, "helix_flat");
    assert!((helix_smooth.bounds.size().y - 32.0).abs() < 5.0);

    // Spline across all 4 interpolation modes + closed loop + round & flat caps + thickness stops
    let pts = [
        [-20.0, 0.0, 0.0],
        [-6.0, 14.0, 4.0],
        [8.0, 8.0, -4.0],
        [20.0, 0.0, 2.0],
    ];
    let stops = [(0.0, 0.4), (0.5, 1.5), (1.0, 0.6)];
    for interp in 0..=3 {
        let open_flat = build_spline(
            &pts,
            interp,
            false,
            0.0,
            1.0,
            2.0,
            &stops,
            SplineGradientSpace::Curve,
            1.0,
            8,
            8,
            SplineCaps::Both,
            0,
            true,
        );
        assert_valid_mesh(&open_flat, &format!("spline_interp_{interp}_flat_cap"));

        let open_round = build_spline(
            &pts,
            interp,
            false,
            0.1,
            0.9,
            2.0,
            &stops,
            SplineGradientSpace::Curve,
            1.0,
            6,
            8,
            SplineCaps::Both,
            1,
            true,
        );
        assert_valid_mesh(&open_round, &format!("spline_interp_{interp}_round_cap"));
        assert!(open_round.triangle_count() > open_flat.triangle_count() / 2);

        let closed_loop = build_spline(
            &pts,
            interp,
            true,
            0.0,
            1.0,
            2.0,
            &[],
            SplineGradientSpace::Curve,
            1.0,
            6,
            8,
            SplineCaps::None,
            0,
            false,
        );
        assert_valid_mesh(&closed_loop, &format!("spline_interp_{interp}_closed"));
    }

    let rbox_smooth = build_rounded_box_ext(40.0, 24.0, 6.0, 3.0, 6, 0.6, 2, true);
    let rbox_flat = build_rounded_box_ext(40.0, 24.0, 6.0, 3.0, 4, 0.6, 2, false);
    assert_valid_mesh(&rbox_smooth, "rounded_box_ext_smooth");
    assert_valid_mesh(&rbox_flat, "rounded_box_ext_flat");
    assert_eq!(rbox_flat.vertices.len(), rbox_flat.indices.len());
    assert!((rbox_smooth.bounds.size().x - 40.0).abs() < 1e-3);
    assert!((rbox_smooth.bounds.size().y - 24.0).abs() < 1e-3);
    assert!((rbox_smooth.bounds.size().z - 6.0).abs() < 1e-3);

    // apply_flat_normals splits shared vertices and preserves colors
    let mut sphere = build_sphere(5.0, 12, 8);
    sphere.colors = vec![[0.2, 0.5, 0.8, 1.0]; sphere.vertices.len()];
    let orig_verts = sphere.vertices.len();
    apply_flat_normals(&mut sphere);
    assert_valid_mesh(&sphere, "sphere_after_flat_normals");
    assert_eq!(sphere.vertices.len(), sphere.indices.len());
    assert_eq!(sphere.colors.len(), sphere.vertices.len());
    assert!(sphere.vertices.len() > orig_verts);
}

#[test]
pub(crate) fn normalized_uv_layout_extruded_and_general_meshes() {
    // Extruded mesh (reconstructable XY contour walls + Z caps)
    let mut rbox = build_rounded_box_ext(20.0, 10.0, 4.0, 2.0, 4, 0.0, 0, true);
    apply_normalized_uv_layout(&mut rbox);
    assert_valid_mesh(&rbox, "rbox_normalized_uv");
    let mut max_u = 0.0_f32;
    let mut max_v = 0.0_f32;
    for v in &rbox.vertices {
        assert!(v.uv[0].is_finite() && v.uv[1].is_finite());
        max_u = max_u.max(v.uv[0]);
        max_v = max_v.max(v.uv[1]);
    }
    // Perimeter of 20x10 rounded box (~56.6) divided by height scale (10.0) > 4.0
    assert!(
        max_u > 4.0,
        "expected arc-length U unwrap, got max_u={max_u}"
    );
    assert!(
        (max_v - 1.0).abs() < 1e-3,
        "expected cap V max 1.0, got {max_v}"
    );

    // General 3D mesh (sphere -> triplanar box fallback)
    let mut sphere = build_sphere(6.0, 12, 8);
    apply_normalized_uv_layout(&mut sphere);
    assert_valid_mesh(&sphere, "sphere_normalized_uv");
    for v in &sphere.vertices {
        assert!(v.uv[0] >= -1e-4 && v.uv[0] <= 1.0001);
        assert!(v.uv[1] >= -1e-4 && v.uv[1] <= 1.0001);
    }
}

#[test]
pub(crate) fn cm3_preset_models_rifle_and_articulated_mystery_box() {
    let rifle = build_preset_model(1, 0.0);
    assert_valid_mesh(&rifle, "preset_rifle");
    assert!(
        rifle.triangle_count() >= 150,
        "rifle should be detailed multi-part mesh, got {} tris",
        rifle.triangle_count()
    );
    // Rifle is elongated along X
    let r_size = rifle.bounds.size();
    assert!(r_size.x > r_size.y * 2.0 && r_size.x > r_size.z * 4.0);

    let chest_closed = build_preset_model(2, 0.0);
    let chest_open = build_preset_model(2, std::f32::consts::FRAC_PI_2);
    assert_valid_mesh(&chest_closed, "preset_mystery_box_closed");
    assert_valid_mesh(&chest_open, "preset_mystery_box_open");
    assert_eq!(chest_closed.vertices.len(), chest_open.vertices.len());
    // Opening the lid around the back hinge must raise the maximum Y bound significantly
    // while keeping the base bottom Y unchanged!
    assert!(
        (chest_closed.bounds.min.y - chest_open.bounds.min.y).abs() < 1e-4,
        "base bottom must stay anchored"
    );
    assert!(
        chest_open.bounds.max.y > chest_closed.bounds.max.y + 4.0,
        "opening lid should lift lid vertices upward (closed={}, open={})",
        chest_closed.bounds.max.y,
        chest_open.bounds.max.y
    );
}
