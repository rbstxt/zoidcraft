use super::*;

#[test]
fn imports_tar_with_pax_global_header_pz_prefix_semver_plugins_and_asset_kinds() {
    use std::io::Write as _;

    let png_bytes = b"\x89PNG\r\n\x1a\nFAKEPNG";
    let font_bytes = b"\x00\x01\x00\x00FAKETTF";
    let audio_bytes = b"OggSFAKEOGG";
    let key_png = crate::sha256::cm3_asset_key(png_bytes);
    let key_font = crate::sha256::cm3_asset_key(font_bytes);
    let key_audio = crate::sha256::cm3_asset_key(audio_bytes);

    let meta_bytes = br#"{"version":"1.0.102"}"#;
    let project_json = serde_json::json!({
        "plugins": [
            { "id": "camera-plus", "name": "Camera+", "features": ["dof", "vibrate"] },
            { "id": "material-plus", "materials": ["pbrplus", "matcap"] }
        ],
        "assets": {
            &key_png: { "source": 1, "external": false, "filename": "hero.png", "size": png_bytes.len(), "sha256": &key_png },
            &key_font: { "source": 1, "external": false, "filename": "blob_without_ext", "size": font_bytes.len(), "sha256": &key_font },
            &key_audio: { "source": 1, "external": false, "filename": "track_no_ext", "size": audio_bytes.len(), "sha256": &key_audio },
            "deadbeefdeadbeefdeadbeefdeadbeef": { "source": 1, "external": false, "filename": "gone.png", "size": 10 }
        },
        "media": [
            {
                "properties": { "name": "Hero Image", "icon": "image" },
                "baseType": "image",
                "assets": [&key_png],
                "thumbnail": { "invalid": true }
            }
        ],
        "sequence": {
            "properties": { "name": "Sequence", "rate": 29.97, "markers": { "keyframes": [{ "frame": 10, "value": 5 }] } },
            "videoTracks": [{
                "type": 0,
                "zoidiumSolo": true,
                "zoidiumLocked": true,
                "_zoidiumLayerInputId": "track-1",
                "clips": [{
                    "start": 0,
                    "length": 60,
                    "properties": { "name": "ImgClip" },
                    "object": {
                        "type": 3,
                        "properties": {
                            "name": "Hero",
                            "blending": 25,
                            "childProperties": { "image": &key_png }
                        },
                        "effects": [{
                            "type": "bloom",
                            "zoidiumBypassed": true,
                            "properties": { "enabled": 1 }
                        }]
                    }
                }]
            }],
            "audioTracks": [{
                "type": 1,
                "enabled": false,
                "zoidiumSolo": false,
                "zoidiumLocked": true,
                "clips": [{
                    "start": 0,
                    "length": 60,
                    "properties": { "name": "BGM", "media": &key_audio },
                    "object": { "type": 0, "customTag": "kept", "properties": { "volume": 1.0 } }
                }]
            }]
        }
    });
    let project_bytes = serde_json::to_vec(&project_json).unwrap();
    let zoidium_json = serde_json::json!({
        "version": 1,
        "name": "Real Zoidium Project",
        "missingAssets": ["deadbeefdeadbeefdeadbeefdeadbeef"],
        "integrity": {
            "meta": { "size": meta_bytes.len(), "sha256": sha256_hex(meta_bytes) },
            "project": { "size": project_bytes.len(), "sha256": sha256_hex(&project_bytes) }
        }
    });
    let zoidium_bytes = serde_json::to_vec(&zoidium_json).unwrap();

    // Build TAR with a PAX global header (`g`) and `pz/` prefix on all entries.
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = tar::Builder::new(encoder);
    let mut pax = tar::Header::new_ustar();
    pax.set_entry_type(tar::EntryType::XGlobalHeader);
    let pax_body = b"20 comment=zoidium\n";
    pax.set_size(pax_body.len() as u64);
    pax.set_mode(0o644);
    pax.set_cksum();
    builder
        .append_data(&mut pax, "pax_global_header", &pax_body[..])
        .unwrap();

    for (path, data) in [
        ("pz/meta", meta_bytes.as_slice()),
        ("pz/project", project_bytes.as_slice()),
        ("pz/zoidium.json", zoidium_bytes.as_slice()),
        (&format!("pz/{key_png}"), png_bytes.as_slice()),
        (&format!("pz/{key_font}"), font_bytes.as_slice()),
        (&format!("pz/{key_audio}"), audio_bytes.as_slice()),
    ] {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_cksum();
        builder.append_data(&mut h, path, data).unwrap();
    }
    let mut inner = builder.into_inner().unwrap();
    inner.flush().unwrap();
    let archive = inner.finish().unwrap();

    let imported = import_pz_from_bytes(&archive).expect("import pz/ + PAX g archive");
    let proj = imported.project;

    // No integrity mismatch or unexpected missing asset warnings.
    assert!(
        imported.warnings.is_empty(),
        "warnings: {:?}",
        imported.warnings
    );
    assert_eq!(proj.name, "Real Zoidium Project");
    assert_eq!(proj.imported_from_pz_version, Some(102));
    assert_eq!(
        proj.preserved.get("imported_from_pz_version_str"),
        Some(&Value::String("1.0.102".to_owned()))
    );
    assert!(proj.plugin_requirements.contains("camera-plus"));
    assert!(proj.plugin_requirements.contains("material-plus"));

    // AssetKind inferred accurately even though JSON had no `"type"` key.
    let sha_png = sha256_hex(png_bytes);
    let sha_font = sha256_hex(font_bytes);
    let sha_audio = sha256_hex(audio_bytes);
    assert_eq!(proj.assets[&sha_png].kind, AssetKind::Image);
    assert_eq!(proj.assets[&sha_font].kind, AssetKind::Font);
    assert_eq!(proj.assets[&sha_audio].kind, AssetKind::Av);

    // Media item parsed with real CM3 keys, remapped asset ID, and non-string thumbnail stripped.
    assert_eq!(proj.media[0].name, "Hero Image");
    assert_eq!(proj.media[0].asset_id.as_deref(), Some(sha_png.as_str()));
    assert_eq!(proj.media[0].kind, AssetKind::Image);
    assert!(!proj.media[0].preserved.contains_key("thumbnail"));

    // Fractional FPS, numeric marker, track solo/lock, audio enabled=false -> muted=true, layer input id.
    assert_eq!(proj.sequence.fps, 30);
    assert!((proj.sequence.exact_fps.unwrap() - 29.97).abs() < 1e-9);
    assert_eq!(proj.sequence.markers[0].label, "5");
    assert!(proj.sequence.video_tracks[0].solo);
    assert!(proj.sequence.video_tracks[0].locked);
    assert_eq!(
        proj.sequence
            .track_layer_input_ids
            .get(&proj.sequence.video_tracks[0].id)
            .map(String::as_str),
        Some("track-1")
    );
    assert!(!proj.sequence.audio_tracks[0].enabled);
    assert!(proj.sequence.audio_tracks[0].muted);
    assert!(proj.sequence.audio_tracks[0].locked);
    assert_eq!(
        proj.sequence.audio_tracks[0].clips[0]
            .audio
            .preserved
            .get("object.customTag"),
        Some(&Value::from("kept"))
    );

    // Blending index 25 => CM3 BLEND_LINEARDODGE (after 23=INVERT, 24=INVERT_RGB).
    let clip = &proj.sequence.video_tracks[0].clips[0];
    assert_eq!(clip.layer.blending, "BLEND_LINEARDODGE");
    assert!(!clip.time_curve.animated);
    assert!(
        proj.sequence
            .bypassed_effects
            .contains(&clip.layer.effects[0].id)
    );
}

#[test]
fn imports_precomp_plus_shape_plus_zoidium_masks_and_camera_layer() {
    let font_bytes = b"OTTOFAKEFONT";
    let tex_bytes = b"\x89PNG\r\n\x1a\nCOMPIMG";
    let key_font = crate::sha256::cm3_asset_key(font_bytes);
    let key_tex = crate::sha256::cm3_asset_key(tex_bytes);

    let project_json = serde_json::json!({
        "assets": {
            &key_font: { "source": 1, "external": false, "filename": "font.otf" },
            &key_tex: { "source": 1, "external": false, "filename": "comp.png" }
        },
        "media": [{
            "baseType": "track",
            "isComp": true,
            "compLength": 90,
            "properties": { "name": "Nested Comp" },
            "comp": { "id": "comp-hero-1", "clipLinks": null },
            "data": [{
                "type": 0,
                "clips": [{
                    "start": 0,
                    "length": 90,
                    "properties": { "name": "CompImg" },
                    "object": {
                        "type": 3,
                        "properties": { "name": "InnerImg", "childProperties": { "image": &key_tex } }
                    }
                }]
            }]
        }],
        "sequence": {
            "properties": { "name": "Main", "resolution": [1920, 1080], "rate": 30 },
            "videoTracks": [{
                "type": 0,
                "clips": [
                    {
                        "start": 0,
                        "length": 60,
                        "properties": { "name": "PrecompClip" },
                        "object": {
                            "type": 2,
                            "compId": "comp-hero-1",
                            "offset": 15,
                            "properties": { "name": "Precomp Layer", "blending": { "value": "blend_screen" } },
                            "objects": []
                        }
                    },
                    {
                        "start": -10,
                        "length": 50,
                        "properties": { "name": "ShapePlusClip" },
                        "object": {
                            "type": "zoidium:shape-plus/shape-layer",
                            "schemaVersion": 1,
                            "properties": { "name": "Vector+", "depth": { "animated": true, "keyframes": [{ "frame": 15, "value": 25.0 }] } },
                            "contents": [{
                                "id": "t1",
                                "kind": "text",
                                "properties": {
                                    "font": &key_font,
                                    "opacity": { "animated": true, "keyframes": [{ "frame": 20, "value": 0.5 }] }
                                }
                            }],
                            "zoidiumMasks": [{
                                "id": "m1",
                                "kind": "path",
                                "mode": "subtract",
                                "feather": 12.5,
                                "expansion": -4.0,
                                "opacity": 0.8,
                                "invert": 1,
                                "vertexIds": ["v1"],
                                "vertexModes": { "v1": "smooth" },
                                "properties": {
                                    "name": "Mask 1",
                                    "enabled": 1,
                                    "closed": 1,
                                    "path": {
                                        "animated": true,
                                        "keyframes": [{ "frame": 15, "value": [10, 20, 0, 0, 0, 0], "tween": 1 }]
                                    }
                                }
                            }]
                        }
                    },
                    {
                        "start": -5,
                        "length": 45,
                        "properties": { "name": "CamLayerClip" },
                        "object": {
                            "type": 9,
                            "properties": { "name": "Camera Layer" },
                            "objects": [{
                                "type": "zoidium:camera-plus/camera",
                                "schemaVersion": 1,
                                "properties": {
                                    "name": "Hero Cam+",
                                    "active": 1,
                                    "position": { "animated": true, "keyframes": [{ "frame": 10, "value": [1, 2, 90] }] },
                                    "projection": "perspective",
                                    "focalLength": { "animated": true, "keyframes": [{ "frame": 10, "value": 50.0 }] },
                                    "filmGate": 24.89,
                                    "zoom": 1.25,
                                    "filmOffsetX": 5.0,
                                    "filmOffsetY": -3.0,
                                    "depthOfField": {
                                        "enabled": 1,
                                        "focusDistance": 120.0,
                                        "aperture": 6.5,
                                        "focusAreaWidth": 20.0,
                                        "nearBlurLevel": 150.0,
                                        "farBlurLevel": 80.0
                                    },
                                    "vibrate": {
                                        "enabled": 1,
                                        "regularPulse": 1,
                                        "relative": 1,
                                        "seed": 42,
                                        "enablePosition": 1,
                                        "positionAmplitude": [2, 3, 4],
                                        "positionFrequency": 3.5,
                                        "enableRotation": 1,
                                        "rotationAmplitude": [5, 6, 7],
                                        "rotationFrequency": 1.5
                                    },
                                    "motionBlur": { "enabled": 1, "samples": 6, "shutter": 0.75 }
                                }
                            }]
                        }
                    }
                ]
            }]
        }
    });

    let archive = build_pz_bytes(&[
        ("project", &serde_json::to_vec(&project_json).unwrap()),
        (&key_font, font_bytes),
        (&key_tex, tex_bytes),
    ]);
    let proj = import_pz_from_bytes(&archive).unwrap().project;

    assert!(proj.plugin_requirements.contains("precomp-plus"));
    assert!(proj.plugin_requirements.contains("shape-plus"));
    assert!(proj.plugin_requirements.contains("camera-plus"));

    // Precomp+ composition imported, asset key remapped inside composition, and PrecompRef linked + offset stored.
    let comp_uuid = proj.composition_ids["comp-hero-1"];
    let comp_seq = &proj.compositions[&comp_uuid];
    assert_eq!(comp_seq.name, "Nested Comp");
    let LayerKind::Image { ref image } = comp_seq.video_tracks[0].clips[0].layer.kind else {
        panic!("expected Image in comp");
    };
    assert_eq!(image.as_deref(), Some(sha256_hex(tex_bytes).as_str()));

    let precomp_clip = &proj.sequence.video_tracks[0].clips[0];
    assert_eq!(
        precomp_clip.layer.kind,
        LayerKind::PrecompRef {
            composition_id: comp_uuid
        }
    );
    assert_eq!(
        proj.sequence.precomp_offsets.get(&precomp_clip.layer.id),
        Some(&15.0)
    );
    assert_eq!(precomp_clip.layer.blending, "BLEND_SCREEN");

    // Shape+ layer unquoted plugin_type, remapped font inside contents[], keyframes shifted by -10,
    // and zoidiumMasks parsed + shifted by -10!
    let shape_clip = &proj.sequence.video_tracks[0].clips[1];
    let LayerKind::Plugin {
        ref plugin_type,
        ref payload,
    } = shape_clip.layer.kind
    else {
        panic!("expected Shape+ Plugin layer");
    };
    assert_eq!(plugin_type, "zoidium:shape-plus/shape-layer");
    assert_eq!(
        payload["contents"][0]["properties"]["font"].as_str(),
        Some(sha256_hex(font_bytes).as_str())
    );
    assert_eq!(
        payload["contents"][0]["properties"]["opacity"]["keyframes"][0]["frame"].as_f64(),
        Some(10.0)
    );
    let p3d = &proj.sequence.layer_3d_props[&shape_clip.layer.id];
    assert!((p3d.depth.keyframes[0].frame - 5.0).abs() < 1e-9);

    let masks = &proj.sequence.layer_masks[&shape_clip.layer.id];
    assert_eq!(masks.len(), 1);
    assert_eq!(masks[0].id, "m1");
    assert_eq!(masks[0].mode, MaskMode::Subtract);
    assert!(masks[0].invert);
    assert!(masks[0].closed);
    assert!((masks[0].feather - 12.5).abs() < 1e-9);
    assert!((masks[0].expansion - (-4.0)).abs() < 1e-9);
    assert!((masks[0].path.keyframes[0].frame - 5.0).abs() < 1e-9);

    // CameraLayer (type 9) preserved full Object3D in camera_layer_objects, parsed Camera+ fields, shifted by -5!
    let cam_clip = &proj.sequence.video_tracks[0].clips[2];
    let cam_objs = &proj.sequence.camera_layer_objects[&cam_clip.layer.id];
    assert_eq!(cam_objs.len(), 1);
    assert_eq!(cam_objs[0].name, "Hero Cam+");
    assert!((cam_objs[0].position.channels[0].keyframes[0].frame - 5.0).abs() < 1e-9);
    let Object3DKind::Camera(ref cam) = cam_objs[0].kind else {
        panic!("expected Camera+ Object3D");
    };
    assert!((cam.focal_length.keyframes[0].frame - 5.0).abs() < 1e-9);
    assert!((cam.film_gate - 24.89).abs() < 1e-9);
    assert!((cam.zoom.value.as_f64().unwrap() - 1.25).abs() < 1e-9);
    assert!((cam.film_offset_x.value.as_f64().unwrap() - 5.0).abs() < 1e-9);
    let dof = cam.dof.as_ref().expect("dof");
    assert!(dof.enabled);
    assert!((dof.aperture.value.as_f64().unwrap() - 6.5).abs() < 1e-9);
    assert!((dof.near_blur.value.as_f64().unwrap() - 150.0).abs() < 1e-9);
    let vib = cam.vibrate.as_ref().expect("vibrate");
    assert!(
        vib.enabled
            && vib.regular_pulse
            && vib.relative
            && vib.enable_position
            && vib.enable_rotation
    );
    assert_eq!(vib.seed, 42);
    assert!((vib.position_frequency.value.as_f64().unwrap() - 3.5).abs() < 1e-9);
    assert!((vib.rotation_frequency.value.as_f64().unwrap() - 1.5).abs() < 1e-9);
    let mb = cam.motion_blur.as_ref().expect("motion_blur");
    assert!(mb.enabled && mb.samples == 6);
}
