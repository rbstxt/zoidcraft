use super::*;

#[test]
pub(crate) fn dynamic_shadow_map_2048_and_shadow_modes_render_cleanly() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color =
        RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Rgba8Unorm, Some("c")).expect("color");
    let depth = RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Depth32Float, Some("d"))
        .expect("depth");
    let box_mesh = create_unit_box_mesh(&ctx);
    let cam = CameraParams::perspective_look_at(
        [0.0, 8.0, 12.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        45.0,
        1.0,
        0.1,
        200.0,
    );
    let light = [SceneLight {
        kind: LightKind::Directional,
        color: [1.0, 1.0, 1.0],
        position: [0.0, 20.0, 0.1],
        target: [0.0, 0.0, 0.0],
        intensity: 1.0,
        cast_shadow: true,
        ..Default::default()
    }];

    // Floor receiver scaled 12x0.2x12 at y=0, occluder box 2x2x2 at y=3.
    let floor_model = [
        [12.0, 0.0, 0.0, 0.0],
        [0.0, 0.2, 0.0, 0.0],
        [0.0, 0.0, 12.0, 0.0],
        [0.0, -0.1, 0.0, 1.0],
    ];
    let caster_model = [
        [2.0, 0.0, 0.0, 0.0],
        [0.0, 2.0, 0.0, 0.0],
        [0.0, 0.0, 2.0, 0.0],
        [0.0, 3.0, 0.0, 1.0],
    ];
    let draws = [
        MeshDrawCall {
            mesh: &box_mesh,
            model: floor_model,
            normal_matrix: mat4_identity(),
            material: MaterialParams {
                shading: ShadingModel::Lambert,
                base_color: [1.0, 1.0, 1.0],
                ..Default::default()
            },
            albedo_view: None,
            normal_view: None,
            matcap_view: None,
            cast_shadow: false,
            receive_shadow: true,
        },
        MeshDrawCall {
            mesh: &box_mesh,
            model: caster_model,
            normal_matrix: mat4_identity(),
            material: MaterialParams {
                shading: ShadingModel::Lambert,
                base_color: [1.0, 1.0, 1.0],
                ..Default::default()
            },
            albedo_view: None,
            normal_view: None,
            matcap_view: None,
            cast_shadow: true,
            receive_shadow: false,
        },
    ];

    renderer
        .render_with_extended_options(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &light,
                meshes: &draws,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
            &Scene3DExtendedOptions::default(),
        )
        .expect("render initial-size shadow map");

    for compat_mode in [CompatMode::Current, CompatMode::Legacy] {
        renderer
            .render_with_extended_options(
                &ctx,
                &color,
                &depth,
                &Scene3DPassInput {
                    camera: cam,
                    lights: &light,
                    meshes: &draws,
                    particles: &[],
                    compat_mode,
                    editing_camera: false,
                    selection_aabb: None,
                },
                &Scene3DExtendedOptions {
                    shadow_map_size: 2048,
                    ..Default::default()
                },
            )
            .expect("render with 2048 shadow map");
    }
    let expected_size = clamp_shadow_map_size(&ctx, 2048);
    assert_eq!(renderer.shadow_map_size(), expected_size);

    let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
    let err = crate::context::pop_validation_error(scope);
    assert!(
        err.is_none(),
        "GPU validation error with 2048 shadow map: {err:?}"
    );

    // Verify shadow is visible on floor right under the caster at origin (32, 32)
    // vs bright lit floor on the side (10, 32) for CompatMode::Current.
    renderer
        .render_with_extended_options(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &light,
                meshes: &draws,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
            &Scene3DExtendedOptions {
                shadow_map_size: 2048,
                ..Default::default()
            },
        )
        .expect("render Current 2048 shadow map");
    let px = readback_rgba8(&ctx, &color);
    let floor_row = 32usize;
    let dark_center = px[(floor_row * 64 + 32) * 4];
    let lit_side = px[(floor_row * 64 + 10) * 4];
    assert!(
        lit_side > 180 && dark_center < lit_side.saturating_sub(100),
        "expected dark shadow under caster ({dark_center}) vs bright lit floor ({lit_side})"
    );

    // Verify receive_shadow = false removes shadow on the floor.
    let mut draws_no_recv = [
        MeshDrawCall {
            mesh: &box_mesh,
            model: floor_model,
            normal_matrix: mat4_identity(),
            material: MaterialParams {
                shading: ShadingModel::Lambert,
                base_color: [1.0, 1.0, 1.0],
                receive_shadow: false,
                ..Default::default()
            },
            albedo_view: None,
            normal_view: None,
            matcap_view: None,
            cast_shadow: false,
            receive_shadow: true,
        },
        MeshDrawCall {
            mesh: &box_mesh,
            model: caster_model,
            normal_matrix: mat4_identity(),
            material: MaterialParams {
                shading: ShadingModel::Lambert,
                base_color: [1.0, 1.0, 1.0],
                ..Default::default()
            },
            albedo_view: None,
            normal_view: None,
            matcap_view: None,
            cast_shadow: true,
            receive_shadow: false,
        },
    ];
    renderer
        .render_with_extended_options(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &light,
                meshes: &draws_no_recv,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
            &Scene3DExtendedOptions {
                shadow_map_size: 2048,
                ..Default::default()
            },
        )
        .expect("render receive_shadow=false");
    let px_no_recv = readback_rgba8(&ctx, &color);
    assert!(
        px_no_recv[(floor_row * 64 + 32) * 4] > 180,
        "receive_shadow=false floor should remain fully lit, got {}",
        px_no_recv[(floor_row * 64 + 32) * 4]
    );

    // Verify cast_shadow = false on the box also removes the floor shadow.
    draws_no_recv[0].material.receive_shadow = true;
    draws_no_recv[1].cast_shadow = false;
    renderer
        .render_with_extended_options(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &light,
                meshes: &draws_no_recv,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
            &Scene3DExtendedOptions {
                shadow_map_size: 2048,
                ..Default::default()
            },
        )
        .expect("render cast_shadow=false");
    let px_no_cast = readback_rgba8(&ctx, &color);
    assert!(
        px_no_cast[(floor_row * 64 + 32) * 4] > 180,
        "cast_shadow=false occluder must not cast a floor shadow, got {}",
        px_no_cast[(floor_row * 64 + 32) * 4]
    );
}

#[test]
pub(crate) fn gpu_sphere_shadow_bias_prevents_self_shadowing_acne_at_zero_light_bias() {
    let ctx = match GpuContext::new_headless() {
        Ok(ctx) => ctx,
        Err(RenderError::NoAdapter(_)) if !crate::require_gpu_in_tests() => return,
        Err(err) => panic!("failed to init GpuContext: {err}"),
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color = RenderTarget::new(
        &ctx,
        64,
        64,
        wgpu::TextureFormat::Rgba8Unorm,
        Some("acne-color"),
    )
    .expect("color");
    let depth = RenderTarget::new(
        &ctx,
        64,
        64,
        wgpu::TextureFormat::Depth32Float,
        Some("acne-depth"),
    )
    .expect("depth");

    let sphere_data = zc_scene::build_sphere(4.0, 32, 24);
    let sphere_mesh = GpuMesh::from_mesh_data(&ctx, &sphere_data, Some("acne-sphere"));
    let cam = CameraParams::perspective_look_at(
        [0.0, 0.0, 12.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        45.0,
        1.0,
        0.1,
        100.0,
    );
    let light = [SceneLight {
        kind: LightKind::Directional,
        color: [1.0, 1.0, 1.0],
        position: [6.0, 8.0, 12.0],
        target: [0.0, 0.0, 0.0],
        intensity: 1.0,
        cast_shadow: true,
        shadow_bias: 0.0,
        ..Default::default()
    }];
    let make_draw = |receive_shadow: bool| {
        [MeshDrawCall {
            mesh: &sphere_mesh,
            model: mat4_identity(),
            normal_matrix: mat4_identity(),
            material: MaterialParams {
                shading: ShadingModel::Lambert,
                base_color: [0.85, 0.85, 0.85],
                receive_shadow,
                ..Default::default()
            },
            albedo_view: None,
            normal_view: None,
            matcap_view: None,
            cast_shadow: true,
            receive_shadow,
        }]
    };
    let draw_no_recv = make_draw(false);
    let draw_recv = make_draw(true);
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &light,
                meshes: &draw_no_recv,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render unshadowed sphere");
    let px_ref = readback_rgba8(&ctx, &color);

    // The shadow map kept from the first frame, and the first frame of a new renderer.
    let mut fresh_renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let [px_kept, px_first] = [&mut renderer, &mut fresh_renderer].map(|renderer| {
        renderer
            .render(
                &ctx,
                &color,
                &depth,
                &Scene3DPassInput {
                    camera: cam,
                    lights: &light,
                    meshes: &draw_recv,
                    particles: &[],
                    compat_mode: CompatMode::Current,
                    editing_camera: false,
                    selection_aabb: None,
                },
            )
            .expect("render self-shadowed sphere");
        readback_rgba8(&ctx, &color)
    });

    // On the lit front cap of a convex sphere, self-shadowing must NOT darken pixels into acne!
    let mut max_drop = 0i32;
    let mut bright_count = 0usize;
    for y in 24..40usize {
        for x in 24..40usize {
            let idx = (y * 64 + x) * 4;
            if px_ref[idx] > 100 {
                bright_count += 1;
                let darkest = px_kept[idx].min(px_first[idx]);
                max_drop = max_drop.max(i32::from(px_ref[idx]) - i32::from(darkest));
            }
        }
    }
    assert!(bright_count > 50, "expected lit sphere center pixels");
    assert!(
        max_drop <= 12,
        "convex sphere lit hemisphere must not exhibit self-shadowing acne (max_drop={max_drop})"
    );
}

#[test]
pub(crate) fn singular_perspective_camera_frustum_clamps_to_finite_projection() {
    for (fov_deg, aspect, near, far) in [
        (0.0_f32, 16.0 / 9.0, 0.1_f32, 1000.0_f32),
        (-45.0, 16.0 / 9.0, 0.1, 1000.0),
        (180.0, 16.0 / 9.0, 0.1, 1000.0),
        (360.0, 16.0 / 9.0, 0.1, 1000.0),
        (f32::NAN, 16.0 / 9.0, 0.1, 1000.0),
        (45.0, 16.0 / 9.0, 0.0, 0.0),
        (45.0, 16.0 / 9.0, 100.0, 10.0),
        (45.0, 0.0, -5.0, -1.0),
    ] {
        let m = mat4_perspective_rh(fov_deg.to_radians(), aspect, near, far);
        for col in &m {
            for &v in col {
                assert!(
                    v.is_finite(),
                    "non-finite entry in projection for fov={fov_deg}, near={near}, far={far}: {m:?}"
                );
            }
        }
        assert!(m[0][0] > 0.0 && m[1][1] > 0.0);
        assert!(m[2][2] < 0.0 && m[3][2] < 0.0);
    }

    let fg = mat4_perspective_film_gate(0.0, 36.0, 16.0 / 9.0, 0.0, 0.0, 0.0, 100.0, 10.0);
    for col in &fg {
        for &v in col {
            assert!(
                v.is_finite(),
                "film-gate singular projection non-finite: {fg:?}"
            );
        }
    }
}

#[test]
pub(crate) fn rectangular_lights_do_not_allocate_shadow_maps() {
    let rectangular = SceneLight {
        kind: LightKind::Point,
        penumbra: -1010.0,
        cast_shadow: true,
        ..Default::default()
    };
    let portal = SceneLight {
        penumbra: -3010.0,
        ..rectangular.clone()
    };
    let lights = [rectangular, portal];
    let assign = assign_shadow_lights(&lights, &[], CompatMode::Current);
    assert!(assign.spot_dir_casters.is_empty());
    assert_eq!(assign.light_slots[0], -1.0);
    assert_eq!(assign.light_slots[1], -1.0);
}

#[test]
pub(crate) fn material_texture_budget_includes_scene_group0() {
    assert_eq!(SCENE3D_GROUP0_SAMPLED_TEXTURES, 5);
    assert_eq!(SCENE3D_MESH_OBJECT_SAMPLED_TEXTURES, 9);
    validate_material_sampled_texture_budget(SCENE3D_MESH_OBJECT_SAMPLED_TEXTURES, 16)
        .expect("the standard mesh material budget fits the default WebGPU limit");
    let err = validate_material_sampled_texture_budget(12, 16)
        .expect_err("twelve material textures plus five scene textures exceed the limit");
    let msg = err.to_string();
    assert!(msg.contains("17"));
    assert!(msg.contains("5 scene group-0 textures"));
    assert!(msg.contains("12 material textures"));
}
