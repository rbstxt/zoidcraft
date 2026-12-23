#![cfg(test)]

use super::*;

use crate::model::{AssetKind, AssetRecord, AssetSource, EffectKind};
use std::fs;

pub(crate) struct TestDir(std::path::PathBuf);

impl TestDir {
    pub(crate) fn new() -> Self {
        let path = std::env::temp_dir().join(format!("zc-zcraft-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&path).expect("create test dir");
        Self(path)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) fn build_raw_tgz(entries: &[(&str, tar::EntryType, &[u8])]) -> Vec<u8> {
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = tar::Builder::new(encoder);
    for (path, kind, data) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(*kind);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        if *kind == tar::EntryType::Symlink {
            header.set_link_name("/etc/passwd").expect("set link");
            header.set_size(0);
            header.set_cksum();
            builder
                .append_data(&mut header, *path, io::empty())
                .expect("append symlink");
        } else {
            header.set_cksum();
            builder
                .append_data(&mut header, *path, *data)
                .expect("append file");
        }
    }
    builder
        .into_inner()
        .expect("finish tar")
        .finish()
        .expect("finish gzip")
}

#[test]
pub(crate) fn zcraft_disk_roundtrip_with_binary_assets_and_atomic_replace() {
    let dir = TestDir::new();
    let archive_path = dir.0.join("demo.zcraft");

    let mut project = Project::new_cm3_default();
    project.name = "RoundTrip".to_owned();
    let payload = vec![0x89, 0x50, 0x4E, 0x47, 1, 2, 3, 4, 5];
    let asset_key = project.insert_binary_asset(AssetKind::Image, "logo.png", payload.clone());

    save_zcraft(&project, &archive_path).expect("save v1");
    let loaded = load_zcraft(&archive_path).expect("load v1");
    assert_eq!(loaded.name, "RoundTrip");
    assert_eq!(
        loaded.assets[&asset_key].bytes.as_deref(),
        Some(payload.as_slice())
    );
    assert!(!loaded.assets[&asset_key].missing);

    // Atomic replace with modified project
    project.name = "RoundTrip v2".to_owned();
    save_zcraft(&project, &archive_path).expect("save v2");
    let loaded2 = load_zcraft(&archive_path).expect("load v2");
    assert_eq!(loaded2.name, "RoundTrip v2");
}

#[test]
pub(crate) fn missing_asset_in_archive_is_tolerated_and_flagged() {
    let mut project = Project::new_cm3_default();
    project.assets.insert(
        "deadbeef".to_owned(),
        AssetRecord {
            id: "deadbeef".to_owned(),
            kind: AssetKind::Image,
            source: AssetSource::File,
            filename: "missing.png".to_owned(),
            url: None,
            external: false,
            bytes: None,
            missing: true,
            sha256: "deadbeef".to_owned(),
            size: 42,
            preserved: BTreeMap::new(),
        },
    );

    let bytes = save_zcraft_to_bytes(&project).expect("save");
    let loaded = load_zcraft_from_bytes(&bytes).expect("load with missing asset");
    let rec = &loaded.assets["deadbeef"];
    assert!(rec.missing);
    assert!(rec.bytes.is_none());
    assert_eq!(rec.filename, "missing.png");
}

#[test]
pub(crate) fn attached_asset_without_readable_bytes_stops_save_and_names_asset() {
    let mut project = Project::new_cm3_default();
    project.assets.insert(
        "unreadable".to_owned(),
        AssetRecord {
            id: "unreadable".to_owned(),
            kind: AssetKind::Image,
            source: AssetSource::File,
            filename: "broken-image.png".to_owned(),
            url: None,
            external: false,
            bytes: None,
            missing: false,
            sha256: String::new(),
            size: 0,
            preserved: BTreeMap::new(),
        },
    );

    let err = save_zcraft_to_bytes(&project).expect_err("save must fail");
    let msg = err.to_string();
    assert!(
        msg.contains("broken-image.png"),
        "error must name the unreadable asset: {msg}"
    );
    assert!(
        msg.contains("bytes could not be read"),
        "error must explain why saving stopped: {msg}"
    );
}

#[test]
pub(crate) fn cancelled_save_never_replaces_existing_file() {
    let dir = TestDir::new();
    let target = dir.0.join("cancelled.zcraft");
    fs::write(&target, b"original bytes").expect("seed original");
    let project = Project::new_cm3_default();
    let err =
        save_zcraft_cancellable(&project, &target, || true).expect_err("cancelled save must fail");
    assert!(matches!(err, ProjectError::Cancelled));
    assert_eq!(fs::read(&target).expect("read original"), b"original bytes");
}

#[test]
pub(crate) fn damaged_parts_become_placeholders_and_survive_load_save_load() {
    let project = Project::new_cm3_default();
    let mut document = serde_json::to_value(&project).expect("serialize valid project");

    let mut malformed_layer = serde_json::json!({
        "id": null,
        "name": "Broken text",
        "kind": { "type": "text2_d", "text": 42 },
    });

    let mut effect_host = serde_json::to_value(Layer::new(
        "Effect host",
        LayerKind::Generator,
        [1920, 1080],
    ))
    .expect("serialize effect host");
    effect_host["effects"] = serde_json::json!([
        {
            "id": null,
            "name": "Broken effect",
            "kind": { "type": "standard", "id": 7 },
            "custom_future_field": { "nested": true },
        }
    ]);

    let mut object = Object3D::new(
        "Material host",
        Object3DKind::Dummy {
            original_type: None,
            payload: serde_json::json!({"kept": true}),
        },
    );
    object.id = uuid::Uuid::new_v4();
    let mut object_json = serde_json::to_value(&object).expect("serialize object");
    object_json["material"] = serde_json::json!({
        "kind": "single_color",
        "color": "not-a-property-track",
    });
    let mut scene_host = serde_json::to_value(Layer::new_scene_3d([1920, 1080], Vec::new()))
        .expect("serialize scene host");
    scene_host["kind"]["objects"] = serde_json::Value::Array(vec![object_json]);

    malformed_layer["resolution"] = serde_json::json!([1920, 1080]);
    document["sequence"]["video_tracks"][0]["clips"][0]["layer"]["kind"] = serde_json::json!({
        "type": "composite",
        "layers": [malformed_layer, effect_host, scene_host],
    });

    let project_json = serde_json::to_vec(&document).expect("encode damaged document");
    let archive = build_raw_tgz(&[("project.json", tar::EntryType::Regular, &project_json)]);
    let loaded = load_zcraft_from_bytes(&archive).expect("damaged parts must not fail open");

    let layer = &loaded.sequence.video_tracks[0].clips[0].layer;
    let LayerKind::Composite { layers } = &layer.kind else {
        panic!("composite host must remain readable");
    };
    assert_eq!(layers.len(), 3);

    assert!(
        layers[0].name.starts_with("Unavailable:"),
        "damaged layer must become an unavailable placeholder"
    );
    let LayerKind::Plugin { payload, .. } = &layers[0].kind else {
        panic!("damaged layer must use a preserved plugin placeholder");
    };
    assert!(
        payload.get("kind").is_some(),
        "original layer data is retained"
    );

    let effect = &layers[1].effects[0];
    assert!(effect.name.starts_with("Unavailable:"));
    assert_eq!(effect.enabled.value, crate::model::PropertyValue::Option(0));
    assert!(
        effect.preserved.contains_key("damaged_payload"),
        "damaged effect payload must be retained for resave"
    );

    let LayerKind::Scene3D { objects, .. } = &layers[2].kind else {
        panic!("scene host must remain readable");
    };
    let material = objects[0].material.as_ref().expect("material retained");
    assert!(
        matches!(material, crate::model::MaterialSpec::Unknown { .. }),
        "damaged material must become a preserved Unknown material"
    );

    let resaved = save_zcraft_to_bytes(&loaded).expect("resave repaired project");
    let reloaded = load_zcraft_from_bytes(&resaved).expect("reload resaved project");
    let resaved_twice = save_zcraft_to_bytes(&reloaded).expect("second resave");
    let third = load_zcraft_from_bytes(&resaved_twice).expect("third load");
    assert_eq!(
        serde_json::to_value(&reloaded).expect("serialize second load"),
        serde_json::to_value(&third).expect("serialize third load"),
        "load-save-load must be stable once placeholders and archive metadata are materialized"
    );
}

pub(crate) fn deterministic_next(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

pub(crate) fn mutate_json_at_pointer(document: &mut serde_json::Value, case: u64) {
    const LAYER: &str = "/sequence/video_tracks/0/clips/0/layer";
    match case % 12 {
        0 => {
            if let Some(v) = document.pointer_mut(&format!("{LAYER}/kind/type")) {
                *v = serde_json::json!("future_plugin_layer");
            }
        }
        1 => {
            if let Some(v) = document.pointer_mut(&format!("{LAYER}/kind")) {
                *v = serde_json::json!({"type":"text2_d","text":9});
            }
        }
        2 => {
            if let Some(v) = document.pointer_mut(&format!("{LAYER}/effects")) {
                *v = serde_json::json!({"not":"a list"});
            }
        }
        3 => {
            if let Some(v) = document.pointer_mut("/sequence/video_tracks") {
                *v = serde_json::json!({"not":"a list"});
            }
        }
        4 => {
            if let Some(v) = document.pointer_mut("/sequence/video_tracks/0/clips/0/length") {
                *v = serde_json::json!(-25.0);
            }
        }
        5 => {
            if let Some(v) = document.pointer_mut("/sequence/video_tracks/0/clips/0/start") {
                *v = serde_json::json!("bad start");
            }
        }
        6 => {
            if let Some(v) = document.pointer_mut("/sequence/fps") {
                *v = serde_json::json!(0);
            }
        }
        7 => {
            if let Some(v) = document.pointer_mut("/sequence/exact_fps") {
                *v = serde_json::json!(0.0);
            }
        }
        8 => {
            if let Some(v) = document.pointer_mut("/sequence/video_tracks/0/clips/0/time_curve") {
                *v = serde_json::Value::Null;
            }
        }
        9 => {
            if let Some(v) = document.pointer_mut(&format!("{LAYER}/opacity")) {
                *v = serde_json::json!("bad opacity");
            }
        }
        10 => {
            if let Some(v) = document.pointer_mut("/sequence/video_tracks/0/clips") {
                *v = serde_json::json!([null, {"name":"missing almost everything"}]);
            }
        }
        _ => {
            if let Some(v) = document.pointer_mut("/sequence/video_tracks/0") {
                *v = serde_json::json!({"name":"damaged track","clips":"bad"});
            }
        }
    }
}

#[test]
pub(crate) fn deterministic_project_mutation_fuzz_never_panics_and_resaves_stably() {
    let valid = Project::new_cm3_default();
    let valid_document = serde_json::to_value(&valid).expect("serialize seed project");
    let mut rng = 0x5a49_c3d2_e1f0_1122_u64;

    for iteration in 0..30_u64 {
        let mut document = valid_document.clone();
        let case = deterministic_next(&mut rng);
        mutate_json_at_pointer(&mut document, case);
        if iteration % 3 == 2 {
            // Exercise two simultaneous repairs without making iteration order dependent on HashMap state.
            mutate_json_at_pointer(&mut document, case / 7 + 1);
        }
        let project_json = serde_json::to_vec(&document).expect("mutated document remains JSON");
        let archive = build_raw_tgz(&[("project.json", tar::EntryType::Regular, &project_json)]);
        if let Ok(first) = load_zcraft_from_bytes(&archive) {
            let saved_once = save_zcraft_to_bytes(&first).expect("save mutated load");
            let second = load_zcraft_from_bytes(&saved_once).expect("reload mutated save");
            let saved_twice = save_zcraft_to_bytes(&second).expect("resave mutated project");
            let third = load_zcraft_from_bytes(&saved_twice).expect("third load");
            assert_eq!(
                serde_json::to_value(&second).expect("serialize second"),
                serde_json::to_value(&third).expect("serialize third"),
                "load-save-load must be stable for mutation iteration {iteration}"
            );
        }
    }

    let valid_archive = save_zcraft_to_bytes(&valid).expect("save valid seed");
    for iteration in 0..24_usize {
        let mut corrupted = valid_archive.clone();
        let pos = (deterministic_next(&mut rng) as usize) % corrupted.len();
        corrupted[pos] ^= 1 << (iteration % 8);
        // Must return normally (normally an error); panicking or aborting fails this test.
        let _ = load_zcraft_from_bytes(&corrupted);
    }
}

#[test]
pub(crate) fn rejects_path_traversal_and_symlinks() {
    assert!(matches!(
        validate_archive_path("../evil.json", false),
        Err(ProjectError::InvalidArchivePath(_))
    ));
    assert!(matches!(
        validate_archive_path("assets/../../etc/passwd", false),
        Err(ProjectError::InvalidArchivePath(_))
    ));
    assert!(matches!(
        validate_archive_path("/etc/passwd", false),
        Err(ProjectError::InvalidArchivePath(_))
    ));
    assert!(matches!(
        validate_archive_path("foo\0bar", false),
        Err(ProjectError::InvalidArchivePath(_))
    ));

    let bad_symlink = build_raw_tgz(&[("assets/link", tar::EntryType::Symlink, b"")]);
    assert!(matches!(
        load_zcraft_from_bytes(&bad_symlink),
        Err(ProjectError::DisallowedEntryType { .. })
    ));
}

#[test]
pub(crate) fn rejects_integrity_mismatch_and_deep_json_and_size_limits() {
    let project = Project::new_cm3_default();
    let project_json = serde_json::to_vec(&project).expect("json");
    let mut integrity = BTreeMap::new();
    integrity.insert(
        "project.json".to_owned(),
        IntegrityEntry {
            size: project_json.len() as u64,
            sha256: "0000000000000000000000000000000000000000000000000000000000000000".into(),
        },
    );
    let meta = ZcraftMeta {
        format: "zoidcraft".into(),
        schema_version: 1,
        app_version: "0.1.0".into(),
        project_name: "Bad".into(),
        created_utc: "2026-11-24T00:00:00Z".into(),
        modified_utc: "2026-11-24T00:00:00Z".into(),
        imported_from_pz_version: None,
        required_plugins: Vec::new(),
        missing_assets: Vec::new(),
        integrity,
    };
    let meta_json = serde_json::to_vec(&meta).expect("meta");
    let corrupted = build_raw_tgz(&[
        ("manifest.json", tar::EntryType::Regular, &meta_json),
        ("project.json", tar::EntryType::Regular, &project_json),
    ]);
    assert!(matches!(
        load_zcraft_from_bytes(&corrupted),
        Err(ProjectError::IntegrityMismatch { .. })
    ));

    let deep = format!("{}{}", "[".repeat(130), "]".repeat(130));
    assert!(matches!(
        check_json_depth(deep.as_bytes(), MAX_JSON_NESTING_DEPTH),
        Err(ProjectError::JsonNestingTooDeep { .. })
    ));

    let valid_bytes = save_zcraft_to_bytes(&project).expect("valid");
    assert!(matches!(
        load_zcraft_with_limits(&valid_bytes, 64, MAX_JSON_ENTRY_BYTES, MAX_ARCHIVE_ENTRIES),
        Err(ProjectError::ArchiveTooLarge { .. })
    ));
}

#[test]
pub(crate) fn writer_emits_spec03_manifest_and_validates_before_clobbering_existing_file() {
    let dir = TestDir::new();
    let archive_path = dir.0.join("guarded.zcraft");

    let mut project = Project::new_cm3_default();
    project.name = "SafeOriginal".to_owned();
    project
        .plugin_requirements
        .insert("expressions-plus".to_owned());
    save_zcraft(&project, &archive_path).expect("initial save");

    // Verify manifest.json is written with {id, features} objects and UTC timestamps.
    let raw = fs::read(&archive_path).expect("read archive");
    let mut tar_archive = tar::Archive::new(GzDecoder::new(raw.as_slice()));
    let mut manifest_raw = None;
    for entry in tar_archive.entries().expect("entries") {
        let mut e = entry.expect("entry");
        if e.path().expect("path").to_string_lossy() == "manifest.json" {
            let mut buf = Vec::new();
            e.read_to_end(&mut buf).expect("read manifest");
            manifest_raw = Some(buf);
        }
    }
    let manifest_bytes = manifest_raw.expect("manifest.json must exist in archive");
    let manifest_val: serde_json::Value =
        serde_json::from_slice(&manifest_bytes).expect("parse manifest json");
    assert!(
        manifest_val["created_utc"]
            .as_str()
            .is_some_and(|s| s.ends_with('Z'))
    );
    assert!(
        manifest_val["modified_utc"]
            .as_str()
            .is_some_and(|s| s.ends_with('Z'))
    );
    assert_eq!(
        manifest_val["required_plugins"][0]["id"],
        "expressions-plus"
    );
    assert!(manifest_val["required_plugins"][0]["features"].is_array());

    // Pre-write validation rejects oversized JSON before touching disk.
    let too_small_limit = save_zcraft_to_bytes_with_limits(
        &project,
        MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        128,
        MAX_ARCHIVE_ENTRIES,
        MAX_JSON_NESTING_DEPTH,
    );
    assert!(matches!(
        too_small_limit,
        Err(ProjectError::JsonEntryTooLarge { .. })
    ));

    // Existing readable archive on disk remains untouched and readable.
    let reloaded = load_zcraft(&archive_path).expect("original archive intact");
    assert_eq!(reloaded.name, "SafeOriginal");

    // Manifest metadata (created_utc + plugin features) survives open -> save -> open.
    let mut custom_manifest = serde_json::json!({
        "format": "zoidcraft",
        "schema_version": 1,
        "app_version": "0.1.0",
        "project_name": "FeatureTest",
        "created_utc": "2025-01-02T03:04:05Z",
        "modified_utc": "2025-01-02T03:04:05Z",
        "required_plugins": [
            { "id": "expressions-plus", "features": ["expressions", "sequence-controls"] }
        ],
        "missing_assets": [],
        "integrity": {}
    });
    let p_json = serde_json::to_vec(&Project::new_cm3_default()).expect("project json");
    custom_manifest["integrity"]["project.json"] = serde_json::json!({
        "size": p_json.len(),
        "sha256": sha256_hex(&p_json)
    });
    let m_json = serde_json::to_vec(&custom_manifest).expect("manifest json");
    let tgz = build_raw_tgz(&[
        ("manifest.json", tar::EntryType::Regular, &m_json),
        ("project.json", tar::EntryType::Regular, &p_json),
    ]);
    let opened = load_zcraft_from_bytes(&tgz).expect("load spec03 manifest");
    assert!(opened.plugin_requirements.contains("expressions-plus"));
    let resaved = save_zcraft_to_bytes(&opened).expect("resave");
    let mut tar2 = tar::Archive::new(GzDecoder::new(resaved.as_slice()));
    let mut resaved_manifest: Option<serde_json::Value> = None;
    for e in tar2.entries().expect("entries") {
        let mut e = e.expect("entry");
        if e.path().expect("path").to_string_lossy() == "manifest.json" {
            let mut buf = Vec::new();
            e.read_to_end(&mut buf).expect("read");
            resaved_manifest = Some(serde_json::from_slice(&buf).expect("parse"));
        }
    }
    let rm = resaved_manifest.expect("manifest preserved");
    assert_eq!(rm["created_utc"], "2025-01-02T03:04:05Z");
    assert_eq!(rm["required_plugins"][0]["id"], "expressions-plus");
    assert_eq!(
        rm["required_plugins"][0]["features"],
        serde_json::json!(["expressions", "sequence-controls"])
    );

    // If manifest later clears features to [], stale features in project.json are cleared on resave.
    let mut stale_project = opened.clone();
    stale_project.preserved.insert(
        "manifest_plugin_features".to_owned(),
        serde_json::json!({ "expressions-plus": ["stale-feature"] }),
    );
    let p_stale_json = serde_json::to_vec(&stale_project).expect("stale project json");
    let empty_feat_manifest = serde_json::json!({
        "format": "zoidcraft",
        "schema_version": 1,
        "app_version": "0.1.0",
        "project_name": "EmptyFeat",
        "created_utc": "2025-01-02T03:04:05Z",
        "modified_utc": "2025-01-02T03:04:05Z",
        "required_plugins": [{ "id": "expressions-plus", "features": [] }],
        "missing_assets": [],
        "integrity": {
            "project.json": { "size": p_stale_json.len(), "sha256": sha256_hex(&p_stale_json) }
        }
    });
    let m_empty_json = serde_json::to_vec(&empty_feat_manifest).expect("empty manifest");
    let tgz_empty = build_raw_tgz(&[
        ("manifest.json", tar::EntryType::Regular, &m_empty_json),
        ("project.json", tar::EntryType::Regular, &p_stale_json),
    ]);
    let opened_empty = load_zcraft_from_bytes(&tgz_empty).expect("load empty features");
    let resaved_empty = save_zcraft_to_bytes(&opened_empty).expect("resave empty features");
    let mut tar3 = tar::Archive::new(GzDecoder::new(resaved_empty.as_slice()));
    let mut rm3: Option<serde_json::Value> = None;
    for e in tar3.entries().expect("entries") {
        let mut e = e.expect("entry");
        if e.path().expect("path").to_string_lossy() == "manifest.json" {
            let mut buf = Vec::new();
            e.read_to_end(&mut buf).expect("read");
            rm3 = Some(serde_json::from_slice(&buf).expect("parse"));
        }
    }
    assert_eq!(
        rm3.expect("manifest")["required_plugins"][0]["features"],
        serde_json::json!([])
    );

    // Long asset path triggering GNU @LongLink header obeys exact uncompressed TAR limit.
    let mut long_proj = Project::new_cm3_default();
    let long_key = "a".repeat(140);
    long_proj.assets.insert(
        long_key.clone(),
        AssetRecord {
            id: long_key,
            kind: AssetKind::Misc,
            source: AssetSource::File,
            filename: "long.bin".to_owned(),
            url: None,
            external: false,
            bytes: Some(vec![7u8; 512].into()),
            missing: false,
            sha256: sha256_hex(&[7u8; 512]),
            size: 512,
            preserved: BTreeMap::new(),
        },
    );
    let full_bytes = save_zcraft_to_bytes(&long_proj).expect("save long path");
    let mut raw_tar = Vec::new();
    GzDecoder::new(full_bytes.as_slice())
        .read_to_end(&mut raw_tar)
        .expect("gunzip");
    // Exact limit succeeds, limit - 1 fails with ArchiveTooLarge.
    assert!(
        save_zcraft_to_bytes_with_limits(
            &long_proj,
            raw_tar.len() as u64,
            MAX_JSON_ENTRY_BYTES,
            MAX_ARCHIVE_ENTRIES,
            MAX_JSON_NESTING_DEPTH,
        )
        .is_ok()
    );
    assert!(matches!(
        save_zcraft_to_bytes_with_limits(
            &long_proj,
            raw_tar.len() as u64 - 1,
            MAX_JSON_ENTRY_BYTES,
            MAX_ARCHIVE_ENTRIES,
            MAX_JSON_NESTING_DEPTH,
        ),
        Err(ProjectError::ArchiveTooLarge { .. })
    ));
}

#[test]
pub(crate) fn zcraft_roundtrips_standard_and_namespaced_plugin_effects() {
    let dir = TestDir::new();
    let archive_path = dir.0.join("effects.zcraft");

    let mut project = Project::new_cm3_default();
    let layer = &mut project.sequence.video_tracks[0].clips[0].layer;
    layer
        .effects
        .push(crate::effects::create_standard_effect("bloom").expect("bloom"));
    layer
        .effects
        .push(crate::effects::create_zoidium_effect("vhs").expect("vhs"));
    project
        .plugin_requirements
        .insert("openzoid-legacy".to_owned());

    save_zcraft(&project, &archive_path).expect("save project with standard and plugin fx");
    let loaded = load_zcraft(&archive_path).expect("load project with standard and plugin fx");
    let loaded_fx = &loaded.sequence.video_tracks[0].clips[0].layer.effects;
    assert_eq!(loaded_fx.len(), 2);
    assert_eq!(loaded_fx[0].kind, EffectKind::Standard("bloom".to_owned()));
    assert_eq!(
        loaded_fx[1].kind,
        EffectKind::Plugin {
            plugin_id: "openzoid-legacy".to_owned(),
            effect_id: "vhs".to_owned(),
        }
    );
}

#[test]
pub(crate) fn save_rejects_non_finite_floats_without_clobbering_existing_file() {
    let dir = TestDir::new();
    let archive_path = dir.0.join("finite.zcraft");

    let valid = Project::new_cm3_default();
    save_zcraft(&valid, &archive_path).expect("initial save");

    let mut bad = Project::new_cm3_default();
    bad.sequence.video_tracks[0].clips[0].layer.opacity =
        crate::model::PropertyTrack::number(f64::NAN);
    assert!(save_zcraft(&bad, &archive_path).is_err());

    let reloaded = load_zcraft(&archive_path).expect("existing file must remain readable");
    assert_eq!(reloaded.name, valid.name);
}

#[test]
pub(crate) fn loader_sanitizes_compositions_and_enforces_integrity_versions_and_duplicates() {
    // 1. Sanitizes compositions and nested layer resolutions.
    let mut proj = Project::new_cm3_default();
    let comp_id = uuid::Uuid::new_v4();
    let mut comp = Sequence {
        fps: 0,
        resolution: [0, 0],
        length_frames: -5.0,
        ..Sequence::default()
    };
    let mut nested_child = Layer::new("Child", LayerKind::Generator, [0, 0]);
    nested_child.resolution = [0, 0];
    let mut parent_layer = Layer::new(
        "Parent",
        LayerKind::Composite {
            layers: vec![nested_child],
        },
        [0, 0],
    );
    parent_layer.resolution = [0, 0];
    comp.video_tracks.push(crate::model::VideoTrack {
        id: uuid::Uuid::new_v4(),
        name: "V1".into(),
        enabled: true,
        solo: false,
        locked: false,
        is_3d: false,
        clips: vec![crate::model::VideoClip {
            id: uuid::Uuid::new_v4(),
            name: "CompClip".into(),
            start: 0.0,
            length: 10.0,
            link: None,
            media: None,
            time_curve: crate::model::PropertyTrack::linear_time_curve(10.0, 30),
            layer: parent_layer,
            preserved: BTreeMap::new(),
        }],
        preserved: BTreeMap::new(),
    });
    proj.compositions.insert(comp_id, comp);
    let bytes = save_zcraft_to_bytes(&proj).expect("save");
    let loaded = load_zcraft_from_bytes(&bytes).expect("load");
    let loaded_comp = &loaded.compositions[&comp_id];
    assert_eq!(loaded_comp.fps, 1);
    assert_eq!(loaded_comp.resolution, [1, 1]);
    assert!((loaded_comp.length_frames - 1.0).abs() < 1e-9);
    let loaded_layer = &loaded_comp.video_tracks[0].clips[0].layer;
    assert_eq!(loaded_layer.resolution, [1, 1]);
    let LayerKind::Composite { ref layers } = loaded_layer.kind else {
        panic!("expected composite");
    };
    assert_eq!(layers[0].resolution, [1, 1]);

    // 2. Rejects duplicate manifest.json and duplicate project.json.
    let base_proj = Project::new_cm3_default();
    let p_json = serde_json::to_vec(&base_proj).expect("json");
    let valid_meta = serde_json::to_vec(&ZcraftMeta {
        format: "zoidcraft".into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        app_version: "0.1.0".into(),
        project_name: "Dup".into(),
        created_utc: String::new(),
        modified_utc: String::new(),
        imported_from_pz_version: None,
        required_plugins: Vec::new(),
        missing_assets: Vec::new(),
        integrity: BTreeMap::new(),
    })
    .expect("meta");
    let dup_manifest = build_raw_tgz(&[
        ("manifest.json", tar::EntryType::Regular, &valid_meta),
        ("manifest.json", tar::EntryType::Regular, &valid_meta),
        ("project.json", tar::EntryType::Regular, &p_json),
    ]);
    assert!(matches!(
        load_zcraft_from_bytes(&dup_manifest),
        Err(ProjectError::UnsupportedFormat(_))
    ));
    let dup_project = build_raw_tgz(&[
        ("manifest.json", tar::EntryType::Regular, &valid_meta),
        ("project.json", tar::EntryType::Regular, &p_json),
        ("project.json", tar::EntryType::Regular, &p_json),
    ]);
    assert!(matches!(
        load_zcraft_from_bytes(&dup_project),
        Err(ProjectError::UnsupportedFormat(_))
    ));

    // 3. Rejects future schema_version and project.version.
    let future_meta = serde_json::to_vec(&ZcraftMeta {
        format: "zoidcraft".into(),
        schema_version: PROJECT_SCHEMA_VERSION + 1,
        app_version: "9.9.9".into(),
        project_name: "Future".into(),
        created_utc: String::new(),
        modified_utc: String::new(),
        imported_from_pz_version: None,
        required_plugins: Vec::new(),
        missing_assets: Vec::new(),
        integrity: BTreeMap::new(),
    })
    .expect("future meta");
    let future_manifest_tgz = build_raw_tgz(&[
        ("manifest.json", tar::EntryType::Regular, &future_meta),
        ("project.json", tar::EntryType::Regular, &p_json),
    ]);
    assert!(matches!(
        load_zcraft_from_bytes(&future_manifest_tgz),
        Err(ProjectError::UnsupportedFormat(_))
    ));

    let mut future_proj = Project::new_cm3_default();
    future_proj.version = PROJECT_SCHEMA_VERSION + 1;
    let fp_json = serde_json::to_vec(&future_proj).expect("fp json");
    let future_proj_tgz = build_raw_tgz(&[("project.json", tar::EntryType::Regular, &fp_json)]);
    assert!(matches!(
        load_zcraft_from_bytes(&future_proj_tgz),
        Err(ProjectError::UnsupportedFormat(_))
    ));

    // 4. Rejects IntegrityEntry size mismatch even when sha256 matches.
    let mut bad_size_integrity = BTreeMap::new();
    bad_size_integrity.insert(
        "project.json".to_owned(),
        IntegrityEntry {
            size: p_json.len() as u64 + 1,
            sha256: sha256_hex(&p_json),
        },
    );
    let bad_size_meta = serde_json::to_vec(&ZcraftMeta {
        format: "zoidcraft".into(),
        schema_version: PROJECT_SCHEMA_VERSION,
        app_version: "0.1.0".into(),
        project_name: "BadSize".into(),
        created_utc: String::new(),
        modified_utc: String::new(),
        imported_from_pz_version: None,
        required_plugins: Vec::new(),
        missing_assets: Vec::new(),
        integrity: bad_size_integrity,
    })
    .expect("bad size meta");
    let bad_size_tgz = build_raw_tgz(&[
        ("manifest.json", tar::EntryType::Regular, &bad_size_meta),
        ("project.json", tar::EntryType::Regular, &p_json),
    ]);
    assert!(matches!(
        load_zcraft_from_bytes(&bad_size_tgz),
        Err(ProjectError::IntegrityMismatch { .. })
    ));

    // 5. Rejects tampered asset against record.sha256 even without manifest.json.
    let mut asset_proj = Project::new_cm3_default();
    let key = asset_proj.insert_binary_asset(AssetKind::Image, "a.png", b"good".to_vec());
    let ap_json = serde_json::to_vec(&asset_proj).expect("ap json");
    let asset_path = format!("assets/{key}");
    let tampered_no_manifest = build_raw_tgz(&[
        ("project.json", tar::EntryType::Regular, &ap_json),
        (&asset_path, tar::EntryType::Regular, b"evil"),
    ]);
    assert!(matches!(
        load_zcraft_from_bytes(&tampered_no_manifest),
        Err(ProjectError::IntegrityMismatch { .. })
    ));
}

#[test]
pub(crate) fn raw_compressed_limit_maps_to_archive_too_large_during_entry_read() {
    let mut proj = Project::new_cm3_default();
    // Incompressible pseudo-random bytes so compressed stream is larger than raw limit.
    let mut blob = Vec::with_capacity(8192);
    let mut state: u32 = 0x1234_5678;
    for _ in 0..8192 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        blob.push((state >> 24) as u8);
    }
    proj.insert_binary_asset(AssetKind::Misc, "noise.bin", blob);
    let bytes = save_zcraft_to_bytes(&proj).expect("save");
    // Set max_uncompressed smaller than compressed size so `raw_exceeded` triggers mid-entry.
    let limit = (bytes.len() / 2) as u64;
    assert!(matches!(
        load_zcraft_from_reader_with_limits(
            bytes.as_slice(),
            limit,
            MAX_JSON_ENTRY_BYTES,
            MAX_ARCHIVE_ENTRIES,
            MAX_RETAINED_ASSET_BYTES,
        ),
        Err(ProjectError::ArchiveTooLarge { .. })
    ));
}

#[test]
pub(crate) fn rejects_truncated_gzip_trailer_on_load() {
    let proj = Project::new_cm3_default();
    let bytes = save_zcraft_to_bytes(&proj).expect("save valid .zcraft");
    // Strip the last 4 bytes (inside the 8-byte gzip CRC32/ISIZE trailer) so the TAR
    // entries themselves decompress completely, but the gzip stream is truncated.
    let truncated = &bytes[..bytes.len().saturating_sub(4)];
    let err = load_zcraft_from_bytes(truncated).expect_err("truncated gzip must fail");
    assert!(
        matches!(err, ProjectError::Io(_)),
        "expected Io error on truncated gzip trailer, got: {err:?}"
    );

    // Also reject a corrupted CRC byte in the gzip trailer.
    let mut bad_crc = bytes.clone();
    let idx = bad_crc.len() - 6;
    bad_crc[idx] ^= 0xFF;
    let err_crc = load_zcraft_from_bytes(&bad_crc).expect_err("corrupt gzip CRC must fail");
    assert!(
        matches!(err_crc, ProjectError::Io(_)),
        "expected Io error on corrupt gzip CRC, got: {err_crc:?}"
    );
}

#[test]
pub(crate) fn adaptive_gzip_compression_selects_stored_for_large_media_and_fast_otherwise() {
    let two_mib = vec![0x42u8; 2 * 1024 * 1024];
    let half_mib = vec![0x11u8; 512 * 1024];
    let one_mib = vec![0x22u8; 1024 * 1024];

    // Empty or small assets -> Compression::fast()
    assert_eq!(choose_archive_gzip_compression(&[]), Compression::fast());
    assert_eq!(
        choose_archive_gzip_compression(&[("logo.png".to_owned(), half_mib.as_slice())]),
        Compression::fast()
    );

    // >= 1 MiB and > 50% already-compressed extension -> Compression::none()
    assert_eq!(
        choose_archive_gzip_compression(&[("clip.MP4".to_owned(), one_mib.as_slice())]),
        Compression::none()
    );
    assert_eq!(
        choose_archive_gzip_compression(&[
            ("clip.mp4".to_owned(), two_mib.as_slice()),
            ("raw.wav".to_owned(), one_mib.as_slice()),
        ]),
        Compression::none()
    );

    // <= 50% already-compressed -> Compression::fast()
    assert_eq!(
        choose_archive_gzip_compression(&[
            ("clip.mp4".to_owned(), one_mib.as_slice()),
            ("raw.wav".to_owned(), one_mib.as_slice()),
        ]),
        Compression::fast()
    );
    assert_eq!(
        choose_archive_gzip_compression(&[("audio.wav".to_owned(), two_mib.as_slice())]),
        Compression::fast()
    );

    // Full disk roundtrip with >1 MiB MP4 exercises stored-block single-member gzip streaming.
    let dir = TestDir::new();
    let path = dir.0.join("large_video.zcraft");
    let mut proj = Project::new_cm3_default();
    let key = proj.insert_binary_asset(AssetKind::Av, "footage.mp4", two_mib.clone());
    save_zcraft(&proj, &path).expect("save streaming stored-block zcraft");
    let loaded = load_zcraft(&path).expect("load stored-block zcraft");
    assert_eq!(
        loaded.assets[&key].bytes.as_deref(),
        Some(two_mib.as_slice())
    );
}
