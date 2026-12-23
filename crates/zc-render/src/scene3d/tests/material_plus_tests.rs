use super::*;

#[test]
pub(super) fn material_plus_cel_fresnel_ramp_bump_uv_proj_ao_and_env_reflection() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color =
        RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Rgba8Unorm, Some("c")).expect("color");
    let depth = RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Depth32Float, Some("d"))
        .expect("depth");
    let cam = ortho_front_camera();

    // Build a curved strip whose normals sweep from [-0.95, 0, 0.31] on the left
    // to [0, 0, 1] at center to [+0.95, 0, 0.31] on the right.
    let mut curved_verts = Vec::new();
    let mut curved_indices = Vec::new();
    let segs = 32usize;
    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        let x = -1.0 + 2.0 * t;
        let ang = (t - 0.5) * 2.6; // -1.3..+1.3 rad
        let n = [ang.sin(), 0.0, ang.cos()];
        curved_verts.push(MeshVertex {
            position: [x, -1.0, 0.0],
            normal: n,
            uv: [t, 0.0],
            material_slot: 0,
        });
        curved_verts.push(MeshVertex {
            position: [x, 1.0, 0.0],
            normal: n,
            uv: [t, 1.0],
            material_slot: 0,
        });
        if i < segs {
            let b = (i * 2) as u32;
            curved_indices.extend_from_slice(&[b, b + 2, b + 3, b, b + 3, b + 1]);
        }
    }
    let curved_mesh = GpuMesh::from_slices(&ctx, &curved_verts, &curved_indices, Some("curved"));
    let flat_mesh = GpuMesh::from_mesh_data(&ctx, &create_split_quad_mesh_data(), Some("flat"));
    let dir_light = [SceneLight {
        kind: LightKind::Directional,
        color: [1.0, 1.0, 1.0],
        position: [0.0, 0.0, 10.0],
        target: [0.0, 0.0, 0.0],
        intensity: 1.0,
        cast_shadow: false,
        ..Default::default()
    }];

    // 1. Cel shading quantizes continuous shading into discrete luminance bands.
    let draw_smooth = [MeshDrawCall {
        mesh: &curved_mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Lambert,
            base_color: [1.0, 1.0, 1.0],
            cel_enabled: false,
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &dir_light,
                meshes: &draw_smooth,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render smooth");
    let px_smooth = readback_rgba8(&ctx, &color);
    let smooth_levels: std::collections::BTreeSet<u8> =
        (2..62).map(|x| px_smooth[(32 * 64 + x) * 4]).collect();

    let draw_cel = [MeshDrawCall {
        mesh: &curved_mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Lambert,
            base_color: [1.0, 1.0, 1.0],
            cel_enabled: true,
            cel_steps: 2.0,
            cel_smoothness: 0.0,
            cel_specular_steps: 2.0,
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &dir_light,
                meshes: &draw_cel,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render cel");
    let px_cel = readback_rgba8(&ctx, &color);
    let cel_levels: std::collections::BTreeSet<u8> =
        (2..62).map(|x| px_cel[(32 * 64 + x) * 4]).collect();
    assert!(
        cel_levels.len() <= 4 && cel_levels.len() < smooth_levels.len(),
        "cel shading should quantize into <=4 bands (got {} vs smooth {})",
        cel_levels.len(),
        smooth_levels.len()
    );

    // 2. Fresnel rim shifts grazing edges toward blue while center stays red.
    let draw_fresnel = [MeshDrawCall {
        mesh: &curved_mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Basic,
            base_color: [1.0, 0.0, 0.0],
            fresnel_enabled: true,
            fresnel_color: [0.0, 0.0, 1.0],
            fresnel_power: 2.0,
            fresnel_mix_strength: 1.0,
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[],
                meshes: &draw_fresnel,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render fresnel");
    let px_fresnel = readback_rgba8(&ctx, &color);
    let center_px = (32 * 64 + 32) * 4;
    let edge_px = (32 * 64 + 2) * 4;
    assert!(
        px_fresnel[center_px] > 230 && px_fresnel[center_px + 2] < 20,
        "fresnel center should remain red, got {:?}",
        &px_fresnel[center_px..center_px + 4]
    );
    assert!(
        px_fresnel[edge_px + 2] > 100 && px_fresnel[edge_px + 2] > px_fresnel[center_px + 2] + 80,
        "fresnel grazing edge should shift strongly blue, got {:?}",
        &px_fresnel[edge_px..edge_px + 4]
    );

    // 3. Color ramp (UV.x source) maps left to red and right to blue.
    let draw_ramp = [MeshDrawCall {
        mesh: &flat_mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Basic,
            base_color: [1.0, 1.0, 1.0],
            ramp_enabled: true,
            ramp_source: 3, // uv.x
            ramp_factor: 1.0,
            ramp_colors: [
                [1.0, 0.0, 0.0, 0.0],
                [1.0, 1.0, 0.0, 0.33],
                [0.0, 1.0, 0.0, 0.67],
                [0.0, 0.0, 1.0, 1.0],
            ],
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[],
                meshes: &draw_ramp,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render ramp");
    let px_ramp = readback_rgba8(&ctx, &color);
    let left_edge = (32 * 64 + 2) * 4;
    let right_edge = (32 * 64 + 61) * 4;
    assert!(
        px_ramp[left_edge] > 200 && px_ramp[left_edge + 2] < 30,
        "ramp left should be red, got {:?}",
        &px_ramp[left_edge..left_edge + 4]
    );
    assert!(
        px_ramp[right_edge + 2] > 200 && px_ramp[right_edge] < 30,
        "ramp right should be blue, got {:?}",
        &px_ramp[right_edge..right_edge + 4]
    );

    // A luminance ramp on a lit material cannot supply light to a dark scene.
    for shading in [
        ShadingModel::StandardPbr,
        ShadingModel::BlinnPhong,
        ShadingModel::Lambert,
    ] {
        let dark_ramp = [MeshDrawCall {
            material: MaterialParams {
                shading,
                ramp_source: 0,
                ..draw_ramp[0].material
            },
            ..draw_ramp[0]
        }];
        renderer
            .render(
                &ctx,
                &color,
                &depth,
                &Scene3DPassInput {
                    camera: cam,
                    lights: &[],
                    meshes: &dark_ramp,
                    particles: &[],
                    compat_mode: CompatMode::Current,
                    editing_camera: false,
                    selection_aabb: None,
                },
            )
            .expect("render luminance ramp with zero lights");
        let pixels = readback_rgba8(&ctx, &color);
        assert_eq!(&pixels[center_px..center_px + 4], &[0, 0, 0, 255]);
    }

    // 4. Procedural 3D bump noise perturbs normals on a flat lit quad, creating luminance variance.
    let angled_light = [SceneLight {
        kind: LightKind::Directional,
        color: [1.0, 1.0, 1.0],
        position: [8.0, 6.0, 6.0],
        target: [0.0, 0.0, 0.0],
        intensity: 1.0,
        cast_shadow: false,
        ..Default::default()
    }];
    let draw_bump = [MeshDrawCall {
        mesh: &flat_mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Lambert,
            base_color: [1.0, 1.0, 1.0],
            bump_noise_enabled: true,
            bump_strength: 2.5,
            bump_noise_scale: 8.0,
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &angled_light,
                meshes: &draw_bump,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render bump noise");
    let px_bump = readback_rgba8(&ctx, &color);
    let (mut min_l, mut max_l) = (255u8, 0u8);
    for y in 8..56 {
        for x in 8..56 {
            let v = px_bump[(y * 64 + x) * 4];
            min_l = min_l.min(v);
            max_l = max_l.max(v);
        }
    }
    assert!(
        max_l.saturating_sub(min_l) >= 35,
        "procedural bump noise must create normal-driven luminance variation, got range {min_l}..{max_l}"
    );

    // 5. Cubic UV projection (mode=3) with 2x1 red/blue texture samples distinct halves.
    let split_tex = ctx
        .create_rgba8_texture("red-blue 2x1", 2, 1, &[255, 0, 0, 255, 0, 0, 255, 255])
        .expect("split tex");
    let draw_proj = [MeshDrawCall {
        mesh: &flat_mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Basic,
            base_color: [1.0, 1.0, 1.0],
            uv_projection: 3, // Cubic
            proj_scale: [0.5, 0.5],
            proj_translate: [0.5, 0.5],
            wrap: TextureWrap::ClampToEdge,
            albedo_premultiplied: false,
            ..Default::default()
        },
        albedo_view: Some(&split_tex.view),
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[],
                meshes: &draw_proj,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render cubic projection");
    let px_proj = readback_rgba8(&ctx, &color);
    let p_left = (32 * 64 + 8) * 4;
    let p_right = (32 * 64 + 56) * 4;
    assert!(
        px_proj[p_left] > 200 && px_proj[p_right + 2] > 200,
        "cubic UV projection should map left->red and right->blue, got left={:?} right={:?}",
        &px_proj[p_left..p_left + 4],
        &px_proj[p_right..p_right + 4]
    );

    // 6. Ambient Occlusion map darkens left half (black AO) vs right half (white AO) under ambient light.
    let ao_tex = ctx
        .create_rgba8_texture("ao 2x1", 2, 1, &[0, 0, 0, 255, 255, 255, 255, 255])
        .expect("ao tex");
    let amb_light = [SceneLight {
        kind: LightKind::Ambient,
        color: [1.0, 1.0, 1.0],
        intensity: 1.0,
        cast_shadow: false,
        ..Default::default()
    }];
    let draw_ao = [MeshDrawCall {
        mesh: &flat_mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::StandardPbr,
            base_color: [1.0, 1.0, 1.0],
            metalness: 0.0,
            roughness: 1.0,
            wrap: TextureWrap::ClampToEdge,
            ao_enabled: true,
            ao_intensity: 0.9,
            ao_color: [1.0, 1.0, 1.0],
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    let ao_views = [Some(&ao_tex.view)];
    renderer
        .render_with_extended_options(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &amb_light,
                meshes: &draw_ao,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
            &Scene3DExtendedOptions {
                mesh_ao_views: &ao_views,
                ..Default::default()
            },
        )
        .expect("render AO");
    let px_ao = readback_rgba8(&ctx, &color);
    assert!(
        px_ao[p_left] < 60 && px_ao[p_right] > 200,
        "AO map must darken occluded left half vs bright right half, got left={} right={}",
        px_ao[p_left],
        px_ao[p_right]
    );

    // 7. Procedural environment reflection illuminates pure metal with zero lights.
    let draw_env = [MeshDrawCall {
        mesh: &flat_mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::StandardPbr,
            base_color: [1.0, 1.0, 1.0],
            metalness: 1.0,
            roughness: 0.1,
            reflection_enabled: true,
            reflection_intensity: 1.0,
            reflection_env_color_top: [0.2, 0.5, 1.0],
            reflection_env_color_bottom: [0.2, 0.5, 1.0],
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[],
                meshes: &draw_env,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render procedural env reflection");
    let px_env = readback_rgba8(&ctx, &color);
    assert!(
        px_env[center_px + 2] > 180 && px_env[center_px + 2] > px_env[center_px] + 80,
        "procedural env reflection should give metallic surface crisp blue sky reflection, got {:?}",
        &px_env[center_px..center_px + 4]
    );
}
