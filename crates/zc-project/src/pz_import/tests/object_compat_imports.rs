use super::*;

#[test]
fn imports_string_typed_3d_objects_compat_flags_matcap_cast_shadows_and_constraints() {
    let matcap_bytes = b"\x89PNG\r\n\x1a\nMATCAP";
    let ao_bytes = b"\x89PNG\r\n\x1a\nAOMAP";
    let front_bytes = b"\x89PNG\r\n\x1a\nFRONT";
    let node_tex_bytes = b"\x89PNG\r\n\x1a\nNODETEX";
    let key_mc = crate::sha256::cm3_asset_key(matcap_bytes);
    let key_ao = crate::sha256::cm3_asset_key(ao_bytes);
    let key_front = crate::sha256::cm3_asset_key(front_bytes);
    let key_node = crate::sha256::cm3_asset_key(node_tex_bytes);

    let project_json = serde_json::json!({
        "assets": {
            &key_mc: { "source": 1, "external": false, "filename": "mc.png" },
            &key_ao: { "source": 1, "external": false, "filename": "ao.png" },
            &key_front: { "source": 1, "external": false, "filename": "front.png" },
            &key_node: { "source": 1, "external": false, "filename": "node.png" }
        },
        "sequence": {
            "properties": { "name": "Scene3DParity", "rate": 30 },
            "videoTracks": [{
                "type": 0,
                "clips": [{
                    "start": 0,
                    "length": 60,
                    "properties": { "name": "SceneClip" },
                    "object": {
                        "type": 4,
                        "zoidiumShadowMode": "current",
                        "properties": {
                            "name": "MainScene",
                            "childProperties": {
                                "zoidiumBackdropMode": 1,
                                "zoidiumBackdropColor": [0.1, 0.2, 0.3],
                                "zoidiumBackdropOpacity": 0.75
                            }
                        },
                        "objects": [
                            {
                                "type": 1,
                                "zoidiumTextScaleMode": "current",
                                "properties": {
                                    "name": "TextPlusProps",
                                    "text": "HELLO",
                                    "spacing": 4.5,
                                    "bevelSide": 1,
                                    "bevelDetail": 6,
                                    "bevelProfile": 0,
                                    "bevelTension": 0.25
                                },
                                "material": {
                                    "type": "pbrplus",
                                    "zoidiumUvMode": "current",
                                    "properties": {
                                        "normalScale": { "animated": true, "keyframes": [{ "frame": 0, "value": 1.8 }] },
                                        "reflectionIntensity": 0.65,
                                        "emissiveIntensity": 2.5,
                                        "alphaTest": 0.4,
                                        "reflection": 1,
                                        "aoTexture": &key_ao
                                    }
                                }
                            },
                            {
                                "type": 3,
                                "objectType": 1,
                                "properties": {
                                    "name": "NoShadowSpot",
                                    "zoidiumCastShadows": 0,
                                    "zoidiumTrackTo": "hero-target"
                                }
                            },
                            {
                                "type": "zoidium:geometry-plus/rounded-box",
                                "properties": { "name": "RBox", "zoidiumTrackTo": "hero-target", "zoidiumFollow": "hero-target" },
                                "material": {
                                    "type": "matcap",
                                    "properties": { "matcap": &key_mc, "brightness": 1.4 }
                                }
                            },
                            {
                                "type": "zoidium:geometry-plus/polyhedron",
                                "properties": { "name": "Ico", "shape": 2, "radius": 15.0, "detail": 1 },
                                "material": {
                                    "type": "uvcustom",
                                    "properties": { "texture": &key_front }
                                }
                            },
                            {
                                "type": "zoidium:geometry-plus/cone",
                                "properties": { "name": "OpenCone", "bottomRadius": 12.0, "height": 20.0, "segments": 18, "endCaps": 1 },
                                "material": {
                                    "type": "nodes",
                                    "properties": {
                                        "bakeResolution": 3,
                                        "graph": serde_json::json!({ "nodes": [{ "params": { "tex": &key_node } }] }).to_string()
                                    }
                                }
                            },
                            {
                                "type": "zoidium:text-plus/character-material",
                                "properties": { "name": "CharMatGrp" },
                                "frontMaterial": { "type": "texture", "properties": { "texture": &key_front } },
                                "objects": [{ "type": 1, "properties": { "name": "ChildText", "text": "A" } }]
                            },
                            {
                                "type": 7,
                                "properties": { "name": "LegacyTwist", "angle": 1.5 },
                                "objects": [{ "type": 0, "objectType": 1, "properties": { "name": "TwistedBox" } }]
                            },
                            {
                                "type": "zoidium:repeater/echo-repeater",
                                "properties": { "name": "EchoRep" },
                                "repeaterProperties": { "count": 4, "delay": 3 },
                                "objects": [{ "type": 0, "objectType": 5, "properties": { "name": "EchoSphere" } }]
                            },
                            {
                                "type": "zoidium:trapcode-suite/area-light",
                                "properties": { "name": "StudioArea", "width": 25.0, "height": 15.0, "distance": 500.0 }
                            },
                            {
                                "type": 4,
                                "_zoidiumParticlesPlusSprite": "spark",
                                "properties": { "name": "Sparks", "number": 100 }
                            }
                        ]
                    }
                }]
            }]
        }
    });

    let archive = build_pz_bytes(&[
        ("project", &serde_json::to_vec(&project_json).unwrap()),
        (&key_mc, matcap_bytes),
        (&key_ao, ao_bytes),
        (&key_front, front_bytes),
        (&key_node, node_tex_bytes),
    ]);
    let imported = import_pz_from_bytes(&archive).unwrap();
    let proj = imported.project;
    assert!(
        imported.warnings.is_empty(),
        "warnings: {:?}",
        imported.warnings
    );

    for req in [
        "text-plus",
        "material-plus",
        "geometry-plus",
        "constraints",
        "repeater",
        "trapcode-suite",
        "particles-plus",
    ] {
        assert!(
            proj.plugin_requirements.contains(req),
            "missing plugin {req}"
        );
    }

    let scene_layer = &proj.sequence.video_tracks[0].clips[0].layer;
    let bd = &proj.sequence.scene_backdrops[&scene_layer.id];
    assert_eq!(bd.mode, 1);
    assert_eq!(bd.color, [0.1, 0.2, 0.3]);

    let LayerKind::Scene3D { ref objects, .. } = scene_layer.kind else {
        panic!("expected Scene3D");
    };

    // 0: Text3D top-level zoidiumTextScaleMode="current" + 7 Text+ props + PBR+ top-level zoidiumUvMode="current" + aoTexture remapped
    assert_eq!(objects[0].zoidium_uv_mode, CompatMode::Current);
    let Object3DKind::Text3D(ref t3d) = objects[0].kind else {
        panic!("expected Text3D");
    };
    assert_eq!(t3d.text_scale_mode, CompatMode::Current);
    assert!((t3d.spacing - 4.5).abs() < 1e-9);
    assert_eq!(t3d.bevel_side, 1);
    assert_eq!(t3d.bevel_detail, 6);
    assert_eq!(t3d.bevel_profile, 0);
    let Some(MaterialSpec::PbrPlus(ref pbr)) = objects[0].material else {
        panic!("expected PbrPlus");
    };
    assert_eq!(
        pbr.ao_texture.as_deref(),
        Some(sha256_hex(ao_bytes).as_str())
    );
    assert!(pbr.normal_scale_track.is_some());
    assert!((pbr.normal_scale - 1.8).abs() < 1e-9);
    assert!((pbr.emissive_intensity.value.as_f64().unwrap() - 2.5).abs() < 1e-9);
    assert!((pbr.alpha_test - 0.4).abs() < 1e-9);
    assert!(pbr.reflection);

    // 1: Light zoidiumCastShadows=0 + Camera/Light default track_axis=5 (-Z) & influence=100.0
    let Object3DKind::Light(ref spot) = objects[1].kind else {
        panic!("expected Light");
    };
    assert!(!spot.cast_shadow);
    let light_tt = objects[1].constraints.track_to.as_ref().unwrap();
    assert_eq!(light_tt.track_axis, 5);
    assert!((light_tt.influence.value.as_f64().unwrap() - 100.0).abs() < 1e-9);

    // 2: Geometry+ RoundedBox + Matcap "matcap" key remapped + non-camera default track_axis=2 & follow_scale=true
    assert!(matches!(
        objects[2].kind,
        Object3DKind::Shape3D(Shape3DKind::RoundedBox {
            size: [40.0, 24.0, 6.0],
            ..
        })
    ));
    let Some(MaterialSpec::Matcap(ref mc)) = objects[2].material else {
        panic!("expected Matcap");
    };
    assert_eq!(
        mc.texture.as_deref(),
        Some(sha256_hex(matcap_bytes).as_str())
    );
    assert_eq!(
        objects[2].constraints.track_to.as_ref().unwrap().track_axis,
        2
    );
    assert!(objects[2].constraints.follow.as_ref().unwrap().follow_scale);

    // 3: Geometry+ Polyhedron shape=2 => Icosahedron + uvcustom material remapped
    assert!(matches!(
        objects[3].kind,
        Object3DKind::Shape3D(Shape3DKind::Icosahedron {
            radius: 15.0,
            detail: 1,
            ..
        })
    ));
    let Some(MaterialSpec::CustomPbr(ref uvc)) = objects[3].material else {
        panic!("expected CustomPbr(uvcustom)");
    };
    assert!(uvc.uv_normalized);
    assert_eq!(
        uvc.texture.as_deref(),
        Some(sha256_hex(front_bytes).as_str())
    );

    // 4: Geometry+ Cone endCaps=1 => open_ended=true + NodeMaterial bakeResolution=3 => 1024 + graph JSON string remapped
    assert!(matches!(
        objects[4].kind,
        Object3DKind::Shape3D(Shape3DKind::Cone {
            open_ended: true,
            detail: 18,
            ..
        })
    ));
    let Some(MaterialSpec::NodeMaterial {
        resolution,
        ref graph,
        ..
    }) = objects[4].material
    else {
        panic!("expected NodeMaterial");
    };
    assert_eq!(resolution, 1024);
    assert!(
        graph["properties"]["graph"]
            .as_str()
            .unwrap()
            .contains(&sha256_hex(node_tex_bytes))
    );

    // 5: Text+ character-material Group preserves child objects AND remapped frontMaterial slot
    let Object3DKind::Group { ref children, .. } = objects[5].kind else {
        panic!("expected Group");
    };
    assert_eq!(children.len(), 1);
    let Some(MaterialSpec::Texture(fm)) = objects[5].material_slots.get("front") else {
        panic!("expected front material slot");
    };
    assert_eq!(
        fm.texture.as_deref(),
        Some(sha256_hex(front_bytes).as_str())
    );

    // 6: Legacy Effector+ type 7 (Twist) preserves children & defaults zoidiumSubdivisionMode="legacy"
    assert_eq!(
        objects[6].preserved.get("zoidiumPluginObjectType"),
        Some(&Value::String("zoidium:repeater/twist".to_owned()))
    );
    assert_eq!(
        objects[6].preserved.get("zoidiumSubdivisionMode"),
        Some(&Value::String("legacy".to_owned()))
    );
    assert!(
        matches!(objects[6].kind, Object3DKind::Group { ref children, .. } if children.len() == 1)
    );

    // 7: Repeater echo-repeater preserves children
    assert!(
        matches!(objects[7].kind, Object3DKind::Group { ref children, .. } if children.len() == 1)
    );

    // 8: Trapcode area-light parsed as Light with distance=500.0
    let Object3DKind::Light(ref area) = objects[8].kind else {
        panic!("expected Trapcode Light");
    };
    assert!((area.distance - 500.0).abs() < 1e-9);
}

#[test]
fn handles_legacy_semver_upgrades_flat_camera_plus_geometry_plus_extras_and_blend_order() {
    // Verify exact CM3 blend mode index order & case-insensitive normalization.
    assert_eq!(cm3_blend_mode_from_index(23), Some("BLEND_INVERT"));
    assert_eq!(cm3_blend_mode_from_index(24), Some("BLEND_INVERT_RGB"));
    assert_eq!(cm3_blend_mode_from_index(25), Some("BLEND_LINEARDODGE"));
    assert_eq!(cm3_blend_mode_from_index(34), Some("BLEND_LUMINOSITY"));
    assert_eq!(cm3_blend_mode_from_index(35), Some("BLEND_PLUS"));
    assert_eq!(
        normalize_blend_mode_token("blend_multiply"),
        "BLEND_MULTIPLY"
    );
    assert_eq!(
        normalize_blend_mode_token("BLEND_COLOR_DODGE"),
        "BLEND_COLORDODGE"
    );
    assert_eq!(normalize_blend_mode_token("blend_add"), "BLEND_PLUS");

    // Legacy CM3 1.0.21 project with pre-core64 clip offset, pre-core43 top-level media,
    // pre-core60 media.title, legacy flat type:6 Camera+, and Geometry+ capsule/tube/gear/helix/spline.
    let project_json = serde_json::json!({
        "media": [{ "title": "Old Media Title", "icon": "film" }],
        "sequence": {
            "properties": { "name": "OldSeq", "rate": 30 },
            "videoTracks": [{
                "clips": [{
                    "start": 0,
                    "length": 60,
                    "offset": 30,
                    "name": "OldClip",
                    "object": {
                        "type": 4,
                        "properties": { "name": "OldScene" },
                        "objects": [
                            {
                                "type": 6,
                                "objectType": 1,
                                "properties": {
                                    "name": "LegacyCamPlus",
                                    "focalLength": 50.0,
                                    "dof": 1,
                                    "dofAperture": 5.0,
                                    "dofFocusDistance": 95.0
                                }
                            },
                            {
                                "type": "zoidium:geometry-plus/capsule",
                                "properties": { "name": "Cap", "radius": 6.0, "height": 30.0, "segments": 10, "radialSegments": 20 }
                            },
                            {
                                "type": "zoidium:geometry-plus/tube",
                                "properties": { "name": "MyTube", "outerRadius": 12.0, "innerRadius": 8.0 },
                                "material": { "type": "singlecolor", "properties": { "color": [0.2, 0.3, 0.4] } }
                            },
                            { "type": "zoidium:geometry-plus/gear", "properties": { "name": "MyGear" } },
                            { "type": "zoidium:geometry-plus/helix", "properties": { "name": "MyHelix" } },
                            { "type": "zoidium:geometry-plus/spline", "properties": { "name": "MySpline", "interpolation": 2, "gradientSpace": 1, "caps": 2, "capStyle": 1 } }
                        ]
                    }
                }]
            }],
            "audioTracks": []
        }
    });
    let archive = build_pz_bytes(&[
        ("meta", br#"{"version":"1.0.21"}"#),
        ("project", &serde_json::to_vec(&project_json).unwrap()),
    ]);
    let imported = import_pz_from_bytes(&archive).unwrap();
    let proj = imported.project;
    assert!(
        imported.warnings.is_empty(),
        "warnings: {:?}",
        imported.warnings
    );
    assert_eq!(proj.imported_from_pz_version, Some(21));
    assert_eq!(proj.media[0].name, "Old Media Title");

    let clip = &proj.sequence.video_tracks[0].clips[0];
    assert_eq!(clip.name, "OldClip");
    // Pre-core64 offset=30 @ 30fps => time_curve starts at 1.0s and ends at 3.0s, animated=false.
    assert!(!clip.time_curve.animated);
    assert!((clip.time_curve.keyframes[0].value.as_f64().unwrap() - 1.0).abs() < 1e-9);
    assert!((clip.time_curve.keyframes[1].value.as_f64().unwrap() - 3.0).abs() < 1e-9);

    let LayerKind::Scene3D { ref objects, .. } = clip.layer.kind else {
        panic!("expected Scene3D");
    };
    let Object3DKind::Camera(ref cam) = objects[0].kind else {
        panic!("expected Camera");
    };
    assert!((cam.focal_length.value.as_f64().unwrap() - 50.0).abs() < 1e-9);
    let dof = cam.dof.as_ref().expect("legacy flat dof migrated");
    assert!(dof.enabled);
    assert!((dof.aperture.value.as_f64().unwrap() - 5.0).abs() < 1e-9);
    assert!((dof.focus_distance.value.as_f64().unwrap() - 95.0).abs() < 1e-9);

    // Capsule total height=30, radius=6 => straight length = 30 - 12 = 18.
    assert!(matches!(
        objects[1].kind,
        Object3DKind::Shape3D(Shape3DKind::Capsule {
            radius: 6.0,
            length: 18.0,
            cap_segments: 10,
            radial_segments: 20,
            ..
        })
    ));
    // Tube, Gear, Helix, Spline all import natively as Shape3D (never Dummy!) and preserve material.
    assert!(matches!(
        objects[2].kind,
        Object3DKind::Shape3D(Shape3DKind::Tube {
            outer_radius: 12.0,
            inner_radius: 8.0,
            ..
        })
    ));
    assert!(matches!(
        objects[2].material,
        Some(MaterialSpec::SingleColor { .. })
    ));
    assert!(matches!(
        objects[3].kind,
        Object3DKind::Shape3D(Shape3DKind::Gear { teeth: 12, .. })
    ));
    assert!(matches!(
        objects[4].kind,
        Object3DKind::Shape3D(Shape3DKind::Helix { .. })
    ));
    assert!(matches!(
        objects[5].kind,
        Object3DKind::Shape3D(Shape3DKind::Spline { ref points, .. }) if points.len() == 3
    ));
    let Object3DKind::Shape3D(Shape3DKind::Spline {
        ref interpolation,
        ref gradient_space,
        ref caps,
        ref cap_style,
        ..
    }) = objects[5].kind
    else {
        panic!("expected spline");
    };
    assert_eq!(interpolation, "2");
    assert_eq!(gradient_space, "1");
    assert_eq!(caps, "2");
    assert_eq!(cap_style, "1");

    // Verify rebase_time_curve_for_clipped_prefix respects Hold (tween=0) & EaseIn (tween=2).
    let mut hold_curve = PropertyTrack {
        animated: true,
        expression: None,
        static_behavior: StaticBehavior::Linear,
        value: PropertyValue::Number(0.0),
        keyframes: vec![
            PropertyKeyframe::from_cm3_tween(
                0.0,
                PropertyValue::Number(2.0),
                1,
                [[-10.0, 0.0], [10.0, 0.0]],
                true,
            ),
            PropertyKeyframe::from_cm3_tween(
                20.0,
                PropertyValue::Number(8.0),
                0,
                [[-10.0, 0.0], [10.0, 0.0]],
                true,
            ),
        ],
        channels: Vec::new(),
    };
    rebase_time_curve_for_clipped_prefix(&mut hold_curve, 10.0, 10.0, 30);
    // Hold segment [0..20] holds value 2.0 at frame 10 (not linear midpoint 5.0!).
    assert!((hold_curve.keyframes[0].value.as_f64().unwrap() - 2.0).abs() < 1e-9);
}
