use super::*;

#[test]
pub(crate) fn render_with_extra_lines_rejects_mismatched_color_depth_dimensions() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color = RenderTarget::new(
        &ctx,
        16,
        16,
        wgpu::TextureFormat::Rgba8Unorm,
        Some("test color"),
    )
    .expect("color target");
    let depth = RenderTarget::new(
        &ctx,
        32,
        16,
        wgpu::TextureFormat::Depth32Float,
        Some("test depth"),
    )
    .expect("depth target");
    let cam = CameraParams::perspective_look_at(
        [0.0, 0.0, 5.0],
        [0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        50.0,
        1.0,
        0.1,
        100.0,
    );
    let res = renderer.render(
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
    );
    assert!(matches!(
        res,
        Err(RenderError::InvalidDimensions {
            width: 32,
            height: 16
        })
    ));
}

#[test]
pub(crate) fn area_and_portal_lights_integrate_rectangles_with_ltc() {
    let base = SceneLight {
        kind: LightKind::Point,
        color: [1.0, 1.0, 1.0],
        ground_color: [1.0, 0.0, 0.0],
        position: [0.0, 0.0, 5.0],
        target: [0.0, 0.0, 0.0],
        intensity: 1.5,
        angle_deg: 4.0,
        distance: 0.0,
        decay: 1.0,
        penumbra: -(1000.0 + 3.0),
        cast_shadow: false,
        ..Default::default()
    };
    let Some(area_front) = render_rect_lit_quad_center(&base) else {
        return;
    };
    assert!(
        area_front[0] > 20,
        "front-facing area rectangle should illuminate the quad, got {area_front:?}"
    );

    let reversed = SceneLight {
        target: [0.0, 0.0, 10.0],
        ..base.clone()
    };
    let area_back = render_rect_lit_quad_center(&reversed).expect("gpu test context");
    assert!(
        area_back[0] <= 4,
        "back-facing area rectangle should be culled by the LTC plane test, got {area_back:?}"
    );

    let portal = SceneLight {
        penumbra: -(3000.0 + 3.0),
        ..base
    };
    let portal_front = render_rect_lit_quad_center(&portal).expect("gpu test context");
    assert!(
        portal_front[0] > 20,
        "portal light should use the same rectangular LTC emitter, got {portal_front:?}"
    );
    assert!(
        portal_front[0].abs_diff(area_front[0]) <= 1
            && portal_front[1].abs_diff(area_front[1]) <= 1
            && portal_front[2].abs_diff(area_front[2]) <= 1,
        "portal and area emitters with matching uniforms should integrate identically: {portal_front:?} vs {area_front:?}"
    );
}

#[test]
pub(crate) fn scene_msaa_resolves_partial_coverage_on_an_angled_mesh_edge() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color = RenderTarget::new(&ctx, 32, 32, wgpu::TextureFormat::Rgba8Unorm, Some("color"))
        .expect("color");
    let depth = RenderTarget::new(
        &ctx,
        32,
        32,
        wgpu::TextureFormat::Depth32Float,
        Some("depth"),
    )
    .expect("depth");
    let vertices =
        [[-0.75, -0.75, 0.0], [0.75, -0.75, 0.0], [-0.75, 0.65, 0.0]].map(|position| MeshVertex {
            position,
            normal: [0.0, 0.0, 1.0],
            uv: [0.0, 0.0],
            material_slot: 0,
        });
    let triangle = GpuMesh::from_slices(&ctx, &vertices, &[0, 1, 2], Some("triangle"));
    let draws = [MeshDrawCall {
        mesh: &triangle,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Basic,
            base_color: [1.0, 0.0, 0.0],
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    let input = Scene3DPassInput {
        camera: ortho_front_camera(),
        lights: &[],
        meshes: &draws,
        particles: &[],
        compat_mode: CompatMode::Current,
        editing_camera: false,
        selection_aabb: None,
    };

    renderer
        .render(&ctx, &color, &depth, &input)
        .expect("render with single-sample depth output");
    let single_sample = readback_rgba8(&ctx, &color);
    assert!(
        single_sample
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[3] == 0 || p[3] == 255)
    );

    renderer
        .render_scene(&ctx, &color, &depth, &input, &Default::default(), false)
        .expect("render with MSAA");
    let multisampled = readback_rgba8(&ctx, &color);
    let (pixels, _) = multisampled.as_chunks::<4>();
    assert!(pixels.contains(&[255, 0, 0, 255]));
    assert!(pixels.contains(&[0, 0, 0, 0]));
    let partial_edges = pixels
        .iter()
        .filter(|p| (1..255).contains(&p[3]) && p[0] == p[3] && p[1] == 0 && p[2] == 0)
        .count();
    assert!(
        partial_edges >= 8,
        "found {partial_edges} antialiased edge pixels"
    );
}

#[test]
pub(crate) fn vertex_colors_render_distinct_red_and_green_halves() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color =
        RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Rgba8Unorm, Some("c")).expect("color");
    let depth = RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Depth32Float, Some("d"))
        .expect("depth");
    let mesh_data = create_split_quad_mesh_data();
    let mesh = GpuMesh::from_mesh_data(&ctx, &mesh_data, Some("vcol quad"));
    let cam = ortho_front_camera();

    // 1. With use_vertex_color = true, left half must be red and right half must be green.
    let draw_vc = [MeshDrawCall {
        mesh: &mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Basic,
            base_color: [1.0, 1.0, 1.0],
            use_vertex_color: true,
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
                meshes: &draw_vc,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render vertex colors");
    let px = readback_rgba8(&ctx, &color);
    let left = (32 * 64 + 16) * 4;
    let right = (32 * 64 + 48) * 4;
    assert!(
        px[left] > 230 && px[left + 1] < 20 && px[left + 2] < 20 && px[left + 3] == 255,
        "expected red left half with vertex colors, got {:?}",
        &px[left..left + 4]
    );
    assert!(
        px[right] < 20 && px[right + 1] > 230 && px[right + 2] < 20 && px[right + 3] == 255,
        "expected green right half with vertex colors, got {:?}",
        &px[right..right + 4]
    );

    // 2. With use_vertex_color = false, both halves ignore vertex colors and render white.
    let draw_plain = [MeshDrawCall {
        mesh: &mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Basic,
            base_color: [1.0, 1.0, 1.0],
            use_vertex_color: false,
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
                meshes: &draw_plain,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render without vertex colors");
    let px_plain = readback_rgba8(&ctx, &color);
    assert_eq!(&px_plain[left..left + 4], &[255, 255, 255, 255]);
    assert_eq!(&px_plain[right..right + 4], &[255, 255, 255, 255]);
}

#[test]
pub(crate) fn multi_slot_materials_and_polygon_offset_cap_render_distinct_slots() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color =
        RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Rgba8Unorm, Some("c")).expect("color");
    let depth = RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Depth32Float, Some("d"))
        .expect("depth");
    let mesh = GpuMesh::from_mesh_data(&ctx, &create_split_quad_mesh_data(), Some("slot quad"));
    let cam = ortho_front_camera();

    let draws = [
        MeshDrawCall {
            mesh: &mesh,
            model: mat4_identity(),
            normal_matrix: mat4_identity(),
            material: MaterialParams {
                shading: ShadingModel::Basic,
                base_color: [1.0, 0.1, 0.1],
                material_slot_filter: Some(0),
                ..Default::default()
            },
            albedo_view: None,
            normal_view: None,
            matcap_view: None,
            cast_shadow: false,
            receive_shadow: false,
        },
        MeshDrawCall {
            mesh: &mesh,
            model: mat4_identity(),
            normal_matrix: mat4_identity(),
            material: MaterialParams {
                shading: ShadingModel::Basic,
                base_color: [0.1, 0.2, 1.0],
                material_slot_filter: Some(1),
                polygon_offset_cap: true,
                ..Default::default()
            },
            albedo_view: None,
            normal_view: None,
            matcap_view: None,
            cast_shadow: false,
            receive_shadow: false,
        },
    ];
    renderer
        .render(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[],
                meshes: &draws,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
        )
        .expect("render multi-slot");
    let px = readback_rgba8(&ctx, &color);
    let left = (32 * 64 + 16) * 4;
    let right = (32 * 64 + 48) * 4;
    assert!(
        px[left] > 230 && px[left + 2] < 40,
        "expected slot 0 red on left half, got {:?}",
        &px[left..left + 4]
    );
    assert!(
        px[right] < 40 && px[right + 2] > 230,
        "expected slot 1 blue on right half, got {:?}",
        &px[right..right + 4]
    );
}
