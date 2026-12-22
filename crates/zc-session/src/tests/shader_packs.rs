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
            .default_value
            .as_str()
            .is_some_and(|s| s.contains("TintColor"))
    );
    assert_eq!(fx.properties["Amount"].default_value, json!(0.75));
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
    assert_eq!(grp.properties["MasterMix"].default_value, json!(0.6));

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
            .default_value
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
        session.document().find_effect(&blur_id).unwrap().properties["strength"].default_value,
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

#[test]
fn project_with_imported_pack_effects_round_trips_without_pack_installed() {
    let mut author_session = Session::new();
    let prepared =
        import_pack_from_zip_bytes(&build_clean_room_pack_zip(), validate_pack_shader_glsl)
            .expect("pack must import");
    author_session
        .plugins
        .install_shader_pack(prepared.pack, true)
        .expect("install pack");

    let clip_id = author_session.document().video_tracks[0].clips[0]
        .id
        .clone();
    author_session
        .execute(Command::AddEffect {
            clip_id: clip_id.clone(),
            kind: "zoidcraft:studio-test-pack/soft-tint".to_owned(),
            name: None,
        })
        .expect("add standalone effect");
    author_session
        .execute(Command::AddEffect {
            clip_id,
            kind: "zoidcraft:studio-test-pack/group/tint-and-blur".to_owned(),
            name: None,
        })
        .expect("add group preset");

    author_session.sync_document_to_project();
    assert!(
        author_session
            .project
            .plugin_requirements
            .contains("studio-test-pack")
    );

    // Save to `.zcraft` bytes and open on another computer (fresh PluginRegistry without the pack).
    let zcraft_bytes =
        zc_project::save_zcraft_to_bytes(&author_session.project).expect("save .zcraft");
    let loaded_project = zc_project::load_zcraft_from_bytes(&zcraft_bytes).expect("load .zcraft");

    let fresh_registry = zc_plugin::PluginRegistry::new();
    assert!(fresh_registry.get("studio-test-pack").is_none());
    let missing = fresh_registry.missing_required_plugins(&loaded_project.plugin_requirements);
    assert!(
        missing.contains(&"studio-test-pack".to_owned()),
        "missing pack must trigger required plugin notice: {missing:?}"
    );

    let mut opened_session = Session::from_project(loaded_project.clone(), fresh_registry);
    let effects = &opened_session.document().video_tracks[0].clips[0].effects;
    assert_eq!(effects.len(), 2);

    // Standalone effect still carries its GLSL, controls, metadata, and pack provenance untouched.
    assert_eq!(effects[0].kind, "customshader");
    assert_eq!(effects[0].name, "Soft Tint");
    assert_eq!(
        effects[0].pack_plugin_id.as_deref(),
        Some("studio-test-pack")
    );
    let carried_glsl = effects[0].properties["fragShader"]
        .default_value
        .as_str()
        .unwrap();
    assert!(carried_glsl.contains("TintColor"));
    validate_pack_shader_glsl(carried_glsl)
        .expect("carried shader must compile on another machine");
    assert_eq!(effects[0].properties["Amount"].default_value, json!(0.75));
    let meta = opened_session
        .document()
        .property_metadata(&effects[0].id, "Amount")
        .expect("control metadata must survive save/load");
    assert_eq!(meta["type"]["zoidiumShader"]["kind"], json!("slider"));

    // Group preset still carries its children and shader untouched.
    assert_eq!(effects[1].kind, "effectgroup");
    assert_eq!(
        effects[1].pack_plugin_id.as_deref(),
        Some("studio-test-pack")
    );
    let children = opened_session
        .document()
        .effect_group_children
        .get(&effects[1].id)
        .expect("group children must survive save/load");
    assert_eq!(children.len(), 2);
    let child_glsl = children[0].properties["fragShader"]
        .default_value
        .as_str()
        .unwrap();
    validate_pack_shader_glsl(child_glsl).expect("group child shader must compile");

    // Re-syncing without the pack installed must never drop effects or plugin_requirements.
    opened_session.sync_document_to_project();
    assert!(
        opened_session
            .project
            .plugin_requirements
            .contains("studio-test-pack")
    );
    assert_eq!(
        opened_session.project.sequence.video_tracks[0].clips[0]
            .layer
            .effects
            .len(),
        2
    );
}
