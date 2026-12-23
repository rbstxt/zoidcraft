use super::*;

pub(crate) fn format_glsl_define_float(v: f64) -> String {
    let clean = if v == 0.0 { 0.0 } else { v };
    let s = format!("{clean}");
    if s.contains(['.', 'e', 'E']) {
        s
    } else {
        format!("{s}.0")
    }
}

pub(crate) fn property_value_to_define(val: &PropertyValue) -> Option<String> {
    match val {
        PropertyValue::Number(v) if v.is_finite() => {
            let clean = if *v == 0.0 { 0.0 } else { *v };
            Some(format!("{clean}"))
        }
        PropertyValue::Option(v) => Some(format!("{v}")),
        PropertyValue::Bool(v) => Some(if *v { "1" } else { "0" }.to_owned()),
        PropertyValue::Vec2(v) if v.iter().all(|x| x.is_finite()) => Some(format!(
            "vec2({}, {})",
            format_glsl_define_float(v[0]),
            format_glsl_define_float(v[1])
        )),
        PropertyValue::Vec3(v) | PropertyValue::Color(v) if v.iter().all(|x| x.is_finite()) => {
            Some(format!(
                "vec3({}, {}, {})",
                format_glsl_define_float(v[0]),
                format_glsl_define_float(v[1]),
                format_glsl_define_float(v[2])
            ))
        }
        PropertyValue::Vec4(v) | PropertyValue::ColorRgba(v) if v.iter().all(|x| x.is_finite()) => {
            Some(format!(
                "vec4({}, {}, {}, {})",
                format_glsl_define_float(v[0]),
                format_glsl_define_float(v[1]),
                format_glsl_define_float(v[2]),
                format_glsl_define_float(v[3])
            ))
        }
        PropertyValue::Text(s) => {
            let trimmed = s.trim();
            if !trimmed.is_empty() && !trimmed.contains(['\n', '\r']) {
                Some(trimmed.to_owned())
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(crate) fn insert_json_define_map(
    val: &serde_json::Value,
    cleaned_shader: &str,
    defines: &mut BTreeMap<String, String>,
) {
    let Some(obj) = val.as_object() else {
        return;
    };
    for (raw_k, v) in obj {
        let k = fix_property_name(raw_k);
        if k.is_empty() || shader_declares_uniform(cleaned_shader, &k) {
            continue;
        }
        let formatted = match v {
            serde_json::Value::Bool(true) => Some("1".to_owned()),
            serde_json::Value::Bool(false) => None,
            serde_json::Value::Number(n) => {
                if let Some(i) = n.as_i64() {
                    Some(i.to_string())
                } else {
                    n.as_f64()
                        .filter(|x| x.is_finite())
                        .map(|x| format!("{}", if x == 0.0 { 0.0 } else { x }))
                }
            }
            serde_json::Value::String(s) => {
                let t = s.trim();
                if !t.is_empty() && !t.contains(['\n', '\r']) {
                    Some(t.to_owned())
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(dv) = formatted {
            defines.insert(k, dv);
        }
    }
}

pub(crate) fn build_custom_shader_compile_options(
    frag_shader: &str,
    custom_properties: &[CustomProperty],
    env: &EvalEnv<'_>,
) -> CompileOptions {
    let mut opts = CompileOptions::default();
    let cleaned_shader = strip_glsl_comments_for_scan(frag_shader);
    let mut has_time_samples = shader_references_ident(&cleaned_shader, "ZOIDIUM_TIME_SAMPLES");
    let mut has_feedback = shader_references_ident(&cleaned_shader, "ZOIDIUM_SHADER_FEEDBACK");

    for cp in custom_properties {
        let norm_name = fix_property_name(&cp.name);
        let type_obj = cp.metadata.get("type").filter(|v| v.is_object());
        let shader_kind = type_obj
            .and_then(|t| t.get("zoidiumShader"))
            .and_then(|s| s.get("kind"))
            .and_then(serde_json::Value::as_str)
            .or_else(|| cp.metadata.get("kind").and_then(serde_json::Value::as_str));
        let shader_kind_lower = shader_kind.map(str::to_ascii_lowercase);
        if shader_kind_lower.as_deref() == Some("timesample") {
            has_time_samples = true;
        }
        if shader_kind_lower.as_deref() == Some("feedback") {
            has_feedback = true;
        }

        // Emit explicit `defines` / `constants` / `macros` maps attached to metadata or `type`.
        for map_key in ["defines", "constants", "macros"] {
            if let Some(map_val) = type_obj.and_then(|t| t.get(map_key)) {
                insert_json_define_map(map_val, &cleaned_shader, &mut opts.defines);
            }
            if let Some(map_val) = cp.metadata.get(map_key) {
                insert_json_define_map(map_val, &cleaned_shader, &mut opts.defines);
            }
        }

        let is_layer_source =
            is_custom_shader_layer_input_prop(cp, Some(&cleaned_shader), &norm_name);
        let is_texture_or_array = is_layer_source
            || matches!(
                shader_kind_lower.as_deref(),
                Some(
                    "gradient" | "curve" | "palette" | "text" | "path" | "timesample" | "feedback"
                )
            )
            || matches!(cp.prop_type, Some(8 | 11))
            || matches!(
                cp.track.value,
                PropertyValue::Asset(_) | PropertyValue::Gradient(_) | PropertyValue::Curve(_)
            );

        if is_texture_or_array {
            continue;
        }

        // Emit `Name_Item` constants for Dropdown / StaticDropdown if referenced in source
        // (matching Zoidium `plugins/shader-plus/runtime.js:144-151` and `kinds.js:90-109`).
        let mut dropdown_items: Vec<String> = Vec::new();
        if let Some(items_str) = type_obj
            .and_then(|t| t.get("items"))
            .and_then(serde_json::Value::as_str)
            .or_else(|| cp.metadata.get("items").and_then(serde_json::Value::as_str))
        {
            dropdown_items.extend(items_str.split(';').map(|s| s.trim().to_owned()));
        } else if let Some(items_arr) = type_obj
            .and_then(|t| {
                t.get("zoidiumShader")
                    .and_then(|s| s.get("items"))
                    .or_else(|| t.get("items"))
            })
            .or_else(|| cp.metadata.get("items"))
            .and_then(serde_json::Value::as_array)
        {
            for item in items_arr {
                if let Some(s) = item.as_str() {
                    dropdown_items.push(s.trim().to_owned());
                } else if let Some(s) = item
                    .get("label")
                    .or_else(|| item.get("name"))
                    .or_else(|| item.get("value"))
                    .and_then(serde_json::Value::as_str)
                {
                    dropdown_items.push(s.trim().to_owned());
                }
            }
        }
        for (idx, raw_item) in dropdown_items.iter().enumerate() {
            let clean = sanitize_dropdown_item_ident(raw_item);
            let const_name = format!("{norm_name}_{clean}");
            if shader_references_ident(&cleaned_shader, &const_name)
                && !shader_declares_uniform(&cleaned_shader, &const_name)
            {
                opts.defines
                    .entry(const_name)
                    .or_insert_with(|| idx.to_string());
            }
        }

        // Determine whether this custom property is a compile-time `#define` constant.
        // In CM3 (`PZ.property.create`), static properties such as Static Number (`SAMPLES`)
        // omit `"dynamic"` in `type` (`{ custom: true, type: 0, value: ... }`), whereas dynamic
        // uniform properties explicitly set `"dynamic": true`.
        let explicit_dynamic = type_obj
            .and_then(|t| t.get("dynamic"))
            .and_then(json_as_bool)
            .or_else(|| cp.metadata.get("dynamic").and_then(json_as_bool));

        let mut custom_define_name: Option<String> = None;
        let mut explicit_static = false;
        for flag_key in [
            "static",
            "compileTime",
            "compile_time",
            "define",
            "isDefine",
            "macro",
        ] {
            for candidate in [
                type_obj.and_then(|t| t.get(flag_key)),
                cp.metadata.get(flag_key),
            ]
            .into_iter()
            .flatten()
            {
                if json_as_bool(candidate) == Some(true) {
                    explicit_static = true;
                } else if matches!(flag_key, "define" | "macro")
                    && let Some(s) = candidate.as_str()
                {
                    let trimmed = fix_property_name(s.trim());
                    if !trimmed.is_empty() {
                        explicit_static = true;
                        custom_define_name = Some(trimmed);
                    }
                }
            }
        }

        let is_known_static_kind = matches!(
            shader_kind_lower.as_deref(),
            Some(
                "staticdropdown"
                    | "staticnumber"
                    | "staticint"
                    | "staticfloat"
                    | "staticslider"
                    | "staticcheckbox"
                    | "statictoggle"
                    | "staticbool"
                    | "statictext"
                    | "staticoption"
                    | "define"
                    | "macro"
                    | "constant"
            )
        );
        let is_known_dynamic_kind = matches!(
            shader_kind_lower.as_deref(),
            Some("point" | "checkbox" | "dropdown" | "slider" | "angle" | "seed" | "color4")
        );
        let has_dynamic_track = cp.track.animated
            || !cp.track.keyframes.is_empty()
            || cp.track.expression.is_some()
            || !cp.track.channels.is_empty();

        let define_name = custom_define_name.unwrap_or(norm_name);
        let declares_uniform = shader_declares_uniform(&cleaned_shader, &define_name);

        let is_static_define = if declares_uniform {
            false
        } else if is_known_static_kind || explicit_static || explicit_dynamic == Some(false) {
            true
        } else if explicit_dynamic == Some(true) || is_known_dynamic_kind {
            false
        } else if type_obj.is_some() {
            // CM3 `PZ.property.create`: `type` object without `"dynamic": true` -> `PZ.property.static`.
            !has_dynamic_track
        } else {
            // Primitive/bare custom property without a CM3 `type` object: treat as compile-time
            // `#define` when it has no dynamic track, is not declared as a `uniform`, and is
            // referenced as an identifier in the shader source.
            !has_dynamic_track && shader_references_ident(&cleaned_shader, &define_name)
        };

        if is_static_define {
            let val = eval_property_track(&cp.track, env);
            if let Some(dv) = property_value_to_define(&val) {
                opts.defines.insert(define_name, dv);
            }
        }
    }

    if has_time_samples {
        opts.defines
            .insert("ZOIDIUM_TIME_SAMPLES".to_owned(), "1".to_owned());
    }
    if has_feedback {
        opts.defines
            .insert("ZOIDIUM_SHADER_FEEDBACK".to_owned(), "1".to_owned());
    }
    opts
}

pub(crate) fn parse_palette_colors_json(val: &serde_json::Value) -> Vec<[f32; 4]> {
    let arr_opt = val
        .as_array()
        .or_else(|| val.get("colors").and_then(serde_json::Value::as_array));
    let Some(arr) = arr_opt else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len().min(16));
    for item in arr.iter().take(16) {
        if let Some(rgba) = parse_json_rgba(item) {
            out.push(rgba);
        }
    }
    out
}
