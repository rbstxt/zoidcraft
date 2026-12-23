use super::*;

pub(crate) fn is_animated_pz_track_value(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    if obj.get("animated").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    if obj
        .get("expression")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
    {
        return true;
    }
    if obj
        .get("keyframes")
        .and_then(Value::as_array)
        .is_some_and(|kfs| kfs.len() > 1)
    {
        return true;
    }
    if let Some(channels) = obj.get("objects").and_then(Value::as_array) {
        return channels.iter().any(is_animated_pz_track_value);
    }
    false
}

pub(crate) fn preserve_animated_geometry_props(
    props: Option<&Map<String, Value>>,
    extra_preserved: &mut BTreeMap<String, Value>,
) {
    let Some(p) = props else {
        return;
    };
    for (k, v) in p {
        if matches!(
            k.as_str(),
            "name" | "enabled" | "position" | "rotation" | "scale" | "eulerOrder"
        ) {
            continue;
        }
        if is_animated_pz_track_value(v) {
            extra_preserved.insert(format!("property.{k}"), v.clone());
        }
    }
}

pub(crate) fn prop_track_f64(props: &Map<String, Value>, key: &str) -> Option<f64> {
    let val = props.get(key)?;
    if let Some(n) = value_as_f64(val) {
        return Some(n);
    }
    let track = parse_property_track(val, PropertyValue::Number(0.0));
    track.value.as_f64()
}

pub(crate) fn prop_track_vec3(props: &Map<String, Value>, key: &str) -> Option<[f64; 3]> {
    let val = props.get(key)?;
    if let Some(v) = value_as_f64_array::<3>(val) {
        return Some(v);
    }
    let track = parse_property_track(val, PropertyValue::Vec3([0.0, 0.0, 0.0]));
    track.value.as_vec3()
}

pub(crate) fn prop_track_u32_val(val: &Value) -> Option<u32> {
    if let Some(n) = value_as_u32(val) {
        return Some(n);
    }
    let track = parse_property_track(val, PropertyValue::Option(0));
    track.value.as_option()
}

pub(crate) fn property_value_to_plain_json(val: &PropertyValue) -> Value {
    match val {
        PropertyValue::Number(n) => serde_json::json!(*n),
        PropertyValue::Option(o) => serde_json::json!(*o),
        PropertyValue::Bool(b) => Value::Bool(*b),
        PropertyValue::Vec2(v) => serde_json::json!(*v),
        PropertyValue::Vec3(v) | PropertyValue::Color(v) => serde_json::json!(*v),
        PropertyValue::Vec4(v) | PropertyValue::ColorRgba(v) => serde_json::json!(*v),
        PropertyValue::Text(s) | PropertyValue::List(s) | PropertyValue::Shader(s) => {
            Value::String(s.clone())
        }
        PropertyValue::Asset(Some(id)) => Value::String(id.clone()),
        PropertyValue::Asset(None) => Value::Null,
        PropertyValue::Gradient(stops) => serde_json::to_value(stops).unwrap_or(Value::Null),
        PropertyValue::Curve(v) | PropertyValue::Json(v) => v.clone(),
    }
}

pub(crate) fn track_is_dynamic(track: &PropertyTrack) -> bool {
    if track.animated
        || track.expression.is_some()
        || track.keyframes.len() > 1
        || track.keyframes.iter().any(|k| k.frame.abs() > 1e-6)
    {
        return true;
    }
    track.channels.iter().any(track_is_dynamic)
}

/// One effector object per ExpressText+ section in the container's custom properties. A section
/// is a dynamic group whose rows carry their parameter name as `effectorKey`.
pub(crate) fn express_sections(obj: &serde_json::Map<String, Value>) -> Vec<Object3D> {
    let list = |v: &Value| {
        v.as_array()
            .or_else(|| v.get("objects").and_then(Value::as_array))
            .cloned()
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    for section in obj.get("customProperties").map(list).unwrap_or_default() {
        let definitions = section.get("type").map(list).unwrap_or_default();
        let rows: Vec<(String, Value)> = list(&section)
            .into_iter()
            .enumerate()
            .filter_map(|(i, row)| {
                let key = row
                    .get("effectorKey")
                    .or_else(|| definitions.get(i)?.get("effectorKey"))?
                    .as_str()?
                    .to_owned();
                Some((key, row))
            })
            .collect();
        let Some((kind, label)) = [
            ("shake", "Shake"),
            ("plain", "Plain"),
            ("random", "Random"),
            ("formula", "Formula"),
            ("delay", "Delay"),
            ("spline", "Spline"),
            ("orbit", "Orbit"),
            ("repeater", "Repeater"),
            ("twist", "Twist"),
            ("wrap", "Wrap"),
            ("voronoi", "Voronoi"),
        ]
        .into_iter()
        .find(|(kind, _)| rows.iter().any(|(k, _)| *k == format!("{kind}Enable"))) else {
            continue;
        };
        let mut effector = Object3D::new(
            label,
            Object3DKind::Group {
                reflection_visibility: 0,
                custom_properties: Vec::new(),
                children: Vec::new(),
            },
        );
        effector.preserved.insert(
            "zoidiumPluginObjectType".to_owned(),
            Value::String(format!("zoidium:expresstext-plus/{kind}")),
        );
        for (key, row) in rows {
            effector.preserved.insert(
                format!("property.{key}"),
                normalize_preserved_plugin_prop(&row),
            );
        }
        out.push(effector);
    }
    out
}
