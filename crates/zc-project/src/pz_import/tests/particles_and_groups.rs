use super::*;

#[test]
fn qa_pz_import_particles_defaults_and_radial_grid_repeaters() {
    let pz_json = serde_json::json!({
        "version": 3,
        "name": "ParticlesAndRepeaters",
        "sequence": {
            "properties": { "name": "ParticlesAndRepeaters", "rate": 30 },
            "videoTracks": [{
                "clips": [{
                    "start": 0,
                    "length": 90,
                    "properties": { "name": "Scene" },
                    "object": {
                        "type": 4,
                        "properties": { "name": "Scene" },
                        "objects": [
                            {
                                "type": 4,
                                "properties": { "name": "SparseParticles" }
                            },
                            {
                                "type": 4,
                                "properties": {
                                    "name": "ExplicitParticles",
                                    "number": 42,
                                    "rate": 10.0,
                                    "lifetime": 1.5
                                }
                            },
                            {
                                "type": "zoidium:repeater/radial",
                                "properties": { "name": "Radial", "count": 8, "radius": 28.0 },
                                "objects": [
                                    { "type": 0, "objectType": 1, "properties": { "name": "ChildBox" } }
                                ]
                            },
                            {
                                "type": "zoidium:repeater/grid",
                                "properties": { "name": "Grid", "countX": 3, "countY": 3, "countZ": 1 },
                                "objects": [
                                    { "type": 0, "objectType": 3, "properties": { "name": "ChildSphere" } }
                                ]
                            }
                        ]
                    }
                }]
            }]
        }
    });

    let archive = build_pz_bytes(&[
        ("meta", br#"{"version":"1.0.102"}"#),
        ("project", &serde_json::to_vec(&pz_json).unwrap()),
    ]);
    let report = import_pz_from_bytes(&archive).expect("import pz");
    assert!(
        report.warnings.is_empty(),
        "expected zero warnings importing radial/grid repeaters, got {:?}",
        report.warnings
    );
    let LayerKind::Scene3D { ref objects, .. } =
        report.project.sequence.video_tracks[0].clips[0].layer.kind
    else {
        panic!("expected Scene3D");
    };
    let Object3DKind::Particles(ref sparse) = objects[0].kind else {
        panic!("expected Particles");
    };
    assert_eq!(sparse.number, 100);
    assert!((sparse.rate - 25.0).abs() < 1e-9);
    assert!((sparse.lifetime - 2.0).abs() < 1e-9);

    let Object3DKind::Particles(ref explicit) = objects[1].kind else {
        panic!("expected explicit Particles");
    };
    assert_eq!(explicit.number, 42);
    assert!((explicit.rate - 10.0).abs() < 1e-9);
    assert!((explicit.lifetime - 1.5).abs() < 1e-9);

    assert_eq!(
        objects[2].preserved.get("zoidiumPluginObjectType"),
        Some(&Value::String("zoidium:repeater/radial".to_owned()))
    );
    let Object3DKind::Group { ref children, .. } = objects[2].kind else {
        panic!("expected Group for radial repeater");
    };
    assert_eq!(children.len(), 1);

    assert_eq!(
        objects[3].preserved.get("zoidiumPluginObjectType"),
        Some(&Value::String("zoidium:repeater/grid".to_owned()))
    );
    let Object3DKind::Group { ref children, .. } = objects[3].kind else {
        panic!("expected Group for grid repeater");
    };
    assert_eq!(children.len(), 1);
}

#[test]
fn effect_group_parses_effects_children_alias_and_optical_flare_alias_has_zero_warnings() {
    let pz_json = serde_json::json!({
        "version": 3,
        "name": "EffectGroupAndFlare",
        "sequence": {
            "properties": { "name": "EffectGroupAndFlare", "rate": 30 },
            "videoTracks": [{
                "clips": [{
                    "start": 0,
                    "length": 60,
                    "properties": { "name": "Scene" },
                    "object": {
                        "type": 4,
                        "properties": { "name": "Scene" },
                        "objects": [
                            {
                                "type": "zoidium:optical-flares/optical-flare",
                                "properties": { "name": "Hero Flare" }
                            }
                        ],
                        "effects": [
                            {
                                "type": 0,
                                "properties": { "name": "Community Group" },
                                "effects": [
                                    { "type": "gaussianblur", "properties": { "name": "Inner Blur", "amount": 4.0 } },
                                    {
                                        "type": "group",
                                        "properties": { "name": "Nested Group" },
                                        "effects": [
                                            { "type": "bloom", "properties": { "name": "Deep Bloom" } }
                                        ]
                                    }
                                ]
                            }
                        ]
                    }
                }]
            }]
        }
    });

    let archive = build_pz_bytes(&[
        ("meta", br#"{"version":"1.0.102"}"#),
        ("project", &serde_json::to_vec(&pz_json).unwrap()),
    ]);
    let report = import_pz_from_bytes(&archive).expect("import pz");
    assert!(
        report.warnings.is_empty(),
        "expected zero warnings, got {:?}",
        report.warnings
    );
    assert!(
        report
            .project
            .plugin_requirements
            .contains("optical-flares")
    );

    let layer = &report.project.sequence.video_tracks[0].clips[0].layer;
    let LayerKind::Scene3D { ref objects, .. } = layer.kind else {
        panic!("expected Scene3D");
    };
    assert_eq!(
        objects[0].preserved.get("zoidiumPluginObjectType"),
        Some(&Value::String("zoidium:optical-flares/flare".to_owned()))
    );

    assert_eq!(layer.effects.len(), 1);
    let EffectKind::EffectGroup { ref children, .. } = layer.effects[0].kind else {
        panic!("expected EffectGroup");
    };
    assert_eq!(children.len(), 2);
    assert_eq!(children[0].name, "Inner Blur");
    assert_eq!(
        children[0].kind,
        EffectKind::Standard("gaussianblur".to_owned())
    );
    let EffectKind::EffectGroup {
        children: ref nested_children,
        ..
    } = children[1].kind
    else {
        panic!("expected nested EffectGroup");
    };
    assert_eq!(nested_children.len(), 1);
    assert_eq!(nested_children[0].name, "Deep Bloom");
    assert_eq!(
        nested_children[0].kind,
        EffectKind::Standard("bloom".to_owned())
    );
}
