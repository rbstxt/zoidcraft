use super::*;

#[test]
fn clip_links_preserve_targets_when_earlier_clips_are_dropped() {
    let project_json = serde_json::json!({
        "sequence": {
            "properties": { "name": "DroppedLinkSeq", "rate": 30 },
            "videoTracks": [{
                "type": 0,
                "clips": [
                    {
                        "start": -50.0,
                        "length": 30.0,
                        "properties": { "name": "DroppedVideo" },
                        "object": { "type": 5, "properties": {} }
                    },
                    {
                        "start": 0.0,
                        "length": 60.0,
                        "properties": { "name": "KeptVideoA" },
                        "object": { "type": 5, "properties": {} }
                    },
                    {
                        "start": 60.0,
                        "length": 60.0,
                        "properties": { "name": "KeptVideoB" },
                        "object": { "type": 5, "properties": {} }
                    }
                ]
            }],
            "audioTracks": [{
                "type": 1,
                "clips": [
                    {
                        "start": -50.0,
                        "length": 30.0,
                        "properties": { "name": "DroppedAudio" }
                    },
                    {
                        "start": 0.0,
                        "length": 60.0,
                        "properties": { "name": "KeptAudioA" }
                    }
                ]
            }],
            "clipLinks": {
                "links": {
                    "0": { "clips": [[0, 1, 0, 0], [0, 2, 0, 0]] },
                    "1": { "clips": [[0, 1, 0, 1], [0, 2, 0, 1]] },
                    "2": { "clips": [[0, 1, 0, 0], [0, 1, 0, 2]] }
                }
            }
        }
    });

    let project_bytes = serde_json::to_vec(&project_json).expect("encode json");
    let archive = build_pz_bytes(&[("project", &project_bytes)]);
    let imported = import_pz_from_bytes(&archive).expect("import pz");
    let seq = &imported.project.sequence;

    assert_eq!(seq.video_tracks[0].clips.len(), 2);
    assert_eq!(seq.audio_tracks[0].clips.len(), 1);

    let kept_video_a = &seq.video_tracks[0].clips[0];
    let kept_video_b = &seq.video_tracks[0].clips[1];
    let kept_audio_a = &seq.audio_tracks[0].clips[0];
    assert_eq!(kept_video_a.name, "KeptVideoA");
    assert_eq!(kept_video_b.name, "KeptVideoB");
    assert_eq!(kept_audio_a.name, "KeptAudioA");

    assert!(!seq.clip_links.contains_key(&0));
    assert_eq!(seq.clip_links[&1], vec![kept_video_a.id, kept_audio_a.id]);
    // Group 2 had only 1 surviving member (`kept_video_b`), so singleton pruning removes it.
    assert!(!seq.clip_links.contains_key(&2));
    assert_eq!(kept_video_a.link, Some(1));
    assert_eq!(kept_audio_a.link, Some(1));
    assert_eq!(kept_video_b.link, None);
}

#[test]
fn clip_links_support_5_element_and_legacy_3_element_and_prune_singletons() {
    let project_json = serde_json::json!({
        "sequence": {
            "properties": { "name": "LinksSeq", "rate": 30 },
            "videoTracks": [{
                "type": 0,
                "clips": [
                    { "start": 0, "length": 30, "link": 99, "properties": { "name": "V0" }, "object": { "type": 5, "properties": {} } },
                    { "start": 30, "length": 30, "properties": { "name": "V1" }, "object": { "type": 5, "properties": {} } },
                    { "start": 60, "length": 30, "properties": { "name": "V2" }, "object": { "type": 5, "properties": {} } }
                ]
            }],
            "audioTracks": [{
                "type": 1,
                "clips": [
                    { "start": 0, "length": 30, "properties": { "name": "A0" } },
                    { "start": 30, "length": 30, "properties": { "name": "A1" } },
                    { "start": 60, "length": 30, "properties": { "name": "A2" } }
                ]
            }],
            "clipLinks": {
                "seed": 7,
                "links": {
                    "1": { "clips": [[0, 1, 0, 0, 1], [0, 2, 0, 0, 2]] },
                    "2": { "clips": [[0, 0, 2], [1, 0, 1]] },
                    "3": { "clips": [[0, 1, 0, 0, 0]] }
                }
            }
        }
    });
    let archive = build_pz_bytes(&[("project", &serde_json::to_vec(&project_json).unwrap())]);
    let seq = import_pz_from_bytes(&archive).unwrap().project.sequence;

    let v0 = &seq.video_tracks[0].clips[0];
    let v1 = &seq.video_tracks[0].clips[1];
    let v2 = &seq.video_tracks[0].clips[2];
    let a1 = &seq.audio_tracks[0].clips[1];
    let a2 = &seq.audio_tracks[0].clips[2];

    // 5-element address links clip index 1 (video) <-> clip index 2 (audio), NOT clip 0!
    assert_eq!(seq.clip_links[&1], vec![v1.id, a2.id]);
    assert_eq!(v1.link, Some(1));
    assert_eq!(a2.link, Some(1));

    // Legacy 3-element address [0, 0, 2] (video clip 2) <-> [1, 0, 1] (audio clip 1)
    assert_eq!(seq.clip_links[&2], vec![v2.id, a1.id]);
    assert_eq!(v2.link, Some(2));
    assert_eq!(a1.link, Some(2));

    // Singleton group 3 pruned and stale link=99 cleared on V0
    assert!(!seq.clip_links.contains_key(&3));
    assert_eq!(v0.link, None);
    assert_eq!(seq.preserved.get("clipLinks.seed"), Some(&Value::from(7)));
}

#[test]
fn parses_real_zoidium_controls_schema_with_keyframes_groups_and_expressions() {
    let controls_payload = serde_json::json!({
        "version": 1,
        "nextId": 5,
        "controls": [
            {
                "type": {
                    "custom": true,
                    "dynamic": true,
                    "type": 0,
                    "value": 0,
                    "zoidiumControlKind": "Slider",
                    "zoidiumControlId": "c1",
                    "min": 0,
                    "max": 100,
                    "step": 0.01
                },
                "properties": { "name": "Master Gain" },
                "animated": true,
                "expression": "value * 2",
                "keyframes": [
                    { "frame": 0, "value": 10.0, "tween": 1 },
                    { "frame": 30, "value": 50.0, "tween": 1 }
                ]
            },
            {
                "type": {
                    "custom": true,
                    "dynamic": true,
                    "type": 1,
                    "value": [0, 0],
                    "zoidiumControlKind": "Point 2D",
                    "zoidiumControlId": "c2"
                },
                "properties": { "name": "Aim" },
                "objects": [
                    { "animated": false, "keyframes": [{ "frame": 0, "value": 12.5, "tween": 1 }] },
                    { "animated": false, "keyframes": [{ "frame": 0, "value": -4.0, "tween": 1 }] }
                ]
            },
            {
                "type": {
                    "custom": true,
                    "dynamic": true,
                    "type": 2,
                    "value": [0, 0, 0],
                    "zoidiumControlKind": "Point 3D",
                    "zoidiumControlId": "c3"
                },
                "properties": { "name": "Offset3D" },
                "objects": [
                    { "animated": false, "keyframes": [{ "frame": 0, "value": 1.0, "tween": 1 }] },
                    { "animated": false, "keyframes": [{ "frame": 0, "value": 2.0, "tween": 1 }] },
                    { "animated": false, "keyframes": [{ "frame": 0, "value": 3.0, "tween": 1 }] }
                ]
            },
            {
                "type": {
                    "custom": true,
                    "dynamic": true,
                    "type": 6,
                    "value": 0,
                    "zoidiumControlKind": "Checkbox",
                    "zoidiumControlId": "c4",
                    "items": "off;on"
                },
                "properties": { "name": "Toggle" },
                "animated": false,
                "keyframes": [{ "frame": 0, "value": 1, "tween": 0 }]
            }
        ]
    });

    let project_json = serde_json::json!({
        "sequence": {
            "properties": {
                "name": "CtlSeq",
                "rate": 30,
                "zoidiumControls": { "value": serde_json::to_string(&controls_payload).unwrap() }
            },
            "videoTracks": [],
            "audioTracks": []
        }
    });
    let archive = build_pz_bytes(&[("project", &serde_json::to_vec(&project_json).unwrap())]);
    let project = import_pz_from_bytes(&archive).unwrap().project;

    assert!(project.plugin_requirements.contains("expressions-plus"));
    assert_eq!(
        project.sequence.preserved.get("zoidiumControls.nextId"),
        Some(&Value::from(5))
    );
    assert_eq!(project.sequence.controls.len(), 4);

    let c1 = &project.sequence.controls[0];
    assert_eq!(c1.id, "c1");
    assert_eq!(c1.name, "Master Gain");
    assert_eq!(c1.kind, SequenceControlKind::Slider);
    assert_eq!(c1.track.keyframes.len(), 2);
    assert_eq!(c1.track.expression.as_deref(), Some("value * 2"));
    assert_eq!(c1.preserved.get("max"), Some(&Value::from(100)));

    let c2 = &project.sequence.controls[1];
    assert_eq!(c2.id, "c2");
    assert_eq!(c2.name, "Aim");
    assert_eq!(c2.kind, SequenceControlKind::Point2D);
    assert_eq!(c2.track.value, PropertyValue::Vec2([12.5, -4.0]));
    assert_eq!(c2.track.channels.len(), 2);

    let c3 = &project.sequence.controls[2];
    assert_eq!(c3.id, "c3");
    assert_eq!(c3.kind, SequenceControlKind::Point3D);
    assert_eq!(c3.track.value, PropertyValue::Vec3([1.0, 2.0, 3.0]));

    let c4 = &project.sequence.controls[3];
    assert_eq!(c4.id, "c4");
    assert_eq!(c4.kind, SequenceControlKind::Checkbox);
    assert_eq!(c4.track.value, PropertyValue::Option(1));
}
