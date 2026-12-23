use super::*;

#[test]
fn validate_all_56_wgsl_shaders_in_headless_wgpu() {
    let ctx = match crate::GpuContext::new_headless() {
        Ok(ctx) => ctx,
        Err(crate::RenderError::NoAdapter(msg)) if !crate::require_gpu_in_tests() => {
            eprintln!("skipping GPU shader validation test (no adapter): {msg}");
            return;
        }
        Err(err) => panic!("failed to initialize headless GpuContext: {err}"),
    };
    let device = &ctx.device;
    let queue = &ctx.queue;

    let mut registry = EffectRegistry::new(device, queue, wgpu::TextureFormat::Rgba8Unorm);
    assert_eq!(registry.compiled_pipeline_count(), 0);

    for &(id, _) in STANDARD_EFFECT_SHADERS
        .iter()
        .chain(PLUGIN_EFFECT_SHADERS.iter())
    {
        registry
            .ensure_pipeline(device, id, false)
            .unwrap_or_else(|e| panic!("failed to compile WGSL shader `{id}`: {e}"));
    }
    assert_eq!(registry.compiled_pipeline_count(), 56);

    // Verify custom WGSL LRU cache stays bounded at MAX_CUSTOM_PIPELINES and evicts cleanly.
    let dummy_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("zc-test-dummy"),
        size: wgpu::Extent3d {
            width: 4,
            height: 4,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let dummy_view = dummy_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let out_tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("zc-test-out"),
        size: wgpu::Extent3d {
            width: 4,
            height: 4,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let out_view = out_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let params = EffectParams::new([4.0, 4.0], 0.0, 0.0);
    let uniforms = EffectUniforms::from_params(&params);
    let targets = EffectTargets {
        input: &dummy_view,
        output: &out_view,
        aux: None,
        aux2: None,
    };
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("zc-test-custom-lru"),
    });
    for i in 0..(MAX_CUSTOM_PIPELINES + 4) {
        let body = format!(
            "@fragment fn fs_main(in_v: VsOut) -> @location(0) vec4<f32> {{ let _k = {i}.0; return sample_diffuse(in_v.v_uv); }}"
        );
        let wgsl = build_effect_wgsl(&body);
        registry
            .run_custom_wgsl(device, &mut encoder, &wgsl, &uniforms, &targets)
            .expect("custom WGSL compile must succeed");
    }
    assert_eq!(registry.custom_pipeline_count(), MAX_CUSTOM_PIPELINES);
    registry.evict_custom_shaders();
    assert_eq!(registry.custom_pipeline_count(), 0);
}

#[test]
fn run_effect_rejects_non_finite_and_oversized_resolution_and_checks_blend_edges() {
    let ctx = match crate::GpuContext::new_headless() {
        Ok(ctx) => ctx,
        Err(crate::RenderError::NoAdapter(_)) if !crate::require_gpu_in_tests() => return,
        Err(err) => panic!("failed to init GpuContext: {err}"),
    };
    let mut registry =
        EffectRegistry::new(&ctx.device, &ctx.queue, wgpu::TextureFormat::Rgba8Unorm);

    let src = crate::RenderTarget::new(
        &ctx,
        4,
        4,
        wgpu::TextureFormat::Rgba8Unorm,
        Some("test src"),
    )
    .expect("src target");
    let dst = crate::RenderTarget::new(
        &ctx,
        4,
        4,
        wgpu::TextureFormat::Rgba8Unorm,
        Some("test dst"),
    )
    .expect("dst target");
    let targets = EffectTargets {
        input: &src.view,
        output: &dst.view,
        aux: None,
        aux2: None,
    };

    let too_big = (ctx.device.limits().max_texture_dimension_2d + 1) as f32;
    for bad_res in [
        [f32::INFINITY, 4.0],
        [4.0, f32::NAN],
        [too_big, 4.0],
        [4.0, too_big],
    ] {
        let params = EffectParams::new(bad_res, 0.0, 0.0);
        let mut enc = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let res = registry.run_effect(
            &ctx.device,
            &ctx.queue,
            &mut enc,
            "boxblur",
            &params,
            &targets,
        );
        assert!(
            matches!(res, Err(EffectError::InvalidDimensions { .. })),
            "expected InvalidDimensions for {bad_res:?}, got {res:?}"
        );
    }

    // ColorDodge: black backdrop (0) with white overlay (1) must stay black (0).
    let black_src = ctx
        .create_rgba8_texture("zc-test-black", 4, 4, &[0, 0, 0, 255].repeat(16))
        .expect("black src");
    let dodge_params = EffectParams::new([4.0, 4.0], 0.0, 0.0)
        .with_param("color", EffectParamValue::Vec3([1.0, 1.0, 1.0]))
        .with_param("opacity", EffectParamValue::Float(1.0))
        .with_param("blending", EffectParamValue::Int(6));
    let mut enc = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    registry
        .run_effect(
            &ctx.device,
            &ctx.queue,
            &mut enc,
            "coloroverlay",
            &dodge_params,
            &EffectTargets {
                input: &black_src.view,
                output: &dst.view,
                aux: None,
                aux2: None,
            },
        )
        .expect("coloroverlay dodge");
    ctx.queue.submit(std::iter::once(enc.finish()));
    let mut dodge_px = Vec::new();
    crate::readback_rgba8(&ctx, &dst, &mut dodge_px).expect("readback dodge");
    assert!(
        dodge_px[0] == 0 && dodge_px[1] == 0 && dodge_px[2] == 0 && dodge_px[3] == 255,
        "ColorDodge(0, 1) must stay black, got {:?}",
        &dodge_px[..4]
    );

    // ColorBurn: white backdrop (1) with black overlay (0) must stay white (255).
    let white_src = ctx
        .create_rgba8_texture("zc-test-white", 4, 4, &[255, 255, 255, 255].repeat(16))
        .expect("white src");
    let burn_params = EffectParams::new([4.0, 4.0], 0.0, 0.0)
        .with_param("color", EffectParamValue::Vec3([0.0, 0.0, 0.0]))
        .with_param("opacity", EffectParamValue::Float(1.0))
        .with_param("blending", EffectParamValue::Int(7));
    let mut enc = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    registry
        .run_effect(
            &ctx.device,
            &ctx.queue,
            &mut enc,
            "coloroverlay",
            &burn_params,
            &EffectTargets {
                input: &white_src.view,
                output: &dst.view,
                aux: None,
                aux2: None,
            },
        )
        .expect("coloroverlay burn");
    ctx.queue.submit(std::iter::once(enc.finish()));
    let mut burn_px = Vec::new();
    crate::readback_rgba8(&ctx, &dst, &mut burn_px).expect("readback burn");
    assert!(
        burn_px[0] == 255 && burn_px[1] == 255 && burn_px[2] == 255 && burn_px[3] == 255,
        "ColorBurn(1, 0) must stay white, got {:?}",
        &burn_px[..4]
    );

    // S_Glow Overlay combine on dark non-glowing pixel must preserve source instead of blacking out.
    let dark_src = ctx
        .create_rgba8_texture("zc-test-dark", 4, 4, &[80, 60, 40, 255].repeat(16))
        .expect("dark src");
    let sglow_params = EffectParams::new([4.0, 4.0], 1.5, 45.0)
        .with_param("combine", EffectParamValue::Int(4))
        .with_param("threshold", EffectParamValue::Float(0.95))
        .with_param("brightness", EffectParamValue::Float(2.0));
    let mut enc = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    registry
        .run_effect(
            &ctx.device,
            &ctx.queue,
            &mut enc,
            "sglow",
            &sglow_params,
            &EffectTargets {
                input: &dark_src.view,
                output: &dst.view,
                aux: None,
                aux2: None,
            },
        )
        .expect("sglow overlay");
    ctx.queue.submit(std::iter::once(enc.finish()));
    let mut sglow_px = Vec::new();
    crate::readback_rgba8(&ctx, &dst, &mut sglow_px).expect("readback sglow");
    assert!(
        (i32::from(sglow_px[0]) - 80).abs() <= 2
            && (i32::from(sglow_px[1]) - 60).abs() <= 2
            && (i32::from(sglow_px[2]) - 40).abs() <= 2,
        "S_Glow Overlay with zero glow must preserve dark source pixels, got {:?}",
        &sglow_px[..4]
    );
}
