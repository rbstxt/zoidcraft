use super::*;

#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_layer(
    val: &Value,
    seq_res: [u32; 2],
    clip_media: Option<String>,
    comp_ids: &BTreeMap<String, Uuid>,
    side_tables: &mut SequenceSideTables,
    plugins: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) -> Layer {
    let Some(obj) = val.as_object() else {
        return Layer::new("Layer", LayerKind::Generator, seq_res);
    };

    let props = obj.get("properties").and_then(Value::as_object);
    let child_props = props
        .and_then(|p| p.get("childProperties"))
        .and_then(Value::as_object)
        .or_else(|| obj.get("childProperties").and_then(Value::as_object));

    let resolution = props
        .and_then(|p| prop_vec2(p, "resolution"))
        .map_or(seq_res, |r| {
            [r[0].round().max(1.0) as u32, r[1].round().max(1.0) as u32]
        });

    let layer_type = obj.get("type");
    let mut parsed_camera_objects: Option<Vec<Object3D>> = None;
    let mut parsed_precomp_offset: Option<f64> = None;
    let mut parsed_backdrop: Option<SceneBackdrop> = None;

    let (default_name, kind) = if let Some(type_str) = layer_type.and_then(Value::as_str) {
        if type_str == "zoidium:shape-plus/shape-layer" {
            plugins.insert("shape-plus".to_owned());
            (
                "Shape+",
                LayerKind::Plugin {
                    plugin_type: type_str.to_owned(),
                    payload: val.clone(),
                },
            )
        } else {
            if let Some((plugin_id, _)) = type_str
                .strip_prefix("zoidium:")
                .and_then(|r| r.split_once('/'))
                .filter(|(p, b)| !p.is_empty() && !b.is_empty())
            {
                plugins.insert(plugin_id.to_owned());
            }
            warnings.push(format!("preserved unknown layer type {type_str:?}"));
            (
                "Plugin Layer",
                LayerKind::Plugin {
                    plugin_type: type_str.to_owned(),
                    payload: val.clone(),
                },
            )
        }
    } else {
        match layer_type.and_then(value_as_u32) {
            Some(0) => ("Layer", LayerKind::Video { media: clip_media }),
            Some(1) => ("Adjustment", LayerKind::Adjustment),
            Some(2) => {
                if let Some(comp_id_str) = obj
                    .get("compId")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    plugins.insert("precomp-plus".to_owned());
                    let composition_id = if let Some(&uuid) = comp_ids.get(comp_id_str) {
                        uuid
                    } else {
                        warnings.push(format!(
                            "precomp layer references unknown composition id {comp_id_str:?}"
                        ));
                        Uuid::new_v4()
                    };
                    parsed_precomp_offset =
                        Some(obj.get("offset").and_then(value_as_f64).unwrap_or(0.0));
                    ("Precomp", LayerKind::PrecompRef { composition_id })
                } else {
                    // CRITICAL INVARIANT: CM3 Composite.objects are top-to-bottom (`0` = top, `M-1` = bottom).
                    // Reverse into ZoidCraft's unified bottom-to-top order (`0` = bottom, `M-1` = top).
                    let mut children = Vec::new();
                    if let Some(arr) = obj.get("objects").and_then(Value::as_array) {
                        for child_val in arr.iter().rev() {
                            children.push(parse_layer(
                                child_val,
                                resolution,
                                None,
                                comp_ids,
                                side_tables,
                                plugins,
                                warnings,
                            ));
                        }
                    }
                    ("Composite", LayerKind::Composite { layers: children })
                }
            }
            Some(3) => {
                let image = child_props
                    .and_then(|cp| cp.get("image"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                ("Image", LayerKind::Image { image })
            }
            Some(4) => {
                let shadow_mode = obj
                    .get("zoidiumShadowMode")
                    .or_else(|| props.and_then(|p| p.get("zoidiumShadowMode")))
                    .and_then(Value::as_str)
                    .map_or(CompatMode::Legacy, CompatMode::from_token);
                if let Some(cp) = child_props
                    && (cp.contains_key("zoidiumBackdropMode")
                        || cp.contains_key("zoidiumBackdropColor")
                        || cp.contains_key("zoidiumBackdropOpacity"))
                {
                    let mut bd = SceneBackdrop::default();
                    if let Some(m) = cp.get("zoidiumBackdropMode").and_then(value_as_u32) {
                        bd.mode = m;
                    }
                    if let Some(c) = prop_vec3(cp, "zoidiumBackdropColor") {
                        bd.color = c;
                    }
                    if let Some(o) = cp.get("zoidiumBackdropOpacity") {
                        bd.opacity = parse_property_track(o, PropertyValue::Number(1.0));
                    }
                    parsed_backdrop = Some(bd);
                }
                let mut objects = Vec::new();
                if let Some(arr) = obj.get("objects").and_then(Value::as_array) {
                    for item in arr {
                        objects.push(parse_object3d(item, plugins, warnings));
                    }
                }
                remap_scene_constraint_targets(&mut objects);
                (
                    "Scene",
                    LayerKind::Scene3D {
                        objects,
                        shadow_mode,
                    },
                )
            }
            Some(5) => ("Layer", LayerKind::Generator),
            Some(6) => {
                let shapes = parse_shapes2d(obj.get("objects"));
                ("Shape", LayerKind::Shape2D { shapes })
            }
            Some(7) => {
                let text = child_props
                    .and_then(|cp| prop_str(cp, "text"))
                    .unwrap_or_else(|| "text".to_owned());
                let font = child_props
                    .and_then(|cp| cp.get("font"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                let size = child_props
                    .and_then(|cp| prop_f64(cp, "size").or_else(|| prop_f64(cp, "fontSize")))
                    .map_or(100, |v| v.round().max(1.0) as u32);
                let mut shapes = parse_shapes2d(obj.get("objects"));
                if shapes.is_empty()
                    && let Some(color_val) = child_props.and_then(|cp| cp.get("color"))
                {
                    let color =
                        parse_property_track(color_val, PropertyValue::Color([1.0, 1.0, 1.0]));
                    shapes.push(Shape2DNode {
                        id: Uuid::new_v4(),
                        name: "Text Fill".to_owned(),
                        kind: Shape2DKind::Group {
                            children: Vec::new(),
                        },
                        position: PropertyTrack::vec2([0.0, 0.0]),
                        rotation: PropertyTrack::number(0.0),
                        scale: PropertyTrack::vec2([1.0, 1.0]),
                        operations: vec![DrawOp::Fill { color }],
                        preserved: BTreeMap::new(),
                    });
                }
                if obj.contains_key("zoidiumTextPlus2D") {
                    plugins.insert("text-plus".to_owned());
                }
                (
                    "Text",
                    LayerKind::Text2D {
                        text,
                        font,
                        size,
                        shapes,
                    },
                )
            }
            Some(8) => {
                let preset = match child_props
                    .and_then(|cp| cp.get("preset"))
                    .and_then(value_as_u32)
                    .unwrap_or(0)
                {
                    1 => PresetShapeKind::Rectangle,
                    _ => PresetShapeKind::Ellipse,
                };
                let shapes = parse_shapes2d(obj.get("objects"));
                ("Preset shape", LayerKind::PresetShape2D { preset, shapes })
            }
            Some(9) => {
                plugins.insert("camera-plus".to_owned());
                let mut objects = Vec::new();
                if let Some(arr) = obj.get("objects").and_then(Value::as_array) {
                    for item in arr {
                        objects.push(parse_object3d(item, plugins, warnings));
                    }
                }
                remap_scene_constraint_targets(&mut objects);
                let primary_cam = objects
                    .iter()
                    .find_map(|o| match &o.kind {
                        Object3DKind::Camera(cam) => Some((**cam).clone()),
                        _ => None,
                    })
                    .unwrap_or_else(|| parse_camera_data(props, 1, plugins));
                if !objects.is_empty() {
                    parsed_camera_objects = Some(objects);
                }
                (
                    "Camera",
                    LayerKind::CameraLayer {
                        camera: Box::new(primary_cam),
                    },
                )
            }
            _ => {
                let type_label = layer_type
                    .map(Value::to_string)
                    .unwrap_or_else(|| "unknown".to_owned());
                warnings.push(format!("preserved unknown layer type {type_label}"));
                (
                    "Plugin Layer",
                    LayerKind::Plugin {
                        plugin_type: type_label,
                        payload: val.clone(),
                    },
                )
            }
        }
    };

    let mut layer = Layer::new(default_name, kind, resolution);
    if let Some(objs) = parsed_camera_objects {
        side_tables.camera_layer_objects.insert(layer.id, objs);
    }
    if let Some(offset) = parsed_precomp_offset {
        side_tables.precomp_offsets.insert(layer.id, offset);
    }
    if let Some(bd) = parsed_backdrop {
        side_tables.scene_backdrops.insert(layer.id, bd);
    }

    if let Some(props) = props {
        if let Some(n) = prop_str(props, "name") {
            layer.name = n;
        }
        if let Some(v) = props.get("position") {
            layer.position = parse_property_track(v, PropertyValue::Vec2([0.0, 0.0]));
        }
        if let Some(v) = props.get("scale") {
            layer.scale = parse_property_track(v, PropertyValue::Vec2([1.0, 1.0]));
        }
        if let Some(v) = props.get("rotation") {
            layer.rotation = parse_property_track(v, PropertyValue::Number(0.0));
        }
        if let Some(v) = props.get("anchor") {
            layer.anchor = parse_property_track(v, PropertyValue::Vec2([0.0, 0.0]));
        }
        if let Some(v) = props.get("opacity") {
            layer.opacity = parse_property_track(v, PropertyValue::Number(1.0));
        }
        if let Some(b) = props.get("blending").and_then(parse_blending_token) {
            layer.blending = b;
        }
        if props.contains_key("depth")
            || props.contains_key("rotationX")
            || props.contains_key("rotationY")
            || props.contains_key("motionBlurAmount")
        {
            plugins.insert("camera-plus".to_owned());
            let mut p3d = Layer3DProps::default();
            if let Some(v) = props.get("depth") {
                p3d.depth = parse_property_track(v, PropertyValue::Number(0.0));
            }
            if let Some(v) = props.get("rotationX") {
                p3d.rotation_x = parse_property_track(v, PropertyValue::Number(0.0));
            }
            if let Some(v) = props.get("rotationY") {
                p3d.rotation_y = parse_property_track(v, PropertyValue::Number(0.0));
            }
            if let Some(v) = props.get("motionBlurAmount") {
                p3d.motion_blur_amount = parse_property_track(v, PropertyValue::Number(1.0));
            }
            side_tables.layer_3d_props.insert(layer.id, p3d);
        }
        for (k, v) in props {
            if !matches!(
                k.as_str(),
                "name"
                    | "childProperties"
                    | "resolution"
                    | "position"
                    | "scale"
                    | "rotation"
                    | "anchor"
                    | "opacity"
                    | "blending"
                    | "zoidiumShadowMode"
                    | "depth"
                    | "rotationX"
                    | "rotationY"
                    | "motionBlurAmount"
            ) {
                layer.preserved.insert(format!("property.{k}"), v.clone());
            }
        }
    }

    if let Some(cp) = child_props {
        for (k, v) in cp {
            let known_child_key = match &layer.kind {
                LayerKind::Image { .. } => k == "image",
                LayerKind::Text2D { .. } => matches!(k.as_str(), "text" | "font" | "size"),
                LayerKind::PresetShape2D { .. } => k == "preset",
                LayerKind::Scene3D { .. } => matches!(
                    k.as_str(),
                    "zoidiumBackdropMode" | "zoidiumBackdropColor" | "zoidiumBackdropOpacity"
                ),
                _ => false,
            };
            if !known_child_key {
                layer
                    .preserved
                    .insert(format!("childProperty.{k}"), v.clone());
            }
        }
    }

    if matches!(layer.kind, LayerKind::Generator)
        && !layer.preserved.contains_key("childProperty.color")
        && let Some(c) = props
            .and_then(|p| p.get("color"))
            .or_else(|| obj.get("color"))
    {
        layer
            .preserved
            .insert("childProperty.color".to_owned(), c.clone());
    }

    if let Some(masks_val) = obj.get("zoidiumMasks").or_else(|| obj.get("masks")) {
        let masks = parse_layer_masks(masks_val);
        if !masks.is_empty() {
            plugins.insert("shape-plus".to_owned());
            side_tables.layer_masks.insert(layer.id, masks);
        }
    }

    if let Some(effects) = obj.get("effects").and_then(Value::as_array) {
        for eff_val in effects {
            layer
                .effects
                .push(parse_effect(eff_val, side_tables, plugins, warnings));
        }
    }

    let plugin_payload_obj = match &layer.kind {
        LayerKind::Plugin {
            payload: Value::Object(map),
            ..
        } => Some(map),
        _ => None,
    };
    for (k, v) in obj {
        if !matches!(
            k.as_str(),
            "type"
                | "properties"
                | "childProperties"
                | "objects"
                | "effects"
                | "zoidiumShadowMode"
                | "zoidiumMasks"
                | "masks"
        ) && !plugin_payload_obj.is_some_and(|map| map.contains_key(k))
        {
            layer.preserved.insert(k.clone(), v.clone());
        }
    }

    layer
}
