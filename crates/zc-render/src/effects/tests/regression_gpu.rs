use super::*;

#[test]
fn gpu_regression_qa05_qa11_alpha_cleanliness_spin_center_timecode_glitch_and_res_scaling() {
    let ctx = match crate::GpuContext::new_headless() {
        Ok(ctx) => ctx,
        Err(crate::RenderError::NoAdapter(_)) if !crate::require_gpu_in_tests() => return,
        Err(err) => panic!("failed to init GpuContext: {err}"),
    };
    let mut registry =
        EffectRegistry::new(&ctx.device, &ctx.queue, wgpu::TextureFormat::Rgba8Unorm);

    let (w, h) = (64u32, 64u32);
    // White centered 16x16 square over strictly transparent (0,0,0,0) backdrop.
    let mut sq_px = vec![0u8; (w * h * 4) as usize];
    for y in 24..40u32 {
        for x in 24..40u32 {
            let i = ((y * w + x) * 4) as usize;
            sq_px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    let tex_sq = ctx
        .create_rgba8_texture("qa-center-sq", w, h, &sq_px)
        .expect("sq");
    let dst = crate::RenderTarget::new(&ctx, w, h, wgpu::TextureFormat::Rgba8Unorm, Some("qa-dst"))
        .expect("dst");

    let run_one =
        |reg: &mut EffectRegistry, id: &str, src: &crate::RenderTarget, params: &EffectParams| {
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
                    aux: None,
                    aux2: None,
                },
            )
            .unwrap_or_else(|e| panic!("run_effect({id}) failed: {e}"));
            ctx.queue.submit(std::iter::once(enc.finish()));
            let mut out = Vec::new();
            crate::readback_rgba8(&ctx, &dst, &mut out).expect("readback");
            out
        };

    let corners = [(0usize, 0usize), (63, 0), (0, 63), (63, 63)];

    // 1. scanlines: empty transparent corners MUST stay alpha = 0, AND opaque interior MUST show crisp alternating rows.
    let sl_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("opacity", EffectParamValue::Float(1.0))
        .with_param("thickness", EffectParamValue::Float(1.0))
        .with_param("feather", EffectParamValue::Float(0.1));
    let sl_out = run_one(&mut registry, "scanlines", &tex_sq, &sl_p);
    for (cx, cy) in corners {
        let a = sl_out[(cy * (w as usize) + cx) * 4 + 3];
        assert_eq!(
            a, 0,
            "scanlines corrupted transparent corner ({cx},{cy}) alpha={a}"
        );
    }
    let row_even = sl_out[(30 * (w as usize) + 32) * 4];
    let row_odd = sl_out[(31 * (w as usize) + 32) * 4];
    assert!(
        row_even.abs_diff(row_odd) > 150,
        "scanlines thickness=1 on even height must produce crisp alternating rows (even={row_even}, odd={row_odd})"
    );

    // 2. rgbshift: empty corners MUST stay alpha = 0, AND shifted R/B fringes outside center square MUST have non-zero alpha.
    let rgb_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("amount", EffectParamValue::Float(6.0))
        .with_param("angle", EffectParamValue::Float(0.0));
    let rgb_out = run_one(&mut registry, "rgbshift", &tex_sq, &rgb_p);
    for (cx, cy) in corners {
        let a = rgb_out[(cy * (w as usize) + cx) * 4 + 3];
        assert_eq!(
            a, 0,
            "rgbshift corrupted transparent corner ({cx},{cy}) alpha={a}"
        );
    }
    // Left fringe at x = 20 (shifted R from x = 26) must be red with alpha > 200.
    let left_fringe = &rgb_out[(32 * (w as usize) + 20) * 4..(32 * (w as usize) + 20) * 4 + 4];
    assert!(
        left_fringe[0] > 200 && left_fringe[1] == 0 && left_fringe[3] > 200,
        "rgbshift left fringe must preserve shifted R channel with alpha, got {left_fringe:?}"
    );

    // 3. bloom: empty transparent corners MUST stay alpha = 0 even at full bloom amount.
    let bl_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("amount", EffectParamValue::Float(1.0))
        .with_param("strength", EffectParamValue::Float(0.75))
        .with_param("radius", EffectParamValue::Float(0.8));
    let bl_out = run_one(&mut registry, "bloom", &tex_sq, &bl_p);
    for (cx, cy) in corners {
        let a = bl_out[(cy * (w as usize) + cx) * 4 + 3];
        assert_eq!(
            a, 0,
            "bloom bled alpha={a} into empty transparent corner ({cx},{cy})"
        );
    }
    // Glow near square edge (x=22, y=32) must still be visible!
    let near_edge = &bl_out[(32 * (w as usize) + 22) * 4..(32 * (w as usize) + 22) * 4 + 4];
    assert!(
        near_edge[0] > 10 && near_edge[3] > 10,
        "bloom must still produce visible halo right next to bright shape, got {near_edge:?}"
    );

    // 4. radialblurspin: default center [0.5, 0.5] must spin symmetrically around screen center (32, 32).
    let mut bar_px = vec![0u8; (w * h * 4) as usize];
    for y in 28..36u32 {
        for x in 12..52u32 {
            let i = ((y * w + x) * 4) as usize;
            bar_px[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
        }
    }
    let tex_bar = ctx
        .create_rgba8_texture("qa-bar", w, h, &bar_px)
        .expect("bar");
    let rbs_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("center", EffectParamValue::Vec2([0.5, 0.5]))
        .with_param("density", EffectParamValue::Float(2.0))
        .with_param("dither", EffectParamValue::Float(0.0));
    let rbs_out = run_one(&mut registry, "radialblurspin", &tex_bar, &rbs_p);
    let rbs_slice = rbs_out.as_slice();
    let top_left_sum: u64 = (18..32usize)
        .flat_map(|y| (12..32usize).map(move |x| u64::from(rbs_slice[(y * 64 + x) * 4])))
        .sum();
    let bot_right_sum: u64 = (32..46usize)
        .flat_map(|y| (32..52usize).map(move |x| u64::from(rbs_slice[(y * 64 + x) * 4])))
        .sum();
    let sym_diff = top_left_sum.abs_diff(bot_right_sum) as f64 / (top_left_sum.max(1) as f64);
    assert!(
        sym_diff < 0.12,
        "radialblurspin center=[0.5,0.5] must be symmetric around screen center (tl={top_left_sum}, br={bot_right_sum}, diff={sym_diff:.3})"
    );

    // 5. timecode: textPosition moves rendered timecode between top (y=0.15) and bottom (y=0.85).
    let tc_top_p = EffectParams::new([w as f32, h as f32], 1.5, 45.0)
        .with_param("textPosition", EffectParamValue::Vec2([0.5, 0.15]))
        .with_param("textSize", EffectParamValue::Float(120.0))
        .with_param("renderOnOriginal", EffectParamValue::Bool(false));
    let tc_bot_p = EffectParams::new([w as f32, h as f32], 1.5, 45.0)
        .with_param("textPosition", EffectParamValue::Vec2([0.5, 0.85]))
        .with_param("textSize", EffectParamValue::Float(120.0))
        .with_param("renderOnOriginal", EffectParamValue::Bool(false));
    let tc_top = run_one(&mut registry, "timecode", &tex_sq, &tc_top_p);
    let tc_bot = run_one(&mut registry, "timecode", &tex_sq, &tc_bot_p);
    let centroid_y = |px: &[u8]| -> f64 {
        let (mut sy, mut sw) = (0.0_f64, 0.0_f64);
        for y in 0..h as usize {
            for x in 0..w as usize {
                let a = f64::from(px[(y * w as usize + x) * 4 + 3]);
                sy += (y as f64) * a;
                sw += a;
            }
        }
        if sw > 0.0 { sy / sw } else { 32.0 }
    };
    let cy_top = centroid_y(&tc_top);
    let cy_bot = centroid_y(&tc_bot);
    assert!(
        cy_top < 24.0 && cy_bot > 40.0,
        "timecode must honor textPosition (cy_top={cy_top:.1}, cy_bot={cy_bot:.1})"
    );

    // 6. glitch: default parameters at time=0.0 must visibly displace a vertical stripe pattern.
    let mut stripe_px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let v = if x < w / 2 { 255u8 } else { 20u8 };
            stripe_px[i..i + 4].copy_from_slice(&[v, v, v, 255]);
        }
    }
    let tex_stripe = ctx
        .create_rgba8_texture("qa-stripe", w, h, &stripe_px)
        .expect("stripe");
    let gl_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0);
    let gl_out = run_one(&mut registry, "glitch", &tex_stripe, &gl_p);
    let changed_px = gl_out
        .as_chunks::<4>()
        .0
        .iter()
        .zip(stripe_px.as_chunks::<4>().0.iter())
        .filter(|(a, b)| a[0].abs_diff(b[0]) > 40)
        .count();
    assert!(
        changed_px > 20,
        "default glitch at time=0 must visibly displace pixels (changed={changed_px})"
    );

    // 7. pixelated & ascii resolution scaling via `_sequenceResolution`
    let pix_full = EffectParams::new([1920.0, 1080.0], 0.0, 0.0)
        .with_param(
            "_sequenceResolution",
            EffectParamValue::Vec2([1920.0, 1080.0]),
        )
        .with_param("size", EffectParamValue::Vec2([32.0, 18.0]));
    let pix_half = EffectParams::new([960.0, 540.0], 0.0, 0.0)
        .with_param(
            "_sequenceResolution",
            EffectParamValue::Vec2([1920.0, 1080.0]),
        )
        .with_param("size", EffectParamValue::Vec2([32.0, 18.0]));
    let u_pf = pack_effect_uniforms("pixelated", &pix_full, false, false);
    let u_ph = pack_effect_uniforms("pixelated", &pix_half, false, false);
    assert!(
        (u_pf.p0[0] / u_pf.resolution[0] - u_ph.p0[0] / u_ph.resolution[0]).abs() < 1e-5,
        "pixelated block UV width must match across Full & Half preview"
    );
    let asc_full = EffectParams::new([1920.0, 1080.0], 0.0, 0.0)
        .with_param(
            "_sequenceResolution",
            EffectParamValue::Vec2([1920.0, 1080.0]),
        )
        .with_param("blockSize", EffectParamValue::Float(24.0))
        .with_param("charSize", EffectParamValue::Float(16.0));
    let asc_half = EffectParams::new([960.0, 540.0], 0.0, 0.0)
        .with_param(
            "_sequenceResolution",
            EffectParamValue::Vec2([1920.0, 1080.0]),
        )
        .with_param("blockSize", EffectParamValue::Float(24.0))
        .with_param("charSize", EffectParamValue::Float(16.0));
    let u_af = pack_effect_uniforms("ascii", &asc_full, false, false);
    let u_ah = pack_effect_uniforms("ascii", &asc_half, false, false);
    assert!(
        (u_af.p0[0] / u_af.resolution[0] - u_ah.p0[0] / u_ah.resolution[0]).abs() < 1e-5,
        "ascii cell UV width must match across Full & Half preview"
    );
}

#[test]
fn gpu_regression_effects_contrast_and_rgb_channel_blend_alpha_cleanliness() {
    let ctx = match crate::GpuContext::new_headless() {
        Ok(ctx) => ctx,
        Err(crate::RenderError::NoAdapter(_)) if !crate::require_gpu_in_tests() => return,
        Err(err) => panic!("failed to init GpuContext: {err}"),
    };
    let mut registry =
        EffectRegistry::new(&ctx.device, &ctx.queue, wgpu::TextureFormat::Rgba8Unorm);

    let (w, h) = (8u32, 8u32);
    // Opaque sky-blue backdrop: (51, 102, 204, 255) ~= (0.2, 0.4, 0.8, 1.0)
    let bg_px = [51u8, 102, 204, 255].repeat((w * h) as usize);
    let tex_bg = ctx
        .create_rgba8_texture("fx-blend-bg", w, h, &bg_px)
        .expect("bg");
    let dst = crate::RenderTarget::new(
        &ctx,
        w,
        h,
        wgpu::TextureFormat::Rgba8Unorm,
        Some("fx-blend-dst"),
    )
    .expect("dst");

    let run_overlay = |reg: &mut EffectRegistry, mode: &str, opacity: f32| -> [u8; 4] {
        let params = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
            .with_param("color", EffectParamValue::Vec3([1.0, 0.9, 0.1]))
            .with_param("opacity", EffectParamValue::Float(opacity))
            .with_param("blending", EffectParamValue::String(mode.to_owned()));
        let mut enc = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        reg.run_effect(
            &ctx.device,
            &ctx.queue,
            &mut enc,
            "coloroverlay",
            &params,
            &EffectTargets {
                input: &tex_bg.view,
                output: &dst.view,
                aux: None,
                aux2: None,
            },
        )
        .expect("run coloroverlay");
        ctx.queue.submit(std::iter::once(enc.finish()));
        let mut out = Vec::new();
        crate::readback_rgba8(&ctx, &dst, &mut out).expect("readback");
        [out[0], out[1], out[2], out[3]]
    };

    let cases: &[(&str, f32, [i32; 4])] = &[
        // opacity == 0.0 must leave backdrop untouched for all 4 modes
        ("BLEND_CONTRAST", 0.0, [51, 102, 204, 255]),
        ("BLEND_RED", 0.0, [51, 102, 204, 255]),
        ("BLEND_GREEN", 0.0, [51, 102, 204, 255]),
        ("BLEND_BLUE", 0.0, [51, 102, 204, 255]),
        // opacity == 0.5 smooth premultiplied blend
        ("BLEND_CONTRAST", 0.5, [70, 110, 150, 255]),
        ("BLEND_RED", 0.5, [153, 102, 204, 255]),
        ("BLEND_GREEN", 0.5, [51, 166, 204, 255]),
        ("BLEND_BLUE", 0.5, [51, 102, 115, 255]),
        // opacity == 1.0 full blend
        ("BLEND_CONTRAST", 1.0, [51, 107, 66, 255]),
        ("BLEND_RED", 1.0, [255, 102, 204, 255]),
        ("BLEND_GREEN", 1.0, [51, 230, 204, 255]),
        ("BLEND_BLUE", 1.0, [51, 102, 26, 255]),
    ];
    for &(mode, opacity, expected) in cases {
        let px = run_overlay(&mut registry, mode, opacity);
        assert!(
            (i32::from(px[0]) - expected[0]).abs() <= 3
                && (i32::from(px[1]) - expected[1]).abs() <= 3
                && (i32::from(px[2]) - expected[2]).abs() <= 3
                && (i32::from(px[3]) - expected[3]).abs() <= 3,
            "coloroverlay {mode} opacity={opacity} expected ~{expected:?}, got {px:?}"
        );
    }
}

#[test]
fn gpu_regression_c5_cardwipe_alpha_blur_fisheye_exposure_pixelsort_keycleaner_smblite_vignette() {
    let ctx = match crate::GpuContext::new_headless() {
        Ok(ctx) => ctx,
        Err(crate::RenderError::NoAdapter(_)) if !crate::require_gpu_in_tests() => return,
        Err(err) => panic!("failed to init GpuContext: {err}"),
    };
    let mut registry =
        EffectRegistry::new(&ctx.device, &ctx.queue, wgpu::TextureFormat::Rgba8Unorm);

    let (w, h) = (64u32, 64u32);
    let dst = crate::RenderTarget::new(&ctx, w, h, wgpu::TextureFormat::Rgba8Unorm, Some("c5-dst"))
        .expect("dst target");

    let run_one = |reg: &mut EffectRegistry,
                   id: &str,
                   src: &crate::RenderTarget,
                   aux: Option<&wgpu::TextureView>,
                   aux2: Option<&wgpu::TextureView>,
                   params: &EffectParams|
     -> Vec<u8> {
        let mut enc = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let ran = reg
            .run_effect(
                &ctx.device,
                &ctx.queue,
                &mut enc,
                id,
                params,
                &EffectTargets {
                    input: &src.view,
                    output: &dst.view,
                    aux,
                    aux2,
                },
            )
            .expect("run_effect");
        assert!(ran, "{id} unexpectedly bypassed");
        ctx.queue.submit(std::iter::once(enc.finish()));
        let mut out = Vec::new();
        crate::readback_rgba8(&ctx, &dst, &mut out).expect("readback");
        out
    };

    // Opaque gradient texture for cardwipe / vignette / rgbshift edge / exposure tests.
    let mut grad_px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            grad_px[i] = ((x * 255) / (w - 1)) as u8;
            grad_px[i + 1] = ((y * 255) / (h - 1)) as u8;
            grad_px[i + 2] = 160;
            grad_px[i + 3] = 255;
        }
    }
    let tex_grad = ctx
        .create_rgba8_texture("c5-grad", w, h, &grad_px)
        .expect("grad");

    // Transparent canvas with centered cyan circle/square + 1px AA ring.
    let mut cyan_px = vec![0u8; (w * h * 4) as usize];
    for y in 20..44u32 {
        for x in 20..44u32 {
            let i = ((y * w + x) * 4) as usize;
            let border = x == 20 || x == 43 || y == 20 || y == 43;
            if border {
                cyan_px[i..i + 4].copy_from_slice(&[0, 100, 100, 100]);
            } else {
                cyan_px[i..i + 4].copy_from_slice(&[0, 255, 255, 255]);
            }
        }
    }
    let tex_cyan = ctx
        .create_rgba8_texture("c5-cyan", w, h, &cyan_px)
        .expect("cyan");
    let corners = [(0usize, 0usize), (63, 0), (0, 63), (63, 63)];

    // 1. cardwipe: completion=0 is 100% pass-through; 0 vs 50 vs 100 all distinct.
    let cw_p = |comp: f32| {
        EffectParams::new([w as f32, h as f32], 0.5, 15.0)
            .with_param("completion", EffectParamValue::Float(comp))
            .with_param("transitionWidth", EffectParamValue::Float(50.0))
            .with_param("backLayer", EffectParamValue::Int(1))
    };
    let cw0 = run_one(&mut registry, "cardwipe", &tex_grad, None, None, &cw_p(0.0));
    let cw50 = run_one(
        &mut registry,
        "cardwipe",
        &tex_grad,
        None,
        None,
        &cw_p(50.0),
    );
    let cw100 = run_one(
        &mut registry,
        "cardwipe",
        &tex_grad,
        None,
        None,
        &cw_p(100.0),
    );
    let max_err_0 = cw0
        .iter()
        .zip(grad_px.iter())
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(
        max_err_0 <= 2,
        "cardwipe completion=0 must be 100% pass-through (max_err={max_err_0})"
    );
    assert_ne!(cw0, cw50, "cardwipe completion=50 must differ from 0");
    assert_ne!(cw50, cw100, "cardwipe completion=100 must differ from 50");
    assert!(
        cw100.as_chunks::<4>().0.iter().all(|p| p[3] == 0),
        "cardwipe completion=100 with transparent backside must flip all cards"
    );

    // 2. static: transparent corners stay alpha == 0.
    let st_p = EffectParams::new([w as f32, h as f32], 0.5, 15.0)
        .with_param("amount", EffectParamValue::Float(0.5))
        .with_param("blending", EffectParamValue::Int(1));
    let st_out = run_one(&mut registry, "static", &tex_cyan, None, None, &st_p);
    for (cx, cy) in corners {
        assert_eq!(
            st_out[(cy * (w as usize) + cx) * 4 + 3],
            0,
            "static corrupted transparent corner ({cx},{cy})"
        );
    }

    // 3. rgbshift: cyan transparent shape has NO jet-black left crescent halo, AND opaque left edge has no dark stripe.
    let rgb_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("amount", EffectParamValue::Float(6.0))
        .with_param("angle", EffectParamValue::Float(0.0));
    let rgb_cyan = run_one(&mut registry, "rgbshift", &tex_cyan, None, None, &rgb_p);
    let left_crescent = &rgb_cyan[(32 * 64 + 17) * 4..(32 * 64 + 17) * 4 + 4];
    assert_eq!(
        left_crescent[3], 0,
        "rgbshift must NOT create opaque black crescent on cyan left fringe, got {left_crescent:?}"
    );
    let right_fringe = &rgb_cyan[(32 * 64 + 46) * 4..(32 * 64 + 46) * 4 + 4];
    assert!(
        right_fringe[2] > 200 && right_fringe[3] > 200,
        "rgbshift right fringe on cyan must remain pure blue, got {right_fringe:?}"
    );
    let solid_tex = ctx
        .create_rgba8_texture(
            "c5-solid",
            w,
            h,
            &[200, 150, 100, 255].repeat((w * h) as usize),
        )
        .expect("solid");
    let rgb_solid = run_one(&mut registry, "rgbshift", &solid_tex, None, None, &rgb_p);
    let left_edge = &rgb_solid[(32 * 64) * 4..(32 * 64) * 4 + 4];
    assert!(
        left_edge[0] >= 198 && left_edge[1] >= 148 && left_edge[2] >= 98,
        "rgbshift must NOT leave dark left-edge stripe on opaque scene, got {left_edge:?}"
    );

    // 4. datamosh: never stamps opaque black (0,0,0,255) blocks onto transparent cyan layer.
    let dm_p = EffectParams::new([w as f32, h as f32], 0.5, 15.0)
        .with_param("algorithm", EffectParamValue::Int(12))
        .with_param("amount", EffectParamValue::Float(1.0))
        .with_param("intensity", EffectParamValue::Float(0.8))
        .with_param("blend", EffectParamValue::Float(0.9));
    let dm_out = run_one(&mut registry, "datamosh", &tex_cyan, None, None, &dm_p);
    let black_opaque_px = dm_out
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 200 && p[0] < 10 && p[1] < 10 && p[2] < 10)
        .count();
    assert_eq!(
        black_opaque_px, 0,
        "datamosh stamped {black_opaque_px} opaque black pixels onto transparent cyan layer"
    );

    // 5. bloom: extreme strength=10, radius=5 must NOT produce black ring halo, and corners stay alpha=0.
    let bl_ext_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("threshold", EffectParamValue::Float(0.5))
        .with_param("strength", EffectParamValue::Float(10.0))
        .with_param("radius", EffectParamValue::Float(5.0))
        .with_param("amount", EffectParamValue::Float(3.0))
        .with_param("blendThreshold", EffectParamValue::Float(0.5))
        .with_param("blendSoften", EffectParamValue::Float(0.5));
    let bl_ext = run_one(&mut registry, "bloom", &tex_cyan, None, None, &bl_ext_p);
    let halo_ring = &bl_ext[(32 * 64 + 19) * 4..(32 * 64 + 19) * 4 + 4];
    assert!(
        halo_ring[1] > 50 && halo_ring[2] > 50,
        "bloom strength=10 radius=5 must produce bright halo, not black ring: {halo_ring:?}"
    );
    let bl_def_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("amount", EffectParamValue::Float(1.0))
        .with_param("strength", EffectParamValue::Float(0.75))
        .with_param("radius", EffectParamValue::Float(0.8));
    let bl_def = run_one(&mut registry, "bloom", &tex_cyan, None, None, &bl_def_p);
    for (cx, cy) in corners {
        assert_eq!(
            bl_def[(cy * 64 + cx) * 4 + 3],
            0,
            "bloom corner ({cx},{cy}) must stay alpha=0"
        );
    }

    // 6. boxblur / gaussianblur / directionalblur at delta=200 produce finite smooth blur.
    for (id, extra) in [
        ("boxblur", None),
        ("gaussianblur", None),
        ("directionalblur", Some(("direction", 0.785_f32))),
    ] {
        let mut p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
            .with_param("delta", EffectParamValue::Float(200.0));
        if let Some((k, v)) = extra {
            p.set(k, EffectParamValue::Float(v));
        }
        let out = run_one(&mut registry, id, &tex_cyan, None, None, &p);
        assert!(
            out.as_chunks::<4>().0.iter().any(|px| px[3] > 0),
            "{id} delta=200 must produce non-empty smooth blur"
        );
    }

    // 7. fisheye: extreme positive amount=500 must NOT wipe centered shape to transparent.
    let fe_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("amount", EffectParamValue::Float(500.0));
    let fe_out = run_one(&mut registry, "fisheye", &tex_cyan, None, None, &fe_p);
    let center_fe = &fe_out[(32 * 64 + 32) * 4..(32 * 64 + 32) * 4 + 4];
    assert!(
        center_fe[1] > 200 && center_fe[3] > 200,
        "fisheye amount=500 must preserve centered subject, got {center_fe:?}"
    );

    // 8. exposure: gamma=1.0 brightens smoothly without blowing out to 100% white (255,255,255).
    let mid_tex = ctx
        .create_rgba8_texture(
            "c5-mid",
            w,
            h,
            &[80, 100, 120, 255].repeat((w * h) as usize),
        )
        .expect("mid");
    let exp_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("exposure", EffectParamValue::Float(0.0))
        .with_param("gamma", EffectParamValue::Float(1.0));
    let exp_out = run_one(&mut registry, "exposure", &mid_tex, None, None, &exp_p);
    assert!(
        exp_out[0] > 120 && exp_out[0] < 248 && exp_out[1] < 250,
        "exposure gamma=1.0 must brighten smoothly without whiteout, got {:?}",
        &exp_out[..4]
    );

    // 9. pixelsort: no stray cyan pixels on top row y=0 of transparent canvas.
    let ps_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("threshold", EffectParamValue::Float(0.5))
        .with_param("direction", EffectParamValue::Int(0))
        .with_param("affect", EffectParamValue::Int(0));
    let ps_out = run_one(&mut registry, "pixelsort", &tex_cyan, None, None, &ps_p);
    let stray_top_row = (0..w as usize).filter(|&x| ps_out[x * 4 + 3] > 0).count();
    assert_eq!(
        stray_top_row, 0,
        "pixelsort must not teleport pixels to y=0 on transparent canvas (stray={stray_top_row})"
    );

    // 10. sglow: transparent far corners stay alpha == 0.
    let sg_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("glowWidth", EffectParamValue::Float(96.0))
        .with_param("brightness", EffectParamValue::Float(2.0))
        .with_param("threshold", EffectParamValue::Float(0.5));
    let sg_out = run_one(&mut registry, "sglow", &tex_cyan, None, None, &sg_p);
    for (cx, cy) in corners {
        assert_eq!(
            sg_out[(cy * 64 + cx) * 4 + 3],
            0,
            "sglow leaked haze into transparent corner ({cx},{cy})"
        );
    }

    // 11. smart-motion-blur-lite: default sensitivity=0.7 produces real diff on translated frames.
    let mut shifted_prev = vec![0u8; (w * h * 4) as usize];
    let mut shifted_next = vec![0u8; (w * h * 4) as usize];
    for y in 20..44u32 {
        for x in 14..38u32 {
            let i = ((y * w + x) * 4) as usize;
            shifted_prev[i..i + 4].copy_from_slice(&[0, 255, 255, 255]);
        }
        for x in 26..50u32 {
            let i = ((y * w + x) * 4) as usize;
            shifted_next[i..i + 4].copy_from_slice(&[0, 255, 255, 255]);
        }
    }
    let tex_prev = ctx
        .create_rgba8_texture("c5-prev", w, h, &shifted_prev)
        .expect("prev");
    let tex_next = ctx
        .create_rgba8_texture("c5-next", w, h, &shifted_next)
        .expect("next");
    let smbl_p = EffectParams::new([w as f32, h as f32], 0.5, 15.0)
        .with_param("qualityPresetVersion", EffectParamValue::Float(2.0))
        .with_param("quality", EffectParamValue::Int(1))
        .with_param("amount", EffectParamValue::Float(1.0))
        .with_param("sensitivity", EffectParamValue::Float(0.7));
    let smbl_out = run_one(
        &mut registry,
        "smart-motion-blur-lite",
        &tex_cyan,
        Some(&tex_prev.view),
        Some(&tex_next.view),
        &smbl_p,
    );
    let smbl_changed = smbl_out
        .iter()
        .zip(cyan_px.iter())
        .filter(|(a, b)| a.abs_diff(**b) > 5)
        .count();
    assert!(
        smbl_changed > 20,
        "smart-motion-blur-lite with sensitivity=0.7 must produce motion blur diff (changed={smbl_changed})"
    );

    // 12. keycleaner: Zoidium alphaContrast=100 is neutral (1.0), 250 tightens soft edges.
    let kc_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0)
        .with_param("additionalEdgeRadius", EffectParamValue::Float(3.0))
        .with_param("alphaContrast", EffectParamValue::Float(250.0))
        .with_param("strength", EffectParamValue::Float(100.0));
    let kc_out = run_one(&mut registry, "keycleaner", &tex_cyan, None, None, &kc_p);
    let kc_changed = kc_out
        .iter()
        .zip(cyan_px.iter())
        .filter(|(a, b)| a.abs_diff(**b) > 5)
        .count();
    assert!(
        kc_changed > 20,
        "keycleaner must tighten/decontaminate partial-alpha border (changed={kc_changed})"
    );

    // 13. vignette: darkens corners smoothly relative to center & preserves transparent alpha.
    let vig_p = EffectParams::new([w as f32, h as f32], 0.0, 0.0);
    let vig_out = run_one(&mut registry, "vignette", &solid_tex, None, None, &vig_p);
    let vig_center = vig_out[(32 * 64 + 32) * 4];
    let vig_corner = vig_out[0];
    assert!(
        vig_center >= 195 && vig_corner + 40 < vig_center,
        "vignette must preserve center ({vig_center}) and darken corners ({vig_corner})"
    );
    let vig_trans = run_one(&mut registry, "vignette", &tex_cyan, None, None, &vig_p);
    assert_eq!(
        vig_trans[3], 0,
        "vignette must keep transparent corner alpha=0"
    );

    // 14. beam: _timeIsSeconds=true produces distinct visible beams at t=0.5s vs t=1.5s.
    let beam_p = |t_sec: f32| {
        EffectParams::new([w as f32, h as f32], t_sec, t_sec * 30.0)
            .with_param("length", EffectParamValue::Float(25.0))
            .with_param("time", EffectParamValue::Float(t_sec))
            .with_param("_timeIsSeconds", EffectParamValue::Bool(true))
            .with_param("composite", EffectParamValue::Int(0))
    };
    let b05 = run_one(&mut registry, "beam", &tex_grad, None, None, &beam_p(0.5));
    let b15 = run_one(&mut registry, "beam", &tex_grad, None, None, &beam_p(1.5));
    let b05_lit = b05.as_chunks::<4>().0.iter().filter(|p| p[3] > 30).count();
    let b15_lit = b15.as_chunks::<4>().0.iter().filter(|p| p[3] > 30).count();
    assert!(
        b05_lit > 40 && b15_lit > 40 && b05 != b15,
        "beam with expr=time must render distinct full beams (b05={b05_lit}, b15={b15_lit})"
    );
}
