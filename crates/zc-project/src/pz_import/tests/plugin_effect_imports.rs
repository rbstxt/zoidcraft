use super::*;

#[test]
fn imports_namespaced_plugin_effects_pbr_plus_defaults_and_preserves_nested_props() {
    let tex_base = b"BASE";
    let tex_emissive = b"EMIS";
    let tex_rough = b"ROUG";
    let tex_metal = b"METL";
    let tex_norm = b"NORM";
    let tex_alpha = b"ALPH";
    let tex_model = b"MODL";

    let project_json = serde_json::json!({
        "assets": {
            "11111111111111111111111111111111": { "type": 0, "source": 1, "external": false, "filename": "base.png" },
            "22222222222222222222222222222222": { "type": 0, "source": 1, "external": false, "filename": "emis.png" },
            "33333333333333333333333333333333": { "type": 0, "source": 1, "external": false, "filename": "roug.png" },
            "44444444444444444444444444444444": { "type": 0, "source": 1, "external": false, "filename": "metl.png" },
            "55555555555555555555555555555555": { "type": 0, "source": 1, "external": false, "filename": "norm.png" },
            "66666666666666666666666666666666": { "type": 0, "source": 1, "external": false, "filename": "alph.png" },
            "77777777777777777777777777777777": { "type": 0, "source": 1, "external": false, "filename": "modl.png" }
        },
        "sequence": {
            "properties": { "name": "EdgeCaseSeq", "rate": 30 },
            "videoTracks": [{
                "type": 0,
                "clips": [
                    {
                        "start": -30,
                        "length": 20,
                        "properties": { "name": "OffTimeline" },
                        "object": { "type": 5, "properties": {} }
                    },
                    {
                        "start": -10,
                        "length": 50,
                        "properties": { "name": "TrimmedClip", "isComp": true, "compLength": 50 },
                        "object": {
                            "type": 4,
                            "properties": {
                                "name": "Scene",
                                "opacity": {
                                    "animated": true,
                                    "keyframes": [
                                        { "frame": 10, "value": 0.25 },
                                        { "frame": 30, "value": 1.0 }
                                    ]
                                }
                            },
                            "objects": [
                                {
                                    "type": 0,
                                    "objectType": 1,
                                    "properties": {
                                        "name": "DefaultMatBox",
                                        "zoidiumTrackTo": "",
                                        "zoidiumFollow": ""
                                    }
                                },
                                {
                                    "type": 0,
                                    "objectType": 1,
                                    "properties": { "name": "PbrPlusBox" },
                                    "material": {
                                        "type": "zoidium:material-plus/pbr-plus",
                                        "properties": {
                                            "baseColor": [0.9, 0.8, 0.7],
                                            "baseColorMap": "11111111111111111111111111111111",
                                            "emissive": [0.1, 0.2, 0.3],
                                            "emissiveMap": "22222222222222222222222222222222",
                                            "roughness": 0.35,
                                            "roughnessMap": "33333333333333333333333333333333",
                                            "metalness": 0.8,
                                            "metalnessMap": "44444444444444444444444444444444",
                                            "normalMap": "55555555555555555555555555555555",
                                            "normalScale": 1.5,
                                            "alphaMap": "66666666666666666666666666666666",
                                            "opacity": 0.9,
                                            "transparent": 1,
                                            "blending": 2,
                                            "side": 2,
                                            "wrap": 0,
                                            "repeat": [2.0, 3.0],
                                            "offset": [0.1, 0.2],
                                            "center": [0.5, 0.5],
                                            "rotation": 0.75,
                                            "reflectionIntensity": 0.4,
                                            "customMatExtra": "kept"
                                        }
                                    }
                                },
                                {
                                    "type": 0,
                                    "objectType": 1,
                                    "properties": { "name": "MatcapBox" },
                                    "material": {
                                        "type": "zoidium:material-plus/matcap",
                                        "properties": { "transparent": 1, "blending": 2, "side": 2 }
                                    }
                                },
                                {
                                    "type": 0,
                                    "objectType": 1,
                                    "properties": { "name": "ImagePlusBox" },
                                    "material": {
                                        "type": "zoidium:material-plus/image-plus",
                                        "properties": {
                                            "transparent": 0,
                                            "blending": 3,
                                            "wrap": 2,
                                            "repeat": [4.0, 5.0],
                                            "offset": [0.2, 0.3],
                                            "center": [0.4, 0.6],
                                            "rotation": 1.25,
                                            "side": 1
                                        }
                                    }
                                },
                                {
                                    "type": 2,
                                    "objectType": 1,
                                    "properties": {
                                        "name": "ModelObj",
                                        "modelProperties": {
                                            "label": "hello",
                                            "texAsset": "77777777777777777777777777777777"
                                        }
                                    }
                                }
                            ],
                            "effects": [
                                {
                                    "type": "zoidium:native-fx/echo",
                                    "properties": { "decay": 0.6 }
                                },
                                {
                                    "type": "zoidium:openzoid-legacy/vhs",
                                    "properties": {}
                                },
                                {
                                    "type": "zoidium:future-pack/superfx",
                                    "properties": { "strength": "NaN" }
                                },
                                {
                                    "type": 1,
                                    "properties": {
                                        "name": "DynShader",
                                        "fragShader": {
                                            "animated": false,
                                            "keyframes": [{ "frame": 0, "value": "void main(){gl_FragColor=vec4(1.0);}" }]
                                        }
                                    },
                                    "customProperties": [
                                        {
                                            "type": { "type": 5, "name": "TintGrad" },
                                            "value": {
                                                "animated": true,
                                                "keyframes": [
                                                    { "frame": 0, "value": [{ "position": 0.0, "color": "rgba(255,0,0,1)" }] }
                                                ]
                                            }
                                        },
                                        {
                                            "name": "MyCurve",
                                            "type": 10,
                                            "value": { "objects": [1, 2], "value": 99, "points": [0, 1] }
                                        },
                                        {
                                            "name": "MyShaderProp",
                                            "type": 11,
                                            "value": "float f() { return 1.0; }"
                                        },
                                        {
                                            "name": "ExprNum",
                                            "type": 0,
                                            "value": { "value": 3.5, "expression": "time * 2.0", "animated": true }
                                        }
                                    ]
                                }
                            ]
                        }
                    },
                    {
                        "start": 10,
                        "length": 60,
                        "properties": { "name": "TextLayerClip" },
                        "object": {
                            "type": 7,
                            "properties": {
                                "name": "Text2D",
                                "scale": { "objects": [{ "keyframes": [] }, { "keyframes": [] }] },
                                "blending": null,
                                "childProperties": {
                                    "text": "Hi",
                                    "zoidiumTextPlus2D": { "tracking": 12 }
                                }
                            },
                            "objects": [{
                                "type": 0,
                                "properties": {
                                    "name": "S",
                                    "customShapeProp": 7,
                                    "position": { "animated": true, "keyframes": [{ "frame": 0, "value": [] }] }
                                }
                            }]
                        }
                    }
                ]
            }],
            "audioTracks": [{
                "type": 1,
                "clips": [
                    { "start": -20, "length": 10, "properties": { "name": "DroppedAudio" } },
                    {
                        "start": -10,
                        "length": 40,
                        "properties": {
                            "name": "TrimmedAudio",
                            "time": {
                                "animated": true,
                                "keyframes": [
                                    { "frame": 0, "value": 0.0 },
                                    { "frame": 5, "value": 0.5 }
                                ]
                            },
                            "audioExtra": "yes"
                        },
                        "object": {
                            "properties": {
                                "volume": {
                                    "animated": true,
                                    "keyframes": [{ "frame": 15, "value": 0.5 }]
                                }
                            }
                        }
                    }
                ]
            }]
        }
    });

    let project_bytes = serde_json::to_vec(&project_json).expect("encode");
    let archive = build_pz_bytes(&[
        ("project", &project_bytes),
        ("11111111111111111111111111111111", tex_base),
        ("22222222222222222222222222222222", tex_emissive),
        ("33333333333333333333333333333333", tex_rough),
        ("44444444444444444444444444444444", tex_metal),
        ("55555555555555555555555555555555", tex_norm),
        ("66666666666666666666666666666666", tex_alpha),
        ("77777777777777777777777777777777", tex_model),
    ]);

    let imported = import_pz_from_bytes(&archive).expect("import pz");
    let project = imported.project;

    // Sequence length computed from max clip end (10 + 60 = 70).
    assert!((project.sequence.length_frames - 70.0).abs() < 1e-9);

    // Off-timeline clips dropped; trimmed clips remain.
    assert_eq!(project.sequence.video_tracks[0].clips.len(), 2);
    assert_eq!(project.sequence.audio_tracks[0].clips.len(), 1);

    let vclip = &project.sequence.video_tracks[0].clips[0];
    assert!((vclip.start - 0.0).abs() < 1e-9);
    assert!((vclip.length - 40.0).abs() < 1e-9);
    // Fallback time_curve was built from raw_length=50 then rebased by 10 frames -> [0..40] => [10/30..50/30].
    assert_eq!(vclip.time_curve.keyframes.len(), 2);
    assert!((vclip.time_curve.keyframes[0].frame - 0.0).abs() < 1e-9);
    assert!((vclip.time_curve.keyframes[1].frame - 40.0).abs() < 1e-9);
    assert!((vclip.time_curve.keyframes[1].value.as_f64().unwrap() - 50.0 / 30.0).abs() < 1e-9);
    // Layer keyframes shifted by raw_start (-10): 10->0, 30->20.
    assert!((vclip.layer.opacity.keyframes[0].frame - 0.0).abs() < 1e-9);
    assert!((vclip.layer.opacity.keyframes[1].frame - 20.0).abs() < 1e-9);
    // Unknown clip.properties preserved.
    assert_eq!(
        vclip.preserved.get("property.isComp"),
        Some(&Value::Bool(true))
    );

    // Audio clip: keyframes shifted by -10 (15->5), and time_curve with all keys < 10 gets a tail keyframe.
    let aclip = &project.sequence.audio_tracks[0].clips[0];
    assert!((aclip.length - 30.0).abs() < 1e-9);
    assert_eq!(aclip.time_curve.keyframes.len(), 2);
    assert!((aclip.time_curve.keyframes[1].frame - 30.0).abs() < 1e-9);
    assert!((aclip.audio.volume.keyframes[0].frame - 5.0).abs() < 1e-9);
    assert_eq!(
        aclip.preserved.get("property.audioExtra"),
        Some(&Value::from("yes"))
    );

    // Namespaced plugin effects registered & recognized.
    assert!(project.plugin_requirements.contains("native-fx"));
    assert!(project.plugin_requirements.contains("openzoid-legacy"));
    assert!(project.plugin_requirements.contains("future-pack"));
    assert!(!project.plugin_requirements.contains("constraints"));

    let fx = &vclip.layer.effects;
    assert_eq!(
        fx[0].kind,
        EffectKind::Plugin {
            plugin_id: "native-fx".into(),
            effect_id: "echo".into(),
        }
    );
    assert_eq!(
        fx[1].kind,
        EffectKind::Plugin {
            plugin_id: "openzoid-legacy".into(),
            effect_id: "vhs".into(),
        }
    );
    assert_eq!(
        fx[2].kind,
        EffectKind::Plugin {
            plugin_id: "future-pack".into(),
            effect_id: "superfx".into(),
        }
    );

    // Dynamic fragShader + custom properties (Gradient, Curve, Shader, {value, expression}).
    let EffectKind::CustomShader {
        ref frag_shader,
        ref custom_properties,
    } = fx[3].kind
    else {
        panic!("expected CustomShader");
    };
    assert_eq!(frag_shader, "void main(){gl_FragColor=vec4(1.0);}");
    assert_eq!(custom_properties[0].name, "TintGrad");
    assert_eq!(custom_properties[0].prop_type, Some(5));
    assert!(matches!(
        custom_properties[0].track.value,
        PropertyValue::Gradient(_)
    ));
    // Non-interpolated types default tween to 0 (Hold).
    assert_eq!(custom_properties[0].track.keyframes[0].tween, 0);
    assert_eq!(custom_properties[0].track.keyframes[0].easing_index, 0);
    // Curve object with "objects" & "value" keys is not mangled.
    assert_eq!(
        custom_properties[1].track.value,
        PropertyValue::Curve(
            serde_json::json!({ "objects": [1, 2], "value": 99, "points": [0, 1] })
        )
    );
    assert_eq!(
        custom_properties[2].track.value,
        PropertyValue::Shader("float f() { return 1.0; }".into())
    );
    assert_eq!(custom_properties[3].track.value, PropertyValue::Number(3.5));
    assert_eq!(
        custom_properties[3].track.expression.as_deref(),
        Some("time * 2.0")
    );
    assert!(custom_properties[3].track.animated);

    // Scene3D objects: default singlecolor material, full PbrPlus/Matcap/ImagePlus & asset remap, ModelData.
    let LayerKind::Scene3D { ref objects, .. } = vclip.layer.kind else {
        panic!("expected Scene3D");
    };
    assert!(matches!(
        objects[0].material,
        Some(MaterialSpec::SingleColor { side: 2, .. })
    ));
    assert!(objects[0].constraints.track_to.is_none());
    assert!(objects[0].constraints.follow.is_none());

    let Some(MaterialSpec::PbrPlus(ref pbr)) = objects[1].material else {
        panic!("expected PbrPlus");
    };
    assert_eq!(
        pbr.base_color_map.as_deref(),
        Some(sha256_hex(tex_base).as_str())
    );
    assert_eq!(
        pbr.emissive_map.as_deref(),
        Some(sha256_hex(tex_emissive).as_str())
    );
    assert_eq!(
        pbr.roughness_map.as_deref(),
        Some(sha256_hex(tex_rough).as_str())
    );
    assert_eq!(
        pbr.metalness_map.as_deref(),
        Some(sha256_hex(tex_metal).as_str())
    );
    assert_eq!(
        pbr.normal_map.as_deref(),
        Some(sha256_hex(tex_norm).as_str())
    );
    assert_eq!(
        pbr.alpha_map.as_deref(),
        Some(sha256_hex(tex_alpha).as_str())
    );
    assert!((pbr.normal_scale - 1.5).abs() < 1e-9);
    assert!((pbr.reflection_intensity - 0.4).abs() < 1e-9);
    assert!(pbr.transparent);
    assert_eq!(pbr.blending, 2);
    assert_eq!(pbr.side, 2);
    assert_eq!(pbr.wrap, 0);
    assert_eq!(pbr.preserved.len(), 1);
    assert_eq!(
        pbr.preserved.get("customMatExtra"),
        Some(&Value::from("kept"))
    );

    let Some(MaterialSpec::Matcap(ref mc)) = objects[2].material else {
        panic!("expected Matcap");
    };
    assert!(mc.transparent);
    assert_eq!(mc.blending, 2);
    assert_eq!(mc.side, 2);

    let Some(MaterialSpec::ImagePlus(ref ip)) = objects[3].material else {
        panic!("expected ImagePlus");
    };
    assert!(!ip.transparent);
    assert_eq!(ip.blending, 3);
    assert_eq!(ip.wrap, 2);
    assert_eq!(ip.side, 1);
    assert_eq!(ip.repeat.value, PropertyValue::Vec2([4.0, 5.0]));

    let Object3DKind::Model(ref mdl) = objects[4].kind else {
        panic!("expected Model");
    };
    assert_eq!(
        mdl.model_properties["label"].value,
        PropertyValue::Text("hello".into())
    );
    // Verify remap_object_3d remaps Asset tracks inside ModelData::model_properties.
    let mut model_obj = objects[4].clone();
    if let Object3DKind::Model(ref mut m) = model_obj.kind {
        m.model_properties.insert(
            "tex".into(),
            PropertyTrack::asset(Some("77777777777777777777777777777777".into())),
        );
    }
    let mut remap = BTreeMap::new();
    remap.insert(
        "77777777777777777777777777777777".into(),
        sha256_hex(tex_model),
    );
    remap_object_3d(&mut model_obj, &remap);
    let Object3DKind::Model(ref remapped_mdl) = model_obj.kind else {
        panic!("expected Model");
    };
    assert_eq!(
        remapped_mdl.model_properties["tex"].value,
        PropertyValue::Asset(Some(sha256_hex(tex_model)))
    );

    // Text2D: empty channel defaults preserve scale [1, 1], childProperty preserved, shape.properties preserved,
    // empty legacy array keyframe doesn't drop keyframes.
    let text_layer = &project.sequence.video_tracks[0].clips[1].layer;
    assert_eq!(text_layer.scale.value, PropertyValue::Vec2([1.0, 1.0]));
    assert_eq!(text_layer.blending, "BLEND_SRC_OVER");
    assert_eq!(
        text_layer.preserved.get("childProperty.zoidiumTextPlus2D"),
        Some(&serde_json::json!({ "tracking": 12 }))
    );
    let LayerKind::Text2D { ref shapes, .. } = text_layer.kind else {
        panic!("expected Text2D");
    };
    assert_eq!(
        shapes[0].preserved.get("property.customShapeProp"),
        Some(&Value::from(7))
    );
    assert_eq!(shapes[0].position.keyframes.len(), 1);

    // Imported project must save & reload cleanly as .zcraft (no NaN, standard/plugin fx serialize).
    let zcraft_bytes = crate::zcraft::save_zcraft_to_bytes(&project).expect("save zcraft");
    let reloaded = crate::zcraft::load_zcraft_from_bytes(&zcraft_bytes).expect("load zcraft");
    assert_eq!(reloaded.sequence.video_tracks[0].clips.len(), 2);
}
