use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cm3_default_starter_project_matches_spec() {
        let project = Project::new_cm3_default();
        assert_eq!(project.version, PROJECT_SCHEMA_VERSION);
        assert_eq!(project.name, "project");
        assert_eq!(project.sequence.resolution, [1920, 1080]);
        assert_eq!(project.sequence.fps, 30);
        assert!((project.sequence.length_frames - 180.0).abs() < 1e-9);
        assert_eq!(project.sequence.background_color, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(project.sequence.video_tracks.len(), 1);
        assert_eq!(project.sequence.video_tracks[0].clips.len(), 1);
        assert_eq!(project.sequence.audio_tracks.len(), 1);
        assert!(project.sequence.audio_tracks[0].clips.is_empty());

        let clip = &project.sequence.video_tracks[0].clips[0];
        assert!((clip.start - 0.0).abs() < 1e-9);
        assert!((clip.length - 180.0).abs() < 1e-9);
        assert_eq!(clip.time_curve.keyframes.len(), 2);
        assert_eq!(clip.time_curve.static_behavior, StaticBehavior::Linear);
        assert_eq!(clip.layer.blending, "BLEND_SRC_OVER");

        let LayerKind::Scene3D {
            objects,
            shadow_mode,
        } = &clip.layer.kind
        else {
            panic!("expected Scene3D layer");
        };
        assert_eq!(*shadow_mode, CompatMode::Current);
        assert_eq!(objects.len(), 1);

        // Camera "Camera" at [0, 0, 80]
        assert_eq!(objects[0].name, "Camera");
        assert_eq!(
            objects[0].position.value,
            PropertyValue::Vec3([0.0, 0.0, 80.0])
        );
        assert!(matches!(objects[0].kind, Object3DKind::Camera(_)));
    }

    #[test]
    fn project_json_roundtrip_is_lossless() {
        let project = Project::new_cm3_default();
        let json = serde_json::to_string(&project).expect("serialize project");
        let parsed: Project = serde_json::from_str(&json).expect("deserialize project");
        assert_eq!(project, parsed);
    }

    #[test]
    fn effect_kind_standard_serializes_internally_tagged_and_roundtrips() {
        let std_kind = EffectKind::Standard("bloom".to_owned());
        let json = serde_json::to_value(&std_kind).expect("serialize standard effect kind");
        assert_eq!(
            json,
            serde_json::json!({ "type": "standard", "id": "bloom" })
        );
        let parsed: EffectKind = serde_json::from_value(json).expect("deserialize standard");
        assert_eq!(parsed, std_kind);

        let plugin_kind = EffectKind::Plugin {
            plugin_id: "openzoid-legacy".to_owned(),
            effect_id: "vhs".to_owned(),
        };
        let pjson = serde_json::to_value(&plugin_kind).expect("serialize plugin effect kind");
        let pparsed: EffectKind = serde_json::from_value(pjson).expect("deserialize plugin");
        assert_eq!(pparsed, plugin_kind);
    }

    #[test]
    fn cm3_tween_decoding_handles_hold_bit8_and_high_bits() {
        let cp = [[-10.0, 0.0], [10.0, 0.0]];
        // tween == 256: easing_index == 0 (Hold) takes precedence over Bezier bit 8.
        let hold_256 =
            PropertyKeyframe::from_cm3_tween(0.0, PropertyValue::Number(1.0), 256, cp, true);
        assert_eq!(hold_256.easing_index, 0);
        assert!(!hold_256.is_bezier);

        // tween == 257: easing_index == 1, bit 8 == 1 => Bezier.
        let bez_257 =
            PropertyKeyframe::from_cm3_tween(0.0, PropertyValue::Number(1.0), 257, cp, true);
        assert_eq!(bez_257.easing_index, 1);
        assert!(bez_257.is_bezier);

        // High bits above bit 8 do not break bit 8 masking: (3 << 8) | 1 => bit 8 is 1.
        let high_on = PropertyKeyframe::from_cm3_tween(
            0.0,
            PropertyValue::Number(1.0),
            (3 << 8) | 1,
            cp,
            true,
        );
        assert_eq!(high_on.easing_index, 1);
        assert!(high_on.is_bezier);

        // (2 << 8) | 1 => bit 8 is 0 => not Bezier.
        let high_off = PropertyKeyframe::from_cm3_tween(
            0.0,
            PropertyValue::Number(1.0),
            (2 << 8) | 1,
            cp,
            true,
        );
        assert_eq!(high_off.easing_index, 1);
        assert!(!high_off.is_bezier);
    }

    #[test]
    fn camera_dof_default_uses_percent_blur_scale() {
        let dof = CameraDofParams::default();
        assert_eq!(dof.near_blur.value.as_f64(), Some(100.0));
        assert_eq!(dof.far_blur.value.as_f64(), Some(100.0));
    }

    #[test]
    fn insert_binary_asset_prehashed_preserves_url_and_avoids_rehashing() {
        let mut project = Project::new_cm3_default();
        let payload = b"prehashed-video-payload".to_vec();
        // Deliberately distinct valid 64-hex digest (with uppercase letters) proves we trust
        // a valid pre-computed SHA-256 without recomputing `sha256_hex(&bytes)`.
        let sentinel_digest = "A1B2C3D4".repeat(8);
        let expected_canonical = sentinel_digest.to_ascii_lowercase();
        let disk_path = "/media/clips/intro.mp4".to_owned();

        let id = project.insert_binary_asset_prehashed(
            AssetKind::Av,
            "intro.mp4",
            Some(disk_path.clone()),
            payload.clone(),
            sentinel_digest,
        );
        assert_eq!(id, expected_canonical);
        assert_ne!(id, sha256_hex(&payload));
        let rec = &project.assets[&id];
        assert_eq!(rec.id, expected_canonical);
        assert_eq!(rec.sha256, expected_canonical);
        assert_eq!(rec.url.as_deref(), Some(disk_path.as_str()));
        assert!(!rec.external);
        assert!(!rec.missing);
        assert_eq!(rec.size, payload.len() as u64);
        assert_eq!(rec.bytes.as_deref(), Some(payload.as_slice()));

        // Invalid digest (wrong length or non-hex) falls back to computing real SHA-256.
        let fallback_short = project.insert_binary_asset_prehashed(
            AssetKind::Av,
            "short.mp4",
            Some("/media/short.mp4".to_owned()),
            payload.clone(),
            "deadbeef".to_owned(),
        );
        let real_digest = sha256_hex(&payload);
        assert_eq!(fallback_short, real_digest);
        assert_eq!(project.assets[&fallback_short].sha256, real_digest);
        assert_eq!(
            project.assets[&fallback_short].url.as_deref(),
            Some("/media/short.mp4")
        );

        let fallback_non_hex = project.insert_binary_asset_prehashed(
            AssetKind::Av,
            "badhex.mp4",
            None,
            payload.clone(),
            "z".repeat(64),
        );
        assert_eq!(fallback_non_hex, real_digest);
        assert_eq!(project.assets[&fallback_non_hex].url, None);
    }

    #[test]
    fn insert_external_asset_roundtrips_through_zcraft_without_missing_flag() {
        let mut project = Project::new_cm3_default();
        let path = "/footage/4k_master_raw.mov".to_owned();
        let size = 1_500_000_000_u64; // 1.5 GB — far above MAX_RETAINED_ASSET_BYTES
        let seed = format!("{path}:{size}:1700000000");

        let id = project.insert_external_asset(
            AssetKind::Av,
            "4k_master_raw.mov",
            path.clone(),
            size,
            &seed,
        );
        assert_eq!(id.len(), 64);
        assert_eq!(id, sha256_hex(seed.as_bytes()));

        let rec = &project.assets[&id];
        assert!(rec.external);
        assert!(!rec.missing);
        assert!(rec.bytes.is_none());
        assert_eq!(rec.url.as_deref(), Some(path.as_str()));
        assert_eq!(rec.sha256, id);
        assert_eq!(rec.size, size);

        // Save and reload via `.zcraft`: must succeed without hitting MAX_RETAINED_ASSET_BYTES
        // and must preserve `external: true, bytes: None, missing: false`.
        let archive = crate::zcraft::save_zcraft_to_bytes(&project).expect("save zcraft");
        let reloaded = crate::zcraft::load_zcraft_from_bytes(&archive).expect("load zcraft");
        let loaded_rec = reloaded
            .assets
            .get(&id)
            .expect("external asset preserved after zcraft roundtrip");
        assert!(loaded_rec.external);
        assert!(!loaded_rec.missing);
        assert!(loaded_rec.bytes.is_none());
        assert_eq!(loaded_rec.url.as_deref(), Some(path.as_str()));
        assert_eq!(loaded_rec.sha256, id);
        assert_eq!(loaded_rec.size, size);
        assert_eq!(loaded_rec.filename, "4k_master_raw.mov");
    }

    #[test]
    fn legacy_scalar_motion_blur_clock_settings_still_deserialize() {
        let settings: MotionBlurSettings = serde_json::from_value(serde_json::json!({
            "enabled": true,
            "track_frame": 2,
            "sensitivity": 145.5
        }))
        .expect("legacy scalar camera-plus settings");
        assert_eq!(settings.track_frame.value, PropertyValue::Option(2));
        assert_eq!(settings.sensitivity.value.as_f64(), Some(145.5));
    }
}
