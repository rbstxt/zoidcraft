use serde_json::json;
use zc_plugin::{import_pack_from_zip_bytes, write_zip_entries};

use crate::{Command, Session, validate_pack_shader_glsl};

const SAMPLE_TINT_SHADER: &str = r#"
precision highp float;
varying vec2 vUvScaled;
uniform sampler2D tDiffuse;
uniform vec3 TintColor;
uniform float Amount;

void main() {
    vec4 bg = texture2D(tDiffuse, vUvScaled);
    vec3 rgb = mix(bg.rgb, bg.rgb * TintColor, clamp(Amount, 0.0, 1.0));
    gl_FragColor = vec4(rgb, bg.a);
}
"#;

const SAMPLE_PULSE_SHADER: &str = r#"
precision highp float;
varying vec2 vUvScaled;
uniform sampler2D tDiffuse;
uniform float PulseTime;

void main() {
    vec4 bg = texture2D(tDiffuse, vUvScaled);
    float boost = 0.85 + 0.15 * sin(PulseTime * 6.28318);
    gl_FragColor = vec4(bg.rgb * boost, bg.a);
}
"#;

fn build_clean_room_pack_zip() -> Vec<u8> {
    let manifest = serde_json::to_vec(&json!({
        "schemaVersion": 1,
        "id": "studio-test-pack",
        "name": "Studio Test Pack",
        "author": "ZoidCraft Test",
        "version": "1.0.0",
        "kind": "shader-pack",
        "category": "STUDIO TEST",
        "effects": [
            {
                "id": "soft-tint",
                "name": "Soft Tint",
                "category": "Color",
                "description": "Clean-room test tint shader",
                "shader": "./shaders/tint.glsl",
                "preset": "./effects/tint.json"
            }
        ],
        "groups": [
            {
                "id": "tint-and-blur",
                "name": "Tint & Blur Stack",
                "category": "Stacks",
                "description": "Editable two-effect stack",
                "preset": "./groups/tint-and-blur.json"
            }
        ]
    }))
    .unwrap();

    let tint_preset = serde_json::to_vec(&json!({
        "type": 1,
        "properties": { "name": "Soft Tint" },
        "customProperties": [
            {
                "type": { "custom": true, "dynamic": true, "type": 4 },
                "properties": { "name": "TintColor" },
                "animated": false,
                "keyframes": [{ "frame": 0, "value": [1.0, 0.5, 0.25], "tween": 1 }]
            },
            {
                "type": { "custom": true, "dynamic": true, "type": 0 },
                "properties": { "name": "Amount" },
                "animated": false,
                "keyframes": [{ "frame": 0, "value": 0.75, "tween": 1 }]
            }
        ]
    }))
    .unwrap();

    let controls = serde_json::to_vec(&json!({
        "soft-tint": {
            "Amount": { "kind": "slider", "min": 0.0, "max": 1.0 }
        }
    }))
    .unwrap();

    let group_preset = serde_json::to_vec(&json!({
        "type": 0,
        "properties": { "name": "Tint & Blur Stack" },
        "customProperties": [
            {
                "type": { "custom": true, "dynamic": true, "type": 0 },
                "properties": { "name": "MasterMix" },
                "animated": false,
                "keyframes": [{ "frame": 0, "value": 0.6, "tween": 1 }]
            }
        ],
        "objects": [
            {
                "type": 1,
                "properties": { "name": "Pulse Pass" },
                "_zoidiumShader": "./shaders/pulse.glsl",
                "customProperties": [
                    {
                        "type": { "custom": true, "dynamic": true, "type": 0 },
                        "properties": { "name": "PulseTime" },
                        "expression": "time",
                        "animated": true,
                        "keyframes": [{ "frame": 0, "value": 0.0, "tween": 1 }]
                    }
                ]
            },
            {
                "type": "blur",
                "properties": {
                    "name": "Finish Blur",
                    "strength": {
                        "animated": false,
                        "keyframes": [{ "frame": 0, "value": 6.0, "tween": 1 }]
                    }
                }
            }
        ]
    }))
    .unwrap();

    write_zip_entries(
        &[
            ("manifest.json", &manifest),
            ("shaders/tint.glsl", SAMPLE_TINT_SHADER.as_bytes()),
            ("shaders/pulse.glsl", SAMPLE_PULSE_SHADER.as_bytes()),
            ("effects/tint.json", &tint_preset),
            ("controls.json", &controls),
            ("groups/tint-and-blur.json", &group_preset),
        ],
        true,
    )
}

#[test]
fn imported_effect_and_group_preset_insert_editable_and_undo_in_one_step() {
    let mut session = Session::new();
    let prepared =
        import_pack_from_zip_bytes(&build_clean_room_pack_zip(), validate_pack_shader_glsl)
            .expect("clean-room pack must validate with custom-shader compiler");
    session
        .plugins
        .install_shader_pack(prepared.pack, true)
        .expect("install pack");

    let clip_id = session.document().video_tracks[0].clips[0].id.clone();

    // 1. Add standalone imported effect and verify controls + metadata.
    let add_fx = session
        .execute(Command::AddEffect {
            clip_id: clip_id.clone(),
            kind: "zoidcraft:studio-test-pack/soft-tint".to_owned(),
            name: None,
        })
        .expect("add imported shader effect");
    let fx_id = add_fx["effect_id"].as_str().unwrap().to_owned();
    let fx = session.document().find_effect(&fx_id).unwrap();
    assert_eq!(fx.kind, "customshader");
    assert_eq!(fx.name, "Soft Tint");
    assert!(
        fx.properties["fragShader"]
            .value
            .as_str()
            .is_some_and(|s| s.contains("TintColor"))
    );
    assert_eq!(fx.properties["Amount"].value, json!(0.75));
    let amount_meta = session
        .document()
        .property_metadata(&fx_id, "Amount")
        .expect("controls.json metadata must attach to custom property");
    assert_eq!(
        amount_meta["type"]["zoidiumShader"]["kind"],
        json!("slider")
    );

    // 2. Add group preset and verify it inserts as an editable EffectGroup stack in ONE undo step.
    let undo_before_group = session.history.undo_len();
    let add_grp = session
        .execute(Command::AddEffect {
            clip_id: clip_id.clone(),
            kind: "zoidcraft:studio-test-pack/group/tint-and-blur".to_owned(),
            name: None,
        })
        .expect("add imported group preset");
    assert_eq!(
        session.history.undo_len(),
        undo_before_group + 1,
        "inserting a multi-effect group preset must consume exactly one undo step"
    );
    let grp_id = add_grp["effect_id"].as_str().unwrap().to_owned();
    let grp = session.document().find_effect(&grp_id).unwrap();
    assert_eq!(grp.kind, "effectgroup");
    assert_eq!(grp.name, "Tint & Blur Stack");
    assert_eq!(grp.properties["MasterMix"].value, json!(0.6));

    let children = session
        .document()
        .effect_group_children
        .get(&grp_id)
        .expect("group preset children must be populated");
    assert_eq!(children.len(), 2);
    assert_eq!(children[0].kind, "customshader");
    assert_eq!(children[0].name, "Pulse Pass");
    assert_eq!(
        children[0].properties["PulseTime"].expression.as_deref(),
        Some("time")
    );
    assert!(
        children[0].properties["fragShader"]
            .value
            .as_str()
            .is_some_and(|s| s.contains("PulseTime"))
    );
    assert_eq!(children[1].kind, "blur");
    assert_eq!(children[1].name, "Finish Blur");

    // Child inside the group is directly editable.
    let blur_id = children[1].id.clone();
    session
        .execute(Command::SetPropertyValue {
            target_id: blur_id.clone(),
            property: "strength".to_owned(),
            value: json!(12.0),
        })
        .expect("child effect inside group preset must be editable");
    assert_eq!(
        session.document().find_effect(&blur_id).unwrap().properties["strength"].value,
        json!(12.0)
    );

    // Undo the edit, then a single Undo removes the entire group preset and its children.
    session.execute(Command::Undo).expect("undo child edit");
    session.execute(Command::Undo).expect("undo group insert");
    assert!(session.document().find_effect(&grp_id).is_none());
    assert!(
        !session
            .document()
            .effect_group_children
            .contains_key(&grp_id)
    );

    // Redo restores the entire group preset and its children in one step.
    session.execute(Command::Redo).expect("redo group insert");
    assert!(session.document().find_effect(&grp_id).is_some());
    assert_eq!(
        session
            .document()
            .effect_group_children
            .get(&grp_id)
            .map(Vec::len),
        Some(2)
    );
}
