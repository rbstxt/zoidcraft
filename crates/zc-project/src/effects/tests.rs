use super::*;

#[test]
fn ascii_choice_lists_use_zoidium_numeric_order() {
    assert_eq!(
        effect_option_items("ascii", "charset"),
        Some(ASCII_CHARSET_ITEMS.as_slice())
    );
    assert_eq!(
        effect_option_items("ascii", "fontFamily"),
        Some(ASCII_FONT_ITEMS.as_slice())
    );
    assert_eq!(ASCII_CHARSET_ITEMS[1], "blocks");
    assert_eq!(ASCII_CHARSET_ITEMS[2], "detailed");
    assert_eq!(ASCII_CHARSET_ITEMS[3], "minimal");
    assert_eq!(ASCII_CHARSET_ITEMS[4], "custom");
    assert_eq!(ASCII_FONT_ITEMS[3], "source code pro");
    assert_eq!(effect_option_index(&ASCII_CHARSET_ITEMS, "Custom", 0), 4);
    assert_eq!(
        effect_option_items("tracery", "lineType"),
        Some(TRACERY_LINE_TYPE_ITEMS.as_slice())
    );
    assert_eq!(TRACERY_LINE_TYPE_ITEMS[2], "smooth bend");
    assert_eq!(TRACERY_LINE_TYPE_ITEMS[3], "step bend");
    assert_eq!(
        effect_option_index(&TRACERY_LINE_TYPE_ITEMS, "PCB Traces", 0),
        1
    );
}

#[test]
fn all_44_standard_effects_instantiate_with_spec_defaults() {
    assert_eq!(STANDARD_EFFECT_IDS.len(), 44);
    assert_eq!(standard_effect_catalog().len(), 44);

    for &id in &STANDARD_EFFECT_IDS {
        let effect = create_standard_effect(id)
            .unwrap_or_else(|| panic!("missing standard effect factory for {id}"));
        assert_eq!(effect.enabled.value, PropertyValue::Option(1));
        assert_eq!(effect.kind, EffectKind::Standard(id.to_owned()));
        assert!(find_effect_descriptor(id).is_some());
    }

    // Spot-check key Spec 04 parameter defaults
    let bloom = create_standard_effect("bloom").expect("bloom");
    assert_eq!(bloom.params["strength"].value, PropertyValue::Number(0.75));
    assert_eq!(
        bloom.params["blendSoften"].value,
        PropertyValue::Number(0.5)
    );

    let glitch = create_standard_effect("glitch").expect("glitch");
    assert_eq!(glitch.params["time"].expression.as_deref(), Some("time"));
    assert!(glitch.params["time"].animated);

    let scanlines = create_standard_effect("scanlines").expect("scanlines");
    let angle = scanlines.params["angle"].value.as_f64().expect("angle");
    assert!((angle - FRAC_PI_2).abs() < 1e-12);

    let pixelated = create_standard_effect("pixelated").expect("pixelated");
    assert_eq!(
        pixelated.params["size"].value,
        PropertyValue::Vec2([16.0, 9.0])
    );

    let chromakey = create_standard_effect("chromakey").expect("chromakey");
    assert_eq!(
        chromakey.params["weights"].value,
        PropertyValue::Vec3([4.0, 1.0, 2.0])
    );
}

#[test]
fn all_36_zoidium_plugin_effects_instantiate() {
    assert_eq!(ZOIDIUM_PLUGIN_EFFECT_IDS.len(), 36);
    assert_eq!(zoidium_effect_catalog().len(), 36);
    for &id in &ZOIDIUM_PLUGIN_EFFECT_IDS {
        let effect = create_zoidium_effect(id)
            .unwrap_or_else(|| panic!("missing zoidium effect factory for {id}"));
        assert!(matches!(effect.kind, EffectKind::Plugin { .. }));
        assert_eq!(effect.enabled.value, PropertyValue::Option(1));
        assert!(
            find_effect_descriptor(id).is_some(),
            "missing descriptor for {id}"
        );
    }

    // Verify all 35 Zoidium manifest nativeEffects resolve (including legacy/manifest aliases)
    let manifest_native_ids = [
        "layerinput",
        "layerinputdisplacement",
        "looks",
        "radialblurspin",
        "colorcurves",
        "echo",
        "dropshadow",
        "timeoffset",
        "timeremap",
        "posterizetime",
        "timedisplacement",
        "ccwidetime",
        "timedifference",
        "colordiffkey",
        "advspill",
        "keycleaner",
        "linearcolorkey",
        "radiowaves",
        "beam",
        "numbers",
        "timecode",
        "ccpageturn",
        "cardwipe",
        "ccpixelpolly",
        "radialshadow",
        "smartmotionblur",
        "echo-legacy",
        "posterizetime-legacy",
        "jpegdamage",
        "vhs",
        "datamosh",
        "tracery",
        "ascii",
        "sglow-hq-v2-preview",
        "smart-motion-blur-lite",
    ];
    assert_eq!(manifest_native_ids.len(), 35);
    for &mid in &manifest_native_ids {
        let fx = create_zoidium_effect(mid)
            .unwrap_or_else(|| panic!("manifest nativeEffect {mid} failed to instantiate"));
        assert!(matches!(fx.kind, EffectKind::Plugin { .. }));
    }

    // Verify canonical aliases
    assert!(matches!(
        create_zoidium_effect("looks").unwrap().kind,
        EffectKind::Plugin { ref effect_id, .. } if effect_id == "magiclooks"
    ));
    assert!(matches!(
        create_zoidium_effect("sglow-hq-v2-preview").unwrap().kind,
        EffectKind::Plugin { ref effect_id, .. } if effect_id == "sglow"
    ));
    assert!(matches!(
        create_zoidium_effect("zsmb").unwrap().kind,
        EffectKind::Plugin { ref effect_id, .. } if effect_id == "smart-motion-blur-lite"
    ));
    assert!(matches!(
        create_zoidium_effect("layer_input").unwrap().kind,
        EffectKind::Plugin { ref effect_id, .. } if effect_id == "layerinput"
    ));

    // Verify exact Zoidium parameter schemas & defaults
    let echo = create_zoidium_effect("echo").expect("echo");
    assert_eq!(echo.params["echoes"].value, PropertyValue::Number(3.0));
    assert_eq!(echo.params["delay"].value, PropertyValue::Number(2.0));
    assert_eq!(echo.params["opacity"].value, PropertyValue::Number(0.7));
    assert_eq!(echo.params["decay"].value, PropertyValue::Number(0.65));
    assert_eq!(echo.params["composite"].value, PropertyValue::Option(2));

    let td = create_zoidium_effect("timedifference").expect("timedifference");
    assert_eq!(td.params["offset"].value, PropertyValue::Number(1.0));

    assert!(find_effect_descriptor("vignette").is_some());
    let vig = create_effect_by_id("vignette").expect("vignette");
    assert_eq!(vig.name, "Vignette");
    assert_eq!(
        vig.params["vignetteStrength"].value,
        PropertyValue::Number(0.65)
    );
    assert!(matches!(
        vig.kind,
        EffectKind::Plugin { ref effect_id, .. } if effect_id == "magiclooks"
    ));

    let tr = create_zoidium_effect("timeremap").expect("timeremap");
    assert_eq!(tr.params["remap"].value, PropertyValue::Option(1));
    assert_eq!(tr.params["mode"].value, PropertyValue::Option(0));
    assert_eq!(tr.params["sourceTime"].value, PropertyValue::Number(0.0));
    assert_eq!(tr.params["speed"].value, PropertyValue::Number(1.0));
    assert_eq!(tr.params["blend"].value, PropertyValue::Option(0));

    let rbs = create_zoidium_effect("radialblurspin").expect("radialblurspin");
    assert_eq!(rbs.params["density"].value, PropertyValue::Number(0.5));
    assert_eq!(rbs.params["center"].value, PropertyValue::Vec2([0.5, 0.5]));
    assert_eq!(rbs.params["weight"].value, PropertyValue::Number(0.2));

    let ds = create_zoidium_effect("dropshadow").expect("dropshadow");
    assert_eq!(ds.params["angle"].value, PropertyValue::Number(135.0));
    assert_eq!(ds.params["distance"].value, PropertyValue::Number(10.0));
    assert_eq!(ds.params["blur"].value, PropertyValue::Number(10.0));
    assert_eq!(ds.params["shadowOnly"].value, PropertyValue::Option(0));

    let pt = create_zoidium_effect("posterizetime").expect("posterizetime");
    assert_eq!(pt.params["fps"].value, PropertyValue::Number(12.0));

    let cc = create_zoidium_effect("colorcurves").expect("colorcurves");
    assert_eq!(cc.params["affectAlpha"].value, PropertyValue::Option(0));

    let sglow = create_zoidium_effect("sglow").expect("sglow");
    assert_eq!(sglow.params["glowWidth"].value, PropertyValue::Number(96.0));
    assert_eq!(sglow.params["widthBlue"].value, PropertyValue::Number(1.4));

    let smb = create_zoidium_effect("smartmotionblur").expect("smb");
    assert_eq!(
        smb.params["motionSensitivity"].value,
        PropertyValue::Number(70.0)
    );
    assert_eq!(
        smb.params["shutterAngle"].value,
        PropertyValue::Number(180.0)
    );
    assert_eq!(
        smb.params["shutterPhase"].value,
        PropertyValue::Number(-90.0)
    );
    assert_eq!(smb.params["samples"].value, PropertyValue::Number(16.0));
    assert_eq!(smb.params["quality"].value, PropertyValue::Option(1));
}

#[test]
fn custom_shader_and_effect_group_factories() {
    let shader = create_custom_shader("My Shader", "void main() {}");
    assert!(matches!(shader.kind, EffectKind::CustomShader { .. }));

    let group = create_effect_group("Twitch");
    assert!(matches!(group.kind, EffectKind::EffectGroup { .. }));
}

#[test]
fn create_effect_by_id_handles_namespaced_plugin_ids_without_standard_collision() {
    let vhs = create_effect_by_id("zoidium:openzoid-legacy/vhs").expect("namespaced vhs");
    assert_eq!(
        vhs.kind,
        EffectKind::Plugin {
            plugin_id: "openzoid-legacy".to_owned(),
            effect_id: "vhs".to_owned(),
        }
    );
    // Namespaced IDs must not fall back to standard effects.
    assert!(create_effect_by_id("zoidium:custom/bloom").is_none());
    assert!(create_effect_by_id("bloom").is_some());
}

#[test]
fn qa_effect_defaults_and_wired_node_effect_graph() {
    let scanlines = create_standard_effect("scanlines").expect("scanlines");
    assert_eq!(
        scanlines.params["thickness"].value,
        PropertyValue::Number(6.0)
    );

    let pixelsort = create_standard_effect("pixelsort").expect("pixelsort");
    assert_eq!(
        pixelsort.params["threshold"].value,
        PropertyValue::Number(0.5)
    );

    let grad = create_standard_effect("gradientoverlay").expect("gradientoverlay");
    match &grad.params["gradient"].value {
        PropertyValue::Gradient(stops) => {
            assert_eq!(stops.len(), 2);
            assert!((stops[0].position - 0.0).abs() < 1e-9);
            assert!((stops[1].position - 1.0).abs() < 1e-9);
            assert_ne!(stops[0].color, stops[1].color);
        }
        other => panic!("expected 2-stop gradient, got {other:?}"),
    }

    for id in ["glitch", "pulse", "beam"] {
        let fx = create_effect_by_id(id).unwrap_or_else(|| panic!("missing {id}"));
        let time = &fx.params["time"];
        assert_eq!(time.value, PropertyValue::Number(0.5), "{id}.time fallback");
        assert_eq!(
            time.expression.as_deref(),
            Some("time"),
            "{id}.time expression"
        );
        assert!(time.animated, "{id}.time should be animated");
    }

    let node_fx = create_effect_by_id("nodeeffect").expect("nodeeffect");
    let PropertyValue::Json(ref graph) = node_fx.params["graph"].value else {
        panic!("expected Json graph on nodeeffect");
    };
    let nodes = graph["nodes"].as_array().expect("nodes array");
    let links = graph["links"].as_array().expect("links array");
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0]["type"], "layer");
    assert_eq!(nodes[1]["type"], "output");
    assert!(links.iter().any(|l| {
        l["from"] == "n1" && l["fromPort"] == "color" && l["to"] == "n2" && l["toPort"] == "color"
    }));
    assert!(links.iter().any(|l| {
        l["from"] == "n1" && l["fromPort"] == "alpha" && l["to"] == "n2" && l["toPort"] == "alpha"
    }));
}

#[test]
fn zoidium_effect_plugin_id_matches_create_effect_by_id_without_allocation() {
    for desc in standard_effect_catalog() {
        assert_eq!(
            zoidium_effect_plugin_id(desc.id),
            None,
            "standard effect {} must not resolve to a plugin ID",
            desc.id
        );
    }
    assert_eq!(zoidium_effect_plugin_id("chromaticaberration"), None);
    assert_eq!(zoidium_effect_plugin_id("zoidium:custom/bloom"), None);
    assert_eq!(zoidium_effect_plugin_id("unknown-fx"), None);

    for desc in zoidium_effect_catalog() {
        let expected = desc.plugin_id.unwrap_or("zoidium");
        assert_eq!(
            zoidium_effect_plugin_id(desc.id),
            Some(expected),
            "bare zoidium effect {}",
            desc.id
        );
        let namespaced = format!("zoidium:{expected}/{}", desc.id);
        assert_eq!(
            zoidium_effect_plugin_id(&namespaced),
            Some(expected),
            "namespaced zoidium effect {namespaced}"
        );
    }
    // Aliases & case-insensitivity
    assert_eq!(zoidium_effect_plugin_id("VIGNETTE"), Some("magic-looks"));
    assert_eq!(zoidium_effect_plugin_id("looks"), Some("magic-looks"));
    assert_eq!(
        zoidium_effect_plugin_id("sglow-hq-v2-preview"),
        Some("sglow-hq-v2-preview")
    );
    assert_eq!(
        zoidium_effect_plugin_id("zsmb"),
        Some("smart-motion-blur-lite")
    );
    assert_eq!(zoidium_effect_plugin_id("layer_input"), Some("layer-input"));
    assert_eq!(zoidium_effect_plugin_id("node-effect"), Some("node-effect"));
}
