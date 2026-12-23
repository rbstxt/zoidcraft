use super::*;

pub(crate) fn property_value_to_expr(val: &PropertyValue) -> ExprValue {
    match val {
        PropertyValue::Number(n) => ExprValue::Number(*n),
        PropertyValue::Option(o) => ExprValue::Number(f64::from(*o)),
        PropertyValue::Bool(b) => ExprValue::Bool(*b),
        PropertyValue::Vec2(v) => ExprValue::vec2(v[0], v[1]),
        PropertyValue::Vec3(v) | PropertyValue::Color(v) => ExprValue::vec3(v[0], v[1], v[2]),
        PropertyValue::Vec4(v) | PropertyValue::ColorRgba(v) => {
            ExprValue::vec4(v[0], v[1], v[2], v[3])
        }
        PropertyValue::Text(s) | PropertyValue::List(s) | PropertyValue::Shader(s) => {
            ExprValue::String(s.clone())
        }
        PropertyValue::Asset(Some(s)) => ExprValue::String(s.clone()),
        PropertyValue::Asset(None) => ExprValue::Null,
        PropertyValue::Gradient(_) | PropertyValue::Curve(_) | PropertyValue::Json(_) => {
            ExprValue::Undefined
        }
    }
}

pub(crate) fn coerce_expr_value(expr: &ExprValue, template: &PropertyValue) -> PropertyValue {
    match template {
        PropertyValue::Number(_) => {
            let n = expr.to_number();
            if n.is_finite() {
                PropertyValue::Number(n)
            } else {
                template.clone()
            }
        }
        PropertyValue::Option(_) => {
            let n = expr.to_number();
            if n.is_finite() && n >= 0.0 {
                PropertyValue::Option(n.round() as u32)
            } else {
                template.clone()
            }
        }
        PropertyValue::Bool(_) => PropertyValue::Bool(expr.to_bool()),
        PropertyValue::Vec2(def) => {
            if let Some(arr) = expr.as_f64_vec() {
                PropertyValue::Vec2([
                    arr.first()
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[0]),
                    arr.get(1)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[1]),
                ])
            } else if let Some(n) = expr.as_f64().filter(|v| v.is_finite()) {
                PropertyValue::Vec2([n, n])
            } else {
                template.clone()
            }
        }
        PropertyValue::Vec3(def) => {
            if let Some(arr) = expr.as_f64_vec() {
                PropertyValue::Vec3([
                    arr.first()
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[0]),
                    arr.get(1)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[1]),
                    arr.get(2)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[2]),
                ])
            } else if let Some(n) = expr.as_f64().filter(|v| v.is_finite()) {
                PropertyValue::Vec3([n, n, n])
            } else {
                template.clone()
            }
        }
        PropertyValue::Color(def) => {
            if let Some(arr) = expr.as_f64_vec() {
                PropertyValue::Color([
                    arr.first()
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[0]),
                    arr.get(1)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[1]),
                    arr.get(2)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[2]),
                ])
            } else if let Some(n) = expr.as_f64().filter(|v| v.is_finite()) {
                PropertyValue::Color([n, n, n])
            } else {
                template.clone()
            }
        }
        PropertyValue::Vec4(def) => {
            if let Some(arr) = expr.as_f64_vec() {
                PropertyValue::Vec4([
                    arr.first()
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[0]),
                    arr.get(1)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[1]),
                    arr.get(2)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[2]),
                    arr.get(3)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[3]),
                ])
            } else if let Some(n) = expr.as_f64().filter(|v| v.is_finite()) {
                PropertyValue::Vec4([n, n, n, n])
            } else {
                template.clone()
            }
        }
        PropertyValue::ColorRgba(def) => {
            if let Some(arr) = expr.as_f64_vec() {
                PropertyValue::ColorRgba([
                    arr.first()
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[0]),
                    arr.get(1)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[1]),
                    arr.get(2)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[2]),
                    arr.get(3)
                        .copied()
                        .filter(|v| v.is_finite())
                        .unwrap_or(def[3]),
                ])
            } else {
                template.clone()
            }
        }
        PropertyValue::Text(_) => PropertyValue::Text(expr.to_js_string()),
        _ => template.clone(),
    }
}

pub(crate) fn eval_f64(track: &PropertyTrack, env: &EvalEnv<'_>) -> f64 {
    eval_property_track(track, env).as_f64().unwrap_or(0.0)
}

pub(crate) fn eval_f32(track: &PropertyTrack, env: &EvalEnv<'_>) -> f32 {
    eval_f64(track, env) as f32
}

pub(crate) fn eval_bool(track: &PropertyTrack, env: &EvalEnv<'_>, default: bool) -> bool {
    match eval_property_track(track, env) {
        PropertyValue::Bool(b) => b,
        PropertyValue::Option(o) => o != 0,
        PropertyValue::Number(n) => n.abs() > 1e-6,
        _ => default,
    }
}

pub(crate) fn eval_vec2(track: &PropertyTrack, env: &EvalEnv<'_>) -> [f32; 2] {
    match eval_property_track(track, env) {
        PropertyValue::Vec2(v) => [v[0] as f32, v[1] as f32],
        PropertyValue::Number(n) => [n as f32, n as f32],
        _ => [0.0, 0.0],
    }
}

pub(crate) fn eval_vec3(track: &PropertyTrack, env: &EvalEnv<'_>) -> [f32; 3] {
    match eval_property_track(track, env) {
        PropertyValue::Vec3(v) | PropertyValue::Color(v) => [v[0] as f32, v[1] as f32, v[2] as f32],
        PropertyValue::Number(n) => [n as f32, n as f32, n as f32],
        _ => [0.0, 0.0, 0.0],
    }
}

pub(crate) fn eval_color_rgb(
    track: &PropertyTrack,
    env: &EvalEnv<'_>,
    default: [f32; 3],
) -> [f32; 3] {
    let c = eval_color_rgba(track, env, [default[0], default[1], default[2], 1.0]);
    [c[0], c[1], c[2]]
}

pub(crate) fn eval_color_rgba(
    track: &PropertyTrack,
    env: &EvalEnv<'_>,
    default: [f32; 4],
) -> [f32; 4] {
    match eval_property_track(track, env) {
        PropertyValue::Color(v) | PropertyValue::Vec3(v) => {
            [v[0] as f32, v[1] as f32, v[2] as f32, 1.0]
        }
        PropertyValue::ColorRgba(v) | PropertyValue::Vec4(v) => {
            [v[0] as f32, v[1] as f32, v[2] as f32, v[3] as f32]
        }
        PropertyValue::Text(s) | PropertyValue::List(s) => parse_css_rgba(&s),
        PropertyValue::Json(v) => parse_json_rgba(&v).unwrap_or(default),
        _ => default,
    }
}

pub(crate) fn parse_preserved_shadows(val: Option<&serde_json::Value>) -> bool {
    match val {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_f64().is_none_or(|v| v.abs() > 1e-6),
        Some(serde_json::Value::String(s)) => !matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off"
        ),
        _ => true,
    }
}

pub(crate) fn parse_json_rgba(val: &serde_json::Value) -> Option<[f32; 4]> {
    match val {
        serde_json::Value::Array(arr) if arr.len() >= 3 => {
            let r = arr[0].as_f64()? as f32;
            let g = arr[1].as_f64()? as f32;
            let b = arr[2].as_f64()? as f32;
            let a = arr
                .get(3)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(1.0) as f32;
            let scale = if r > 1.0 || g > 1.0 || b > 1.0 {
                1.0 / 255.0
            } else {
                1.0
            };
            let a_norm = if a > 1.0 { a / 255.0 } else { a };
            Some([
                (r * scale).clamp(0.0, 1.0),
                (g * scale).clamp(0.0, 1.0),
                (b * scale).clamp(0.0, 1.0),
                a_norm.clamp(0.0, 1.0),
            ])
        }
        serde_json::Value::String(s) => Some(parse_css_rgba(s)),
        serde_json::Value::Object(map) => {
            if let Some(inner) = map.get("value") {
                return parse_json_rgba(inner);
            }
            if let (Some(r), Some(g), Some(b)) = (
                map.get("r").and_then(serde_json::Value::as_f64),
                map.get("g").and_then(serde_json::Value::as_f64),
                map.get("b").and_then(serde_json::Value::as_f64),
            ) {
                let (r, g, b) = (r as f32, g as f32, b as f32);
                let a = map
                    .get("a")
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(1.0) as f32;
                let scale = if r > 1.0 || g > 1.0 || b > 1.0 {
                    1.0 / 255.0
                } else {
                    1.0
                };
                let a_norm = if a > 1.0 { a / 255.0 } else { a };
                return Some([
                    (r * scale).clamp(0.0, 1.0),
                    (g * scale).clamp(0.0, 1.0),
                    (b * scale).clamp(0.0, 1.0),
                    a_norm.clamp(0.0, 1.0),
                ]);
            }
            None
        }
        _ => None,
    }
}

/// Evaluates solid fill color for CM3 `type: 5` (`LayerKind::Generator`) from `layer.preserved`.
pub(crate) fn eval_generator_layer_color(layer: &Layer, env: &EvalEnv<'_>) -> wgpu::Color {
    const COLOR_KEYS: &[&str] = &[
        "childProperty.color",
        "property.color",
        "color",
        "childProperty.fillColor",
        "fillColor",
        "childProperty.backgroundColor",
        "backgroundColor",
    ];
    for &key in COLOR_KEYS {
        let Some(val) = layer.preserved.get(key) else {
            continue;
        };
        if let Some([r, g, b, a]) = parse_json_rgba(val) {
            let a_c = f64::from(a.clamp(0.0, 1.0));
            return wgpu::Color {
                r: f64::from(r.clamp(0.0, 1.0)) * a_c,
                g: f64::from(g.clamp(0.0, 1.0)) * a_c,
                b: f64::from(b.clamp(0.0, 1.0)) * a_c,
                a: a_c,
            };
        }
        let tr = json_to_property_track(val, PropertyValue::Color([0.0, 0.0, 0.0]));
        let rgb = eval_color_rgb(&tr, env, [0.0, 0.0, 0.0]);
        let alpha = layer
            .preserved
            .get("childProperty.alpha")
            .or_else(|| layer.preserved.get("childProperty.opacity"))
            .map(|v| {
                let tr_a = json_to_property_track(v, PropertyValue::Number(1.0));
                f64::from(eval_f32(&tr_a, env).clamp(0.0, 1.0))
            })
            .unwrap_or(1.0);
        return wgpu::Color {
            r: f64::from(rgb[0].clamp(0.0, 1.0)) * alpha,
            g: f64::from(rgb[1].clamp(0.0, 1.0)) * alpha,
            b: f64::from(rgb[2].clamp(0.0, 1.0)) * alpha,
            a: alpha,
        };
    }
    wgpu::Color::TRANSPARENT
}
