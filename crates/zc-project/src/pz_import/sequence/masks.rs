use super::*;

pub(crate) fn parse_blending_token(val: &Value) -> Option<String> {
    if let Some(s) = val.as_str() {
        return (!s.trim().is_empty()).then(|| normalize_blend_mode_token(s));
    }
    if let Some(idx) = val.as_u64().and_then(|n| usize::try_from(n).ok()) {
        return cm3_blend_mode_from_index(idx).map(ToOwned::to_owned);
    }
    if let Some(inner) = val.as_object().and_then(|o| o.get("value")) {
        return parse_blending_token(inner);
    }
    None
}

pub(crate) fn parse_layer_masks(val: &Value) -> Vec<LayerMask> {
    let Some(arr) = val.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let props = obj.get("properties").and_then(Value::as_object);
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| format!("mask-{}", idx + 1));
        let name = props
            .and_then(|p| prop_str(p, "name"))
            .or_else(|| {
                obj.get("name")
                    .and_then(Value::as_str)
                    .map(sanitize_display_name)
            })
            .unwrap_or_else(|| format!("Mask {}", idx + 1));
        let top_enabled = obj.get("enabled").and_then(value_as_bool).unwrap_or(true);
        let prop_enabled = props
            .and_then(|p| p.get("enabled"))
            .and_then(value_as_bool)
            .unwrap_or(true);
        let enabled = top_enabled && prop_enabled;
        let mode = obj
            .get("mode")
            .or_else(|| props.and_then(|p| p.get("mode")))
            .and_then(Value::as_str)
            .map_or(MaskMode::Add, MaskMode::from_token);
        let invert = obj
            .get("invert")
            .or_else(|| obj.get("inverted"))
            .or_else(|| props.and_then(|p| p.get("invert").or_else(|| p.get("inverted"))))
            .and_then(value_as_bool)
            .unwrap_or(false);
        let feather = obj
            .get("feather")
            .or_else(|| props.and_then(|p| p.get("feather")))
            .and_then(value_as_f64)
            .unwrap_or(0.0);
        let expansion = obj
            .get("expansion")
            .or_else(|| props.and_then(|p| p.get("expansion")))
            .and_then(value_as_f64)
            .unwrap_or(0.0);
        let opacity = obj
            .get("opacity")
            .or_else(|| props.and_then(|p| p.get("opacity")))
            .and_then(value_as_f64)
            .unwrap_or(1.0);
        let closed = props
            .and_then(|p| p.get("closed"))
            .or_else(|| obj.get("closed"))
            .and_then(value_as_bool)
            .unwrap_or_else(|| {
                obj.contains_key("vertices")
                    || obj.contains_key("points")
                    || props.is_some_and(|p| p.contains_key("vertices") || p.contains_key("points"))
            });
        let locked = obj.get("locked").and_then(value_as_bool).unwrap_or(false);
        let outline_color = obj
            .get("outlineColor")
            .or_else(|| obj.get("outline_color"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        let vertex_ids: Vec<String> = obj
            .get("vertexIds")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let mut vertex_modes = BTreeMap::new();
        if let Some(vm) = obj.get("vertexModes").and_then(Value::as_object) {
            for (k, v) in vm {
                if let Some(s) = v.as_str() {
                    vertex_modes.insert(k.clone(), s.to_owned());
                }
            }
        }
        // Mask path is either `{ objects: [6*N scalar tracks] }`, `{ animated, keyframes: [{ frame, value: [6*N numbers] }] }`,
        // or shorthand `vertices` / `points` array `[[x, y], ...]` / `[{ x, y, ... }, ...]`.
        let path = props
            .and_then(|p| p.get("path"))
            .or_else(|| obj.get("path"))
            .map(parse_mask_path_track)
            .or_else(|| {
                obj.get("vertices")
                    .or_else(|| obj.get("points"))
                    .or_else(|| props.and_then(|p| p.get("vertices").or_else(|| p.get("points"))))
                    .and_then(parse_mask_vertices_shorthand)
            })
            .unwrap_or_else(|| {
                PropertyTrack::constant(PropertyValue::Json(Value::Array(Vec::new())))
            });
        let mut preserved = BTreeMap::new();
        for (k, v) in obj {
            if !matches!(
                k.as_str(),
                "id" | "name"
                    | "kind"
                    | "mode"
                    | "feather"
                    | "expansion"
                    | "opacity"
                    | "invert"
                    | "inverted"
                    | "enabled"
                    | "locked"
                    | "outlineColor"
                    | "outline_color"
                    | "vertexIds"
                    | "vertexModes"
                    | "properties"
            ) {
                preserved.insert(k.clone(), v.clone());
            }
        }
        if let Some(p) = props {
            for (k, v) in p {
                if !matches!(k.as_str(), "name" | "enabled" | "closed" | "path") {
                    preserved.insert(format!("property.{k}"), v.clone());
                }
            }
        }
        out.push(LayerMask {
            id,
            name,
            enabled,
            mode,
            invert,
            feather,
            expansion,
            opacity,
            closed,
            locked,
            outline_color,
            vertex_ids,
            vertex_modes,
            path,
            preserved,
        });
    }
    out
}

pub(crate) fn parse_mask_path_track(val: &Value) -> PropertyTrack {
    if let Some(obj) = val.as_object()
        && let Some(channels_arr) = obj.get("objects").and_then(Value::as_array)
        && obj.get("keyframes").is_none()
    {
        let channels: Vec<PropertyTrack> = channels_arr
            .iter()
            .map(|c| parse_property_track(c, PropertyValue::Number(0.0)))
            .collect();
        let animated = channels.iter().any(|c| c.animated)
            || obj
                .get("animated")
                .and_then(Value::as_bool)
                .unwrap_or(false);
        let expression = obj
            .get("expression")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        let combined_arr: Vec<Value> = channels
            .iter()
            .map(|c| Value::from(c.value.as_f64().unwrap_or(0.0)))
            .collect();
        return PropertyTrack {
            animated,
            expression,
            static_behavior: StaticBehavior::Constant,
            value: PropertyValue::Json(Value::Array(combined_arr)),
            keyframes: Vec::new(),
            channels,
        };
    }
    parse_property_track(val, PropertyValue::Json(Value::Array(Vec::new())))
}

pub(crate) fn parse_mask_vertices_shorthand(val: &Value) -> Option<PropertyTrack> {
    let arr = val.as_array()?;
    let mut flat = Vec::new();
    if arr.iter().all(Value::is_number) {
        for n in arr {
            flat.push(Value::from(value_as_f64(n).unwrap_or(0.0)));
        }
    } else {
        for v in arr {
            if let Some(pair) = v.as_array()
                && pair.len() >= 2
            {
                let x = value_as_f64(&pair[0]).unwrap_or(0.0);
                let y = value_as_f64(&pair[1]).unwrap_or(0.0);
                let in_x = pair.get(2).and_then(value_as_f64).unwrap_or(0.0);
                let in_y = pair.get(3).and_then(value_as_f64).unwrap_or(0.0);
                let out_x = pair.get(4).and_then(value_as_f64).unwrap_or(0.0);
                let out_y = pair.get(5).and_then(value_as_f64).unwrap_or(0.0);
                flat.extend([
                    Value::from(x),
                    Value::from(y),
                    Value::from(in_x),
                    Value::from(in_y),
                    Value::from(out_x),
                    Value::from(out_y),
                ]);
            } else if let Some(vo) = v.as_object() {
                let x = vo.get("x").and_then(value_as_f64).unwrap_or(0.0);
                let y = vo.get("y").and_then(value_as_f64).unwrap_or(0.0);
                let in_x = vo
                    .get("inX")
                    .or_else(|| vo.get("ix"))
                    .and_then(value_as_f64)
                    .unwrap_or(0.0);
                let in_y = vo
                    .get("inY")
                    .or_else(|| vo.get("iy"))
                    .and_then(value_as_f64)
                    .unwrap_or(0.0);
                let out_x = vo
                    .get("outX")
                    .or_else(|| vo.get("ox"))
                    .and_then(value_as_f64)
                    .unwrap_or(0.0);
                let out_y = vo
                    .get("outY")
                    .or_else(|| vo.get("oy"))
                    .and_then(value_as_f64)
                    .unwrap_or(0.0);
                flat.extend([
                    Value::from(x),
                    Value::from(y),
                    Value::from(in_x),
                    Value::from(in_y),
                    Value::from(out_x),
                    Value::from(out_y),
                ]);
            }
        }
    }
    Some(PropertyTrack::constant(PropertyValue::Json(Value::Array(
        flat,
    ))))
}
