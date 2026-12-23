use super::*;

pub(crate) fn parse_object3d(
    val: &Value,
    plugins: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) -> Object3D {
    let Some(obj) = val.as_object() else {
        return Object3D::new(
            "3D Object",
            Object3DKind::Dummy {
                original_type: None,
                payload: val.clone(),
            },
        );
    };

    let props = obj.get("properties").and_then(Value::as_object);
    let obj_type_val = obj.get("type");
    let sub_type = obj.get("objectType").and_then(value_as_u32).unwrap_or(1);

    let mut plugin_object_type: Option<String> = None;
    let mut parsed_material_slots: BTreeMap<String, MaterialSpec> = BTreeMap::new();
    let mut extra_preserved: BTreeMap<String, Value> = BTreeMap::new();

    let (default_name, default_pos, kind) =
        if let Some(type_str) = obj_type_val.and_then(Value::as_str) {
            parse_string_typed_object3d(
                type_str,
                obj,
                props,
                val,
                &mut plugin_object_type,
                &mut parsed_material_slots,
                &mut extra_preserved,
                plugins,
                warnings,
            )
        } else {
            let explicit_type = obj_type_val.and_then(value_as_u32);
            let explicit_object_type = obj.get("objectType").and_then(value_as_u32);
            let has_group_children = obj.get("objects").and_then(Value::as_array).is_some()
                || obj.get("children").and_then(Value::as_array).is_some();
            // Native CM3 3D Group objects may arrive as `{ "objectType": 0, "objects": [...] }`
            // or `{ "type": 0, "objectType": 0, "objects": [...] }`; bare CM3 shapes may omit `"type"`
            // and carry `"objectType": 1..=6`.
            let resolved_numeric_type = match (explicit_type, explicit_object_type) {
                (None, Some(0)) => Some(5),
                (None, Some(1..=6)) => Some(0),
                (Some(0), Some(0)) if has_group_children => Some(5),
                (t, _) => t,
            };
            match resolved_numeric_type {
                Some(0) => parse_shape3d_object(props, sub_type, val, warnings),
                Some(1) => (
                    "Text",
                    [0.0, 0.0, 0.0],
                    Object3DKind::Text3D(Box::new(parse_text3d_data(obj, props, plugins))),
                ),
                Some(2) => {
                    let mut model_props = BTreeMap::new();
                    if let Some(mp) = props
                        .and_then(|p| p.get("modelProperties"))
                        .and_then(Value::as_object)
                    {
                        for (k, v) in mp {
                            let default_val = infer_default_value(v);
                            model_props.insert(k.clone(), parse_property_track(v, default_val));
                        }
                    }
                    let asset_id = extract_model_asset_id(obj, props);
                    let preset_type = match (explicit_object_type, asset_id.is_some()) {
                        (Some(0), _) => None,
                        (None, true) => None,
                        (Some(ot), true) if !matches!(ot, 1 | 2) => None,
                        _ => Some(sub_type),
                    };
                    (
                        "Model",
                        [0.0, 0.0, 0.0],
                        Object3DKind::Model(Box::new(ModelData {
                            preset_type,
                            asset_id,
                            model_properties: model_props,
                        })),
                    )
                }
                Some(3) => {
                    let light = parse_light_data(props, sub_type);
                    let name = match light.kind {
                        LightKind::Spot => "Light",
                        LightKind::Point => "Point Light",
                        LightKind::Directional => "Directional Light",
                        LightKind::Hemisphere => "Hemisphere Light",
                        LightKind::Ambient => "Ambient Light",
                    };
                    (name, [0.0, 10.0, 0.0], Object3DKind::Light(Box::new(light)))
                }
                Some(4) => {
                    let sprite_preset = obj
                        .get("_zoidiumParticlesPlusSprite")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(ToOwned::to_owned);
                    let has_particles_plus_props = props
                        .is_some_and(|p| p.contains_key("turbulence") || p.contains_key("drag"))
                        || obj.contains_key("turbulence")
                        || obj.contains_key("drag");
                    if sprite_preset.is_some() || has_particles_plus_props {
                        plugins.insert("particles-plus".to_owned());
                    }
                    let mut particles = parse_particles_data(props);
                    particles.sprite_preset = sprite_preset;
                    (
                        "Particles",
                        [0.0, 0.0, 0.0],
                        Object3DKind::Particles(Box::new(particles)),
                    )
                }
                Some(5) => {
                    let reflection_visibility = props
                        .and_then(|p| p.get("reflectionVisibility"))
                        .and_then(value_as_u32)
                        .unwrap_or(0);
                    let custom_properties = parse_custom_properties_from_maps(obj, props);
                    let mut children = Vec::new();
                    if let Some(arr) = obj
                        .get("objects")
                        .and_then(Value::as_array)
                        .or_else(|| obj.get("children").and_then(Value::as_array))
                    {
                        for child in arr {
                            children.push(parse_object3d(child, plugins, warnings));
                        }
                    }
                    (
                        "Group",
                        [0.0, 0.0, 0.0],
                        Object3DKind::Group {
                            reflection_visibility,
                            custom_properties,
                            children,
                        },
                    )
                }
                Some(6) => {
                    let cam = parse_camera_data(props, sub_type, plugins);
                    let name = match cam.kind {
                        CameraKind::Perspective => "Perspective Camera",
                        CameraKind::Orthographic => "Orthographic Camera",
                    };
                    (name, [0.0, 0.0, 80.0], Object3DKind::Camera(Box::new(cam)))
                }
                // Legacy Effector+ numeric types: 7 = twist, 8 = warp, 9 = voronoi-fracture.
                Some(7) => parse_string_typed_object3d(
                    "zoidium:repeater/twist",
                    obj,
                    props,
                    val,
                    &mut plugin_object_type,
                    &mut parsed_material_slots,
                    &mut extra_preserved,
                    plugins,
                    warnings,
                ),
                Some(8) => parse_string_typed_object3d(
                    "zoidium:repeater/warp",
                    obj,
                    props,
                    val,
                    &mut plugin_object_type,
                    &mut parsed_material_slots,
                    &mut extra_preserved,
                    plugins,
                    warnings,
                ),
                Some(9) => parse_string_typed_object3d(
                    "zoidium:repeater/voronoi-fracture",
                    obj,
                    props,
                    val,
                    &mut plugin_object_type,
                    &mut parsed_material_slots,
                    &mut extra_preserved,
                    plugins,
                    warnings,
                ),
                Some(10) => {
                    plugins.insert("trapcode-suite".to_owned());
                    let canonical = "zoidium:trapcode-suite/particular";
                    plugin_object_type = Some(canonical.to_owned());
                    extra_preserved.insert("type".to_owned(), Value::String(canonical.to_owned()));
                    (
                        "Particular",
                        [0.0, 0.0, 0.0],
                        Object3DKind::Dummy {
                            original_type: Some(canonical.to_owned()),
                            payload: val.clone(),
                        },
                    )
                }
                Some(11) => {
                    plugins.insert("trapcode-suite".to_owned());
                    let canonical = "zoidium:trapcode-suite/form";
                    plugin_object_type = Some(canonical.to_owned());
                    extra_preserved.insert("type".to_owned(), Value::String(canonical.to_owned()));
                    (
                        "Form",
                        [0.0, 0.0, 0.0],
                        Object3DKind::Dummy {
                            original_type: Some(canonical.to_owned()),
                            payload: val.clone(),
                        },
                    )
                }
                Some(12) => {
                    plugins.insert("trapcode-suite".to_owned());
                    let canonical = "zoidium:trapcode-suite/plexus";
                    plugin_object_type = Some(canonical.to_owned());
                    extra_preserved.insert("type".to_owned(), Value::String(canonical.to_owned()));
                    (
                        "Plexus",
                        [0.0, 0.0, 0.0],
                        Object3DKind::Dummy {
                            original_type: Some(canonical.to_owned()),
                            payload: val.clone(),
                        },
                    )
                }
                Some(13) => {
                    plugins.insert("optical-flares".to_owned());
                    let canonical = "zoidium:optical-flares/flare";
                    plugin_object_type = Some(canonical.to_owned());
                    extra_preserved.insert("type".to_owned(), Value::String(canonical.to_owned()));
                    (
                        "Optical Flares",
                        [0.0, 0.0, 0.0],
                        Object3DKind::Dummy {
                            original_type: Some(canonical.to_owned()),
                            payload: val.clone(),
                        },
                    )
                }
                Some(99) => (
                    "3D Object",
                    [0.0, 0.0, 0.0],
                    Object3DKind::Dummy {
                        original_type: Some("99".to_owned()),
                        payload: val.clone(),
                    },
                ),
                _ => {
                    let raw_t = obj_type_val.map(Value::to_string);
                    if let Some(ref s) = raw_t {
                        warnings.push(format!("preserved unknown 3D object type {s} as Dummy"));
                    }
                    (
                        "3D Object",
                        [0.0, 0.0, 0.0],
                        Object3DKind::Dummy {
                            original_type: raw_t,
                            payload: val.clone(),
                        },
                    )
                }
            }
        };

    let is_camera_or_light = matches!(kind, Object3DKind::Camera(_) | Object3DKind::Light(_));
    let mut out = Object3D::new(default_name, kind);
    out.position = PropertyTrack::vec3(default_pos);
    out.zoidium_uv_mode = CompatMode::Legacy;
    out.zoidium_shadow_mode = CompatMode::Legacy;
    out.material_slots = parsed_material_slots;
    out.preserved.extend(extra_preserved);
    if let Some(pt) = plugin_object_type {
        out.preserved
            .insert("zoidiumPluginObjectType".to_owned(), Value::String(pt));
    }

    // Check top-level compatibility flags on the object before falling back to `properties`.
    if let Some(uv) = obj.get("zoidiumUvMode").and_then(Value::as_str) {
        out.zoidium_uv_mode = CompatMode::from_token(uv);
    }
    if let Some(sh) = obj.get("zoidiumShadowMode").and_then(Value::as_str) {
        out.zoidium_shadow_mode = CompatMode::from_token(sh);
    }

    if let Some(props) = props {
        if let Some(n) = prop_str(props, "name") {
            out.name = n;
        }
        if let Some(v) = props.get("enabled") {
            out.enabled = parse_property_track(v, PropertyValue::Option(1));
        }
        if let Some(v) = props.get("position") {
            out.position = parse_property_track(v, PropertyValue::Vec3(default_pos));
        }
        if let Some(v) = props.get("rotation") {
            out.rotation = parse_property_track(v, PropertyValue::Vec3([0.0, 0.0, 0.0]));
        }
        if let Some(v) = props.get("scale") {
            out.scale = parse_property_track(v, PropertyValue::Vec3([1.0, 1.0, 1.0]));
        }
        if let Some(order_str) = prop_str(props, "eulerOrder")
            && let Some(order) = EulerOrder::from_token(&order_str)
        {
            out.euler_order = order;
        }
        if !obj.contains_key("zoidiumUvMode")
            && let Some(uv) = prop_str(props, "zoidiumUvMode")
        {
            out.zoidium_uv_mode = CompatMode::from_token(&uv);
        }
        if !obj.contains_key("zoidiumShadowMode")
            && let Some(sh) = prop_str(props, "zoidiumShadowMode")
        {
            out.zoidium_shadow_mode = CompatMode::from_token(&sh);
        }
        out.constraints = parse_constraints(props, is_camera_or_light, plugins);

        for (k, v) in props {
            if !is_known_object3d_prop_for_kind(k, &out.kind) {
                out.preserved
                    .insert(format!("property.{k}"), normalize_preserved_plugin_prop(v));
            }
        }
    }

    // Unpack Zoidium plugin property containers (`characterProperties`, `repeaterProperties`,
    // `effectorProperties`, `fieldProperties`, `expressProperties`, `bevelProperties`) into `preserved["property.<k>"]` so both the
    // renderer (`effectors.rs`) and `zc-session` (`sync_from_project.rs`) see them directly
    // with keyframes & expressions intact.
    for container_key in [
        "characterProperties",
        "repeaterProperties",
        "effectorProperties",
        "fieldProperties",
        "expressProperties",
        "bevelProperties",
    ] {
        let container_map = obj
            .get(container_key)
            .and_then(Value::as_object)
            .or_else(|| {
                props
                    .and_then(|p| p.get(container_key))
                    .and_then(Value::as_object)
            });
        if let Some(cmap) = container_map {
            for (k, v) in cmap {
                if k == "name" {
                    continue;
                }
                let prop_key = format!("property.{k}");
                out.preserved
                    .entry(prop_key)
                    .or_insert_with(|| normalize_preserved_plugin_prop(v));
            }
        }
    }

    // Zoidium Effector/Repeater legacy migrations & unit tags:
    // - Radial repeater `repeaterProperties` stores `startAngle`/`sweep` in radians.
    // - Legacy `polygonCount` / `smoothness` / `curveQuality` map to `subdivision`.
    // - Legacy `field` without `fieldFalloff` enables `legacyField`.
    if let Some(pt) = out
        .preserved
        .get("zoidiumPluginObjectType")
        .and_then(Value::as_str)
        .map(str::to_owned)
    {
        if pt == "zoidium:repeater/radial"
            && let Some(rp) = obj.get("repeaterProperties").and_then(Value::as_object)
            && (rp.contains_key("sweep")
                || (rp.contains_key("startAngle") && !rp.contains_key("endAngle")))
        {
            out.preserved
                .insert("zoidiumRadialRadians".to_owned(), Value::Bool(true));
        }
        if pt.starts_with("zoidium:repeater/") {
            if !out.preserved.contains_key("property.subdivision") {
                for legacy_key in [
                    "property.polygonCount",
                    "property.smoothness",
                    "property.curveQuality",
                ] {
                    if let Some(v) = out.preserved.get(legacy_key).cloned() {
                        out.preserved.insert("property.subdivision".to_owned(), v);
                        break;
                    }
                }
            }
            let has_active_field = out.preserved.get("property.field").is_some_and(|v| {
                value_as_u32(v).is_some_and(|n| n != 0)
                    || v.as_str().is_some_and(|s| {
                        !s.is_empty() && !s.eq_ignore_ascii_case("infinite") && s != "0"
                    })
            });
            if has_active_field
                && !out.preserved.contains_key("property.fieldFalloff")
                && !out.preserved.contains_key("property.legacyField")
            {
                out.preserved
                    .insert("property.legacyField".to_owned(), Value::Bool(true));
            }
        }
    }

    // Non-Group objects with legacy `customProperties` / `userProperties` / `extraProperties`:
    // unpack each entry into `preserved["property.<name>"]` as a serialized `PropertyTrack`
    // so keyframes & expressions survive into `SessionObject3D.properties`.
    if !matches!(out.kind, Object3DKind::Group { .. }) {
        for cp in parse_custom_properties_from_maps(obj, props) {
            if cp.name.is_empty() {
                continue;
            }
            let track_val = serde_json::to_value(&cp.track)
                .unwrap_or_else(|_| property_value_to_plain_json(&cp.track.value));
            out.preserved
                .entry(format!("property.{}", cp.name))
                .or_insert(track_val);
        }
    }

    if let Some(mat_val) = obj.get("material")
        && !mat_val.is_null()
    {
        let (mat, mat_uv_mode) = parse_material(mat_val, plugins);
        if let Some(mode) = mat_uv_mode {
            out.zoidium_uv_mode = mode;
        }
        out.material = Some(mat);
    } else if matches!(out.kind, Object3DKind::Shape3D(_) | Object3DKind::Text3D(_)) {
        out.material = Some(MaterialSpec::single_color_default());
    }

    // Parse direct `frontMaterial` / `sideMaterial` slots on Text3D and other 3D objects.
    for (slot_key, json_key) in [("front", "frontMaterial"), ("side", "sideMaterial")] {
        if !out.material_slots.contains_key(slot_key)
            && let Some(mat_val) = obj
                .get(json_key)
                .or_else(|| props.and_then(|p| p.get(json_key)))
            && !mat_val.is_null()
        {
            let (mat, mat_uv_mode) = parse_material(mat_val, plugins);
            if let Some(mode) = mat_uv_mode {
                out.zoidium_uv_mode = mode;
            }
            out.material_slots.insert(slot_key.to_owned(), mat);
        }
    }

    let is_group_kind = matches!(out.kind, Object3DKind::Group { .. });
    for (k, v) in obj {
        let skip_custom_props = is_group_kind
            && matches!(
                k.as_str(),
                "customProperties" | "userProperties" | "extraProperties"
            );
        if !skip_custom_props
            && !matches!(
                k.as_str(),
                "type"
                    | "objectType"
                    | "properties"
                    | "material"
                    | "objects"
                    | "zoidiumTextScaleMode"
                    | "zoidiumUvMode"
                    | "zoidiumShadowMode"
                    | "frontMaterial"
                    | "sideMaterial"
                    | "_zoidiumParticlesPlusSprite"
            )
        {
            out.preserved.insert(k.clone(), v.clone());
        }
    }

    out
}
