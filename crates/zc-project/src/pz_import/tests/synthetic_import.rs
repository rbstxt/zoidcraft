use super::*;

#[test]
fn imports_synthetic_pz_covering_cm3_quirks_and_preservation() {
    let meta = br#"{"version": 5}"#;
    let zoidium = br#"{"name":"demo","plugins":["expressions-plus","constraints"]}"#;
    let present_asset_bytes = b"PNGDATA";

    let project_json = serde_json::json!({
        "customRootField": 42,
        "assets": {
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa": {
                "type": 0,
                "source": 1,
                "external": false,
                "filename": "present.png",
                "size": 7,
                "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            },
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb": {
                "type": 0,
                "source": 1,
                "external": false,
                "filename": "missing.png",
                "size": 999,
                "sha256": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
            }
        },
        "media": [],
        "sequence": {
            "length": 150,
            "properties": {
                "name": "Intro",
                "resolution": [1280, 720],
                "rate": 60,
                "zoidiumControls": "{\"version\":1,\"controls\":[{\"id\":\"ctl_1\",\"name\":\"Master\",\"kind\":\"slider\",\"value\":0.5}]}"
            },
            "videoTracks": [
                {
                    "type": 0,
                    "enabled": true,
                    "clips": [
                        {
                            "start": 0,
                            "length": 150,
                            "properties": { "name": "Comp Clip" },
                            "object": {
                                "type": 2,
                                "properties": { "name": "MyComp", "unknownLayerProp": "keepme" },
                                "objects": [
                                    {
                                        "type": 3,
                                        "properties": {
                                            "name": "TopChild",
                                            "childProperties": { "image": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" }
                                        }
                                    },
                                    {
                                        "type": 4,
                                        "properties": { "name": "BottomScene" },
                                        "objects": [
                                            {
                                                "type": 1,
                                                "properties": {
                                                    "name": "Title3D",
                                                    "text": "ZOID",
                                                    "bevel": 1,
                                                    "bevelSize": [0.25, 0.75],
                                                    "positionMode": 1,
                                                    "zoidiumTrackTo": "target-uuid",
                                                    "zoidiumTrackAxis": 5
                                                },
                                                "material": { "type": "singlecolor", "properties": { "color": [1.0, 0.5, 0.25] } }
                                            },
                                            {
                                                "type": 0,
                                                "objectType": 2,
                                                "properties": {
                                                    "name": "OpenCyl",
                                                    "geometryProperties": {
                                                        "cylinder_size": [5, 10, 20],
                                                        "cylinder_detail": 16,
                                                        "cylinder_openEnded": 0
                                                    }
                                                }
                                            },
                                            {
                                                "type": 0,
                                                "objectType": 2,
                                                "properties": {
                                                    "name": "ClosedCyl",
                                                    "geometryProperties": {
                                                        "cylinder_openEnded": 1
                                                    }
                                                }
                                            },
                                            {
                                                "type": 5,
                                                "properties": {
                                                    "name": "LegacyGroup",
                                                    "position": {
                                                        "animated": true,
                                                        "keyframes": [
                                                            { "frame": 0, "value": [1, 2, 3], "tween": 257 },
                                                            { "frame": 30, "value": [4, 5, 6], "tween": 1 }
                                                        ]
                                                    }
                                                },
                                                "objects": []
                                            },
                                            {
                                                "type": 99,
                                                "properties": { "name": "Mystery" },
                                                "mysteryField": true
                                            }
                                        ]
                                    },
                                    {
                                        "type": 6,
                                        "properties": { "name": "VecLayer" },
                                        "objects": [
                                            {
                                                "type": 0,
                                                "properties": { "name": "G" },
                                                "operations": [
                                                    {
                                                        "type": 0,
                                                        "properties": {
                                                            "color": [0.2, 0.4, 0.8]
                                                        }
                                                    },
                                                    {
                                                        "type": 1,
                                                        "properties": {
                                                            "color": [0.1, 0.9, 0.3],
                                                            "size": 3.0,
                                                            "opacity": 0.5
                                                        }
                                                    }
                                                ],
                                                "objects": []
                                            }
                                        ]
                                    }
                                ],
                                "effects": [
                                    {
                                        "type": "bloom",
                                        "properties": { "strength": 1.5, "extraUnknown": "ok" }
                                    },
                                    {
                                        "type": 1,
                                        "properties": { "name": "CustomFX", "fragShader": "void main(){}" }
                                    },
                                    {
                                        "type": 0,
                                        "properties": { "name": "Macro" },
                                        "objects": [
                                            { "type": "negative", "properties": { "enabled": "0" } }
                                        ]
                                    }
                                ]
                            }
                        }
                    ]
                }
            ],
            "audioTracks": [
                {
                    "type": 1,
                    "clips": [
                        {
                            "start": 0,
                            "length": 150,
                            "properties": { "name": "Track Audio" },
                            "object": { "properties": { "volume": 0.8, "pan": -0.25 } }
                        }
                    ]
                }
            ],
            "clipLinks": {
                "seed": 2,
                "links": {
                    "1": { "clips": [[0, 1, 0, 0], [0, 2, 0, 0]] }
                }
            }
        }
    });

    let project_bytes = serde_json::to_vec(&project_json).expect("encode json");
    let archive = build_pz_bytes(&[
        ("meta", meta),
        ("project", &project_bytes),
        ("zoidium.json", zoidium),
        ("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", present_asset_bytes),
    ]);

    let imported = import_pz_from_bytes(&archive).expect("import pz");
    let project = imported.project;

    assert_eq!(project.imported_from_pz_version, Some(5));
    assert_eq!(
        project.preserved.get("customRootField"),
        Some(&Value::from(42))
    );
    assert!(project.plugin_requirements.contains("expressions-plus"));
    assert!(project.plugin_requirements.contains("constraints"));

    // Present vs missing assets (normalized to full 64-hex SHA-256 keys per Spec 03 §7.3)
    let expected_present_key = sha256_hex(present_asset_bytes);
    let expected_missing_key =
        sha256_hex(b"pz-missing:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb:missing.png");
    assert_eq!(expected_present_key.len(), 64);
    assert!(!project.assets[&expected_present_key].missing);
    assert_eq!(
        project.assets[&expected_present_key].bytes.as_deref(),
        Some(present_asset_bytes.as_slice())
    );
    assert!(project.assets[&expected_missing_key].missing);
    assert!(project.assets[&expected_missing_key].bytes.is_none());
    assert!(imported.warnings.iter().any(|w| w.contains("missing.png")));

    // Sequence & controls
    assert_eq!(project.sequence.resolution, [1280, 720]);
    assert_eq!(project.sequence.fps, 60);
    assert_eq!(project.sequence.controls.len(), 1);
    assert_eq!(project.sequence.controls[0].name, "Master");

    // Clip links resolved to UUIDs
    let v_clip_id = project.sequence.video_tracks[0].clips[0].id;
    let a_clip_id = project.sequence.audio_tracks[0].clips[0].id;
    assert_eq!(project.sequence.clip_links[&1], vec![v_clip_id, a_clip_id]);

    let comp_layer = &project.sequence.video_tracks[0].clips[0].layer;
    assert_eq!(
        comp_layer.preserved.get("property.unknownLayerProp"),
        Some(&Value::from("keepme"))
    );

    // Effects: bloom override + custom shader + group with Shader+ stringified "0" option
    assert_eq!(comp_layer.effects.len(), 3);
    assert_eq!(
        comp_layer.effects[0].params["strength"].value,
        PropertyValue::Number(1.5)
    );
    assert_eq!(
        comp_layer.effects[0].params["radius"].value,
        PropertyValue::Number(0.8)
    );
    assert!(matches!(
        comp_layer.effects[1].kind,
        EffectKind::CustomShader { .. }
    ));
    let EffectKind::EffectGroup { children, .. } = &comp_layer.effects[2].kind else {
        panic!("expected EffectGroup");
    };
    assert_eq!(children[0].enabled.value, PropertyValue::Option(0));

    // Composite reversal: CM3 [TopChild, BottomScene, VecLayer] -> ZoidCraft [VecLayer, BottomScene, TopChild]
    let LayerKind::Composite { layers } = &comp_layer.kind else {
        panic!("expected Composite");
    };
    assert_eq!(layers.len(), 3);
    assert_eq!(layers[0].name, "VecLayer");
    assert_eq!(layers[1].name, "BottomScene");
    assert_eq!(layers[2].name, "TopChild");

    // Verify draw.fill & draw.stroke strict [0]=R, [1]=G, [2]=B index order
    let LayerKind::Shape2D { shapes } = &layers[0].kind else {
        panic!("expected Shape2D");
    };
    assert_eq!(
        shapes[0].operations[0],
        DrawOp::Fill {
            color: PropertyTrack::color([0.2, 0.4, 0.8])
        }
    );
    assert_eq!(
        shapes[0].operations[1],
        DrawOp::Stroke {
            color: PropertyTrack::color([0.1, 0.9, 0.3]),
            size: PropertyTrack::number(3.0),
            opacity: PropertyTrack::number(0.5),
        }
    );

    // Verify Scene3D objects
    let LayerKind::Scene3D {
        objects,
        shadow_mode,
    } = &layers[1].kind
    else {
        panic!("expected Scene3D");
    };
    assert_eq!(*shadow_mode, CompatMode::Legacy);

    // 3D Text bevelSize[0] -> bevel_thickness, bevelSize[1] -> bevel_size
    let Object3DKind::Text3D(ref t3d) = objects[0].kind else {
        panic!("expected Text3D");
    };
    assert_eq!(t3d.text, "ZOID");
    assert!(t3d.bevel);
    assert!((t3d.bevel_thickness - 0.25).abs() < 1e-12);
    assert!((t3d.bevel_size - 0.75).abs() < 1e-12);
    assert_eq!(t3d.position_mode, Text3DAlign::Left);
    assert_eq!(
        objects[0]
            .constraints
            .track_to
            .as_ref()
            .map(|c| c.target_id.as_str()),
        Some("target-uuid")
    );

    // Cylinder openEnded inversion: 0 => open_ended = true; 1 => open_ended = false
    assert!(matches!(
        objects[1].kind,
        Object3DKind::Shape3D(Shape3DKind::Cylinder {
            open_ended: true,
            detail: 16,
            ..
        })
    ));
    assert!(matches!(
        objects[2].kind,
        Object3DKind::Shape3D(Shape3DKind::Cylinder {
            open_ended: false,
            ..
        })
    ));

    // Legacy array-keyframed group split into 3 per-axis channels with Bezier tween (257 = (1<<8)|1)
    assert_eq!(objects[3].position.channels.len(), 3);
    assert_eq!(objects[3].position.channels[0].keyframes.len(), 2);
    assert!(objects[3].position.channels[0].keyframes[0].is_bezier);
    assert_eq!(objects[3].position.channels[0].keyframes[0].easing_index, 1);
    assert_eq!(
        objects[3].position.channels[2].keyframes[1].value,
        PropertyValue::Number(6.0)
    );

    // Unknown / Dummy preserved
    assert!(matches!(objects[4].kind, Object3DKind::Dummy { .. }));
}
