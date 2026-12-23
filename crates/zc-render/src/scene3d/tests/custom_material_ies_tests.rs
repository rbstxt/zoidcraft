use super::*;

#[test]
pub(crate) fn custom_3d_material_shader_compiles_renders_and_rejects_invalid_wgsl() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color =
        RenderTarget::new(&ctx, 32, 32, wgpu::TextureFormat::Rgba8Unorm, Some("c")).expect("color");
    let depth = RenderTarget::new(&ctx, 32, 32, wgpu::TextureFormat::Depth32Float, Some("d"))
        .expect("depth");
    let box_mesh = create_unit_box_mesh(&ctx);
    let cam = ortho_front_camera();

    // Clear color & depth first via empty 3D pass.
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[],
                meshes: &[],
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("clear");

    // Invalid WGSL must return Err(RenderError::Shader(_)) without panicking.
    let bad_res = renderer.register_custom_material_shader(&ctx, "broken", "fn oops( {");
    assert!(matches!(bad_res, Err(RenderError::Shader(_))));

    // Valid WGSL custom 3D shader renders magenta from params_a.
    let good_body = r#"
        fn custom_material_fs(
            world_pos: vec3<f32>,
            world_normal: vec3<f32>,
            uv: vec2<f32>,
            vertex_color: vec4<f32>,
            camera_pos: vec3<f32>,
            time: f32,
            params_a: vec4<f32>,
            params_b: vec4<f32>,
        ) -> vec4<f32> {
            return vec4<f32>(params_a.rgb, 1.0);
        }
    "#;
    renderer
        .register_custom_material_shader(&ctx, "magenta", good_body)
        .expect("register custom 3d shader");
    renderer
        .render_custom_material_mesh(
            &ctx,
            &color,
            &depth,
            &cam,
            "magenta",
            &CustomMaterial3DDrawCall {
                mesh: &box_mesh,
                model: mat4_identity(),
                normal_matrix: mat4_identity(),
                side: CullSide::Front,
                blend: MaterialBlend::Opaque,
                time: 0.0,
                params_a: [1.0, 0.0, 1.0, 1.0],
                params_b: [0.0; 4],
            },
        )
        .expect("render custom 3d material");
    let px = readback_rgba8(&ctx, &color);
    let center = (16 * 32 + 16) * 4;
    assert!(
        px[center] > 240 && px[center + 1] < 10 && px[center + 2] > 240 && px[center + 3] == 255,
        "expected magenta custom 3D material output, got {:?}",
        &px[center..center + 4]
    );
}

#[test]
pub(crate) fn batched_scenes_keep_independent_ies_atlases() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let mesh = create_unit_box_mesh(&ctx);
    let cam = CameraParams::perspective_look_at(
        [0.0, 0.0, 3.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        45.0,
        1.0,
        0.1,
        100.0,
    );
    let make_light = |profile: IesProfile| SceneLight {
        kind: LightKind::Point,
        color: [1.0, 1.0, 1.0],
        position: [0.0, 0.0, 2.0],
        target: [0.0, 0.0, 0.0],
        intensity: 3.0,
        penumbra: -2000.0,
        ies_profile: Some(std::sync::Arc::new(profile)),
        cast_shadow: false,
        ..Default::default()
    };
    let light_wide = make_light(IesProfile::from_sample_fn(|_, _| 1.0));
    let light_narrow = make_light(IesProfile::from_sample_fn(|vertical, _| {
        if vertical < 10.0 { 1.0 } else { 0.0 }
    }));
    let material = MaterialParams {
        shading: ShadingModel::StandardPbr,
        base_color: [1.0, 1.0, 1.0],
        roughness: 1.0,
        metalness: 0.0,
        ..Default::default()
    };
    let draw = MeshDrawCall {
        mesh: &mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material,
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    };
    let make_targets = |label: &str| {
        let color = RenderTarget::new(
            &ctx,
            48,
            48,
            wgpu::TextureFormat::Rgba8Unorm,
            Some(&format!("{label} color")),
        )
        .expect("color target");
        let depth = RenderTarget::new(
            &ctx,
            48,
            48,
            wgpu::TextureFormat::Depth32Float,
            Some(&format!("{label} depth")),
        )
        .expect("depth target");
        (color, depth)
    };
    let render_one = |renderer: &mut Scene3DRenderer,
                      color: &RenderTarget,
                      depth: &RenderTarget,
                      light: &SceneLight| {
        renderer
            .render(
                &ctx,
                color,
                depth,
                &Scene3DPassInput {
                    camera: cam,
                    lights: std::slice::from_ref(light),
                    meshes: std::slice::from_ref(&draw),
                    particles: &[],
                    compat_mode: CompatMode::Current,
                    editing_camera: false,
                    selection_aabb: None,
                },
            )
            .expect("render IES scene");
    };

    let (batch_a_color, batch_a_depth) = make_targets("batched wide");
    let (batch_b_color, batch_b_depth) = make_targets("batched narrow");
    ctx.begin_batch();
    render_one(&mut renderer, &batch_a_color, &batch_a_depth, &light_wide);
    render_one(&mut renderer, &batch_b_color, &batch_b_depth, &light_narrow);
    ctx.end_batch();
    let batched_wide = readback_rgba8(&ctx, &batch_a_color);
    let batched_narrow = readback_rgba8(&ctx, &batch_b_color);

    let (single_a_color, single_a_depth) = make_targets("single wide");
    let (single_b_color, single_b_depth) = make_targets("single narrow");
    render_one(&mut renderer, &single_a_color, &single_a_depth, &light_wide);
    render_one(
        &mut renderer,
        &single_b_color,
        &single_b_depth,
        &light_narrow,
    );
    let single_wide = readback_rgba8(&ctx, &single_a_color);
    let single_narrow = readback_rgba8(&ctx, &single_b_color);

    assert_eq!(
        batched_wide, single_wide,
        "the first scene in a batch must use its own IES atlas"
    );
    assert_eq!(
        batched_narrow, single_narrow,
        "the second scene in a batch must use its own IES atlas"
    );
    assert_ne!(
        batched_wide, batched_narrow,
        "different photometric profiles must light the two scenes differently"
    );
}

#[test]
pub(crate) fn ies_light_uniform_carries_atlas_slot_not_vertical_lut() {
    let cam = CameraParams::perspective_look_at(
        [0.0, 0.0, 5.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        50.0,
        1.0,
        0.1,
        100.0,
    );
    let profile = std::sync::Arc::new(IesProfile::from_sample_fn(|_, _| 1.0));
    let lights = [
        SceneLight {
            kind: LightKind::Point,
            ..Default::default()
        },
        SceneLight {
            kind: LightKind::Point,
            penumbra: -2000.0,
            ies_profile: Some(profile),
            cast_shadow: false,
            ..Default::default()
        },
    ];
    let assign = assign_shadow_lights(&lights, &[], CompatMode::Current);
    let uniforms = build_scene_uniforms(&cam, &lights, &assign, false, SHADOW_MAP_SIZE);
    let gpu = uniforms.lights[1];
    assert_eq!(gpu.ground_kind[3], 7.0);
    assert_eq!(gpu.cos_inner_decay_penumbra[0], 1.0);
    assert_eq!(gpu.cos_inner_decay_penumbra[2], 0.0);
}
