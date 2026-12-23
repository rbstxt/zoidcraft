use super::*;

#[test]
fn gpu_tracery_two_instances_in_one_frame_keep_independent_overlay_data() {
    let ctx = match crate::GpuContext::new_headless() {
        Ok(ctx) => ctx,
        Err(crate::RenderError::NoAdapter(_)) if !crate::require_gpu_in_tests() => return,
        Err(err) => panic!("failed to init GpuContext: {err}"),
    };
    let mut registry =
        EffectRegistry::new(&ctx.device, &ctx.queue, wgpu::TextureFormat::Rgba8Unorm);
    let (w, h) = (128u32, 128u32);
    let black = [0u8, 0, 0, 255].repeat((w * h) as usize);
    let src = ctx
        .create_rgba8_texture("tracery-two-src", w, h, &black)
        .expect("source texture");
    let dst_a = crate::RenderTarget::new(
        &ctx,
        w,
        h,
        wgpu::TextureFormat::Rgba8Unorm,
        Some("tracery-two-a"),
    )
    .expect("dst a");
    let dst_b = crate::RenderTarget::new(
        &ctx,
        w,
        h,
        wgpu::TextureFormat::Rgba8Unorm,
        Some("tracery-two-b"),
    )
    .expect("dst b");

    let params = |x: f32, color: [f32; 3], label: &str| {
        EffectParams::new([w as f32, h as f32], 0.0, 0.0)
            .with_param("detectEnable", EffectParamValue::Bool(false))
            .with_param("point1Enable", EffectParamValue::Bool(true))
            .with_param("point1X", EffectParamValue::Float(x))
            .with_param("point1Y", EffectParamValue::Float(50.0))
            .with_param("point1Size", EffectParamValue::Float(250.0))
            .with_param("labelsEnable", EffectParamValue::Bool(true))
            .with_param("labelMode", EffectParamValue::Int(4))
            .with_param("point1Label", EffectParamValue::String(label.to_owned()))
            .with_param("boxColor", EffectParamValue::Vec3(color))
            .with_param("opacity", EffectParamValue::Float(1.0))
    };

    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    registry
        .run_effect_for_instance(
            &ctx.device,
            &ctx.queue,
            &mut encoder,
            "tracery",
            &params(25.0, [1.0, 0.0, 0.0], "Alpha"),
            &EffectTargets {
                input: &src.view,
                output: &dst_a.view,
                aux: None,
                aux2: None,
            },
            1,
        )
        .expect("first tracery run");
    registry
        .run_effect_for_instance(
            &ctx.device,
            &ctx.queue,
            &mut encoder,
            "tracery",
            &params(75.0, [0.0, 0.0, 1.0], "Beta"),
            &EffectTargets {
                input: &src.view,
                output: &dst_b.view,
                aux: None,
                aux2: None,
            },
            2,
        )
        .expect("second tracery run");
    ctx.queue.submit([encoder.finish()]);

    let mut out_a = Vec::new();
    let mut out_b = Vec::new();
    crate::readback_rgba8(&ctx, &dst_a, &mut out_a).expect("readback first");
    crate::readback_rgba8(&ctx, &dst_b, &mut out_b).expect("readback second");
    assert_ne!(
        out_a, out_b,
        "independent point positions and colors must not collapse to the second run"
    );
    let count_where = |px: &[u8], right_half: bool, red: bool| {
        px.as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                let x = i % w as usize;
                (x >= 64) == right_half
                    && if red {
                        p[0] > 100 && p[1] < 100 && p[2] < 100
                    } else {
                        p[2] > 100 && p[0] < 100 && p[1] < 100
                    }
            })
            .count()
    };
    assert!(
        count_where(&out_a, false, true) > count_where(&out_a, true, true),
        "first Tracery run must keep its left red point data"
    );
    assert!(
        count_where(&out_b, true, false) > count_where(&out_b, false, false),
        "second Tracery run must keep its right blue point data"
    );
}
