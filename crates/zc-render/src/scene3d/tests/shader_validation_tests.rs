use super::*;

#[test]
pub(super) fn all_wgsl_shaders_validate_and_compile_cleanly() {
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = Scene3DRenderer::new(&ctx).expect("scene3d renderer");
    let fmt = wgpu::TextureFormat::Rgba8Unorm;
    for side in [CullSide::Front, CullSide::Back, CullSide::Both] {
        for blend in [
            MaterialBlend::Opaque,
            MaterialBlend::Normal,
            MaterialBlend::Additive,
            MaterialBlend::Subtractive,
            MaterialBlend::Multiply,
        ] {
            for polygon_offset_cap in [false, true] {
                renderer.ensure_mesh_pipeline(
                    &ctx,
                    MeshPipelineKey {
                        format: fmt,
                        sample_count: 1,
                        side,
                        blend,
                        polygon_offset_cap,
                    },
                );
            }
        }
    }
    renderer.ensure_lines_pipeline(&ctx, (fmt, 1));
    for blend in [ParticleBlend::Normal, ParticleBlend::Additive] {
        renderer.ensure_particle_pipeline(
            &ctx,
            ParticlePipelineKey {
                format: fmt,
                sample_count: 1,
                blend,
            },
        );
    }
    renderer.ensure_dof_composite_pipeline(&ctx, fmt);
    renderer.ensure_optical_flare_pipeline(&ctx, fmt);
    let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
    let err = crate::context::pop_validation_error(scope);
    assert!(err.is_none(), "WGSL / pipeline validation error: {err:?}");
}

/// Implicit-derivative samples inside a loop make the DX12 shader compiler unroll the
/// loop, which exhausts its stack on the large 3D shader.
#[test]
pub(super) fn scene3d_shaders_never_sample_with_implicit_derivatives_inside_loops() {
    for (name, src) in [
        ("SCENE3D_WGSL", SCENE3D_WGSL),
        ("PARTICLE_WGSL", PARTICLE_WGSL),
        ("DOF_TILE_WGSL", DOF_TILE_WGSL),
        ("DOF_DILATE_WGSL", DOF_DILATE_WGSL),
        ("DOF_COMPOSITE_WGSL", DOF_COMPOSITE_WGSL),
        ("OPTICAL_FLARE_WGSL", OPTICAL_FLARE_WGSL),
    ] {
        let mut depth = 0usize;
        let mut loop_depth = None;
        for (index, line) in src.lines().enumerate() {
            let code = line.split("//").next().unwrap_or_default();
            let trimmed = code.trim_start();
            if loop_depth.is_none()
                && ["for ", "for(", "while ", "loop "]
                    .iter()
                    .any(|keyword| trimmed.starts_with(keyword))
            {
                loop_depth = Some(depth);
            }
            assert!(
                loop_depth.is_none()
                    || ![
                        "textureSample(",
                        "textureSampleBias(",
                        "dpdx(",
                        "dpdy(",
                        "fwidth("
                    ]
                    .iter()
                    .any(|call| code.contains(call)),
                "{name}:{} uses implicit derivatives inside a loop: {trimmed}",
                index + 1
            );
            depth += code.matches('{').count();
            depth = depth.saturating_sub(code.matches('}').count());
            if loop_depth.is_some_and(|start| depth <= start) {
                loop_depth = None;
            }
        }
    }
}

#[test]
pub(super) fn all_scene3d_wgsl_shaders_compile_and_never_texture_load_depth_textures() {
    let shaders = [
        ("SHADOW_WGSL", SHADOW_WGSL),
        ("SCENE3D_WGSL", SCENE3D_WGSL),
        ("LINES_WGSL", LINES_WGSL),
        ("PARTICLE_WGSL", PARTICLE_WGSL),
        ("DOF_TILE_WGSL", DOF_TILE_WGSL),
        ("DOF_DILATE_WGSL", DOF_DILATE_WGSL),
        ("DOF_COMPOSITE_WGSL", DOF_COMPOSITE_WGSL),
        ("OPTICAL_FLARE_WGSL", OPTICAL_FLARE_WGSL),
    ];

    // Static OpenGL/GLES (Naga GLSL backend) guard:
    // - Naga GLSL rejects `textureLoad` on any `texture_depth_*`.
    // - Naga GLSL emits `sampler*Shadow` for `texture_depth_*`, so non-comparison
    //   `textureSample` / `textureSampleLevel` on `texture_depth_*` is also invalid GLSL.
    for (name, src) in shaders {
        let mut depth_vars = Vec::new();
        for line in src.lines() {
            if let Some(after_var) = line.split("var ").nth(1)
                && let Some((ident, ty_part)) = after_var.split_once(':')
                && ty_part.trim_start().starts_with("texture_depth_")
            {
                depth_vars.push(ident.trim());
            }
        }
        for var_name in depth_vars {
            let forbidden_load = format!("textureLoad({var_name}");
            assert!(
                !src.contains(&forbidden_load),
                "{name} uses `{forbidden_load}` on a `texture_depth_*`, which fails on Naga GLSL / OpenGL"
            );
            let forbidden_sample = format!("textureSample({var_name}");
            assert!(
                !src.contains(&forbidden_sample),
                "{name} uses non-comparison `{forbidden_sample}` on a `texture_depth_*`, which fails on Naga GLSL / OpenGL"
            );
            let forbidden_sample_level = format!("textureSampleLevel({var_name}");
            assert!(
                !src.contains(&forbidden_sample_level),
                "{name} uses non-comparison `{forbidden_sample_level}` on a `texture_depth_*`, which fails on Naga GLSL / OpenGL"
            );
        }
    }
    assert!(!DOF_TILE_WGSL.contains("textureLoad(t_depth"));
    assert!(!DOF_COMPOSITE_WGSL.contains("textureLoad(t_depth"));
    assert!(!OPTICAL_FLARE_WGSL.contains("textureLoad(t_depth"));

    // Verify every WGSL shader module compiles cleanly under wgpu.
    let Some(ctx) = headless_ctx_or_skip() else {
        return;
    };
    let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
    for (name, src) in shaders {
        let _module = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(name),
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(src)),
            });
    }
    let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
    let err = crate::context::pop_validation_error(scope);
    assert!(err.is_none(), "WGSL module compilation error: {err:?}");
}
