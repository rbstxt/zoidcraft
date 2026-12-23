//! End-to-end tests of the `examples/plugins/gear` plugin: the real manifest installs with a
//! WebAssembly text module standing in for the compiled Rust binary (so no binary is committed),
//! and every contribution runs the whole path: use, undo, save/open, missing plugin.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::json;
use zc_plugin::{PluginValidationHooks, parse_api_plugin_files};
use zc_plugin_host::encode_block;
use zc_project::PropertyTrack;
use zc_render::PluginGeometryProvider;

use crate::{Command, Session};

/// The manifest of the example, loaded from the repository so the test fails when
/// the example and the host format drift apart.
fn gear_manifest_bytes() -> Vec<u8> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/plugins/gear/plugin.json"
    );
    std::fs::read(path).expect("examples/plugins/gear/plugin.json exists")
}

/// Copies a static output block into low memory, exactly like the module tests of the
/// host runtime: each exported function copies its own data segment and returns it.
fn static_function_wat(function: &str, data_offset: i32, len: i32) -> String {
    let packed = ((1024_u64) << 32 | u64::from(len as u32)) as i64;
    format!(
        r#"(func (export "{function}") (param $ptr i32) (param $len i32) (result i64)
            (local $i i32)
            (block $done
                (loop $copy
                    (br_if $done (i32.ge_u (local.get $i) (i32.const {len})))
                    (i32.store8
                        (i32.add (i32.const 1024) (local.get $i))
                        (i32.load8_u (i32.add (i32.const {data_offset}) (local.get $i))))
                    (local.set $i (i32.add (local.get $i) (i32.const 1)))
                    (br $copy)))
            (i64.const {packed}))"#
    )
}

/// Builds the canonical small gear mesh (4 teeth) the same way the Rust module does:
/// extruded outline fans, positions only. Returned as the raw output data payload.
fn gear_mesh_data(teeth: usize, radius: f32, thickness: f32) -> (usize, usize, Vec<u8>) {
    let root = radius * 0.78;
    let half = thickness * 0.5;
    let outline = teeth * 4;
    let vertex_count = outline * 2 + 2;
    let index_count = outline * 12;
    let mut data = Vec::new();
    let mut push_v = |x: f32, y: f32, z: f32| {
        data.extend_from_slice(&x.to_le_bytes());
        data.extend_from_slice(&y.to_le_bytes());
        data.extend_from_slice(&z.to_le_bytes());
    };
    let tooth = std::f32::consts::TAU / teeth as f32;
    let mut ring = Vec::new();
    for t in 0..teeth {
        for corner in 0..4 {
            let (frac, r) = match corner {
                0 => (0.0, root),
                1 => (0.2, radius),
                2 => (0.5, radius),
                _ => (0.8, root),
            };
            let angle = (t as f32 + frac) * tooth;
            ring.push((r * angle.cos(), r * angle.sin()));
        }
    }
    push_v(0.0, 0.0, half);
    for &(x, y) in &ring {
        push_v(x, y, half);
    }
    push_v(0.0, 0.0, -half);
    for &(x, y) in &ring {
        push_v(x, y, -half);
    }
    let mut push_i = |index: u32| data.extend_from_slice(&index.to_le_bytes());
    let front_ring = |i: usize| 1 + i as u32;
    let back_center = 1 + outline as u32;
    let back_ring = |i: usize| back_center + 1 + i as u32;
    for i in 0..outline {
        let next = (i + 1) % outline;
        push_i(0);
        push_i(front_ring(i));
        push_i(front_ring(next));
        push_i(back_center);
        push_i(back_ring(next));
        push_i(back_ring(i));
        push_i(front_ring(i));
        push_i(back_ring(i));
        push_i(back_ring(next));
        push_i(front_ring(i));
        push_i(back_ring(next));
        push_i(front_ring(next));
    }
    assert_eq!(data.len(), vertex_count * 12 + index_count * 4);
    (vertex_count, index_count, data)
}

fn wat_escape(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("\\{b:02x}")).collect()
}

/// One WAT module implementing all four contribution functions of the example:
/// the gear mesh and the command/importer outputs are static, the gain halved live.
fn gear_module_wasm() -> Vec<u8> {
    let (vertex_count, index_count, mesh) = gear_mesh_data(4, 30.0, 8.0);
    let gear_output = encode_block(
        &json!({"vertices": vertex_count, "indices": index_count, "normals": 0, "uvs": 0, "colors": 0}),
        &mesh,
    )
    .expect("gear block");
    let command_output = encode_block(
        &json!({"commands":[{"command":"project.set_name","params":{"name":"Gear Project"}}]}),
        &[],
    )
    .expect("command block");
    let importer_output = encode_block(
        &json!({
            "commands":[{"command":"project.set_name","params":{"name":"Imported Gear ${asset0}"}}],
            "assets":[{"length":3,"name":"spec.gear","kind":"misc"}],
        }),
        b"abc",
    )
    .expect("importer block");

    // Layout the three static output blobs in memory starting at 65536.
    let mut offset = 65_536i32;
    let mut segments = String::new();
    let mut functions = String::new();
    for (function, blob) in [
        ("gear", &gear_output),
        ("add_gear", &command_output),
        ("import_gear", &importer_output),
    ] {
        functions.push_str(&static_function_wat(function, offset, blob.len() as i32));
        segments.push_str(&format!(
            "(data (i32.const {offset}) \"{}\")",
            wat_escape(blob)
        ));
        offset += blob.len() as i32;
    }

    // The gain function scales live samples by 0.5, exactly like the Rust module.
    let gain = r#"(func (export "gain") (param $ptr i32) (param $len i32) (result i64)
        (local $hlen i32) (local $pad i32) (local $doff i32)
        (local $i i32) (local $data_len i32) (local $samples i32)
        (local.set $hlen (i32.load (local.get $ptr)))
        (local.set $pad
            (i32.rem_u
                (i32.sub (i32.const 4) (i32.rem_u (local.get $hlen) (i32.const 4)))
                (i32.const 4)))
        (local.set $doff
            (i32.add (i32.const 4) (i32.add (local.get $hlen) (local.get $pad))))
        (local.set $i (i32.const 0))
        (block $done_copy
            (loop $copy
                (br_if $done_copy (i32.ge_u (local.get $i) (local.get $doff)))
                (i32.store8
                    (i32.add (i32.const 1024) (local.get $i))
                    (i32.load8_u (i32.add (local.get $ptr) (local.get $i))))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br $copy)))
        (local.set $data_len (i32.sub (local.get $len) (local.get $doff)))
        (local.set $samples (i32.div_u (local.get $data_len) (i32.const 4)))
        (local.set $i (i32.const 0))
        (block $done_samples
            (loop $scale
                (br_if $done_samples (i32.ge_u (local.get $i) (local.get $samples)))
                (f32.store
                    (i32.add
                        (i32.add (i32.const 1024) (local.get $doff))
                        (i32.mul (local.get $i) (i32.const 4)))
                    (f32.mul
                        (f32.load
                            (i32.add
                                (i32.add (local.get $ptr) (local.get $doff))
                                (i32.mul (local.get $i) (i32.const 4))))
                        (f32.const 0.5)))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br $scale)))
        (i64.or
            (i64.shl (i64.const 1024) (i64.const 32))
            (i64.extend_i32_u (i32.add (local.get $doff) (local.get $data_len)))))"#;

    wat::parse_str(format!(
        r#"(module
            (memory (export "memory") 4)
            (func (export "zc_alloc") (param i32) (result i32)
                (i32.const 200000))
            {functions}
            {gain}
            {segments}
        )"#
    ))
    .expect("gear WAT compiles")
}

fn install_gear_plugin(session: &mut Session) {
    let wasm = gear_module_wasm();
    let files = BTreeMap::from([
        ("plugin.json".to_owned(), Arc::from(gear_manifest_bytes())),
        ("main.wasm".to_owned(), Arc::from(wasm)),
    ]);
    let hooks = PluginValidationHooks::new(&|_| Ok(()));
    let prepared = parse_api_plugin_files(files, &hooks).expect("gear manifest parses");
    assert_eq!(prepared.plugin.manifest.id, "zoidcraft.gear");
    assert_eq!(prepared.plugin.manifest.contributes.geometry.len(), 1);
    assert_eq!(prepared.plugin.manifest.contributes.audio.len(), 1);
    assert_eq!(prepared.plugin.manifest.contributes.commands.len(), 1);
    assert_eq!(prepared.plugin.manifest.contributes.importers.len(), 1);
    session
        .plugins
        .install_api_plugin(prepared.plugin, true)
        .expect("install gear plugin");
}

fn tone_project(length_frames: f64) -> zc_project::Project {
    let sr = 48_000u32;
    let mut project = zc_project::Project::new_cm3_default();
    project.sequence.fps = 30;
    project.sequence.length_frames = length_frames;
    let tone: Vec<[f32; 2]> = (0..sr as usize).map(|_| [0.8, 0.8]).collect();
    let wav = zc_audio::encode_wav_f32_stereo(&tone, sr);
    let size = wav.len() as u64;
    project.assets.insert(
        "tone.wav".to_owned(),
        zc_project::AssetRecord {
            id: "tone.wav".to_owned(),
            kind: zc_project::AssetKind::default(),
            source: zc_project::AssetSource::default(),
            filename: "tone.wav".to_owned(),
            url: None,
            external: false,
            bytes: Some(wav.into()),
            missing: false,
            sha256: String::new(),
            size,
            preserved: BTreeMap::new(),
        },
    );
    project.sequence.audio_tracks = vec![zc_project::AudioTrack {
        id: zc_project::Uuid::new_v4(),
        name: "A1".to_owned(),
        enabled: true,
        muted: false,
        solo: false,
        locked: false,
        clips: vec![zc_project::AudioClip {
            id: zc_project::Uuid::new_v4(),
            name: "Tone".to_owned(),
            start: 0.0,
            length: length_frames,
            link: None,
            media: Some("tone.wav".to_owned()),
            time_curve: PropertyTrack::linear_time_curve(length_frames, 30),
            audio: zc_project::AudioClipData::default(),
            effects: Vec::new(),
            preserved: BTreeMap::new(),
        }],
        preserved: BTreeMap::new(),
    }];
    project
}

#[test]
fn gear_example_manifest_installs_and_every_contribution_runs() {
    let mut session = Session::new();
    install_gear_plugin(&mut session);

    // 1. Command: runs as one undo step and renames the project.
    let undo_before = session.history.undo_len();
    session
        .run_plugin_command("zoidcraft.gear", "add-gear", &BTreeMap::new())
        .expect("gear command runs");
    assert_eq!(session.document().project_name, "Gear Project");
    assert_eq!(session.history.undo_len(), undo_before + 1);
    session.execute(Command::Undo).expect("undo command");
    assert_ne!(session.document().project_name, "Gear Project");

    // 2. Importer: registers the spec asset and renames the project in one undo step.
    let undo_before = session.history.undo_len();
    let result = session
        .run_plugin_importer("zoidcraft.gear", "gear-spec", "spec.gear", b"teeth = 18")
        .expect("gear importer runs");
    let asset_id = zc_project::sha256_hex(b"abc");
    assert_eq!(result["assets"], json!([asset_id.clone()]));
    assert_eq!(
        session.document().project_name,
        format!("Imported Gear {asset_id}")
    );
    assert_eq!(session.history.undo_len(), undo_before + 1);
    session.execute(Command::Undo).expect("undo import");
    assert!(!session.project.assets.contains_key(&asset_id));

    // 3. Geometry: the gear object builds the mesh through the provider.
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    session
        .execute(Command::AddObject3D {
            clip_id: clip_id.clone(),
            parent_id: None,
            kind: "zoidcraft.gear/gear".to_owned(),
            name: Some("Gear".to_owned()),
        })
        .expect("gear object accepted");
    let provider = crate::PluginModuleGeometryProvider::new();
    let mesh = provider
        .build_plugin_geometry(
            &session.plugins,
            "zoidcraft.gear/gear",
            &BTreeMap::new(),
            0.0,
            30.0,
        )
        .expect("gear mesh builds");
    // 4 teeth: 16 outline points -> 16 * 12 = 192 indices (64 triangles). The gear mesh
    // carries no normals, so the flat-normal pass unrolls every triangle corner: the
    // vertex count equals the index count.
    assert_eq!(mesh.indices.len(), 192);
    assert_eq!(mesh.vertices.len(), 192);
    assert!(
        mesh.vertices
            .iter()
            .all(|v| v.position.iter().all(|c| c.is_finite())),
        "every gear vertex is finite"
    );

    // 4. Audio: the gain halves the tone clip, the values round-trip, and a missing
    //    plugin silences the contribution while keeping them.
    let mut audio_session = Session::from_project(tone_project(30.0), session.plugins.clone());
    let audio_clip_id = audio_session.document().audio_tracks[0].clips[0].id.clone();
    audio_session
        .execute(Command::AddEffect {
            clip_id: audio_clip_id,
            kind: "zoidcraft.gear/gain".to_owned(),
            name: None,
        })
        .expect("gear gain adds to an audio clip");
    let mixed = zc_audio::mix_project_audio_with_precomps_filtered(
        &audio_session.project,
        0.0,
        30.0,
        48_000,
        true,
        Some(audio_session.plugin_audio_mix()),
    )
    .expect("mix")
    .expect("audio");
    assert!(
        (mixed[500][0] - 0.4).abs() < 1e-3,
        "gear gain halves the tone, got {}",
        mixed[500][0]
    );

    // Save/open: the whole project round-trips through the .zcraft archive codec (asset
    // bytes never embed in JSON), with the plugin installed and without it.
    let saved = zc_project::save_zcraft_to_bytes(&audio_session.project).expect("serialize");
    let reopened = zc_project::load_zcraft_from_bytes(&saved).expect("deserialize");
    let with_plugin = Session::from_project(reopened.clone(), session.plugins.clone());
    let remixed = zc_audio::mix_project_audio_with_precomps_filtered(
        &with_plugin.project,
        0.0,
        30.0,
        48_000,
        true,
        Some(with_plugin.plugin_audio_mix()),
    )
    .expect("mix")
    .expect("audio");
    let loaded_fx = &reopened.sequence.audio_tracks[0].clips[0].effects;
    assert!(
        (remixed[500][0] - 0.4).abs() < 1e-3,
        "reopened mix: got {}, effects in loaded project: {loaded_fx:?}",
        remixed[500][0]
    );
    assert!(
        with_plugin
            .project
            .plugin_requirements
            .contains("zoidcraft.gear")
    );

    let missing = Session::from_project(reopened, zc_plugin::PluginRegistry::new());
    let silent = zc_audio::mix_project_audio_with_precomps_filtered(
        &missing.project,
        0.0,
        30.0,
        48_000,
        true,
        Some(missing.plugin_audio_mix()),
    )
    .expect("mix")
    .expect("audio");
    assert!(silent.iter().all(|f| f[0] == 0.0 && f[1] == 0.0));
    let doc_fx = &missing.document().audio_tracks[0].clips[0].effects[0];
    assert_eq!(doc_fx.kind, "zoidcraft.gear/gain");
    assert!(doc_fx.properties.contains_key("gain"));
}
