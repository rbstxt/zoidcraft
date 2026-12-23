use super::*;

const EXPECTED_44_STANDARD_IDS: [&str; 44] = [
    "anamorphicflare",
    "bloom",
    "boxblur",
    "brightnesscontrast",
    "chromakey",
    "colorcorrection",
    "colorgrading",
    "colorize",
    "coloroverlay",
    "crop",
    "cubelut",
    "directionalblur",
    "displacementmap",
    "duplicate",
    "edgedetection",
    "exposure",
    "fisheye",
    "flip",
    "fxaa",
    "gaussianblur",
    "glitch",
    "gradientoverlay",
    "grayscale",
    "hueshift",
    "lumakey",
    "mask",
    "mirror",
    "negative",
    "overlay",
    "pixelated",
    "pixelsort",
    "posterize",
    "pulse",
    "radialblur",
    "rgbshift",
    "scanlines",
    "shake",
    "sharpen",
    "shutter",
    "static",
    "swirl",
    "technicolor",
    "transform",
    "wavy",
];

const EXPECTED_12_PLUGIN_IDS: [&str; 12] = [
    "colorcurves",
    "radialblurspin",
    "dropshadow",
    "vhs",
    "jpegdamage",
    "datamosh",
    "tracery",
    "ascii",
    "magiclooks",
    "sglow",
    "smartmotionblur",
    "echo",
];

#[test]
fn effect_uniforms_layout_matches_wgsl_byte_for_byte() {
    assert_eq!(size_of::<EffectUniforms>(), 256);
    assert_eq!(size_of::<EffectUniforms>() % 16, 0);
    assert!(align_of::<EffectUniforms>() <= 16);

    assert_eq!(offset_of!(EffectUniforms, resolution), 0);
    assert_eq!(offset_of!(EffectUniforms, time), 8);
    assert_eq!(offset_of!(EffectUniforms, frame), 12);
    assert_eq!(offset_of!(EffectUniforms, mode), 16);
    assert_eq!(offset_of!(EffectUniforms, flags), 20);
    assert_eq!(offset_of!(EffectUniforms, pass), 24);
    assert_eq!(offset_of!(EffectUniforms, extra), 28);
    assert_eq!(offset_of!(EffectUniforms, p0), 32);
    assert_eq!(offset_of!(EffectUniforms, p1), 48);
    assert_eq!(offset_of!(EffectUniforms, p2), 64);
    assert_eq!(offset_of!(EffectUniforms, p3), 80);
    assert_eq!(offset_of!(EffectUniforms, p4), 96);
    assert_eq!(offset_of!(EffectUniforms, p5), 112);
    assert_eq!(offset_of!(EffectUniforms, p6), 128);
    assert_eq!(offset_of!(EffectUniforms, p7), 144);
    assert_eq!(offset_of!(EffectUniforms, c0), 160);
    assert_eq!(offset_of!(EffectUniforms, c1), 176);
    assert_eq!(offset_of!(EffectUniforms, c2), 192);
    assert_eq!(offset_of!(EffectUniforms, c3), 208);
    assert_eq!(offset_of!(EffectUniforms, m0), 224);
    assert_eq!(offset_of!(EffectUniforms, m1), 240);
}

#[test]
fn all_44_standard_and_12_plugin_effect_ids_present_and_unique() {
    assert_eq!(STANDARD_EFFECT_SHADERS.len(), 44);
    assert_eq!(PLUGIN_EFFECT_SHADERS.len(), 12);

    let std_set: BTreeSet<&str> = STANDARD_EFFECT_SHADERS.iter().map(|(id, _)| *id).collect();
    let expected_std: BTreeSet<&str> = EXPECTED_44_STANDARD_IDS.into_iter().collect();
    assert_eq!(std_set, expected_std);

    let plugin_set: BTreeSet<&str> = PLUGIN_EFFECT_SHADERS.iter().map(|(id, _)| *id).collect();
    let expected_plugin: BTreeSet<&str> = EXPECTED_12_PLUGIN_IDS.into_iter().collect();
    assert_eq!(plugin_set, expected_plugin);

    // Disjoint sets
    assert!(std_set.is_disjoint(&plugin_set));

    // Structural sanity check on every assembled WGSL shader
    for &(id, body) in STANDARD_EFFECT_SHADERS
        .iter()
        .chain(PLUGIN_EFFECT_SHADERS.iter())
    {
        let full = build_effect_wgsl(body);
        assert!(full.contains("fn vs_main("), "{id}: missing vs_main");
        assert!(full.contains("fn fs_main("), "{id}: missing fs_main");
        assert!(!body.contains("discard;"), "{id}: must never use discard");
    }
}

#[test]
fn neutral_auto_bypass_rules_match_spec_04() {
    let base = EffectParams::new([1920.0, 1080.0], 1.5, 45.0);

    // Global enabled == false bypasses every effect
    let disabled = base
        .clone()
        .with_param("enabled", EffectParamValue::Bool(false));
    for &(id, _) in &STANDARD_EFFECT_SHADERS {
        assert!(
            should_bypass(id, &disabled),
            "{id} should bypass when disabled"
        );
    }

    // delta == 0
    for id in ["boxblur", "directionalblur", "gaussianblur"] {
        assert!(!should_bypass(id, &base));
        let zero = base
            .clone()
            .with_param("delta", EffectParamValue::Float(0.0));
        assert!(should_bypass(id, &zero), "{id} must bypass at delta == 0");
    }

    // amount == 0
    for id in [
        "colorize",
        "edgedetection",
        "fisheye",
        "glitch",
        "hueshift",
        "rgbshift",
        "static",
        "wavy",
    ] {
        assert!(
            !should_bypass(id, &base),
            "{id} should be active at default"
        );
        let zero = base
            .clone()
            .with_param("amount", EffectParamValue::Float(0.0));
        assert!(should_bypass(id, &zero), "{id} must bypass at amount == 0");
    }

    // saturation == 1
    assert!(should_bypass("grayscale", &base));
    let desat = base
        .clone()
        .with_param("saturation", EffectParamValue::Float(0.5));
    assert!(!should_bypass("grayscale", &desat));

    // size == (1, 1)
    assert!(!should_bypass("pixelated", &base));
    let unit_px = base
        .clone()
        .with_param("size", EffectParamValue::Vec2([1.0, 1.0]));
    assert!(should_bypass("pixelated", &unit_px));

    // opacity == 0
    for id in ["scanlines", "shutter"] {
        assert!(!should_bypass(id, &base));
        let zero = base
            .clone()
            .with_param("opacity", EffectParamValue::Float(0.0));
        assert!(should_bypass(id, &zero));
    }

    // angle == 0
    assert!(!should_bypass("swirl", &base));
    let zero_ang = base
        .clone()
        .with_param("angle", EffectParamValue::Float(0.0));
    assert!(should_bypass("swirl", &zero_ang));

    // time % 1 == 0
    assert!(should_bypass("pulse", &base)); // default time == 0.0
    let int_t = base
        .clone()
        .with_param("time", EffectParamValue::Float(3.0));
    assert!(should_bypass("pulse", &int_t));
    let frac_t = base
        .clone()
        .with_param("time", EffectParamValue::Float(1.25));
    assert!(!should_bypass("pulse", &frac_t));

    // lut == null
    assert!(should_bypass("cubelut", &base));
    let with_lut = base.clone().with_param(
        "lut",
        EffectParamValue::Lut1D(vec![[0, 0, 0, 255], [255, 255, 255, 255]]),
    );
    assert!(!should_bypass("cubelut", &with_lut));
}

#[test]
fn transform_identity_homography_maps_ndc_to_ndc() {
    for cam_type in [0, 1] {
        let params = EffectParams::new([1920.0, 1080.0], 0.0, 0.0)
            .with_param("cameraType", EffectParamValue::Int(cam_type));
        let u = pack_effect_uniforms("transform", &params, false, false);
        assert_eq!(u.flags, 1);
        let ndc = [0.25_f32, -0.5, 1.0];
        let qx = u.p0[0] * ndc[0] + u.p0[1] * ndc[1] + u.p0[2] * ndc[2];
        let qy = u.p1[0] * ndc[0] + u.p1[1] * ndc[1] + u.p1[2] * ndc[2];
        let qw = u.p2[0] * ndc[0] + u.p2[1] * ndc[1] + u.p2[2] * ndc[2];
        assert!(qw > 0.0);
        assert!((qx / qw - ndc[0]).abs() < 1e-5);
        assert!((qy / qw - ndc[1]).abs() < 1e-5);
    }
}

#[test]
fn ascii_uniforms_use_zoidium_choice_indices_and_band_glyphs() {
    let base = EffectParams::new([320.0, 180.0], 0.0, 0.0);
    for (label, expected) in [
        ("blocks", 1.0),
        ("detailed", 2.0),
        ("minimal", 3.0),
        ("custom", 4.0),
    ] {
        let params = base
            .clone()
            .with_param("charset", EffectParamValue::String(label.to_owned()));
        let u = pack_effect_uniforms("ascii", &params, false, false);
        assert_eq!(u.p1[0], expected, "string charset {label}");
    }

    let numeric_custom = base.clone().with_param("charset", EffectParamValue::Int(4));
    assert_eq!(
        pack_effect_uniforms("ascii", &numeric_custom, false, false).p1[0],
        4.0,
        "numeric charset 4 must remain custom"
    );
    let legacy_custom = base.clone().with_param("charset", EffectParamValue::Int(5));
    assert_eq!(
        pack_effect_uniforms("ascii", &legacy_custom, false, false).p1[0],
        4.0,
        "legacy numeric charset 5 remaps to canonical custom"
    );

    let standard = base
        .clone()
        .with_param("charset", EffectParamValue::Int(0))
        .with_param("blackFill", EffectParamValue::String("B".to_owned()))
        .with_param("charSize", EffectParamValue::Float(18.0));
    let u = pack_effect_uniforms("ascii", &standard, false, false);
    assert_eq!(u.extra, 18);
    assert_ne!(
        u.p6[2], 0.0,
        "black fill glyph must be packed for standard charset"
    );

    let font = base.clone().with_param(
        "fontFamily",
        EffectParamValue::String("source code pro".to_owned()),
    );
    assert_eq!(
        pack_effect_uniforms("ascii", &font, false, false).p1[1],
        3.0
    );
}

#[test]
fn tracery_overlay_points_use_percent_positions_labels_and_per_point_offsets() {
    let params = EffectParams::new([1920.0, 1080.0], 0.0, 0.0)
        .with_param("point1X", EffectParamValue::Float(25.0))
        .with_param("point1Y", EffectParamValue::Float(50.0))
        .with_param("point1Size", EffectParamValue::Float(120.0))
        .with_param("point1LabelDX", EffectParamValue::Float(150.0))
        .with_param("point1LabelDY", EffectParamValue::Float(-70.0))
        .with_param("labelMode", EffectParamValue::Int(4))
        .with_param("point1Label", EffectParamValue::String("Hero".to_owned()));
    let points = collect_manual_tracery_points(&params, 1920, 1080);
    assert_eq!(points.len(), 1);
    let point = &points[0];
    assert_eq!(point.cx, 480.0);
    assert_eq!(point.cy, 540.0);
    assert_eq!(point.bw, 180.0);
    assert_eq!(point.bh, 120.0);
    assert_eq!(point.lx, 630.0);
    assert_eq!(point.ly, 470.0);
    assert_eq!(point.label, "Hero");

    assert_eq!(
        tracery_label_text(0, 0, "", 630.0, 470.0, 180.0, 120.0, 1920.0, 1080.0),
        "X: -330  Y: 70"
    );
    assert_eq!(
        tracery_label_text(1, 0, "", 0.0, 0.0, 180.0, 120.0, 1920.0, 1080.0),
        "180 x 120"
    );
    assert_eq!(
        tracery_label_text(2, 0, "", 0.0, 0.0, 180.0, 120.0, 1920.0, 1080.0),
        "21600 px"
    );
}

#[test]
fn tracery_overlay_data_packs_independent_colors_styles_and_label_glyphs() {
    let params = EffectParams::new([1920.0, 1080.0], 0.0, 0.0)
        .with_param("boxFillColor", EffectParamValue::Vec3([0.1, 0.2, 0.3]))
        .with_param("gridColor", EffectParamValue::Vec3([0.4, 0.5, 0.6]))
        .with_param("arrowColor", EffectParamValue::Vec3([0.7, 0.8, 0.9]))
        .with_param("labelColor", EffectParamValue::Vec3([0.9, 0.8, 0.7]));
    let points = vec![TraceryOverlayPoint {
        cx: 100.0,
        cy: 200.0,
        bw: 150.0,
        bh: 100.0,
        lx: 250.0,
        ly: 130.0,
        size: 120.0,
        label: "P1".to_owned(),
    }];
    let mut pixels = vec![0u16; TRACERY_DATA_WIDTH * TRACERY_DATA_HEIGHT * 4];
    pack_tracery_overlay_data(&params, &points, &mut pixels);
    let at = |x: usize, y: usize, c: usize| (y * TRACERY_DATA_WIDTH + x) * 4 + c;
    assert_eq!(pixels[at(0, 1, 0)], crate::context::f32_to_f16_bits(100.0));
    assert_eq!(pixels[at(1, 1, 0)], crate::context::f32_to_f16_bits(250.0));
    assert_eq!(pixels[at(1, 1, 1)], crate::context::f32_to_f16_bits(130.0));
    assert_eq!(pixels[at(8, 0, 1)], crate::context::f32_to_f16_bits(0.2));
    assert_eq!(pixels[at(12, 0, 1)], crate::context::f32_to_f16_bits(0.5));
    assert_eq!(pixels[at(4, 0, 2)], crate::context::f32_to_f16_bits(0.9));
    assert_eq!(pixels[at(14, 0, 0)], crate::context::f32_to_f16_bits(0.9));
    // 'P' occupies character texels x=3/4 and has lit bits in the first glyph row.
    assert_ne!(pixels[at(3, 1, 0)], 0);
}

#[test]
fn datamosh_sample_plan_matches_zoidium_spacing_and_look_rules() {
    // Frame 42 in a 30-frame segment is age 12: four samples at -3, -6, -9, -12.
    assert_eq!(datamosh_sample_plan(42.0, 30.0, 4, 0.0, 1.0, true), (4, 3));
    // Fifteen requested samples are enough to reach the segment start every frame.
    assert_eq!(
        datamosh_sample_plan(42.0, 30.0, 15, 0.0, 1.0, true),
        (12, 1)
    );
    // Analytic donor looks request one anchor sample and no motion accumulation chain.
    assert_eq!(datamosh_sample_plan(42.0, 30.0, 6, 3.0, 1.0, true), (1, 12));
    assert_eq!(datamosh_sample_plan(30.0, 30.0, 6, 0.0, 1.0, true), (0, 1));
    assert_eq!(datamosh_sample_plan(42.0, 30.0, 6, 0.0, 0.0, true), (0, 1));
}

#[test]
fn smart_motion_blur_lite_quality_drives_analysis_resolution() {
    assert_eq!(smart_motion_blur_analysis_size(1920, 1080, 0), (1920, 1080));
    assert_eq!(smart_motion_blur_analysis_size(1920, 1080, 1), (240, 135));
    assert_eq!(smart_motion_blur_analysis_size(1920, 1080, 2), (120, 67));
    assert_eq!(smart_motion_blur_analysis_size(1920, 1080, 3), (60, 33));

    let params = EffectParams::new([1920.0, 1080.0], 0.0, 0.0)
        .with_param("quality", EffectParamValue::String("1/4".to_owned()));
    let u = pack_effect_uniforms("smart-motion-blur-lite", &params, true, true);
    assert_eq!(u.p1[2], 2.0);
    assert_eq!(u.p1[3], 16.0);
}

#[test]
fn tracery_uniforms_use_shared_line_type_and_connection_shape_controls() {
    let params = EffectParams::new([320.0, 180.0], 0.0, 0.0)
        .with_param(
            "lineType",
            EffectParamValue::String("smooth bend".to_owned()),
        )
        .with_param("splineContinuity", EffectParamValue::Float(0.5))
        .with_param("splineBias", EffectParamValue::Float(-0.5))
        .with_param("lineCorner", EffectParamValue::Float(0.25));
    let u = pack_effect_uniforms("tracery", &params, false, false);
    assert_eq!(u.p5[3], 2.0, "canonical smooth bend index");
    assert_eq!(u.mode & 0xff, 191, "quantized positive continuity");
    assert_eq!((u.mode >> 8) & 0xff, 64, "quantized negative bias");
    assert_eq!((u.mode >> 16) & 0xff, 64, "quantized step corner");

    let step = EffectParams::new([320.0, 180.0], 0.0, 0.0)
        .with_param("lineType", EffectParamValue::String("step bend".to_owned()));
    assert_eq!(
        pack_effect_uniforms("tracery", &step, false, false).p5[3],
        3.0,
        "canonical step bend index"
    );
    let body = lookup_effect_shader("tracery").expect("tracery shader").1;
    assert!(body.contains("Smooth bend: quadratic through a tension-offset midpoint"));
    assert!(body.contains("Step bend: horizontal to the selected corner fraction"));
    assert!(body.contains("Spline: Kochanek-Bartels through duplicated endpoints"));
}

#[test]
fn blend_mode_parser_handles_all_43_cm3_modes() {
    let names = [
        ("BLEND_SRC_OVER", 0),
        ("BLEND_MULTIPLY", 1),
        ("BLEND_SCREEN", 2),
        ("BLEND_OVERLAY", 3),
        ("BLEND_DARKEN", 4),
        ("BLEND_LIGHTEN", 5),
        ("BLEND_COLOR_DODGE", 6),
        ("BLEND_COLOR_BURN", 7),
        ("BLEND_HARD_LIGHT", 8),
        ("BLEND_SOFT_LIGHT", 9),
        ("BLEND_DIFFERENCE", 10),
        ("BLEND_EXCLUSION", 11),
        ("BLEND_HUE", 12),
        ("BLEND_SATURATION", 13),
        ("BLEND_COLOR", 14),
        ("BLEND_LUMINOSITY", 15),
        ("BLEND_ADD", 16),
        ("BLEND_SUBTRACT", 17),
        ("BLEND_LINEARDODGE", 18),
        ("BLEND_LINEARBURN", 19),
        ("BLEND_VIVIDLIGHT", 20),
        ("BLEND_LINEARLIGHT", 21),
        ("BLEND_PINLIGHT", 22),
        ("BLEND_HARDMIX", 23),
        ("BLEND_INVERT", 24),
        ("BLEND_INVERT_RGB", 25),
        ("BLEND_PLUS_DARKER", 26),
        ("BLEND_CONTRAST", 27),
        ("BLEND_INVERT_OVG", 28),
        ("BLEND_RED", 29),
        ("BLEND_GREEN", 30),
        ("BLEND_BLUE", 31),
        ("BLEND_ZERO", 32),
        ("BLEND_SRC", 33),
        ("BLEND_DST", 34),
        ("BLEND_DST_OVER", 35),
        ("BLEND_SRC_IN", 36),
        ("BLEND_DST_IN", 37),
        ("BLEND_SRC_OUT", 38),
        ("BLEND_DST_OUT", 39),
        ("BLEND_SRC_ATOP", 40),
        ("BLEND_DST_ATOP", 41),
        ("BLEND_XOR", 42),
    ];
    assert_eq!(names.len(), 43);
    for (name, expected) in names {
        let val = EffectParamValue::String(name.to_owned());
        assert_eq!(parse_blend_mode(Some(&val)), expected, "failed for {name}");
    }
}

#[test]
fn canonical_plugin_aliases_resolve_to_shaders() {
    assert_eq!(
        lookup_effect_shader("looks").map(|(id, _)| id),
        Some("magiclooks")
    );
    assert_eq!(
        lookup_effect_shader("sglow-hq-v2-preview").map(|(id, _)| id),
        Some("sglow")
    );
    assert_eq!(
        lookup_effect_shader("smart-motion-blur-lite").map(|(id, _)| id),
        Some("smartmotionblur")
    );
    assert_eq!(
        lookup_effect_shader("echo-legacy").map(|(id, _)| id),
        Some("echo")
    );
    // radialblurspin must NOT bypass at density == 0
    let rbs_zero = EffectParams::new([64.0, 64.0], 0.0, 0.0)
        .with_param("density", EffectParamValue::Float(0.0));
    assert!(!should_bypass("radialblurspin", &rbs_zero));
}
