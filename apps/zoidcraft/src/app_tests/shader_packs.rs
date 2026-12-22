use super::*;
use crate::ui::panels::build_effect_picker_items;

const CLEAN_GAIN_GLSL: &str = r#"
precision highp float;
varying vec2 vUvScaled;
uniform sampler2D tDiffuse;
uniform float Gain;
void main() {
    vec4 bg = texture2D(tDiffuse, vUvScaled);
    gl_FragColor = vec4(bg.rgb * Gain, bg.a);
}
"#;

const CLEAN_INVERT_GLSL: &str = r#"
precision highp float;
varying vec2 vUvScaled;
uniform sampler2D tDiffuse;
void main() {
    vec4 bg = texture2D(tDiffuse, vUvScaled);
    gl_FragColor = vec4(vec3(bg.a) - bg.rgb, bg.a);
}
"#;

fn unique_test_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zc_{label}_{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn import_reimport_remove_and_broken_entry_skip_workflow() {
    let tmp = unique_test_dir("pack_lifecycle");
    let packs_dir = tmp.join("packs");

    // Version 1 contains one valid shader effect and one broken shader entry.
    let manifest_v1 = serde_json::to_vec(&json!({
        "schemaVersion": 1,
        "id": "custom-fx-pack",
        "name": "Custom FX Pack",
        "author": "Tester",
        "version": "1.0.0",
        "category": "CUSTOM FX",
        "effects": [
            {
                "id": "gain",
                "name": "Gain",
                "category": "Tone",
                "description": "Multiplies RGB by Gain",
                "shader": "shaders/gain.glsl"
            },
            {
                "id": "broken-fx",
                "name": "Broken FX",
                "category": "Tone",
                "shader": "shaders/broken.glsl"
            }
        ]
    }))
    .unwrap();
    let zip_v1 = zc_plugin::write_zip_entries(
        &[
            ("manifest.json", &manifest_v1),
            ("shaders/gain.glsl", CLEAN_GAIN_GLSL.as_bytes()),
            ("shaders/broken.glsl", b"not valid glsl syntax !!!"),
        ],
        true,
    );

    let mut app = make_headless_app_for_test();
    app.shader_packs.packs_dir = packs_dir.clone();
    app.import_shader_pack_from_zip_bytes(&zip_v1, "custom-fx-pack-v1.zip");

    assert!(app.session.plugins.is_imported_pack("custom-fx-pack"));
    assert!(app.session.plugins.is_enabled("custom-fx-pack"));
    assert!(packs_dir.join("custom-fx-pack").is_dir());

    // Broken entry is skipped with a reason while valid entry appears in effect picker with category.
    let loaded_v1 = app
        .session
        .plugins
        .imported_pack("custom-fx-pack")
        .expect("pack loaded");
    assert_eq!(loaded_v1.effects.len(), 1);
    assert_eq!(loaded_v1.skipped.len(), 1);
    assert_eq!(loaded_v1.skipped[0].id, "broken-fx");
    assert!(
        app.workspace
            .panels
            .plugin_notice
            .as_deref()
            .is_some_and(|msg| msg.contains("broken-fx")),
        "skipped broken entry reason must surface in plugin_notice"
    );

    let picker_v1 = build_effect_picker_items(&app.session);
    assert!(picker_v1.iter().any(|it| {
        it.id == "zoidcraft:custom-fx-pack/gain"
            && it.category == "CUSTOM FX · Tone"
            && it.name == "Gain"
    }));
    assert!(
        !picker_v1
            .iter()
            .any(|it| it.id == "zoidcraft:custom-fx-pack/broken-fx")
    );

    // Re-import version 2 (same ID, updated version + second valid effect, zero broken entries).
    let manifest_v2 = serde_json::to_vec(&json!({
        "schemaVersion": 1,
        "id": "custom-fx-pack",
        "name": "Custom FX Pack",
        "author": "Tester",
        "version": "2.0.0",
        "category": "CUSTOM FX",
        "effects": [
            {
                "id": "gain",
                "name": "Gain Pro",
                "category": "Tone",
                "shader": "shaders/gain.glsl"
            },
            {
                "id": "invert",
                "name": "Clean Invert",
                "category": "Stylize",
                "shader": "shaders/invert.glsl"
            }
        ]
    }))
    .unwrap();
    let zip_v2 = zc_plugin::write_zip_entries(
        &[
            ("manifest.json", &manifest_v2),
            ("shaders/gain.glsl", CLEAN_GAIN_GLSL.as_bytes()),
            ("shaders/invert.glsl", CLEAN_INVERT_GLSL.as_bytes()),
        ],
        true,
    );

    app.import_shader_pack_from_zip_bytes(&zip_v2, "custom-fx-pack-v2.zip");
    assert_eq!(
        app.session
            .plugins
            .get("custom-fx-pack")
            .map(|d| d.version.as_str()),
        Some("2.0.0")
    );
    assert!(app.workspace.panels.plugin_notice.is_none());
    let picker_v2 = build_effect_picker_items(&app.session);
    assert!(
        picker_v2
            .iter()
            .any(|it| it.id == "zoidcraft:custom-fx-pack/gain" && it.name == "Gain Pro")
    );
    assert!(picker_v2.iter().any(
        |it| it.id == "zoidcraft:custom-fx-pack/invert" && it.category == "CUSTOM FX · Stylize"
    ));

    // Remove the pack: deletes data directory and unregisters its effects from picker.
    app.handle_remove_effect_pack("custom-fx-pack");
    assert!(!packs_dir.join("custom-fx-pack").exists());
    assert!(!app.session.plugins.is_imported_pack("custom-fx-pack"));
    assert!(app.session.plugins.get("custom-fx-pack").is_none());
    let picker_after = build_effect_picker_items(&app.session);
    assert!(
        !picker_after
            .iter()
            .any(|it| it.id.starts_with("zoidcraft:custom-fx-pack/"))
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn lazy_startup_scan_registers_summary_without_loading_shaders_until_needed() {
    let tmp = unique_test_dir("pack_lazy_startup");
    let packs_dir = tmp.join("packs");

    let manifest = serde_json::to_vec(&json!({
        "schemaVersion": 1,
        "id": "lazy-pack",
        "name": "Lazy Pack",
        "author": "Tester",
        "version": "1.0.0",
        "effects": [{
            "id": "gain",
            "name": "Gain",
            "shader": "shaders/gain.glsl"
        }]
    }))
    .unwrap();
    let zip = zc_plugin::write_zip_entries(
        &[
            ("manifest.json", &manifest),
            ("shaders/gain.glsl", CLEAN_GAIN_GLSL.as_bytes()),
        ],
        true,
    );

    let mut prepared =
        zc_plugin::import_pack_from_zip_bytes(&zip, zc_session::validate_pack_shader_glsl)
            .expect("import zip");
    zc_plugin::persist_pack_to_dir(&packs_dir, &mut prepared).expect("persist pack");

    // Simulate startup summary scan into a fresh registry.
    let mut reg = PluginRegistry::new();
    let summaries = zc_plugin::scan_installed_pack_summaries(&packs_dir);
    assert_eq!(summaries.len(), 1);
    reg.register_installed_pack_summary(summaries[0].clone(), true)
        .expect("register summary");
    assert!(reg.is_enabled("lazy-pack"));
    assert!(
        reg.imported_pack("lazy-pack").is_none(),
        "startup summary scan must not eagerly parse/compile shaders"
    );

    let needing = reg.packs_needing_lazy_load();
    assert_eq!(needing.len(), 1);
    assert_eq!(needing[0].0, "lazy-pack");

    // Lazy load on demand populates effects cleanly.
    let loaded = zc_plugin::load_installed_pack_from_dir(
        &needing[0].1,
        zc_session::validate_pack_shader_glsl,
    )
    .expect("lazy load pack");
    reg.install_shader_pack(loaded, true)
        .expect("install lazy-loaded pack");
    assert!(reg.packs_needing_lazy_load().is_empty());
    assert_eq!(reg.enabled_imported_effects().len(), 1);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn drop_classification_recognizes_pack_zips_and_manifest_folders() {
    let tmp = unique_test_dir("pack_drop_classify");
    let pack_folder = tmp.join("my-pack");
    fs::create_dir_all(&pack_folder).unwrap();
    assert_eq!(
        classify_dropped_path(&pack_folder),
        DroppedFileKind::Unsupported,
        "plain folder without manifest.json must not classify as an effect pack"
    );

    fs::write(pack_folder.join("manifest.json"), b"{}").unwrap();
    assert_eq!(
        classify_dropped_path(&pack_folder),
        DroppedFileKind::EffectPack
    );
    assert_eq!(
        classify_dropped_path(&tmp.join("bundle.zip")),
        DroppedFileKind::EffectPack
    );

    let _ = fs::remove_dir_all(&tmp);
}
