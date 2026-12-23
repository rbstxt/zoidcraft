use super::*;

#[derive(Debug, Clone)]
pub(crate) struct ShaderPlusTextOptions {
    pub(crate) text: String,
    pub(crate) font: Option<String>,
    pub(crate) size: f32,
    pub(crate) align: TextAlignMode,
    pub(crate) line_height: f32,
    pub(crate) letter_spacing: f32,
    pub(crate) atlas: bool,
    pub(crate) sdf: bool,
}

pub(crate) fn parse_shader_plus_text_options(val: &PropertyValue) -> ShaderPlusTextOptions {
    let parsed_owned;
    let obj_opt = match val {
        PropertyValue::Json(v) => v.as_object(),
        PropertyValue::Text(s) => {
            parsed_owned = serde_json::from_str::<serde_json::Value>(s).ok();
            parsed_owned.as_ref().and_then(serde_json::Value::as_object)
        }
        _ => None,
    };

    if let Some(obj) = obj_opt {
        let num = |key: &str, default: f32, lo: f32, hi: f32| -> f32 {
            obj.get(key)
                .and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
                })
                .filter(|v| v.is_finite())
                .map_or(default, |v| (v as f32).clamp(lo, hi))
        };
        let text: String = obj
            .get("text")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .chars()
            .take(2000)
            .collect();
        let font = obj
            .get("font")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let align = match obj.get("align").and_then(serde_json::Value::as_str) {
            Some("left") => TextAlignMode::Left,
            Some("right") => TextAlignMode::Right,
            _ => TextAlignMode::Center,
        };
        let atlas = obj.get("mode").and_then(serde_json::Value::as_str) == Some("atlas");
        let sdf = obj
            .get("sdf")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        return ShaderPlusTextOptions {
            text,
            font,
            size: num("size", 128.0, 4.0, 512.0),
            align,
            line_height: num("lineHeight", 1.2, 0.5, 4.0),
            letter_spacing: num("letterSpacing", 0.0, -0.5, 2.0),
            atlas,
            sdf,
        };
    }

    let plain_text = match val {
        PropertyValue::Text(s) => s.chars().take(2000).collect(),
        _ => String::new(),
    };
    ShaderPlusTextOptions {
        text: plain_text,
        font: None,
        size: 128.0,
        align: TextAlignMode::Center,
        line_height: 1.2,
        letter_spacing: 0.0,
        atlas: false,
        sdf: false,
    }
}

pub(crate) fn bake_shader_plus_gradient_json(
    val: &serde_json::Value,
    cp: &CustomProperty,
) -> (Vec<u8>, bool, f32) {
    let shader_meta = cp.metadata.get("type").and_then(|t| t.get("zoidiumShader"));
    let stops_arr = val
        .get("stops")
        .and_then(serde_json::Value::as_array)
        .or_else(|| val.as_array());
    let mut stops: Vec<ShaderGradientStop> = Vec::new();
    if let Some(arr) = stops_arr {
        for item in arr {
            let pos = item
                .get("position")
                .or_else(|| item.get("pos"))
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
                .clamp(0.0, 1.0) as f32;
            let rgba = item
                .get("color")
                .and_then(parse_json_rgba)
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            let midpoint = item
                .get("midpoint")
                .and_then(serde_json::Value::as_f64)
                .filter(|v| v.is_finite())
                .map_or(0.5, |v| (v as f32).clamp(0.0, 1.0));
            stops.push(ShaderGradientStop {
                position: pos,
                color: rgba,
                midpoint,
            });
        }
    }
    if stops.is_empty() {
        stops.push(ShaderGradientStop::new(0.0, [1.0, 1.0, 1.0, 1.0]));
    }
    let mut opacity_stops: Vec<ShaderOpacityStop> = Vec::new();
    if let Some(arr) = val
        .get("opacityStops")
        .or_else(|| val.get("opacity_stops"))
        .and_then(serde_json::Value::as_array)
    {
        for item in arr {
            let pos = item
                .get("position")
                .or_else(|| item.get("pos"))
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(0.0)
                .clamp(0.0, 1.0) as f32;
            let alpha = item
                .get("opacity")
                .or_else(|| item.get("alpha"))
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(1.0)
                .clamp(0.0, 1.0) as f32;
            let midpoint = item
                .get("midpoint")
                .and_then(serde_json::Value::as_f64)
                .filter(|v| v.is_finite())
                .map_or(0.5, |v| (v as f32).clamp(0.0, 1.0));
            opacity_stops.push(ShaderOpacityStop {
                position: pos,
                alpha,
                midpoint,
            });
        }
    }
    let cyclic = val
        .get("cyclic")
        .and_then(serde_json::Value::as_bool)
        .or_else(|| {
            shader_meta
                .and_then(|s| s.get("cyclic"))
                .and_then(serde_json::Value::as_bool)
        })
        .unwrap_or(false);
    let reps = val
        .get("repetitions")
        .and_then(serde_json::Value::as_f64)
        .or_else(|| {
            shader_meta
                .and_then(|s| s.get("repetitions"))
                .and_then(serde_json::Value::as_f64)
        })
        .filter(|v| v.is_finite())
        .map_or(1.0, |v| (v as f32).max(1.0));
    let interpolation = parse_gradient_interpolation(
        val.get("interpolation")
            .or_else(|| shader_meta.and_then(|s| s.get("interpolation"))),
    );
    let color_space = parse_gradient_color_space(
        val.get("colorSpace")
            .or_else(|| val.get("space"))
            .or_else(|| val.get("color_space"))
            .or_else(|| shader_meta.and_then(|s| s.get("colorSpace").or_else(|| s.get("space")))),
    );
    let spec = GradientSpec {
        stops,
        interpolation,
        color_space,
        cyclic,
        repetitions: reps,
    };
    let raw = if opacity_stops.is_empty() {
        bake_gradient_rgba8(&spec)
    } else {
        bake_gradient_rgba8_with_opacity(&spec, &opacity_stops)
    };
    (raw, cyclic, reps)
}
