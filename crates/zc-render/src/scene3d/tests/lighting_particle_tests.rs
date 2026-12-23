use super::*;

#[test]
pub(super) fn default_cm3_light_distance_zero_and_pbr_irradiance_match_three_r91() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color =
        RenderTarget::new(&ctx, 32, 32, wgpu::TextureFormat::Rgba8Unorm, Some("c")).expect("color");
    let depth = RenderTarget::new(&ctx, 32, 32, wgpu::TextureFormat::Depth32Float, Some("d"))
        .expect("depth");
    let mesh = create_unit_box_mesh(&ctx);
    let cam = CameraParams::perspective_look_at(
        [0.0, 0.0, 2.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        45.0,
        1.0,
        0.1,
        500.0,
    );

    // 1. Default CM3 PointLight (distance=0, decay=1) at dist ~141.4 must have NO falloff (atten = 1.0)
    //    and * PI irradiance scaling -> white matte face directly facing light renders near 255.
    let far_point = SceneLight {
        kind: LightKind::Point,
        color: [1.0, 1.0, 1.0],
        position: [0.0, 0.0, 141.9],
        intensity: 1.0,
        distance: 0.0,
        decay: 1.0,
        cast_shadow: false,
        ..Default::default()
    };
    let draw = MeshDrawCall {
        mesh: &mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::StandardPbr,
            base_color: [1.0, 1.0, 1.0],
            roughness: 1.0,
            metalness: 0.0,
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    };
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[far_point],
                meshes: &[draw],
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render");
    let px = readback_rgba8(&ctx, &color);
    let center = (16 * 32 + 16) * 4;
    assert!(
        px[center] >= 245 && px[center + 1] >= 245 && px[center + 2] >= 245,
        "expected bright ~255 lit face (no distance=0 attenuation, *PI irradiance), got {:?}",
        &px[center..center + 4]
    );

    // 2. Zero lights must render pure black (0, 0, 0, 255) — no fake headlight or 0.08 floor.
    let draw_dark = MeshDrawCall {
        mesh: &mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::StandardPbr,
            base_color: [1.0, 1.0, 1.0],
            roughness: 0.5,
            metalness: 0.0,
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    };
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[],
                meshes: &[draw_dark],
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render 0 lights");
    let px_dark = readback_rgba8(&ctx, &color);
    assert_eq!(
        &px_dark[center..center + 4],
        &[0, 0, 0, 255],
        "0 lights must render pure black"
    );

    // 3. Pure metal (metalness = 1.0) under pure Ambient light must have zero diffuse ambient.
    let amb = SceneLight {
        kind: LightKind::Ambient,
        color: [1.0, 1.0, 1.0],
        intensity: 1.0,
        cast_shadow: false,
        ..Default::default()
    };
    let draw_metal = MeshDrawCall {
        mesh: &mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::StandardPbr,
            base_color: [1.0, 1.0, 1.0],
            roughness: 0.5,
            metalness: 1.0,
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    };
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[amb],
                meshes: &[draw_metal],
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render pure metal ambient");
    let px_metal = readback_rgba8(&ctx, &color);
    assert_eq!(
        &px_metal[center..center + 4],
        &[0, 0, 0, 255],
        "metalness=1.0 must have zero diffuse ambient"
    );

    // 4. Matcap with no texture must use flat 0.5 fallback (~128).
    let draw_matcap = MeshDrawCall {
        mesh: &mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Matcap,
            base_color: [1.0, 1.0, 1.0],
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    };
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[],
                meshes: &[draw_matcap],
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render matcap fallback");
    let px_mc = readback_rgba8(&ctx, &color);
    assert!(
        (px_mc[center] as i32 - 128).abs() <= 2 && px_mc[center + 3] == 255,
        "matcap fallback must be flat 0.5 (~128), got {:?}",
        &px_mc[center..center + 4]
    );
}

#[test]
pub(super) fn particle_screen_space_size_matches_cm3_gl_point_size() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let size = 128u32;
    let color = RenderTarget::new(&ctx, size, size, wgpu::TextureFormat::Rgba8Unorm, Some("c"))
        .expect("color");
    let depth = RenderTarget::new(
        &ctx,
        size,
        size,
        wgpu::TextureFormat::Depth32Float,
        Some("d"),
    )
    .expect("depth");
    let solid_white = ctx
        .create_rgba8_texture("solid particle", 1, 1, &[255, 255, 255, 255])
        .expect("sprite");
    let cam = CameraParams::perspective_look_at(
        [0.0, 0.0, 80.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        60.0,
        1.0,
        0.1,
        500.0,
    );
    // Expected CM3 gl_PointSize = 0.149 * 128 * 50 / 80 = 11.92 px.
    let inst = [ParticleInstance {
        position: [0.0, 0.0, 0.0],
        size: 0.149,
        rotation: 0.0,
        color: [1.0, 1.0, 1.0, 1.0],
        end_position: [0.0; 3],
        params: [0.0; 4],
    }];
    let pdraw = [ParticleDrawCall {
        instances: &inst,
        sprite_view: Some(&solid_white.view),
        blend: ParticleBlend::Normal,
    }];
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[],
                meshes: &[],
                particles: &pdraw,
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render particle");
    let px = readback_rgba8(&ctx, &color);
    let mid_row = (size / 2) as usize;
    let lit_cols = (0..size as usize)
        .filter(|&x| px[(mid_row * size as usize + x) * 4 + 3] > 128)
        .count();
    assert!(
        (10..=14).contains(&lit_cols),
        "expected ~12px CM3 screen-space particle width, got {lit_cols}px"
    );
}

#[test]
pub(super) fn multi_light_point_shadows_pbr_maps_and_dof_render_cleanly() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color =
        RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Rgba8Unorm, Some("c")).expect("color");
    let depth = RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Depth32Float, Some("d"))
        .expect("depth");
    let mesh = create_unit_box_mesh(&ctx);
    let tex = ctx
        .create_rgba8_texture("pbr map", 2, 2, &[200; 16])
        .expect("tex");
    let cam = CameraParams::perspective_look_at(
        [0.0, 2.0, 12.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        45.0,
        1.0,
        0.1,
        500.0,
    );
    let lights = [
        SceneLight {
            kind: LightKind::Directional,
            position: [10.0, 15.0, 10.0],
            target: [0.0, 0.0, 0.0],
            cast_shadow: true,
            ..Default::default()
        },
        SceneLight {
            kind: LightKind::Spot,
            position: [-10.0, 12.0, 10.0],
            target: [0.0, 0.0, 0.0],
            cast_shadow: true,
            ..Default::default()
        },
        SceneLight {
            kind: LightKind::Point,
            position: [0.0, 10.0, 8.0],
            cast_shadow: true,
            ..Default::default()
        },
    ];
    let draws = [MeshDrawCall {
        mesh: &mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::StandardPbr,
            wrap: TextureWrap::MirroredRepeat,
            emissive: [0.1, 0.1, 0.1],
            emissive_intensity: 0.5,
            alpha_test: 0.1,
            reflection_intensity: 0.5,
            albedo_premultiplied: false,
            ..Default::default()
        },
        albedo_view: Some(&tex.view),
        normal_view: None,
        matcap_view: None,
        cast_shadow: true,
        receive_shadow: true,
    }];
    let extra = [MeshExtraMaps {
        emissive_view: Some(&tex.view),
        roughness_view: Some(&tex.view),
        metalness_view: Some(&tex.view),
        alpha_view: Some(&tex.view),
        env_view: Some(&tex.view),
    }];
    let dof = DofPassParams {
        enabled: true,
        orthographic: false,
        near: 0.1,
        far: 500.0,
        aperture: 3.0,
        focus_distance: 40.0,
        focus_area_width: 0.0,
        near_blur_level: 1.0,
        far_blur_level: 1.0,
    };
    renderer
        .render_with_options(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &lights,
                meshes: &draws,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
            &Scene3DRenderOptions {
                mesh_extra_maps: &extra,
                dof: Some(dof),
                ..Default::default()
            },
        )
        .expect("render with multi-shadow + pbr maps + dof");
    let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
    let err = crate::context::pop_validation_error(scope);
    assert!(err.is_none(), "GPU validation error: {err:?}");
    let px = readback_rgba8(&ctx, &color);
    assert!(
        px.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
        "expected non-empty rendered output after DOF"
    );
}
