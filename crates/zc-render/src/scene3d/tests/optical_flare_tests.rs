use super::*;

#[test]
pub(crate) fn optical_flares_render_bright_unoccluded_and_dimmed_when_depth_occluded() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color =
        RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Rgba8Unorm, Some("c")).expect("color");
    let depth = RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Depth32Float, Some("d"))
        .expect("depth");
    let cam = ortho_front_camera();
    let box_mesh = create_unit_box_mesh(&ctx);
    let flare = OpticalFlareDrawCall {
        screen_pos_ndc: [0.0, 0.0],
        depth_ndc: 0.5,
        color: [1.0, 0.9, 0.7],
        brightness: 1.5,
        scale: 1.0,
        anamorphic: 1.0,
        ghosts: 4,
        starburst_rays: 8,
        ring_intensity: 0.5,
        occlusion_enabled: true,
        rotation_rad: 0.0,
        ..OpticalFlareDrawCall::default()
    };

    // 1. Empty scene (depth = 1.0 everywhere) -> flare at depth_ndc = 0.5 is fully unoccluded.
    renderer
        .render_with_extended_options(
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
            &Scene3DExtendedOptions {
                optical_flares: &[flare],
                ..Default::default()
            },
        )
        .expect("render unoccluded optical flare");
    let px_open = readback_rgba8(&ctx, &color);
    let center = (32 * 64 + 32) * 4;
    let streak_pt = (32 * 64 + 46) * 4;
    assert!(
        px_open[center] > 220 && px_open[center + 3] > 220,
        "unoccluded optical flare core must be bright, got {:?}",
        &px_open[center..center + 4]
    );
    assert!(
        px_open[streak_pt] > 20 || px_open[streak_pt + 2] > 20,
        "unoccluded optical flare must emit anamorphic horizontal streak, got {:?}",
        &px_open[streak_pt..streak_pt + 4]
    );

    // 2. Place an opaque black box at z=0 (depth_ndc ≈ 0.22 in [0.1, 20] ortho) in front of
    //    the flare at depth_ndc = 0.5 -> depth occlusion must hide the flare completely!
    let occluder = [MeshDrawCall {
        mesh: &box_mesh,
        model: mat4_identity(),
        normal_matrix: mat4_identity(),
        material: MaterialParams {
            shading: ShadingModel::Basic,
            base_color: [0.0, 0.0, 0.0],
            ..Default::default()
        },
        albedo_view: None,
        normal_view: None,
        matcap_view: None,
        cast_shadow: false,
        receive_shadow: false,
    }];
    renderer
        .render_with_extended_options(
            &ctx,
            &color,
            &depth,
            &Scene3DPassInput {
                camera: cam,
                lights: &[],
                meshes: &occluder,
                particles: &[],
                compat_mode: CompatMode::Current,
                editing_camera: false,
                selection_aabb: None,
            },
            &Scene3DExtendedOptions {
                optical_flares: &[flare],
                ..Default::default()
            },
        )
        .expect("render occluded optical flare");
    let px_occ = readback_rgba8(&ctx, &color);
    assert!(
        px_occ[center] < 10 && px_occ[center + 1] < 10 && px_occ[center + 2] < 10,
        "depth-occluded optical flare must be hidden behind 3D geometry, got {:?}",
        &px_occ[center..center + 4]
    );

    // 3. Standalone `render_optical_flares` with occlusion_enabled = false shines over the occluder.
    let unoccluded_override = OpticalFlareDrawCall {
        occlusion_enabled: false,
        ..flare
    };
    renderer
        .render_optical_flares(&ctx, &color, &depth, &[unoccluded_override])
        .expect("render standalone optical flare");
    let px_forced = readback_rgba8(&ctx, &color);
    assert!(
        px_forced[center] > 220,
        "optical flare with occlusion_enabled=false must shine through geometry, got {:?}",
        &px_forced[center..center + 4]
    );

    let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
    let err = crate::context::pop_validation_error(scope);
    assert!(err.is_none(), "Optical flare GPU validation error: {err:?}");
}

#[test]
pub(crate) fn optical_flare_stack_elements_keep_independent_axis_positions_and_colors() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let color =
        RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Rgba8Unorm, Some("c")).expect("color");
    let depth = RenderTarget::new(&ctx, 64, 64, wgpu::TextureFormat::Depth32Float, Some("d"))
        .expect("depth");
    let cam = ortho_front_camera();

    let element = |distance: f32, rgb: [f32; 3]| OpticalFlareElement {
        element_type: 10, // Caustic: compact disc, ideal for testing independent anchors.
        visible: true,
        distance,
        rotation_rad: 0.0,
        opacity: 1.0,
        scale: 0.2,
        aspect_ratio: 1.0,
        animate: 0.0,
        texture_mode: 0,
        illumination_radius: 100.0,
        falloff: 0.5,
        matte_shape: 0,
        matte_start: 25.0,
        matte_fade: 25.0,
        blend_mode: 0,
        seed: 6.0,
        color: rgb,
    };
    let mut elements = [OpticalFlareElement::default(); MAX_OPTICAL_FLARE_ELEMENTS];
    elements[0] = element(0.0, [0.0, 1.0, 0.0]);
    elements[1] = element(1.0, [1.0, 0.0, 0.0]);
    let flare = OpticalFlareDrawCall {
        screen_pos_ndc: [-0.5, 0.0],
        depth_ndc: 0.5,
        color: [1.0, 1.0, 1.0],
        brightness: 2.0,
        scale: 1.0,
        occlusion_enabled: false,
        color_mode: 1,
        element_count: 2,
        elements,
        ..OpticalFlareDrawCall::default()
    };

    renderer
        .render_with_extended_options(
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
            &Scene3DExtendedOptions {
                optical_flares: &[flare],
                ..Default::default()
            },
        )
        .expect("render independent optical flare elements");
    let px = readback_rgba8(&ctx, &color);
    let source_px = (32 * 64 + 16) * 4;
    let center_px = (32 * 64 + 32) * 4;
    assert!(
        px[source_px + 1] > 30 && px[source_px + 1] > px[source_px] * 2,
        "distance-zero element must anchor green at the source, got {:?}",
        &px[source_px..source_px + 4]
    );
    assert!(
        px[center_px] > 30 && px[center_px] > px[center_px + 1] * 2,
        "distance-one element must anchor red at the screen center, got {:?}",
        &px[center_px..center_px + 4]
    );
}
