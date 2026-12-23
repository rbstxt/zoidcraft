use super::*;

pub(crate) fn is_layer_input_token_prefix(s: &str) -> bool {
    let t = s.trim();
    t.starts_with("track:id:")
        || t.starts_with("track:[")
        || t.starts_with("layer:id:")
        || t.starts_with("layer:")
        || t.starts_with("clip:id:")
        || t.starts_with("clip:")
}

pub(crate) fn is_layer_input_kind_str(kind: &str) -> bool {
    matches!(
        kind.trim().to_ascii_lowercase().as_str(),
        "layer-input"
            | "layerinput"
            | "layer_input"
            | "layersource"
            | "layer_source"
            | "layer-source"
            | "sourcelayer"
            | "source_layer"
            | "source-layer"
            | "inputlayer"
            | "input_layer"
            | "input-layer"
            | "layer"
    )
}

pub(crate) fn is_custom_shader_layer_input_prop(
    cp: &CustomProperty,
    cleaned_shader: Option<&str>,
    norm_name: &str,
) -> bool {
    let type_obj = cp.metadata.get("type").filter(|v| v.is_object());
    for key in [
        "_zoidiumShaderLayerSource",
        "_zoidiumLayerSource",
        "isLayerInput",
        "is_layer_input",
    ] {
        if type_obj
            .and_then(|t| t.get(key))
            .and_then(json_as_bool)
            .or_else(|| cp.metadata.get(key).and_then(json_as_bool))
            == Some(true)
        {
            return true;
        }
    }
    for key in [
        "layerInput",
        "layer_input",
        "sourceLayer",
        "source_layer",
        "inputLayer",
        "input_layer",
    ] {
        for candidate in [type_obj.and_then(|t| t.get(key)), cp.metadata.get(key)]
            .into_iter()
            .flatten()
        {
            if json_as_bool(candidate) == Some(true)
                || candidate.as_str().is_some_and(|s| !s.trim().is_empty())
            {
                return true;
            }
        }
    }
    for stage_key in [
        "_zoidiumLayerInputMode",
        "zoidiumLayerStage",
        "layerInputMode",
        "layerStage",
    ] {
        if type_obj.and_then(|t| t.get(stage_key)).is_some() || cp.metadata.contains_key(stage_key)
        {
            return true;
        }
    }
    let kind_opt = type_obj
        .and_then(|t| {
            t.get("zoidiumShader")
                .and_then(|s| s.get("kind"))
                .or_else(|| t.get("kind"))
        })
        .or_else(|| cp.metadata.get("kind"))
        .and_then(serde_json::Value::as_str);
    if kind_opt.is_some_and(is_layer_input_kind_str) {
        return true;
    }
    if let Some(s) = cp.track.value.as_str()
        && is_layer_input_token_prefix(s)
    {
        return true;
    }
    if let PropertyValue::Asset(Some(s)) = &cp.track.value
        && is_layer_input_token_prefix(s)
    {
        return true;
    }
    if let PropertyValue::Json(v) = &cp.track.value
        && let Some(obj) = v.as_object()
        && (obj.contains_key("sourceLayer")
            || obj.contains_key("inputLayer")
            || obj.contains_key("layerInput")
            || obj
                .get("source")
                .or_else(|| obj.get("track"))
                .and_then(serde_json::Value::as_str)
                .is_some_and(is_layer_input_token_prefix))
    {
        return true;
    }
    if let Some(src) = cleaned_shader
        && shader_declares_sampler2d(src, norm_name)
    {
        return true;
    }
    false
}

pub(crate) fn extract_layer_input_ref<'a>(
    cp: &'a CustomProperty,
    val: &'a PropertyValue,
) -> Option<&'a str> {
    match val {
        PropertyValue::Text(s) | PropertyValue::List(s) | PropertyValue::Shader(s) => {
            let t = s.trim();
            (!t.is_empty()).then_some(t)
        }
        PropertyValue::Asset(Some(s)) => {
            let t = s.trim();
            (!t.is_empty()).then_some(t)
        }
        PropertyValue::Json(v) => {
            let obj = v.as_object()?;
            for key in [
                "source",
                "track",
                "layer",
                "layerId",
                "layer_id",
                "sourceLayer",
                "source_layer",
                "inputLayer",
                "input_layer",
                "layerInput",
                "layer_input",
                "value",
            ] {
                if let Some(s) = obj.get(key).and_then(serde_json::Value::as_str) {
                    let t = s.trim();
                    if !t.is_empty() {
                        return Some(t);
                    }
                }
            }
            None
        }
        _ => None,
    }
    .or_else(|| {
        let type_obj = cp.metadata.get("type").filter(|v| v.is_object());
        for key in [
            "sourceLayer",
            "source_layer",
            "inputLayer",
            "input_layer",
            "layerInput",
            "layer_input",
        ] {
            for candidate in [type_obj.and_then(|t| t.get(key)), cp.metadata.get(key)]
                .into_iter()
                .flatten()
            {
                if let Some(s) = candidate.as_str() {
                    let t = s.trim();
                    if !t.is_empty() {
                        return Some(t);
                    }
                }
            }
        }
        None
    })
}

pub(crate) fn extract_layer_input_stage<'a>(
    cp: &'a CustomProperty,
    val: Option<&'a PropertyValue>,
) -> &'a str {
    if let Some(PropertyValue::Json(v)) = val
        && let Some(obj) = v.as_object()
    {
        for key in [
            "_zoidiumLayerInputMode",
            "zoidiumLayerStage",
            "layerInputMode",
            "layerStage",
            "sourceMode",
            "mode",
            "stage",
        ] {
            if let Some(s) = obj.get(key).and_then(serde_json::Value::as_str) {
                let t = s.trim();
                if !t.is_empty() {
                    return t;
                }
            }
        }
    }
    let type_obj = cp.metadata.get("type").filter(|v| v.is_object());
    let shader_obj = type_obj.and_then(|t| t.get("zoidiumShader"));
    for key in [
        "_zoidiumLayerInputMode",
        "zoidiumLayerStage",
        "layerInputMode",
        "layerStage",
        "sourceMode",
        "stage",
        "mode",
    ] {
        for candidate in [
            type_obj.and_then(|t| t.get(key)),
            shader_obj.and_then(|s| s.get(key)),
            cp.metadata.get(key),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(s) = candidate.as_str() {
                let t = s.trim();
                if !t.is_empty() {
                    return t;
                }
            }
        }
    }
    "effects-masks"
}

/// Returns `true` if `ident` appears as a whole GLSL identifier in comment-stripped source.
pub(crate) fn shader_references_ident(cleaned_shader: &str, ident: &str) -> bool {
    if ident.is_empty() {
        return false;
    }
    let bytes = cleaned_shader.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        let b = bytes[i];
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if &cleaned_shader[start..i] == ident {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

/// Sanitizes a Dropdown / StaticDropdown item label to a valid GLSL identifier suffix
/// matching Zoidium `plugins/shader-plus/kinds.js:90-93`.
pub(crate) fn sanitize_dropdown_item_ident(label: &str) -> String {
    let mut out = String::new();
    let mut prev_underscore = false;
    for ch in label.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_underscore = false;
        } else if !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }
    if out.is_empty() {
        "_".to_owned()
    } else if out.as_bytes()[0].is_ascii_digit() {
        format!("_{out}")
    } else {
        out
    }
}

pub(crate) fn json_as_bool(v: &serde_json::Value) -> Option<bool> {
    v.as_bool()
        .or_else(|| v.as_i64().map(|n| n != 0))
        .or_else(|| v.as_f64().filter(|n| n.is_finite()).map(|n| n != 0.0))
}
