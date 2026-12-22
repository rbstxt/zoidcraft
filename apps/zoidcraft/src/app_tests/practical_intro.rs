//! Shared realistic intro-project fixture used by viewport tests and the UI tour.

use super::*;

/// Stable identifiers for the important clips, objects, and effects in [`build_practical_intro_session`].
pub(crate) struct PracticalIntroScene {
    pub session: Session,
    pub scene_clip_id: String,
    pub camera_id: String,
    pub text3d_id: String,
    pub bloom_effect_id: String,
    pub text2d_clip_id: String,
    pub shape_plus_clip_id: String,
}

/// Builds the multi-track 3D + 2D intro project used for realistic rendering and UI inspection.
pub(crate) fn build_practical_intro_session() -> PracticalIntroScene {
    let mut session = Session::new();
    for pid in [
        "particles-plus",
        "repeater-plus",
        "effector-plus",
        "shape-plus",
        "camera-plus",
        "material-plus",
        "sglow-hq-v2-preview",
    ] {
        let _ = session.plugins.enable(pid);
    }
    session
        .execute(Command::SetProjectName {
            name: "Practical Intro Test".to_owned(),
        })
        .expect("project name");
    session
        .execute(Command::SetResolution {
            width: 640,
            height: 360,
        })
        .expect("resolution");
    session.execute(Command::SetFps { fps: 60.0 }).expect("fps");
    session
        .execute(Command::SetSequenceLength { frames: 180.0 })
        .expect("sequence length");

    // Track 0 (V1): Reuse the default 3D Scene clip if present, or create one.
    let scene_clip_id = if let Some(existing) = session
        .document()
        .video_tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.kind == "scene")
    {
        existing.id.clone()
    } else {
        let v0 = session.document().video_tracks[0].id.clone();
        session
            .execute(Command::AddClip {
                track_id: v0,
                kind: "scene".to_owned(),
                name: Some("Intro 3D Scene".to_owned()),
                start: 0.0,
                length: 180.0,
            })
            .expect("add 3d scene")["clip_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    // Find or create Scene Camera and animate zoom-in (Z: 125 -> 62 -> 52).
    let cam_id = if let Some(existing_cam) = session
        .document()
        .video_tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == scene_clip_id)
        .and_then(|c| {
            c.objects_3d
                .iter()
                .find(|o| o.kind.to_ascii_lowercase().contains("camera"))
        }) {
        existing_cam.id.clone()
    } else {
        session
            .execute(Command::AddObject3D {
                clip_id: scene_clip_id.clone(),
                kind: "PerspectiveCamera".to_owned(),
                name: Some("Main Camera".to_owned()),
                parent_id: None,
            })
            .expect("add camera")["object_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    for (f, pos) in [
        (0.0, [0.0, 12.0, 145.0]),
        (45.0, [6.0, 4.0, 88.0]),
        (120.0, [-6.0, 2.0, 76.0]),
    ] {
        session
            .execute(Command::SetKeyframe {
                target_id: cam_id.clone(),
                property: "position".to_owned(),
                frame: f,
                value: json!(pos),
                tween: Some(3),
            })
            .expect("camera keyframe");
    }

    // Reuse default Text3D object if present (or add one) and configure "ZOIDCRAFT" + SourceCodePro + Bevel + rotation.
    let text3d_id = if let Some(existing_text) = session
        .document()
        .video_tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == scene_clip_id)
        .and_then(|c| {
            c.objects_3d
                .iter()
                .find(|o| o.kind.to_ascii_lowercase().contains("text"))
        }) {
        existing_text.id.clone()
    } else {
        session
            .execute(Command::AddObject3D {
                clip_id: scene_clip_id.clone(),
                kind: "Text3D".to_owned(),
                name: Some("Hero Title".to_owned()),
                parent_id: None,
            })
            .expect("add Text3D")["object_id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    session
        .execute(Command::SetPropertyValue {
            target_id: text3d_id.clone(),
            property: "text".to_owned(),
            value: json!("ZOIDCRAFT"),
        })
        .expect("set 3d text");
    session
        .execute(Command::SetPropertyValue {
            target_id: text3d_id.clone(),
            property: "font".to_owned(),
            value: json!("SourceCodePro-Regular.ttf"),
        })
        .expect("set 3d font");
    session
        .execute(Command::SetPropertyValue {
            target_id: text3d_id.clone(),
            property: "bevel".to_owned(),
            value: json!(true),
        })
        .expect("enable bevel");
    for (f, rot) in [(0.0, [0.0, -0.5, 0.0]), (90.0, [0.0, 0.25, 0.0])] {
        session
            .execute(Command::SetKeyframe {
                target_id: text3d_id.clone(),
                property: "rotation".to_owned(),
                frame: f,
                value: json!(rot),
                tween: Some(4),
            })
            .expect("text3d rot kf");
    }

    // Add 3D Directional + Ambient light so 3D PBR meshes (Ring Cube) and bevels catch crisp shading.
    let light_id = session
        .execute(Command::AddObject3D {
            clip_id: scene_clip_id.clone(),
            kind: "DirectionalLight".to_owned(),
            name: Some("Key Light".to_owned()),
            parent_id: None,
        })
        .expect("add DirectionalLight")["object_id"]
        .as_str()
        .unwrap()
        .to_owned();
    session
        .execute(Command::SetPropertyValue {
            target_id: light_id,
            property: "position".to_owned(),
            value: json!([40.0, 60.0, 80.0]),
        })
        .expect("light pos");
    let _amb_id = session
        .execute(Command::AddObject3D {
            clip_id: scene_clip_id.clone(),
            kind: "AmbientLight".to_owned(),
            name: Some("Fill Light".to_owned()),
            parent_id: None,
        })
        .expect("add AmbientLight");

    // Add 3D Particles+ burst with star_4 sprite preset (keeping valid GradientStop JSON for size/color).
    let part_id = session
        .execute(Command::AddObject3D {
            clip_id: scene_clip_id.clone(),
            kind: "Particles".to_owned(),
            name: Some("Sparkles".to_owned()),
            parent_id: None,
        })
        .expect("add Particles")["object_id"]
        .as_str()
        .unwrap()
        .to_owned();
    for (prop, val) in [
        ("position", json!([0.0, 0.0, -24.0])),
        ("particles.spritePreset", json!("star_4")),
        ("particles.rate", json!(45.0)),
        ("particles.vspread", json!([65.0, 38.0, 35.0])),
    ] {
        session
            .execute(Command::SetPropertyValue {
                target_id: part_id.clone(),
                property: prop.to_owned(),
                value: val,
            })
            .expect("set particle prop");
    }

    // Add Radial Repeater + Box child positioned behind the title.
    let rep_id = session
        .execute(Command::AddObject3D {
            clip_id: scene_clip_id.clone(),
            kind: "zoidium:repeater/radial".to_owned(),
            name: Some("Orbit Ring".to_owned()),
            parent_id: None,
        })
        .expect("add Radial Repeater")["object_id"]
        .as_str()
        .unwrap()
        .to_owned();
    session
        .execute(Command::SetPropertyValue {
            target_id: rep_id.clone(),
            property: "position".to_owned(),
            value: json!([0.0, 0.0, -32.0]),
        })
        .expect("repeater pos");
    let box_id = session
        .execute(Command::AddObject3D {
            clip_id: scene_clip_id.clone(),
            kind: "Box".to_owned(),
            name: Some("Ring Cube".to_owned()),
            parent_id: Some(rep_id),
        })
        .expect("add Box under repeater")["object_id"]
        .as_str()
        .unwrap()
        .to_owned();
    session
        .execute(Command::SetPropertyValue {
            target_id: box_id,
            property: "scale".to_owned(),
            value: json!([0.28, 0.28, 0.28]),
        })
        .expect("box scale");

    // Add Bloom + RGB Shift effects to the 3D scene clip.
    let bloom_id = session
        .execute(Command::AddEffect {
            clip_id: scene_clip_id.clone(),
            kind: "bloom".to_owned(),
            name: Some("Bloom".to_owned()),
        })
        .expect("add bloom")["effect_id"]
        .as_str()
        .unwrap()
        .to_owned();
    session
        .execute(Command::SetPropertyValue {
            target_id: bloom_id.clone(),
            property: "amount".to_owned(),
            value: json!(1.1),
        })
        .expect("bloom amount");

    let rgb_id = session
        .execute(Command::AddEffect {
            clip_id: scene_clip_id.clone(),
            kind: "rgbshift".to_owned(),
            name: Some("RGB Shift".to_owned()),
        })
        .expect("add rgbshift")["effect_id"]
        .as_str()
        .unwrap()
        .to_owned();
    session
        .execute(Command::SetPropertyValue {
            target_id: rgb_id.clone(),
            property: "amount".to_owned(),
            value: json!(4.5),
        })
        .expect("rgbshift amount");

    // Track 1: 2D Subtitle Text with Geist Mono font positioned below the 3D title.
    let v1 = session
        .execute(Command::AddVideoTrack {
            name: Some("V2 Subtitle".to_owned()),
        })
        .expect("create V2")["track_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let text2d_clip_id = session
        .execute(Command::AddClip {
            track_id: v1,
            kind: "text".to_owned(),
            name: Some("Subtitle".to_owned()),
            start: 15.0,
            length: 165.0,
        })
        .expect("add text2d")["clip_id"]
        .as_str()
        .unwrap()
        .to_owned();
    session
        .execute(Command::SetPropertyValue {
            target_id: text2d_clip_id.clone(),
            property: "text".to_owned(),
            value: json!("MOTION ENGINE v0.2"),
        })
        .expect("set 2d text");
    session
        .execute(Command::SetPropertyValue {
            target_id: text2d_clip_id.clone(),
            property: "font".to_owned(),
            value: json!("GeistMono-Regular.ttf"),
        })
        .expect("set 2d font");
    session
        .execute(Command::SetPropertyValue {
            target_id: text2d_clip_id.clone(),
            property: "position".to_owned(),
            value: json!([0.0, -95.0]),
        })
        .expect("set 2d position");
    session
        .execute(Command::SetPropertyValue {
            target_id: text2d_clip_id.clone(),
            property: "fontSize".to_owned(),
            value: json!(24.0),
        })
        .expect("set 2d size");

    // Track 2: Shape+ sleek cyan accent frame (stroke only so it frames the intro cleanly).
    let v2 = session
        .execute(Command::AddVideoTrack {
            name: Some("V3 Shape+".to_owned()),
        })
        .expect("create V3")["track_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let shape_plus_id = session
        .execute(Command::AddClip {
            track_id: v2,
            kind: "zoidium:shape-plus/shape-layer".to_owned(),
            name: Some("Accent Frame".to_owned()),
            start: 0.0,
            length: 180.0,
        })
        .expect("add Shape+")["clip_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let shape_plus_uuid = Uuid::parse_str(&shape_plus_id).expect("shape plus uuid");
    session
        .execute(Command::UpdateShapePlusPayload {
            clip_id: shape_plus_uuid,
            payload: json!({
                "schemaVersion": 1,
                "renderVersion": 1,
                "nextId": 5,
                "contents": [
                    {
                        "id": "s1",
                        "kind": "group",
                        "properties": {
                            "name": "Accent Border",
                            "enabled": 1,
                            "anchor": [0.0, 0.0],
                            "position": [0.0, 0.0],
                            "scale": [1.0, 1.0],
                            "rotation": 0.0,
                            "opacity": 0.85
                        },
                        "contents": [
                            {
                                "id": "s2",
                                "kind": "rectangle",
                                "properties": {
                                    "name": "Frame",
                                    "enabled": 1,
                                    "size": [580.0, 310.0],
                                    "position": [0.0, 0.0],
                                    "roundness": 12.0
                                }
                            },
                            {
                                "id": "s4",
                                "kind": "fill",
                                "properties": {
                                    "name": "Dark Fill",
                                    "enabled": 0,
                                    "color": [0.01, 0.05, 0.08],
                                    "opacity": 0.35
                                }
                            },
                            {
                                "id": "s3",
                                "kind": "stroke",
                                "properties": {
                                    "name": "Cyan Border",
                                    "enabled": 1,
                                    "color": [0.25, 0.85, 1.0],
                                    "opacity": 0.9,
                                    "width": 2.5
                                }
                            }
                        ]
                    }
                ]
            }),
        })
        .expect("configure Shape+ cyan border");

    PracticalIntroScene {
        session,
        scene_clip_id,
        camera_id: cam_id,
        text3d_id,
        bloom_effect_id: bloom_id,
        text2d_clip_id,
        shape_plus_clip_id: shape_plus_id,
    }
}
