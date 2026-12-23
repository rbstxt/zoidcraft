use super::*;
use serde_json::json;

#[test]
fn parse_object3d_resolves_model_asset_id_torus_knot_and_numeric_fx_types() {
    let mut plugins = BTreeSet::new();
    let mut warnings = Vec::new();

    // 1. Model with asset_id across alias keys
    for key in ["asset", "assetId", "model", "file", "src"] {
        let val = json!({
            "type": 2,
            "objectType": 0,
            "properties": {
                "name": "MeshModel",
                key: "mesh_sha256_abc"
            }
        });
        let obj = parse_object3d(&val, &mut plugins, &mut warnings);
        let Object3DKind::Model(m) = obj.kind else {
            panic!("expected Model for key {key}");
        };
        assert_eq!(m.asset_id.as_deref(), Some("mesh_sha256_abc"));
        assert_eq!(m.preset_type, None);
    }

    // 2. TorusKnot imports as Shape3DKind::TorusKnot (not Dummy)
    let tk_val = json!({
        "type": "zoidium:geometry-plus/torus-knot",
        "properties": {
            "name": "Knot",
            "radius": 8.0,
            "tube": 2.0,
            "tubularSegments": 96,
            "radialSegments": 16,
            "p": 3,
            "q": 5
        }
    });
    let tk = parse_object3d(&tk_val, &mut plugins, &mut warnings);
    assert!(matches!(
        tk.kind,
        Object3DKind::Shape3D(Shape3DKind::TorusKnot {
            radius,
            tube,
            tubular_segments: 96,
            radial_segments: 16,
            p: 3,
            q: 5,
        }) if (radius - 8.0).abs() < 1e-9 && (tube - 2.0).abs() < 1e-9
    ));

    // 3. Numeric types 10, 11, 12, 13 + Portal Light import with zero warnings
    for (num, expected_tag) in [
        (10u32, "zoidium:trapcode-suite/particular"),
        (11, "zoidium:trapcode-suite/form"),
        (12, "zoidium:trapcode-suite/plexus"),
        (13, "zoidium:optical-flares/flare"),
    ] {
        let val = json!({ "type": num, "properties": { "name": format!("FX {num}") } });
        let parsed = parse_object3d(&val, &mut plugins, &mut warnings);
        assert_eq!(
            parsed.preserved.get("type").and_then(Value::as_str),
            Some(expected_tag)
        );
        assert_eq!(
            parsed
                .preserved
                .get("zoidiumPluginObjectType")
                .and_then(Value::as_str),
            Some(expected_tag)
        );
        assert!(matches!(
            parsed.kind,
            Object3DKind::Dummy {
                original_type: Some(ref t),
                ..
            } if t == expected_tag
        ));
    }

    for portal_ty in ["zoidium:light-plus/portal-light", "Portal Light"] {
        let val = json!({
            "type": portal_ty,
            "properties": {
                "name": "Portal",
                "shadowMapSize": 2048,
                "shadowBias": 0.004
            }
        });
        let parsed = parse_object3d(&val, &mut plugins, &mut warnings);
        let Object3DKind::Light(l) = parsed.kind else {
            panic!("expected Light for {portal_ty}");
        };
        assert_eq!(l.shadow_map_size, 2048);
        assert!((l.shadow_bias - 0.004).abs() < 1e-9);
        assert_eq!(
            parsed
                .preserved
                .get("zoidiumPluginObjectType")
                .and_then(Value::as_str),
            Some("zoidium:light-plus/portal-light")
        );
    }

    assert!(
        warnings.is_empty(),
        "expected zero warnings, got {warnings:?}"
    );
}
