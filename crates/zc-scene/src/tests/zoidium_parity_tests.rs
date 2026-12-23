use super::*;

#[test]
pub(crate) fn text3d_position_mode_matches_cm3_with_sidebearing_descenders_and_bevel() {
    // Bounds with non-zero left sidebearing (min.x = 1.0), descender (min.y = -3.0),
    // and front/back bevel (min.z = -0.5, max.z = 4.5).
    let b_min = Vec3::new(1.0, -3.0, -0.5);
    let b_max = Vec3::new(11.0, 17.0, 4.5);
    // Base center offset: -(min + max) / 2 = (-6.0, -7.0, -2.0)
    assert_eq!(
        TextAlignMode::Center.alignment_offset(b_min, b_max),
        Vec3::new(-6.0, -7.0, -2.0)
    );
    // Left: x = 0 (preserves pen origin / left sidebearing!)
    assert_eq!(
        TextAlignMode::Left.alignment_offset(b_min, b_max),
        Vec3::new(0.0, -7.0, -2.0)
    );
    // Right: x = -(min.x + max.x) = -12.0 (NOT -11.0!)
    assert_eq!(
        TextAlignMode::Right.alignment_offset(b_min, b_max),
        Vec3::new(-12.0, -7.0, -2.0)
    );
    // Top: y = -(min.y + max.y) = -14.0 (NOT -17.0!)
    assert_eq!(
        TextAlignMode::Top.alignment_offset(b_min, b_max),
        Vec3::new(-6.0, -14.0, -2.0)
    );
    // Bottom: y = 0 (preserves typography baseline for descenders!)
    assert_eq!(
        TextAlignMode::Bottom.alignment_offset(b_min, b_max),
        Vec3::new(-6.0, 0.0, -2.0)
    );
    // Front: z = -(min.z + max.z) = -4.0 (NOT -4.5!)
    assert_eq!(
        TextAlignMode::Front.alignment_offset(b_min, b_max),
        Vec3::new(-6.0, -7.0, -4.0)
    );
    // Back: z = 0 (NOT +0.5!)
    assert_eq!(
        TextAlignMode::Back.alignment_offset(b_min, b_max),
        Vec3::new(-6.0, -7.0, 0.0)
    );
}

#[test]
pub(crate) fn text3d_bevel_side_profile_tension_line_height_and_scale_mode() {
    let rect = vec![vec![
        Vec2::new(0.0, 0.0),
        Vec2::new(10.0, 0.0),
        Vec2::new(10.0, 10.0),
        Vec2::new(0.0, 10.0),
    ]];
    let base_params = Text3DParams {
        thickness: 4.0,
        bevel_enabled: true,
        bevel_thickness: 1.0,
        bevel_size: 1.0,
        bevel_segments: 4,
        align: TextAlignMode::Center,
        ..Text3DParams::default()
    };

    // Both bevels front & back (Z span = 4 + 2*1 = 6); Front bevels front only (Z span = 5);
    // Back bevels back only (Z span = 5). All keep clean XY outset = 10 + 2*1 = 12 without cap holes.
    let m_both = extrude_contours_with_options(
        &rect,
        &base_params,
        &Text3DExtendedOptions {
            bevel_side: BevelSide::Both,
            bevel_profile: BevelProfile::Round,
            bevel_tension: 0.5,
            ..Text3DExtendedOptions::default()
        },
    )
    .expect("both bevel");
    let m_front = extrude_contours_with_options(
        &rect,
        &base_params,
        &Text3DExtendedOptions {
            bevel_side: BevelSide::Front,
            bevel_profile: BevelProfile::Round,
            bevel_tension: 0.5,
            ..Text3DExtendedOptions::default()
        },
    )
    .expect("front bevel");
    let m_back = extrude_contours_with_options(
        &rect,
        &base_params,
        &Text3DExtendedOptions {
            bevel_side: BevelSide::Back,
            bevel_profile: BevelProfile::Round,
            bevel_tension: 0.5,
            ..Text3DExtendedOptions::default()
        },
    )
    .expect("back bevel");
    assert_valid_mesh(&m_both, "bevel_both");
    assert_valid_mesh(&m_front, "bevel_front");
    assert_valid_mesh(&m_back, "bevel_back");
    assert!(((m_both.bounds.max.x - m_both.bounds.min.x) - 12.0).abs() < 1e-3);
    assert!(((m_both.bounds.max.z - m_both.bounds.min.z) - 6.0).abs() < 1e-3);
    assert!(((m_front.bounds.max.z - m_front.bounds.min.z) - 5.0).abs() < 1e-3);
    assert!(((m_back.bounds.max.z - m_back.bounds.min.z) - 5.0).abs() < 1e-3);
    assert_ne!(m_front.vertices, m_back.vertices);

    // Flat vs Round profile and different bevelTension produce distinct intermediate bevel vertices.
    let m_flat = extrude_contours_with_options(
        &rect,
        &base_params,
        &Text3DExtendedOptions {
            bevel_profile: BevelProfile::Flat,
            ..Text3DExtendedOptions::default()
        },
    )
    .expect("flat bevel");
    let m_tense = extrude_contours_with_options(
        &rect,
        &base_params,
        &Text3DExtendedOptions {
            bevel_profile: BevelProfile::Round,
            bevel_tension: 0.9,
            ..Text3DExtendedOptions::default()
        },
    )
    .expect("tense bevel");
    assert_valid_mesh(&m_flat, "bevel_flat");
    assert_valid_mesh(&m_tense, "bevel_tense");
    assert_ne!(m_both.vertices, m_flat.vertices);
    assert_ne!(m_both.vertices, m_tense.vertices);

    // Font line height from bbox (yMax=700, yMin=0, underline=0, upem=1000, height=20 -> lineHeight=14.0)
    // and TextScaleMode Current vs Legacy per-character split.
    let ttf = make_minimal_test_ttf();
    let multi_params = Text3DParams {
        text: String::from("A\nA"),
        height: 20.0,
        thickness: 2.0,
        letter_spacing: 3.0,
        ..Text3DParams::default()
    };
    let chars_cur = build_text3d_character_meshes(
        &ttf,
        &multi_params,
        &Text3DExtendedOptions {
            text_scale_mode: TextScaleMode::Current,
            ..Text3DExtendedOptions::default()
        },
        Vec3::new(2.0, 3.0, 0.0),
    )
    .expect("split current");
    let chars_leg = build_text3d_character_meshes(
        &ttf,
        &multi_params,
        &Text3DExtendedOptions {
            text_scale_mode: TextScaleMode::Legacy,
            ..Text3DExtendedOptions::default()
        },
        Vec3::new(2.0, 3.0, 0.0),
    )
    .expect("split legacy");
    assert_eq!(chars_cur.len(), 2);
    // Second line sits at y = -14.0 = -(700 - 0 + 0) * (20 / 1000)
    assert!((chars_cur[1].layout_pos.y + 14.0).abs() < 1e-4);
    assert_eq!(chars_cur[0].mesh_scale, Vec3::new(2.0, 3.0, 0.0));
    assert_eq!(chars_leg[0].mesh_scale, Vec3::ONE);
}

#[test]
pub(crate) fn particles_pid_zero_rotation_sign_alpha_and_cm3_lut_parity() {
    // pid = 0 MUST evaluate rand(vec2(0, 0)) = 0.0 (NOT pid + 1 = 1!)
    let params = ParticleSystemParams {
        count: 2,
        rate: 10.0,
        lifetime: 2.0,
        position_dist: PositionDistribution::Box,
        origin: Vec3::ZERO,
        position_spread: Vec3::new(10.0, 20.0, 30.0),
        velocity_dist: VelocityDistribution::Box,
        velocity: Vec3::ZERO,
        velocity_spread: Vec3::ZERO,
        initial_angle_deg: 30.0,
        angle_spread_deg: 60.0,
        ..ParticleSystemParams::default()
    };
    let p0 = evaluate_particle(0, 1.0, &params);
    assert!(p0.alive);
    // For pid = 0: r1 = r2 = r3 = particle_hash(0, 0) = 0.0 -> offset = -0.5 * spread
    assert!((p0.position[0] + 5.0).abs() < 1e-5);
    assert!((p0.position[1] + 10.0).abs() < 1e-5);
    assert!((p0.position[2] + 15.0).abs() < 1e-5);
    // a0 = (30 + (0 - 0.5) * 60) deg = 0 deg
    assert!(p0.angle.abs() < 1e-5);

    // For pid = 1 at time = 1.0: delay = 0.1, elapsed = 0.9, cycle = 1.0, k = 1.0
    let p1 = evaluate_particle(1, 1.0, &params);
    let expected_r1 = particle_hash(1.0, 1.0);
    let expected_r2 = particle_hash(1.0, 2.0);
    let expected_r3 = particle_hash(1.0, 3.0);
    assert!((p1.position[0] - (expected_r1 - 0.5) * 10.0).abs() < 1e-5);
    assert!((p1.position[1] - (expected_r2 - 0.5) * 20.0).abs() < 1e-5);
    assert!((p1.position[2] - (expected_r3 - 0.5) * 30.0).abs() < 1e-5);

    // Perspective point size parity: default Zoidium size (38/255) at dist=80, width=1920 -> 178.8235px
    let px = perspective_point_size(38.0 / 255.0, 1920.0, 80.0);
    assert!((px - 178.82353).abs() < 1e-3);

    // Rotation sign: +vAngle rotates sprite UV CCW -> visual CW -> quad rotation is -vAngle
    let v_angle = std::f32::consts::FRAC_PI_2;
    assert_eq!(cm3_quad_rotation_rad(v_angle), -v_angle);
    let uv_rot = cm3_rotate_point_sprite_uv([1.0, 0.5], v_angle);
    // x = +0.5, y = 0.0; c = 0, s = -1 -> rotatedUV = (0.5, 0.5 + 0.5) = (0.5, 1.0)
    assert!((uv_rot[0] - 0.5).abs() < 1e-5);
    assert!((uv_rot[1] - 1.0).abs() < 1e-5);

    // Single premultiplication check (no double alpha^2 darkening)
    let straight_sprite = [1.0, 0.5, 0.25, 0.5];
    let premul_sprite = [0.5, 0.25, 0.125, 0.5];
    let v_color_premul = [0.5, 0.5, 0.5, 0.5];
    let c_from_straight = compose_particle_fragment_premul(straight_sprite, v_color_premul, false);
    let c_from_premul = compose_particle_fragment_premul(premul_sprite, v_color_premul, true);
    for k in 0..4 {
        assert!((c_from_straight[k] - c_from_premul[k]).abs() < 1e-6);
    }
    assert!((c_from_premul[0] - 0.25).abs() < 1e-6);

    // 32-texel CM3 LUT baking and texel-center linear sampling
    let stops = vec![
        GradientStop {
            position: 0.0,
            color: [1.0, 1.0, 1.0, 1.0],
        },
        GradientStop {
            position: 1.0,
            color: [1.0, 1.0, 1.0, 0.0],
        },
    ];
    let lut = bake_cm3_gradient_lut_rgba8(&stops, true);
    assert_eq!(lut[0], [255, 255, 255, 255]);
    // i = 16 -> t = 0.5 -> a = 0.5 -> floor(255 * 0.5) = 127
    assert_eq!(lut[16], [127, 127, 127, 127]);
    let s0 = sample_cm3_gradient_lut(&lut, 0.0);
    assert!((s0[3] - 1.0).abs() < 1e-5);
}

#[test]
pub(crate) fn wire_point_count_preset_centering_and_subdivision_parity() {
    // CM3 Wire uses `loops * outer` points (NOT +1): for loops=1, outer=4, size=(0,0,10),
    // points are z = 0, 2.5, 5.0, 7.5 -> total Z span = 7.5 + 2*radius (not 10.0 + 2*radius!).
    let wire = build_wire(Vec3::new(0.0, 0.0, 10.0), 0.1, 1, 6, 4);
    assert_valid_mesh(&wire, "wire_exact_points");
    let z_span = wire.bounds.max.z - wire.bounds.min.z;
    assert!(
        (z_span - 7.5).abs() < 0.25,
        "expected wire z_span ~7.5 for loops*outer=4 points, got {z_span}"
    );
    let wire_center = 0.5 * (wire.bounds.min + wire.bounds.max);
    assert!(wire_center.length() < 1e-4);

    // Odd-segment preset shapes must be bounding-box centered (matching CM3 `e.center()`).
    for (name, m) in [
        ("cyl_3", build_cylinder(5.0, 5.0, 10.0, 3, false)),
        ("circle_3", build_circle(6.0, 3)),
        ("sphere_5x3", build_sphere(8.0, 5, 3)),
        ("donut_3x5", build_donut(10.0, 2.0, 3, 5)),
    ] {
        assert_valid_mesh(&m, name);
        let c = 0.5 * (m.bounds.min + m.bounds.max);
        assert!(
            c.length() < 1e-4,
            "{name}: expected centered bounds, got {c:?}"
        );
    }

    // 4-way triangle subdivision parity (`subdivision_polygons` & `subdivide_mesh`)
    assert_eq!(subdivision_polygons(1), 1);
    assert_eq!(subdivision_polygons(4), 4);
    assert_eq!(subdivision_polygons(16), 16);
    assert_eq!(subdivision_polygons(64), 64);
    assert_eq!(subdivision_polygons(256), 256);
    assert_eq!(subdivision_polygons(999), 256);
    let b = build_box(4.0, 4.0, 4.0);
    let sub16 = subdivide_mesh(&b, 16);
    assert_valid_mesh(&sub16, "subdivided_box_16");
    assert_eq!(sub16.triangle_count(), b.triangle_count() * 16);
}

#[test]
pub(crate) fn camera_plus_vibrate_film_gate_and_ortho_resolution_parity() {
    // Exact Zoidium `vibrateHashNoise(0, 0)` = fract(sin(12.9898) * 43758.5453) * 2 - 1
    let raw = (12.9898_f64).sin() * 43758.5453_f64;
    let expected_h0 = (raw - raw.floor()) * 2.0 - 1.0;
    assert!((vibrate_hash_noise(0, 0.0) - expected_h0).abs() < 1e-12);

    // Stepped (`regular_pulse`) vs smooth value noise at fractional x = 0.25
    let smooth_v = vibrate_sample_noise(0.25, 0.0, false);
    let stepped_v = vibrate_sample_noise(0.25, 0.0, true);
    assert!((stepped_v - expected_h0).abs() < 1e-12);
    assert!((smooth_v - stepped_v).abs() > 1e-3);

    // Full vibrate: rotation amplitude in degrees, relative mode, additive pose
    let full = CameraPlusVibrateFullParams {
        enabled: true,
        regular_pulse: false,
        relative: true,
        seed: 7.0,
        enable_position: true,
        position_amplitude: Vec3::new(10.0, 0.0, 0.0),
        position_frequency: 1.5,
        enable_rotation: true,
        rotation_amplitude_deg: Vec3::new(0.0, 90.0, 0.0),
        rotation_frequency: 0.5,
    };
    let base_pos = Vec3::new(200.0, 0.0, 80.0);
    let base_rot = Vec3::new(0.0, 1.0, 0.0);
    let (p_out, r_out) = apply_camera_vibrate(10.0, &full, base_pos, base_rot);
    let exp_px =
        base_pos.x + (vibrate_sample_noise(15.0, 7.0, false) * (10.0 * 0.01 * 200.0)) as f32;
    let exp_ry = base_rot.y
        + (vibrate_sample_noise(5.0, 7.0 + 101.0 + 17.0, false)
            * (90.0 * 0.01 * 1.0)
            * (std::f64::consts::PI / 180.0)) as f32;
    assert!((p_out.x - exp_px).abs() < 1e-5);
    assert!((r_out.y - exp_ry).abs() < 1e-5);

    // Film gate 36mm at 1920x1080 with 35mm focal length and zoom=1
    let film = CameraPlusFilmParams::default();
    let [hfov, vfov] = film.field_of_view_deg(1920.0, 1080.0);
    assert!((vfov - 32.269_38).abs() < 1e-3);
    assert!((hfov - 54.432_22).abs() < 1e-3);
    let roundtrip_fl = CameraPlusFilmParams::focal_length_for_fov(1, vfov, 36.0, 1.0, 16.0 / 9.0)
        .expect("valid focal length");
    assert!((roundtrip_fl - 35.0).abs() < 1e-3);

    // Orthographic projection coupled to sequence resolution
    let ortho_1x = CameraProjection::orthographic_from_resolution(1920.0, 1080.0, 1.0, 0.1, 5000.0);
    let ortho_2x = CameraProjection::orthographic_from_resolution(1920.0, 1080.0, 2.0, 0.1, 5000.0);
    assert!((ortho_2x.x_axis.x - 2.0 * ortho_1x.x_axis.x).abs() < 1e-5);
}
