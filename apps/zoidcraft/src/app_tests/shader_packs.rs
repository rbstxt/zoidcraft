use super::*;
use crate::ui::panels::{
    add_plugin_clip_preset, build_effect_picker_items, cached_effect_picker_items,
    decode_pack_thumbnail_rgba, plugin_clip_preset_entries,
    resolve_effect_picker_thumbnail_budgeted,
};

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

/// Every file of `examples/plugins/starter` as it ships, for zip-import tests.
const STARTER_PLUGIN_FILES: &[(&str, &[u8])] = &[
    (
        "plugin.json",
        include_bytes!("../../../../examples/plugins/starter/plugin.json"),
    ),
    (
        "soft_gain.glsl",
        include_bytes!("../../../../examples/plugins/starter/soft_gain.glsl"),
    ),
    (
        "lower_third.json",
        include_bytes!("../../../../examples/plugins/starter/lower_third.json"),
    ),
    (
        "starter_dusk.json",
        include_bytes!("../../../../examples/plugins/starter/starter_dusk.json"),
    ),
    (
        "rename_project_steps.json",
        include_bytes!("../../../../examples/plugins/starter/rename_project_steps.json"),
    ),
    (
        "starter_look.json",
        include_bytes!("../../../../examples/plugins/starter/starter_look.json"),
    ),
    (
        "starter_font.ttf",
        include_bytes!("../../../../examples/plugins/starter/starter_font.ttf"),
    ),
    (
        "starter_template.zcraft",
        include_bytes!("../../../../examples/plugins/starter/starter_template.zcraft"),
    ),
];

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

#[test]
fn broken_and_disconnected_lazy_pack_does_not_retry_until_toggled_reimported_or_removed() {
    let tmp = unique_test_dir("pack_failed_lazy");
    let broken_dir = tmp.join("broken-pack");
    fs::create_dir_all(&broken_dir).unwrap();
    let summary = zc_plugin::InstalledPackSummary {
        descriptor: zc_plugin::PluginDescriptor {
            id: "broken-pack".to_owned(),
            name: "Broken Pack".to_owned(),
            author: "Tester".to_owned(),
            version: "1.0.0".to_owned(),
            category: zc_plugin::PluginCategory::Adjustment,
            kind: zc_plugin::PluginKind::ShaderPack,
            tagline: "Broken".to_owned(),
            description: String::new(),
            default_enabled: true,
            always_enabled: false,
            visible: true,
            warning: None,
            accent_color: [120, 140, 160],
            features: vec!["shader-pack".to_owned()],
        },
        pack_category: "BROKEN".to_owned(),
        effect_count: 1,
        group_count: 0,
        skipped_count: 0,
        source_dir: Some(broken_dir),
    };

    let mut app = make_headless_app_for_test();
    app.shader_packs.packs_dir = tmp.clone();
    app.session
        .plugins
        .register_installed_pack_summary(summary, true)
        .expect("register summary");

    let ctx = egui::Context::default();

    // 1. Simulate lazy load returning Err -> recorded as failed, never respawns.
    let (tx, rx) = mpsc::channel();
    tx.send(Err("missing manifest.json".to_owned())).unwrap();
    app.shader_packs
        .pending_lazy_loads
        .insert("broken-pack".to_owned(), rx);
    app.workspace.panels.add_effect_open = true;
    app.poll_shader_pack_workers(&ctx);

    assert!(app.shader_packs.failed_lazy_loads.contains("broken-pack"));
    assert!(
        app.shader_packs.pending_lazy_loads.is_empty(),
        "failed lazy pack must not respawn another worker thread on the next poll"
    );
    app.poll_shader_pack_workers(&ctx);
    assert!(app.shader_packs.pending_lazy_loads.is_empty());

    // 2. Switching the pack off and back on clears the failure latch so it retries once.
    app.session
        .plugins
        .disable("broken-pack", &BTreeSet::new())
        .expect("disable broken-pack");
    app.poll_shader_pack_workers(&ctx);
    assert!(!app.shader_packs.failed_lazy_loads.contains("broken-pack"));

    // 3. Simulate worker disconnecting unexpectedly -> also latched without retrying.
    app.session
        .plugins
        .enable("broken-pack")
        .expect("re-enable broken-pack");
    let (disc_tx, disc_rx) = mpsc::channel();
    drop(disc_tx);
    app.shader_packs
        .pending_lazy_loads
        .insert("broken-pack".to_owned(), disc_rx);
    app.poll_shader_pack_workers(&ctx);
    assert!(app.shader_packs.failed_lazy_loads.contains("broken-pack"));
    assert!(app.shader_packs.pending_lazy_loads.is_empty());

    // 4. Removing the pack clears the failure latch cleanly.
    app.handle_remove_effect_pack("broken-pack");
    assert!(!app.shader_packs.failed_lazy_loads.contains("broken-pack"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn pending_startup_scan_preserves_saved_enabled_packs_and_hides_missing_banner() {
    let tmp = unique_test_dir("pack_startup_race");
    let prefs_path = tmp.join("preferences.json");
    let packs_dir = tmp.join("packs");
    fs::create_dir_all(&packs_dir).unwrap();

    let mut app = make_headless_app_for_test();
    app.shader_packs.packs_dir = packs_dir.clone();
    app.preferences_path = Some(prefs_path.clone());
    app.shader_packs.has_saved_preferences = true;
    app.shader_packs
        .saved_enabled_plugins
        .insert("my-saved-pack".to_owned());

    // Simulate an in-flight startup scan that hasn't delivered yet.
    let (_tx, rx) = mpsc::channel::<Vec<zc_plugin::InstalledPackSummary>>();
    app.shader_packs.pending_startup_scan = Some(rx);
    app.session
        .project
        .plugin_requirements
        .insert("my-saved-pack".to_owned());
    app.cached_missing_plugins_revision = None;

    // Missing-plugin banner stays hidden while the startup scan is still pending.
    assert!(
        app.visible_missing_required_plugins().is_empty(),
        "missing-plugin banner must wait until startup pack scan finishes"
    );

    // Saving preferences before startup scan finishes must preserve unknown saved pack IDs.
    app.save_user_preferences(true);
    let reloaded = UserPreferences::load(&prefs_path).expect("reload saved preferences");
    assert!(
        reloaded
            .enabled_plugins
            .iter()
            .any(|id| id == "my-saved-pack"),
        "early preference save must preserve saved enabled pack IDs before startup scan completes"
    );

    // Once the real startup scan completes against the empty packs folder, missing banner shows.
    app.spawn_startup_shader_pack_scan();
    let ctx = egui::Context::default();
    for _ in 0..50 {
        app.poll_shader_pack_workers(&ctx);
        if app.shader_packs.pending_startup_scan.is_none() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(app.shader_packs.pending_startup_scan.is_none());
    assert!(
        app.visible_missing_required_plugins()
            .contains(&"my-saved-pack".to_owned()),
        "missing pack must surface once startup scan completes"
    );

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn thumbnail_decoding_enforces_image_limits_caches_failures_and_budgets_per_frame() {
    // 1. Valid 2x2 PNG decodes cleanly.
    let mut valid_png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut valid_png, 2, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&[255u8; 2 * 2 * 4]).unwrap();
    }
    let decoded = decode_pack_thumbnail_rgba(&valid_png).expect("valid PNG must decode");
    assert_eq!((decoded.0, decoded.1), (2, 2));

    // 2. Oversized dimensions (5000x5000 in valid-CRC PNG IHDR) are rejected by image::Limits without OOM.
    let mut oversized_png = valid_png.clone();
    // IHDR chunk: length[8..12], type "IHDR"[12..16], width[16..20], height[20..24], ..., crc[29..33].
    oversized_png[16..20].copy_from_slice(&5000u32.to_be_bytes());
    oversized_png[20..24].copy_from_slice(&5000u32.to_be_bytes());
    let mut crc = 0xffff_ffffu32;
    for &byte in &oversized_png[12..29] {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    oversized_png[29..33].copy_from_slice(&(!crc).to_be_bytes());
    assert!(
        decode_pack_thumbnail_rgba(&oversized_png).is_none(),
        "oversized PNG exceeding 4096x4096 must be rejected by image::Limits"
    );

    // 3. Per-frame decode budget caps at 2 images per frame, requests repaint, and caches failures.
    let tmp = unique_test_dir("pack_thumb_budget");
    let manifest = serde_json::to_vec(&json!({
        "schemaVersion": 1,
        "id": "thumb-pack",
        "name": "Thumb Pack",
        "author": "Tester",
        "version": "1.0.0",
        "effects": [
            { "id": "fx1", "name": "FX 1", "shader": "shaders/g.glsl" },
            { "id": "fx2", "name": "FX 2", "shader": "shaders/g.glsl" },
            { "id": "fx3", "name": "FX 3", "shader": "shaders/g.glsl" },
            { "id": "fx4", "name": "FX 4", "shader": "shaders/g.glsl" }
        ]
    }))
    .unwrap();
    // Make fx2 have a PNG magic header with corrupt payload so it enters the decode path and fails.
    let corrupt_png = b"\x89PNG\r\n\x1a\nnot-a-valid-png-body";
    let zip = zc_plugin::write_zip_entries(
        &[
            ("manifest.json", &manifest),
            ("shaders/g.glsl", CLEAN_GAIN_GLSL.as_bytes()),
            ("thumbnails/fx1.png", &valid_png),
            ("thumbnails/fx2.png", corrupt_png),
            ("thumbnails/fx3.png", &valid_png),
            ("thumbnails/fx4.png", &valid_png),
        ],
        true,
    );

    let mut app = make_headless_app_for_test();
    app.shader_packs.packs_dir = tmp.join("packs");
    app.import_shader_pack_from_zip_bytes(&zip, "thumb-pack.zip");

    let ctx = egui::Context::default();
    let mut cache = HashMap::new();
    let mut decoded_this_frame = 0usize;
    let mut needs_repaint = false;

    let t1 = resolve_effect_picker_thumbnail_budgeted(
        &ctx,
        &app.session,
        &mut cache,
        "zoidcraft:thumb-pack/fx1",
        &mut decoded_this_frame,
        &mut needs_repaint,
    );
    let t2 = resolve_effect_picker_thumbnail_budgeted(
        &ctx,
        &app.session,
        &mut cache,
        "zoidcraft:thumb-pack/fx2",
        &mut decoded_this_frame,
        &mut needs_repaint,
    );
    let t3 = resolve_effect_picker_thumbnail_budgeted(
        &ctx,
        &app.session,
        &mut cache,
        "zoidcraft:thumb-pack/fx3",
        &mut decoded_this_frame,
        &mut needs_repaint,
    );
    assert!(t1.is_some());
    assert!(t2.is_none());
    assert!(
        matches!(cache.get("zoidcraft:thumb-pack/fx2"), Some(None)),
        "failed thumbnail decode must be cached as None"
    );
    assert!(
        t3.is_none(),
        "3rd uncached thumbnail must defer to next frame"
    );
    assert_eq!(decoded_this_frame, 2);
    assert!(needs_repaint);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn effect_picker_items_cache_reuses_arc_until_plugin_revision_changes() {
    let tmp = unique_test_dir("pack_picker_cache");
    let mut app = make_headless_app_for_test();
    app.shader_packs.packs_dir = tmp.join("packs");

    let first = cached_effect_picker_items(&app.session, &mut app.workspace.panels);
    let second = cached_effect_picker_items(&app.session, &mut app.workspace.panels);
    assert!(
        Arc::ptr_eq(&first, &second),
        "unchanged plugin revision must reuse cached picker items without reallocating"
    );

    let manifest = serde_json::to_vec(&json!({
        "schemaVersion": 1,
        "id": "cache-pack",
        "name": "Cache Pack",
        "author": "Tester",
        "version": "1.0.0",
        "effects": [{ "id": "gain", "name": "Gain", "shader": "shaders/g.glsl" }]
    }))
    .unwrap();
    let zip = zc_plugin::write_zip_entries(
        &[
            ("manifest.json", &manifest),
            ("shaders/g.glsl", CLEAN_GAIN_GLSL.as_bytes()),
        ],
        true,
    );
    app.import_shader_pack_from_zip_bytes(&zip, "cache-pack.zip");

    let third = cached_effect_picker_items(&app.session, &mut app.workspace.panels);
    assert!(!Arc::ptr_eq(&second, &third));
    assert!(third.iter().any(|it| it.id == "zoidcraft:cache-pack/gain"));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn starter_plugin_imports_runs_and_is_removed() {
    let tmp = unique_test_dir("starter_plugin");
    let mut app = make_headless_app_for_test();
    app.shader_packs.plugins_dir = tmp.join("plugins");

    app.import_api_plugin_from_zip_bytes(
        &zc_plugin::write_zip_entries(STARTER_PLUGIN_FILES, true),
        "starter.zcplugin",
    );
    assert_eq!(app.workspace.panels.plugin_notice, None);
    let plugin = app
        .session
        .plugins
        .api_plugin("zoidcraft.starter")
        .expect("plugin installed");
    assert!(plugin.manifest.contributes.skipped.is_empty());
    assert_eq!(plugin.manifest.contributes.valid_count(), 9);
    assert!(
        app.shader_packs
            .plugins_dir
            .join("zoidcraft.starter")
            .is_dir()
    );

    let palette_items = crate::ui::layout::plugin_command_palette_items(&app.session);
    let palette_entry = palette_items
        .iter()
        .find(|item| item.id == "zoidcraft.starter/rename-project")
        .expect("installed plugin command must be visible in the command palette");
    assert_eq!(palette_entry.category, "Starter Plugin");
    assert_eq!(palette_entry.name, "Rename Project from Plugin");

    let before_undo = app.session.history.undo_len();
    app.handle_run_api_plugin_command("zoidcraft.starter", "rename-project");
    let dialog = app
        .pending_plugin_command_dialog
        .as_ref()
        .expect("command with properties opens its generated dialog");
    assert_eq!(
        dialog.values.get("name").and_then(Value::as_str),
        Some("Starter Plugin Project")
    );
    let properties = dialog.values.clone();
    app.execute_api_plugin_command(
        "zoidcraft.starter",
        "rename-project",
        properties.clone(),
        Some("Rename Project from Plugin"),
    );
    assert_eq!(app.session.project.name, "Starter Plugin Project");
    assert_eq!(app.session.history.undo_len(), before_undo + 1);
    assert_eq!(
        app.plugin_command_memory
            .get(&("zoidcraft.starter".to_owned(), "rename-project".to_owned())),
        Some(&properties)
    );

    app.perform_remove_api_plugin("zoidcraft.starter");
    assert!(!app.session.plugins.is_api_plugin("zoidcraft.starter"));
    assert!(
        !app.shader_packs
            .plugins_dir
            .join("zoidcraft.starter")
            .exists()
    );
    let _ = fs::remove_dir_all(tmp);
}

#[test]
fn starter_plugin_presets_are_visible_and_apply_in_one_undo_step() {
    let tmp = unique_test_dir("starter_plugin_presets");
    let mut app = make_headless_app_for_test();
    app.shader_packs.plugins_dir = tmp.join("plugins");
    app.import_api_plugin_from_zip_bytes(
        &zc_plugin::write_zip_entries(STARTER_PLUGIN_FILES, true),
        "starter.zcplugin",
    );
    assert_eq!(app.workspace.panels.plugin_notice, None);

    // Clip preset: visible in the media library entries and applied with its properties in
    // exactly one undo step.
    let entries = plugin_clip_preset_entries(&app.session, "");
    assert!(
        entries
            .iter()
            .any(|(plugin_id, preset_id, name, plugin_name)| {
                plugin_id == "zoidcraft.starter"
                    && preset_id == "starter-lower-third"
                    && name == "Starter Lower Third"
                    && plugin_name == "Starter Plugin"
            }),
        "clip preset must be listed next to the built-in media presets: {entries:?}"
    );
    let total_clips = |app: &ZoidCraftApp| {
        app.session
            .document()
            .video_tracks
            .iter()
            .map(|track| track.clips.len())
            .sum::<usize>()
    };
    let clips_before = total_clips(&app);
    let undo_before = app.session.history.undo_len();
    let clip_id =
        add_plugin_clip_preset(&mut app.session, "zoidcraft.starter", "starter-lower-third")
            .expect("clip preset creates a clip");
    assert_eq!(total_clips(&app), clips_before + 1);
    assert_eq!(
        app.session.history.undo_len(),
        undo_before + 1,
        "clip preset creation including its properties must be one undo step"
    );
    let clip_kind = app
        .session
        .document()
        .video_tracks
        .iter()
        .flat_map(|track| track.clips.iter())
        .find(|clip| clip.id == clip_id)
        .map(|clip| clip.kind.clone())
        .expect("clip");
    assert_eq!(clip_kind, "text_2d");
    let text_value = app
        .session
        .document()
        .video_tracks
        .iter()
        .flat_map(|track| track.clips.iter())
        .find(|clip| clip.id == clip_id)
        .and_then(|clip| clip.properties.get("text"))
        .and_then(|prop| prop.keyframes.first())
        .and_then(|key| key.value.as_str())
        .unwrap_or_default()
        .to_owned();
    assert_eq!(text_value, "STARTER PLUGIN");
    app.session.execute(Command::Undo).expect("undo");
    assert_eq!(
        total_clips(&app),
        clips_before,
        "one undo removes the preset clip again"
    );
    app.session.execute(Command::Redo).expect("redo");

    // Effects preset: visible in the effect picker, marked with the plugin name, and applied
    // through the same effect-group hydration path as user shader pack presets.
    let picker_items = build_effect_picker_items(&app.session);
    let item = picker_items
        .iter()
        .find(|item| item.id == "zoidcraft:zoidcraft.starter/preset/starter-look")
        .expect("effects preset must be visible in the effect picker");
    assert!(
        item.category.contains("Starter Plugin"),
        "picker entry must be marked with the plugin name: {}",
        item.category
    );
    let undo_before = app.session.history.undo_len();
    let result = app.session.execute(Command::AddEffect {
        clip_id: clip_id.clone(),
        kind: "zoidcraft:zoidcraft.starter/preset/starter-look".to_owned(),
        name: None,
    });
    assert!(result.is_ok(), "effects preset applies: {result:?}");
    assert_eq!(app.session.history.undo_len(), undo_before + 1);
    let grp_id = result
        .as_ref()
        .ok()
        .and_then(|res| res.get("effect_id"))
        .and_then(Value::as_str)
        .expect("effect id")
        .to_owned();
    let group = app
        .session
        .document()
        .find_effect(&grp_id)
        .expect("effect group from the preset");
    assert_eq!(group.name, "Starter Look");
    let children = app
        .session
        .document()
        .effect_group_children
        .get(&grp_id)
        .expect("preset hydrates its child effects");
    assert_eq!(children.len(), 1);
    assert_eq!(children[0].kind, "boxblur");

    // Disabling the plugin hides both presets at once.
    app.session
        .plugins
        .disable("zoidcraft.starter", &BTreeSet::new())
        .expect("disable");
    assert!(plugin_clip_preset_entries(&app.session, "").is_empty());
    assert!(
        !build_effect_picker_items(&app.session)
            .iter()
            .any(|item| item.id == "zoidcraft:zoidcraft.starter/preset/starter-look")
    );

    let _ = fs::remove_dir_all(tmp);
}

#[test]
fn starter_plugin_theme_and_template_integrate() {
    // The starter example ships the template as a real `.zcraft` archive; opening it must
    // produce a project equal to a default project with the template's name.
    let zip = zc_plugin::write_zip_entries(&STARTER_PLUGIN_FILES, true);

    let tmp = unique_test_dir("starter_plugin_theme_template");
    let mut app = make_headless_app_for_test();
    app.shader_packs.plugins_dir = tmp.join("plugins");
    app.import_api_plugin_from_zip_bytes(&zip, "starter.zcplugin");
    assert_eq!(app.workspace.panels.plugin_notice, None);
    let plugin = app
        .session
        .plugins
        .api_plugin("zoidcraft.starter")
        .expect("plugin installed");
    assert!(
        plugin.manifest.contributes.skipped.is_empty(),
        "nothing skipped: {:?}",
        plugin.manifest.contributes.skipped
    );

    // Theme: mirrored into the settings theme list with a plugin-scoped id, selectable like a
    // user theme, and its palette applies.
    crate::ui::theme_library::sync_plugin_themes(&mut app.theme, &app.session.plugins);
    let theme_id = "plugin:zoidcraft.starter/starter-dusk";
    assert!(
        app.theme
            .user_themes
            .iter()
            .any(|t| t.id == theme_id && t.name == "Starter Dusk"),
        "plugin theme must appear in the theme list: {:?}",
        app.theme
            .user_themes
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>()
    );
    let builtin_palette = app.theme.builtin_palette();
    app.theme.select_user_theme(theme_id);
    assert_eq!(app.theme.selection_name(), "Starter Dusk");
    assert_eq!(
        app.theme.palette.focus.to_u8(),
        zc_color::Rgb::from_hex("#536184").expect("hex").to_u8(),
        "selecting the plugin theme applies its main color"
    );
    assert_ne!(app.theme.palette, builtin_palette);

    // Disabling the plugin removes the theme from the list at once and resets the selection.
    app.session
        .plugins
        .disable("zoidcraft.starter", &BTreeSet::new())
        .expect("disable");
    crate::ui::theme_library::sync_plugin_themes(&mut app.theme, &app.session.plugins);
    assert!(
        !app.theme.user_themes.iter().any(|t| t.id == theme_id),
        "disabled plugin theme must disappear"
    );
    assert_eq!(app.theme.selected_user_theme, None);
    app.session
        .plugins
        .enable("zoidcraft.starter")
        .expect("re-enable");

    // Template: opens as a new unsaved project through the normal open-project path.
    app.perform_open_plugin_template("zoidcraft.starter", "starter-template");
    assert_eq!(app.session.project.name, "Starter Template Project");
    assert!(app.current_file.is_none(), "template opens unsaved");

    // Missing or disabled plugin templates error as a toast instead of panicking.
    app.session
        .plugins
        .disable("zoidcraft.starter", &BTreeSet::new())
        .expect("disable");
    app.perform_open_plugin_template("zoidcraft.starter", "starter-template");
    assert!(
        app.status_toast
            .as_ref()
            .is_some_and(|(message, _)| message.contains("not available")),
        "unavailable template surfaces as a toast: {:?}",
        app.status_toast
    );

    let _ = fs::remove_dir_all(tmp);
}

#[test]
fn starter_plugin_contributions_update_live_without_restart() {
    let tmp = unique_test_dir("starter_plugin_live");
    let mut app = make_headless_app_for_test();
    app.shader_packs.plugins_dir = tmp.join("plugins");
    app.import_api_plugin_from_zip_bytes(
        &zc_plugin::write_zip_entries(STARTER_PLUGIN_FILES, true),
        "starter.zcplugin",
    );
    assert_eq!(app.workspace.panels.plugin_notice, None);

    let visible = |app: &ZoidCraftApp| {
        let palette = crate::ui::layout::plugin_command_palette_items(&app.session)
            .iter()
            .any(|item| item.id == "zoidcraft.starter/rename-project");
        let clip_presets = plugin_clip_preset_entries(&app.session, "").iter().any(
            |(plugin_id, preset_id, _, _)| {
                plugin_id == "zoidcraft.starter" && preset_id == "starter-lower-third"
            },
        );
        let effects = build_effect_picker_items(&app.session)
            .iter()
            .any(|item| item.id == "zoidcraft:zoidcraft.starter/preset/starter-look");
        let font = app
            .session
            .plugins
            .find_api_font_bytes("Starter Font")
            .is_some();
        let template = app
            .session
            .plugins
            .api_plugin("zoidcraft.starter")
            .filter(|_| app.session.plugins.is_enabled("zoidcraft.starter"))
            .and_then(|plugin| plugin.templates.first())
            .is_some();
        (palette, clip_presets, effects, font, template)
    };
    assert_eq!(
        visible(&app),
        (true, true, true, true, true),
        "all contributions visible after install"
    );

    // Put plugin content into the open project: the clip preset creates a real clip.
    let clip_id =
        add_plugin_clip_preset(&mut app.session, "zoidcraft.starter", "starter-lower-third")
            .expect("clip preset creates a clip");

    // Disabling hides every contribution at once; the open project keeps its clip.
    app.session
        .plugins
        .disable("zoidcraft.starter", &BTreeSet::new())
        .expect("disable");
    assert_eq!(
        visible(&app),
        (false, false, false, false, false),
        "all contributions hidden after disable without a restart"
    );
    assert!(
        app.session
            .document()
            .video_tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .any(|clip| clip.id.to_string() == clip_id),
        "disabling the plugin must not remove project content"
    );

    // Re-enabling brings every contribution back at once.
    app.session
        .plugins
        .enable("zoidcraft.starter")
        .expect("re-enable");
    assert_eq!(visible(&app), (true, true, true, true, true));

    // Updating (re-installing with changed contribution data) replaces the visible data at
    // once and invalidates render caches so previews depending on it refresh.
    let mut updated_manifest: Value = serde_json::from_slice(
        STARTER_PLUGIN_FILES
            .iter()
            .find(|(name, _)| *name == "plugin.json")
            .expect("manifest")
            .1,
    )
    .expect("manifest json");
    updated_manifest["contributes"]["presets"][1]["name"] = json!("Starter Look V2");
    let mut updated_files: Vec<(&str, &[u8])> = STARTER_PLUGIN_FILES.to_vec();
    let manifest_bytes = serde_json::to_vec(&updated_manifest).expect("manifest bytes");
    updated_files[0].1 = &*Box::leak(manifest_bytes.into_boxed_slice());
    app.force_single_render = false;
    app.import_api_plugin_from_zip_bytes(
        &zc_plugin::write_zip_entries(&updated_files, true),
        "starter.zcplugin",
    );
    assert!(
        app.force_single_render,
        "updating a plugin must invalidate preview and frame caches"
    );
    let picker_items = build_effect_picker_items(&app.session);
    let item = picker_items
        .iter()
        .find(|item| item.id == "zoidcraft:zoidcraft.starter/preset/starter-look")
        .expect("updated preset still in the picker");
    assert!(
        item.name.contains("Starter Look V2"),
        "updated contribution data must be visible at once: {}",
        item.name
    );

    // Removing the plugin hides everything again and invalidates the caches; project content
    // created from it is still untouched.
    app.force_single_render = false;
    app.perform_remove_api_plugin("zoidcraft.starter");
    assert_eq!(visible(&app), (false, false, false, false, false));
    assert!(
        app.force_single_render,
        "removing a plugin must invalidate preview and frame caches"
    );
    assert!(
        app.session
            .document()
            .video_tracks
            .iter()
            .flat_map(|track| track.clips.iter())
            .any(|clip| clip.id.to_string() == clip_id),
        "removing the plugin must not remove project content"
    );
    let _ = fs::remove_dir_all(tmp);
}
