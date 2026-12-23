//! Whole-path application tests for module-backed plugin commands and importers:
//! install plugin -> use it -> undo -> save -> open -> plugin missing/removed.

use super::*;

fn unique_test_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("zc_{label}_{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn module_plugin_zip() -> Vec<u8> {
    let command_block = zc_plugin_host::encode_block(
        &json!({"commands":[{"command":"project.set_name","params":{"name":"Module Renamed"}}]}),
        &[],
    )
    .expect("command block");
    let importer_block = zc_plugin_host::encode_block(
        &json!({
            "commands":[{"command":"project.set_name","params":{"name":"Imported ${asset0}"}}],
            "assets":[{"length":3,"name":"note.txt","kind":"misc"}],
        }),
        b"abc",
    )
    .expect("importer block");
    let manifest = serde_json::to_vec(&json!({
        "format":"zoidcraft-plugin","api":1,"id":"acme.appmodules","name":"App Modules","version":"1.0.0","author":"T",
        "modules":{"main":"main.wasm"},
        "contributes":{
            "commands":[{"id":"rename","name":"Rename","properties":[],"run":{"module":"main","function":"run_command"}}],
            "importers":[{"id":"notes","name":"Notes","extensions":["note"],"run":{"module":"main","function":"run_import"}}]
        }
    }))
    .unwrap();
    // One wasm module exporting both functions, each copying its own static output block.
    let escaped_command: String = command_block
        .iter()
        .map(|byte| format!("\\{byte:02x}"))
        .collect();
    let escaped_importer: String = importer_block
        .iter()
        .map(|byte| format!("\\{byte:02x}"))
        .collect();
    let clen = command_block.len() as i32;
    let ilen = importer_block.len() as i32;
    let cpacked = ((1024_u64) << 32 | u64::from(clen as u32)) as i64;
    let ipacked = ((2048_u64) << 32 | u64::from(ilen as u32)) as i64;
    let wat_src = format!(
        r#"(module
            (memory (export "memory") 4)
            (func (export "zc_alloc") (param i32) (result i32)
                (i32.const 200000))
            (func $copy (param $src i32) (param $dst i32) (param $n i32)
                (local $i i32)
                (block $done
                    (loop $copy
                        (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
                        (i32.store8
                            (i32.add (local.get $dst) (local.get $i))
                            (i32.load8_u (i32.add (local.get $src) (local.get $i))))
                        (local.set $i (i32.add (local.get $i) (i32.const 1)))
                        (br $copy))))
            (func (export "run_command") (param $ptr i32) (param $len i32) (result i64)
                (call $copy (i32.const 65536) (i32.const 1024) (i32.const {clen}))
                (i64.const {cpacked}))
            (func (export "run_import") (param $ptr i32) (param $len i32) (result i64)
                (call $copy (i32.const 131072) (i32.const 2048) (i32.const {ilen}))
                (i64.const {ipacked}))
            (data (i32.const 65536) "{escaped_command}")
            (data (i32.const 131072) "{escaped_importer}")
        )"#
    );
    let wasm = wat::parse_str(wat_src).expect("combined WAT compiles");
    zc_plugin::write_zip_entries(
        &[
            ("plugin.json", manifest.as_slice()),
            ("main.wasm", wasm.as_slice()),
        ],
        true,
    )
}

#[test]
fn module_command_and_importer_whole_application_path() {
    let tmp = unique_test_dir("module_plugin_path");
    let mut app = make_headless_app_for_test();
    app.shader_packs.plugins_dir = tmp.join("plugins");

    // install plugin
    app.import_api_plugin_from_zip_bytes(&module_plugin_zip(), "modules.zcplugin");
    assert_eq!(app.workspace.panels.plugin_notice, None);
    assert!(app.session.plugins.is_api_plugin("acme.appmodules"));

    // use it: module command renames the project as one undo step
    let undo_before = app.session.history.undo_len();
    app.session
        .execute(Command::RunPluginCommand {
            plugin_id: "acme.appmodules".to_owned(),
            command_id: "rename".to_owned(),
            properties: Default::default(),
        })
        .expect("module command runs");
    assert_eq!(app.session.document().project_name, "Module Renamed");
    assert_eq!(app.session.history.undo_len(), undo_before + 1);

    // undo
    app.session.execute(Command::Undo).expect("undo");
    assert_ne!(app.session.document().project_name, "Module Renamed");

    // importer: assets and commands become one undo step
    let undo_before = app.session.history.undo_len();
    let result = app
        .session
        .run_plugin_importer("acme.appmodules", "notes", "test.note", b"file bytes")
        .expect("importer runs");
    let asset_id = result["assets"][0].as_str().expect("asset id").to_owned();
    assert_eq!(
        app.session.document().project_name,
        format!("Imported {asset_id}")
    );
    assert_eq!(app.session.history.undo_len(), undo_before + 1);
    assert!(app.session.project.assets.contains_key(&asset_id));

    // save -> open roundtrip keeps the imported state
    let bytes = zc_project::save_zcraft_to_bytes(&app.session.project).expect("save zcraft");
    let reopened = zc_project::load_zcraft_from_bytes(&bytes).expect("open zcraft");
    assert_eq!(reopened.name, format!("Imported {asset_id}"));

    // undo the import as one step (asset registration included)
    app.session.execute(Command::Undo).expect("undo import");
    assert!(!app.session.project.assets.contains_key(&asset_id));

    // plugin missing/removed: commands fail clearly, module cache is dropped
    app.perform_remove_api_plugin("acme.appmodules");
    assert!(!app.session.plugins.is_api_plugin("acme.appmodules"));
    assert_eq!(app.session.module_runtime.len(), 0);
    let err = app
        .session
        .execute(Command::RunPluginCommand {
            plugin_id: "acme.appmodules".to_owned(),
            command_id: "rename".to_owned(),
            properties: Default::default(),
        })
        .expect_err("removed plugin cannot run commands");
    assert!(err.to_string().contains("not enabled") || err.to_string().contains("not loaded"));

    let _ = std::fs::remove_dir_all(tmp);
}

#[test]
fn plugin_importer_extension_routing_prefers_builtin() {
    let mut app = make_headless_app_for_test();
    app.import_api_plugin_from_zip_bytes(&module_plugin_zip(), "modules.zcplugin");
    // `.note` is not a built-in extension, so the plugin importer claims it.
    let claimed = plugin_importer_for_path(&app.session, Path::new("x.note"));
    assert!(claimed.is_some());
    // `.png` is built-in: even if asked, routing treats it as media, never as a plugin import.
    assert_eq!(
        classify_dropped_path(Path::new("x.png")),
        DroppedFileKind::Media
    );
}
