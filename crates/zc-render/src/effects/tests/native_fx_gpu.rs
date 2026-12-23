use super::*;

#[test]
fn wave2a_all_16_native_fx_upgraded_plugins_and_cm3_fixes_gpu() {
    // 1. Structural & uniqueness check for all 16 native FX + 3 helper shaders
    assert_eq!(NATIVE_FX_EFFECT_SHADERS.len(), 16);
    assert_eq!(HELPER_EFFECT_SHADERS.len(), 3);
    let std_set: BTreeSet<&str> = STANDARD_EFFECT_SHADERS.iter().map(|(id, _)| *id).collect();
    let plg_set: BTreeSet<&str> = PLUGIN_EFFECT_SHADERS.iter().map(|(id, _)| *id).collect();
    let nfx_set: BTreeSet<&str> = NATIVE_FX_EFFECT_SHADERS.iter().map(|(id, _)| *id).collect();
    let hlp_set: BTreeSet<&str> = HELPER_EFFECT_SHADERS.iter().map(|(id, _)| *id).collect();
    assert_eq!(nfx_set.len(), 16);
    assert!(nfx_set.is_disjoint(&std_set));
    assert!(nfx_set.is_disjoint(&plg_set));
    assert!(hlp_set.is_disjoint(&nfx_set));
    for &(id, body) in NATIVE_FX_EFFECT_SHADERS
        .iter()
        .chain(HELPER_EFFECT_SHADERS.iter())
    {
        assert!(!body.contains("discard;"), "{id}: must never use discard");
        assert!(lookup_effect_shader(id).is_some(), "{id}: missing lookup");
    }
    assert!(!SHADER_POLLY_MESH_WGSL.contains("discard;"));

    // 2. Verify 3 CM3 fixes (CPU checks)
    // 2a. bloom amount == 0 bypass
    let bloom_zero = EffectParams::new([32.0, 32.0], 0.0, 0.0)
        .with_param("amount", EffectParamValue::Float(0.0));
    assert!(should_bypass("bloom", &bloom_zero));
    let bloom_active = EffectParams::new([32.0, 32.0], 0.0, 0.0)
        .with_param("amount", EffectParamValue::Float(1.0));
    assert!(!should_bypass("bloom", &bloom_active));

    // 2b. shake exact zoom without arbitrary d * 0.85 clamp
    let shake_p = EffectParams::new([100.0, 100.0], 0.0, 0.0)
        .with_param("amplitude", EffectParamValue::Float(0.0))
        .with_param("zoom", EffectParamValue::Float(95.0));
    let u_shake = pack_effect_uniforms("shake", &shake_p, false, false);
    assert_eq!(u_shake.flags, 1);
    // At zoom=95, d=100, o_cam.z = -100 - (-95) = -5 (old clamp 85 gave -15).
    assert!(
        (u_shake.p4[2] - (-5.0)).abs() < 1e-3,
        "shake must not clamp zoom to d*0.85, got o_cam.z = {}",
        u_shake.p4[2]
    );

    // 2c. transform wrap mapping: 0=tile -> mode 1u, 1=reflect -> mode 2u
    let tf_tile =
        EffectParams::new([64.0, 64.0], 0.0, 0.0).with_param("wrap", EffectParamValue::Int(0));
    let tf_ref =
        EffectParams::new([64.0, 64.0], 0.0, 0.0).with_param("wrap", EffectParamValue::Int(1));
    assert_eq!(
        pack_effect_uniforms("transform", &tf_tile, false, false).mode,
        1
    );
    assert_eq!(
        pack_effect_uniforms("transform", &tf_ref, false, false).mode,
        2
    );

    // 3. Headless GPU compilation + rendering of ALL 16 native FX + upgraded plugins + Wave 2D helpers
    let ctx = match crate::GpuContext::new_headless() {
        Ok(ctx) => ctx,
        Err(crate::RenderError::NoAdapter(_)) if !crate::require_gpu_in_tests() => return,
        Err(err) => panic!("failed to init GpuContext: {err}"),
    };
    let mut registry =
        EffectRegistry::new(&ctx.device, &ctx.queue, wgpu::TextureFormat::Rgba8Unorm);

    // Compile every native FX + helper shader in Naga/wgpu
    for &(id, _) in NATIVE_FX_EFFECT_SHADERS
        .iter()
        .chain(HELPER_EFFECT_SHADERS.iter())
    {
        registry
            .ensure_pipeline(&ctx.device, id, false)
            .unwrap_or_else(|e| panic!("failed to compile WGSL `{id}`: {e}"));
    }

    // Build colorful 32x32 test textures (A = gradient/green block, B = shifted pattern, M = luma ramp)
    let (w, h) = (32u32, 32u32);
    let mut px_a = vec![0u8; (w * h * 4) as usize];
    let mut px_b = vec![0u8; (w * h * 4) as usize];
    let mut px_m = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let green_zone = x < w / 2;
            px_a[i] = if green_zone {
                20
            } else {
                (x * 8).min(255) as u8
            };
            px_a[i + 1] = if green_zone {
                230
            } else {
                (y * 8).min(255) as u8
            };
            px_a[i + 2] = if green_zone { 20 } else { 180 };
            px_a[i + 3] = 255;

            px_b[i] = ((x + 6) % w * 8).min(255) as u8;
            px_b[i + 1] = ((y + 4) % h * 8).min(255) as u8;
            px_b[i + 2] = 90;
            px_b[i + 3] = 255;

            let ramp = (x * 255 / (w - 1)) as u8;
            px_m[i] = ramp;
            px_m[i + 1] = ramp;
            px_m[i + 2] = ramp;
            px_m[i + 3] = 255;
        }
    }
    let tex_a = ctx.create_rgba8_texture("w2a-a", w, h, &px_a).expect("a");
    let tex_b = ctx.create_rgba8_texture("w2a-b", w, h, &px_b).expect("b");
    let tex_m = ctx.create_rgba8_texture("w2a-m", w, h, &px_m).expect("m");
    let dst = crate::RenderTarget::new(&ctx, w, h, wgpu::TextureFormat::Rgba8Unorm, Some("dst"))
        .expect("dst");

    let run_fx = |reg: &mut EffectRegistry,
                  id: &str,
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
                    input: &tex_a.view,
                    output: &dst.view,
                    aux,
                    aux2,
                },
            )
            .unwrap_or_else(|e| panic!("effect `{id}` failed: {e}"));
        assert!(ran, "effect `{id}` unexpectedly bypassed");
        ctx.queue.submit(std::iter::once(enc.finish()));
        let mut out = Vec::new();
        crate::readback_rgba8(&ctx, &dst, &mut out).expect("readback");
        assert_eq!(out.len(), (w * h * 4) as usize, "{id}: bad readback len");
        out
    };

    let base_p = EffectParams::new([w as f32, h as f32], 1.25, 37.0);

    // Execute EVERY ONE of the 16 nativeEffects and assert valid functional output
    for (id, aux, aux2, p) in [
        (
            "timedisplacement",
            Some(&tex_b.view),
            Some(&tex_m.view),
            base_p.clone(),
        ),
        ("ccwidetime", Some(&tex_b.view), None, base_p.clone()),
        (
            "timedifference",
            Some(&tex_b.view),
            None,
            base_p
                .clone()
                .with_param("absoluteDifference", EffectParamValue::Bool(true)),
        ),
        (
            "colordiffkey",
            None,
            None,
            base_p
                .clone()
                .with_param("keyColor", EffectParamValue::Vec3([0.0, 1.0, 0.0])),
        ),
        (
            "advspill",
            None,
            None,
            base_p
                .clone()
                .with_param("keyColor", EffectParamValue::Vec3([0.0, 1.0, 0.0])),
        ),
        (
            "keycleaner",
            None,
            None,
            base_p
                .clone()
                .with_param("reduceChatter", EffectParamValue::Bool(true)),
        ),
        (
            "linearcolorkey",
            None,
            None,
            base_p
                .clone()
                .with_param("keyColor", EffectParamValue::Vec3([0.0, 1.0, 0.0])),
        ),
        (
            "radiowaves",
            None,
            None,
            base_p
                .clone()
                .with_param("polygonSides", EffectParamValue::Int(5))
                .with_param("star", EffectParamValue::Bool(true)),
        ),
        ("beam", None, None, base_p.clone()),
        (
            "numbers",
            None,
            None,
            base_p
                .clone()
                .with_param("value", EffectParamValue::Float(42.5))
                .with_param("decimalPlaces", EffectParamValue::Int(1))
                .with_param("size", EffectParamValue::Float(14.0)),
        ),
        (
            "timecode",
            None,
            None,
            base_p
                .clone()
                .with_param("size", EffectParamValue::Float(12.0))
                .with_param("showBox", EffectParamValue::Bool(true)),
        ),
        ("ccpageturn", None, None, base_p.clone()),
        ("cardwipe", None, None, base_p.clone()),
        (
            "ccpixelpolly",
            None,
            None,
            base_p
                .clone()
                .with_param("time", EffectParamValue::Float(0.6))
                .with_param("gridSpacing", EffectParamValue::Float(8.0)),
        ),
        ("radialshadow", None, None, base_p.clone()),
        (
            "layerinputdisplacement",
            Some(&tex_m.view),
            None,
            base_p
                .clone()
                .with_param("amount", EffectParamValue::Float(0.15)),
        ),
    ] {
        let out = run_fx(&mut registry, id, aux, aux2, &p);
        assert!(
            out.iter().any(|&b| b > 0),
            "native FX `{id}` rendered all-zero output"
        );
    }

    // Verify `colordiffkey` keyed out the pure green left half (x=2, y=16 -> lower alpha than right half)
    let cdk_out = run_fx(
        &mut registry,
        "colordiffkey",
        None,
        None,
        &base_p
            .clone()
            .with_param("keyColor", EffectParamValue::Vec3([0.0, 1.0, 0.0])),
    );
    let left_a = cdk_out[((16 * w + 2) * 4 + 3) as usize];
    let right_a = cdk_out[((16 * w + 24) * 4 + 3) as usize];
    assert!(
        left_a < right_a,
        "colordiffkey must key green left half ({left_a}) more than right half ({right_a})"
    );

    // Verify Magic Looks full 29-tool chain execution via `looksInstances` JSON!
    let all_29_tools = serde_json::json!([
        {"toolId": "color-contrast", "ccPivot": 0.18, "ccExposure": 0.05},
        {"toolId": "hsl-colors", "hslRedSat": 0.1, "hslBlueLight": 0.05},
        {"toolId": "color-ranges", "crStrength": 0.3},
        {"toolId": "crush", "crGamma": 1.05},
        {"toolId": "contrast", "ctContrast": 0.1, "ctPivot": 0.5},
        {"toolId": "color-reversal", "rvStrength": 0.0},
        {"toolId": "three-strip", "tsStrength": 0.2},
        {"toolId": "lift-gamma-gain", "lggStrength": 0.25},
        {"toolId": "ranged-saturation", "rsSatMidtone": 1.1},
        {"toolId": "warm-cool", "wcWarmCool": 0.15, "wcTint": -0.05},
        {"toolId": "four-way", "fwStrength": 0.2},
        {"toolId": "mojo", "mjMojo": 0.2},
        {"toolId": "auto-shoulder", "asStrength": 0.15},
        {"toolId": "curves", "curvCurvesJson": "{\"master\":[[0,0],[0.5,0.55],[1,1]]}"},
        {"toolId": "s-curve", "scvScurveJson": "[[0,0],[0.25,0.22],[0.75,0.78],[1,1]]"},
        {"toolId": "lut", "lutMode": 1, "lutStrength": 0.25},
        {"toolId": "lightflex", "lfBoost": 0.3},
        {"toolId": "deflare", "dfStrength": 0.2},
        {"toolId": "vignette", "vgStrength": 0.25, "vgRadius": 0.8},
        {"toolId": "haze-flare", "hfSpillage": 0.1},
        {"toolId": "pop", "popPop": 0.2},
        {"toolId": "diffusion", "diffSize": 0.4, "diffGlow": 0.35},
        {"toolId": "star-filter", "sfSize": 0.3, "sfBoost": 0.4, "sfThreshold": 0.5},
        {"toolId": "anamorphic-flare", "afSize": 0.3, "afBoost": 0.4, "afThreshold": 0.5},
        {"toolId": "lens-distortion", "ldDistortion": 0.05, "ldFlatness": 1.0},
        {"toolId": "shutter-streak", "ssSize": 0.2, "ssBoost": 0.2, "ssFalloff": 0.5},
        {"toolId": "edge-softness", "esBlurSize": 0.01, "esRadius": 0.6},
        {"toolId": "chromatic-aberration", "caRedCyan": 0.2, "caBlueYellow": 0.2},
        {"toolId": "telecine-net", "tnSize": 0.05, "tnStrength": 0.15}
    ])
    .to_string();
    let ml_p = base_p
        .clone()
        .with_param("looksInstances", EffectParamValue::String(all_29_tools));
    let ml_out = run_fx(&mut registry, "looks", None, None, &ml_p);
    assert!(
        ml_out.iter().any(|&b| b > 0),
        "magiclooks 29-tool chain all-zero"
    );

    // Verify upgraded plugins: vhs (OSD + persistence), jpegdamage (DCT + errors), datamosh (anchor),
    // tracery (boxes/markers/lines/arrows/callouts), ascii (katakana + sine/noise),
    // smartmotionblur (quality 0/1/2), echo-legacy (modes 0..3), colorcurves (curves JSON + affectAlpha)
    let vhs_p = base_p
        .clone()
        .with_param("osd", EffectParamValue::Float(1.0))
        .with_param("tracking", EffectParamValue::Float(0.4))
        .with_param("persistence", EffectParamValue::Float(0.5));
    let _ = run_fx(&mut registry, "vhs", Some(&tex_b.view), None, &vhs_p);

    let jd_p = base_p
        .clone()
        .with_param("quality", EffectParamValue::Float(0.15))
        .with_param("errRate", EffectParamValue::Float(2.0))
        .with_param("highFreq", EffectParamValue::Float(0.5));
    let _ = run_fx(&mut registry, "jpegdamage", None, None, &jd_p);

    let dm_p = base_p
        .clone()
        .with_param("algorithm", EffectParamValue::Float(0.0))
        .with_param("blockSize", EffectParamValue::Float(8.0));
    let _ = run_fx(&mut registry, "datamosh", Some(&tex_b.view), None, &dm_p);

    let tr_p = base_p
        .clone()
        .with_param("point1Enable", EffectParamValue::Bool(true))
        .with_param("point2Enable", EffectParamValue::Bool(true))
        .with_param("arrowEnable", EffectParamValue::Bool(true))
        .with_param("labelsEnable", EffectParamValue::Bool(true))
        .with_param("dashEnable", EffectParamValue::Bool(true))
        .with_param("gridEnable", EffectParamValue::Bool(true));
    let _ = run_fx(&mut registry, "tracery", None, None, &tr_p);

    let ascii_p = base_p
        .clone()
        .with_param("charset", EffectParamValue::Int(4))
        .with_param("colorMode", EffectParamValue::Int(2))
        .with_param("sineEnable", EffectParamValue::Bool(true))
        .with_param("noiseEnable", EffectParamValue::Bool(true))
        .with_param("glitchEnable", EffectParamValue::Bool(true));
    let _ = run_fx(&mut registry, "ascii", None, None, &ascii_p);

    for q in [0, 1, 2] {
        let smb_p = base_p
            .clone()
            .with_param("quality", EffectParamValue::Int(q))
            .with_param("shutterAngle", EffectParamValue::Float(270.0));
        let _ = run_fx(
            &mut registry,
            "smart-motion-blur-lite",
            Some(&tex_b.view),
            Some(&tex_m.view),
            &smb_p,
        );
    }

    for m in 0..=3 {
        let echo_leg = base_p
            .clone()
            .with_param("mode", EffectParamValue::Int(m))
            .with_param("strength", EffectParamValue::Float(0.8))
            .with_param("threshold", EffectParamValue::Float(0.1))
            .with_param("wsum", EffectParamValue::Float(2.0))
            .with_param("finalize", EffectParamValue::Bool(true));
        let _ = run_fx(
            &mut registry,
            "echo-legacy",
            Some(&tex_b.view),
            None,
            &echo_leg,
        );
    }

    let cc_json_p = base_p
        .clone()
        .with_param(
            "curves",
            EffectParamValue::String(
                "{\"master\":[[0,0],[0.5,0.75],[1,1]],\"a\":[[0,0],[1,0.5]]}".to_owned(),
            ),
        )
        .with_param("affectAlpha", EffectParamValue::Bool(true));
    let cc_out = run_fx(&mut registry, "colorcurves", None, None, &cc_json_p);
    assert!(
        cc_out[3] < 160,
        "colorcurves affectAlpha with alpha curve [1->0.5] must halve alpha, got {}",
        cc_out[3]
    );

    // Verify Wave 2D helpers: run_frame_mix, run_shutter_accumulate, run_time_displacement_slice, run_wide_time_tap
    let mut enc = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    registry
        .run_frame_mix(
            &ctx.device,
            &mut enc,
            &tex_a.view,
            &tex_b.view,
            &dst.view,
            [w as f32, h as f32],
            0.5,
            0,
        )
        .expect("run_frame_mix");
    registry
        .run_shutter_accumulate(
            &ctx.device,
            &mut enc,
            &tex_a.view,
            &tex_b.view,
            &dst.view,
            [w as f32, h as f32],
            1.0,
            1.0,
            true,
            true,
            wgpu::TextureFormat::Rgba8Unorm,
        )
        .expect("run_shutter_accumulate");
    registry
        .run_time_displacement_slice(
            &ctx.device,
            &mut enc,
            &tex_a.view,
            &tex_b.view,
            Some(&tex_m.view),
            &dst.view,
            &base_p,
            1,
            4,
        )
        .expect("run_time_displacement_slice");
    registry
        .run_wide_time_tap(
            &ctx.device,
            &mut enc,
            &tex_a.view,
            &tex_b.view,
            &dst.view,
            &base_p,
            0.5,
            false,
            false,
        )
        .expect("run_wide_time_tap");
    ctx.queue.submit(std::iter::once(enc.finish()));

    // Verify bloom brightTexture luma gating runs cleanly on GPU
    let bloom_p = base_p
        .clone()
        .with_param("amount", EffectParamValue::Float(1.0))
        .with_param("blendThreshold", EffectParamValue::Float(0.4))
        .with_param("blendSoften", EffectParamValue::Float(0.25));
    let bloom_out = run_fx(&mut registry, "bloom", None, None, &bloom_p);
    assert!(bloom_out.iter().any(|&b| b > 0));
}
