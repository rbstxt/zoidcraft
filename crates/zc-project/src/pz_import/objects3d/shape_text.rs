use super::*;

pub(crate) fn parse_shape3d_object(
    props: Option<&Map<String, Value>>,
    sub_type: u32,
    raw_obj: &Value,
    warnings: &mut Vec<String>,
) -> (&'static str, [f64; 3], Object3DKind) {
    let gp = props
        .and_then(|p| p.get("geometryProperties"))
        .and_then(Value::as_object);

    let (name, shape) = match sub_type {
        1 => {
            let size = gp
                .and_then(|g| prop_vec3(g, "box_size"))
                .or_else(|| {
                    props.and_then(|p| prop_vec3(p, "box_size").or_else(|| prop_vec3(p, "size")))
                })
                .filter(|s| s.iter().all(|v| v.is_finite() && *v > 0.0))
                .unwrap_or([10.0, 10.0, 10.0]);
            ("Box", Shape3DKind::Box { size })
        }
        2 => {
            let size = gp
                .and_then(|g| prop_vec3(g, "cylinder_size"))
                .or_else(|| {
                    props.and_then(|p| {
                        prop_vec3(p, "cylinder_size").or_else(|| prop_vec3(p, "size"))
                    })
                })
                .filter(|s| s.iter().all(|v| v.is_finite() && *v > 0.0))
                .unwrap_or([10.0, 10.0, 10.0]);
            let detail = gp
                .and_then(|g| prop_f64(g, "cylinder_detail"))
                .map_or(10, |v| v.round().max(0.0) as u32);
            // CRITICAL CM3 INVERSION: `cylinder_openEnded == 0` means open (`open_ended = true`),
            // `1` means closed (`open_ended = false`).
            let raw_open = gp
                .and_then(|g| g.get("cylinder_openEnded"))
                .and_then(value_as_u32)
                .unwrap_or(0);
            (
                "Cylinder",
                Shape3DKind::Cylinder {
                    top_radius: size[0],
                    bottom_radius: size[1],
                    height: size[2],
                    detail,
                    open_ended: raw_open == 0,
                },
            )
        }
        3 => {
            let size = gp
                .and_then(|g| prop_vec2(g, "rect_size"))
                .or_else(|| {
                    props.and_then(|p| prop_vec2(p, "rect_size").or_else(|| prop_vec2(p, "size")))
                })
                .filter(|s| s.iter().all(|v| v.is_finite() && *v > 0.0))
                .unwrap_or([10.0, 10.0]);
            ("Rectangle", Shape3DKind::Rectangle { size })
        }
        4 => {
            let radius = gp
                .and_then(|g| prop_f64(g, "circle_size"))
                .or_else(|| {
                    props.and_then(|p| prop_f64(p, "circle_size").or_else(|| prop_f64(p, "radius")))
                })
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(10.0);
            let detail = gp
                .and_then(|g| prop_f64(g, "circle_detail"))
                .map_or(10, |v| v.round().max(1.0) as u32);
            ("Circle", Shape3DKind::Circle { radius, detail })
        }
        5 => {
            let radius = gp
                .and_then(|g| prop_f64(g, "sphere_size"))
                .or_else(|| {
                    props.and_then(|p| prop_f64(p, "sphere_size").or_else(|| prop_f64(p, "radius")))
                })
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(10.0);
            let det = gp
                .and_then(|g| prop_vec2(g, "sphere_detail"))
                .unwrap_or([10.0, 10.0]);
            (
                "Sphere",
                Shape3DKind::Sphere {
                    radius,
                    width_segments: det[0].round().max(1.0) as u32,
                    height_segments: det[1].round().max(1.0) as u32,
                },
            )
        }
        6 => {
            let sz = gp
                .and_then(|g| prop_vec2(g, "donut_size"))
                .unwrap_or([10.0, 10.0]);
            let det = gp
                .and_then(|g| prop_vec2(g, "donut_detail"))
                .unwrap_or([10.0, 10.0]);
            (
                "Donut",
                Shape3DKind::Donut {
                    radius: sz[0],
                    tube: sz[1],
                    radial_segments: det[0].round().max(1.0) as u32,
                    tubular_segments: det[1].round().max(1.0) as u32,
                },
            )
        }
        7 => {
            let size = gp
                .and_then(|g| prop_vec3(g, "path_size"))
                .unwrap_or([10.0, 10.0, 10.0]);
            let thickness = gp
                .and_then(|g| prop_f64(g, "path_thickness"))
                .unwrap_or(2.0);
            let loops = gp
                .and_then(|g| prop_f64(g, "path_loops"))
                .map_or(5, |v| v.round().max(1.0) as u32);
            let det = gp
                .and_then(|g| prop_vec2(g, "path_detail"))
                .unwrap_or([10.0, 10.0]);
            (
                "Wire",
                Shape3DKind::Wire {
                    size,
                    thickness,
                    loops,
                    inner_segments: det[0].round().max(1.0) as u32,
                    outer_segments: det[1].round().max(1.0) as u32,
                },
            )
        }
        99 => {
            let asset_id = gp
                .and_then(|g| g.get("customGeometry"))
                .or_else(|| props.and_then(|p| p.get("customGeometry")))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned);
            ("Geometry", Shape3DKind::CustomGeometry { asset_id })
        }
        other => {
            warnings.push(format!(
                "preserved unknown 3D shape objectType {other} as Dummy"
            ));
            return (
                "Shape",
                [0.0, 0.0, 0.0],
                Object3DKind::Dummy {
                    original_type: Some(format!("shape:{other}")),
                    payload: raw_obj.clone(),
                },
            );
        }
    };

    (name, [0.0, 0.0, 0.0], Object3DKind::Shape3D(shape))
}

pub(crate) fn parse_text3d_data(
    obj: &Map<String, Value>,
    props: Option<&Map<String, Value>>,
    plugins: &mut BTreeSet<String>,
) -> Text3DData {
    let mut data = Text3DData {
        text_scale_mode: CompatMode::Legacy,
        ..Text3DData::default()
    };

    // Zoidium project-compatibility.js:49-51 stores `zoidiumTextScaleMode` at the top level of the Text3D object.
    if let Some(mode) = obj
        .get("zoidiumTextScaleMode")
        .and_then(Value::as_str)
        .or_else(|| {
            props
                .and_then(|p| p.get("zoidiumTextScaleMode"))
                .and_then(Value::as_str)
        })
    {
        data.text_scale_mode = CompatMode::from_token(mode);
    }

    let Some(props) = props else {
        return data;
    };

    if let Some(t) = prop_str(props, "text") {
        data.text = t;
    }
    if let Some(f) = props.get("font") {
        data.font = f.as_str().map(ToOwned::to_owned);
    }
    if let Some(sz) = prop_vec2(props, "size") {
        data.size = sz;
    } else if let Some(s) = prop_f64(props, "size") {
        data.size[0] = s;
    }
    if let Some(th) = prop_f64(props, "thickness")
        .or_else(|| prop_f64(props, "depth"))
        .or_else(|| prop_f64(props, "height"))
    {
        data.size[1] = th;
    }
    if let Some(d) = prop_f64(props, "detail").or_else(|| prop_f64(props, "curveSegments")) {
        data.detail = d.round().max(1.0) as u32;
    }
    if let Some(b) = props
        .get("bevel")
        .or_else(|| props.get("bevelEnabled"))
        .and_then(value_as_u32)
    {
        data.bevel = b != 0;
    }
    // CRITICAL CM3 MAPPING QUIRK: `bevelSize[0]` => `bevel_thickness`, `bevelSize[1]` => `bevel_size`.
    // Also accept community scalar `bevelSize` + `bevelThickness`.
    if let Some(bs) = prop_vec2(props, "bevelSize") {
        data.bevel_thickness = bs[0];
        data.bevel_size = bs[1];
    } else if let Some(bs) = prop_f64(props, "bevelSize") {
        data.bevel_size = bs;
    }
    if let Some(bt) = prop_f64(props, "bevelThickness") {
        data.bevel_thickness = bt;
    }
    if let Some(pm) = props.get("positionMode").and_then(value_as_u32) {
        data.position_mode = Text3DAlign::from_cm3_id(pm);
    }

    // 7 Text+ properties injected onto native type 1 Text3D (plugins/text-plus/text-plus.js:360-448).
    let mut has_text_plus = false;
    if let Some(v) = prop_f64(props, "spacing") {
        data.spacing = v;
        has_text_plus = true;
    }
    if let Some(v) = props.get("characterIndexOffset") {
        data.character_index_offset = parse_property_track(v, PropertyValue::Number(0.0));
        has_text_plus = true;
    }
    if let Some(v) = props.get("characterCountOverride") {
        data.character_count_override = parse_property_track(v, PropertyValue::Number(0.0));
        has_text_plus = true;
    }
    if let Some(v) = props.get("bevelSide").and_then(value_as_u32) {
        data.bevel_side = v;
        has_text_plus = true;
    }
    if let Some(v) = prop_f64(props, "bevelDetail") {
        data.bevel_detail = v.round().max(1.0) as u32;
        has_text_plus = true;
    }
    if let Some(v) = props.get("bevelProfile").and_then(value_as_u32) {
        data.bevel_profile = v;
        has_text_plus = true;
    }
    if let Some(v) = prop_f64(props, "bevelTension") {
        data.bevel_tension = v;
        has_text_plus = true;
    }
    if has_text_plus {
        plugins.insert("text-plus".to_owned());
    }

    data
}
