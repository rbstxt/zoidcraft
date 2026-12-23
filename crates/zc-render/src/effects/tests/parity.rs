use super::*;

#[test]
fn parity_regression_checks_for_fixed_cm3_and_plugin_shaders() {
    let ctx = match crate::GpuContext::new_headless() {
        Ok(ctx) => ctx,
        Err(crate::RenderError::NoAdapter(_)) if !crate::require_gpu_in_tests() => return,
        Err(err) => panic!("failed to init GpuContext: {err}"),
    };
    let mut registry =
        EffectRegistry::new(&ctx.device, &ctx.queue, wgpu::TextureFormat::Rgba8Unorm);

    let dst = crate::RenderTarget::new(
        &ctx,
        8,
        8,
        wgpu::TextureFormat::Rgba8Unorm,
        Some("parity dst"),
    )
    .expect("dst");
    let run_and_read = |reg: &mut EffectRegistry,
                        id: &str,
                        src: &crate::RenderTarget,
                        aux: Option<&wgpu::TextureView>,
                        params: &EffectParams|
     -> Vec<u8> {
        let mut enc = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        reg.run_effect(
            &ctx.device,
            &ctx.queue,
            &mut enc,
            id,
            params,
            &EffectTargets {
                input: &src.view,
                output: &dst.view,
                aux,
                aux2: None,
            },
        )
        .unwrap_or_else(|e| panic!("effect {id} failed: {e}"));
        ctx.queue.submit(std::iter::once(enc.finish()));
        let mut out = Vec::new();
        crate::readback_rgba8(&ctx, &dst, &mut out).expect("readback");
        out
    };

    // 1. colorcorrection: addRGB applied BEFORE pow: (0.2 + 0.3)^2 * 1.0 = 0.25 (~64)
    // Old bug gave 0.2^2 + 0.3 = 0.34 (~87).
    let src_cc = ctx
        .create_rgba8_texture("cc", 8, 8, &[51, 51, 51, 255].repeat(64))
        .expect("cc");
    let p_cc = EffectParams::new([8.0, 8.0], 0.0, 0.0)
        .with_param("powRGB", EffectParamValue::Vec3([2.0, 2.0, 2.0]))
        .with_param("mulRGB", EffectParamValue::Vec3([1.0, 1.0, 1.0]))
        .with_param("addRGB", EffectParamValue::Vec3([0.3, 0.3, 0.3]));
    let px = run_and_read(&mut registry, "colorcorrection", &src_cc, None, &p_cc);
    assert!(
        (i32::from(px[0]) - 64).abs() <= 3,
        "colorcorrection addRGB must happen before pow (expected ~64, got {})",
        px[0]
    );

    // 2. colorgrading: John Hable mean-subtracted neutral grey [0.5, 0.5, 0.5] must be identity.
    let src_cg = ctx
        .create_rgba8_texture("cg", 8, 8, &[180, 90, 45, 255].repeat(64))
        .expect("cg");
    let p_cg = EffectParams::new([8.0, 8.0], 0.0, 0.0)
        .with_param("shadows", EffectParamValue::Vec3([0.5, 0.5, 0.5]))
        .with_param("midtones", EffectParamValue::Vec3([0.5, 0.5, 0.5]))
        .with_param("highlights", EffectParamValue::Vec3([0.5, 0.5, 0.5]));
    let px = run_and_read(&mut registry, "colorgrading", &src_cg, None, &p_cg);
    assert!(
        (i32::from(px[0]) - 180).abs() <= 2
            && (i32::from(px[1]) - 90).abs() <= 2
            && (i32::from(px[2]) - 45).abs() <= 2,
        "colorgrading with neutral grey [0.5,0.5,0.5] must be identity, got {:?}",
        &px[..4]
    );

    // 3. colorize: must replace ONLY hue and preserve source saturation (grey stays grey!).
    let src_gray = ctx
        .create_rgba8_texture("gray", 8, 8, &[128, 128, 128, 255].repeat(64))
        .expect("gray");
    let p_col = EffectParams::new([8.0, 8.0], 0.0, 0.0)
        .with_param("color", EffectParamValue::Vec3([1.0, 0.0, 0.0]))
        .with_param("amount", EffectParamValue::Float(1.0));
    let px = run_and_read(&mut registry, "colorize", &src_gray, None, &p_col);
    assert!(
        (i32::from(px[0]) - 128).abs() <= 2
            && (i32::from(px[1]) - 128).abs() <= 2
            && (i32::from(px[2]) - 128).abs() <= 2,
        "colorize on desaturated grey must preserve 0 saturation, got {:?}",
        &px[..4]
    );

    // 4. gradientoverlay & overlay: OVERLAP_MODE = 3 must NEVER paint over transparent pixels.
    let src_clear = ctx
        .create_rgba8_texture("clear", 8, 8, &[0, 0, 0, 0].repeat(64))
        .expect("clear");
    let p_grad = EffectParams::new([8.0, 8.0], 0.0, 0.0)
        .with_param(
            "gradient",
            EffectParamValue::Lut1D(vec![[255, 0, 0, 255], [0, 255, 0, 255]]),
        )
        .with_param("opacity", EffectParamValue::Float(1.0));
    let px = run_and_read(&mut registry, "gradientoverlay", &src_clear, None, &p_grad);
    assert_eq!(
        &px[..4],
        &[0, 0, 0, 0],
        "gradientoverlay OVERLAP_MODE=3 must preserve transparent bg"
    );

    let ov_tex = ctx
        .create_rgba8_texture("ov", 8, 8, &[255, 255, 255, 255].repeat(64))
        .expect("ov");
    let p_ov =
        EffectParams::new([8.0, 8.0], 0.0, 0.0).with_param("opacity", EffectParamValue::Float(1.0));
    let px = run_and_read(
        &mut registry,
        "overlay",
        &src_clear,
        Some(&ov_tex.view),
        &p_ov,
    );
    assert_eq!(
        &px[..4],
        &[0, 0, 0, 0],
        "overlay OVERLAP_MODE=3 must preserve transparent bg"
    );

    // 5. mask: invert=true, opacity=0.0 must preserve 100% of image (1 - cov*0 = 1).
    let p_mask = EffectParams::new([8.0, 8.0], 0.0, 0.0)
        .with_param("invert", EffectParamValue::Bool(true))
        .with_param("opacity", EffectParamValue::Float(0.0));
    let px = run_and_read(&mut registry, "mask", &src_cg, None, &p_mask);
    assert!(
        (i32::from(px[0]) - 180).abs() <= 2 && px[3] == 255,
        "mask invert=1 opacity=0 must preserve 100% image, got {:?}",
        &px[..4]
    );

    // 6. transform: quad moved behind near plane (z > d - 1) must be clipped to transparent.
    let p_tf = EffectParams::new([8.0, 8.0], 0.0, 0.0)
        .with_param("imagePosition", EffectParamValue::Vec3([0.0, 0.0, 100.0]));
    let px = run_and_read(&mut registry, "transform", &src_cg, None, &p_tf);
    assert_eq!(
        &px[..4],
        &[0, 0, 0, 0],
        "transform quad behind camera near plane must clip"
    );

    // 7. sglow-hq-v2-preview alias + Mult combine (0) + Show Threshold (1) + legacy engine (0)
    let p_sglow_alias = EffectParams::new([8.0, 8.0], 0.5, 15.0)
        .with_param("engine", EffectParamValue::Int(0))
        .with_param("show", EffectParamValue::Int(1))
        .with_param("threshold", EffectParamValue::Float(0.2));
    let px = run_and_read(
        &mut registry,
        "sglow-hq-v2-preview",
        &src_cg,
        None,
        &p_sglow_alias,
    );
    assert!(
        px[0] > 0 && px[3] == 255,
        "sglow-hq-v2-preview show=1 must output threshold emitter, got {:?}",
        &px[..4]
    );

    // 8. anamorphicflare + bloom + dropshadow + radialblurspin + echo Screen unpremult
    for (id, params) in [
        ("anamorphicflare", EffectParams::new([8.0, 8.0], 0.0, 0.0)),
        ("bloom", EffectParams::new([8.0, 8.0], 0.0, 0.0)),
        ("dropshadow", EffectParams::new([8.0, 8.0], 0.0, 0.0)),
        ("radialblurspin", EffectParams::new([8.0, 8.0], 0.0, 0.0)),
        ("pixelsort", EffectParams::new([8.0, 8.0], 0.0, 0.0)),
        ("shake", EffectParams::new([8.0, 8.0], 0.0, 10.0)),
        ("exposure", EffectParams::new([8.0, 8.0], 0.0, 0.0)),
    ] {
        let out = run_and_read(&mut registry, id, &src_cg, None, &params);
        assert_eq!(out.len(), 8 * 8 * 4, "{id} readback size mismatch");
    }

    // echo Screen on semi-transparent red + semi-transparent green
    let semi_r = ctx
        .create_rgba8_texture("sr", 8, 8, &[128, 0, 0, 128].repeat(64))
        .expect("sr");
    let semi_g = ctx
        .create_rgba8_texture("sg", 8, 8, &[0, 128, 0, 128].repeat(64))
        .expect("sg");
    let p_echo = EffectParams::new([8.0, 8.0], 0.0, 0.0)
        .with_param("composite", EffectParamValue::Int(3))
        .with_param("opacity", EffectParamValue::Float(1.0));
    let px = run_and_read(&mut registry, "echo", &semi_r, Some(&semi_g.view), &p_echo);
    // base=(0.5,0,0,0.5), tap=(0,0.5,0,0.5): straight bs=(1,0,0), ts=(0,1,0), screen=(1,1,0)
    // rgb = (0.5,0,0)*0.5 + (0,0.5,0)*0.5 + (1,1,0)*0.25 = (0.5, 0.5, 0), a = 0.75 (~191)
    assert!(
        (i32::from(px[0]) - 128).abs() <= 3
            && (i32::from(px[1]) - 128).abs() <= 3
            && (i32::from(px[3]) - 191).abs() <= 3,
        "echo Screen unpremultiplied math mismatch: expected ~(128,128,0,191), got {:?}",
        &px[..4]
    );

    // 9. coloroverlay with BLEND_MINUS must preserve bg.a instead of wiping opaque bg to (0,0,0,0).
    let src_minus = ctx
        .create_rgba8_texture("minus_bg", 8, 8, &[204, 153, 102, 255].repeat(64))
        .expect("minus_bg");
    let p_minus = EffectParams::new([8.0, 8.0], 0.0, 0.0)
        .with_param("color", EffectParamValue::Vec3([0.3, 0.2, 0.1]))
        .with_param("opacity", EffectParamValue::Float(1.0))
        .with_param(
            "blending",
            EffectParamValue::String("BLEND_MINUS".to_owned()),
        );
    let px = run_and_read(&mut registry, "coloroverlay", &src_minus, None, &p_minus);
    // bg=(0.8, 0.6, 0.4, 1.0), s=(0.3, 0.2, 0.1, 1.0) -> (0.5, 0.4, 0.3, 1.0) = ~(128, 102, 77, 255)
    assert!(
        (i32::from(px[0]) - 128).abs() <= 3
            && (i32::from(px[1]) - 102).abs() <= 3
            && (i32::from(px[2]) - 77).abs() <= 3
            && px[3] == 255,
        "coloroverlay BLEND_MINUS must preserve bg.a & subtract RGB, got {:?}",
        &px[..4]
    );
    // Over transparent backdrop, BLEND_MINUS stays transparent.
    let px_clear = run_and_read(&mut registry, "coloroverlay", &src_clear, None, &p_minus);
    assert_eq!(
        &px_clear[..4],
        &[0, 0, 0, 0],
        "coloroverlay BLEND_MINUS over transparent bg must remain transparent"
    );
}
