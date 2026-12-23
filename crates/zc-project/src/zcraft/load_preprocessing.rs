use super::*;

pub(crate) fn preserved_map_mut(
    obj: &mut serde_json::Map<String, serde_json::Value>,
) -> &mut serde_json::Map<String, serde_json::Value> {
    let needs_replacement = obj.get("preserved").is_some_and(|value| !value.is_object());
    if needs_replacement {
        let damaged = obj.remove("preserved").unwrap_or(serde_json::Value::Null);
        let mut replacement = serde_json::Map::new();
        replacement.insert("damaged_preserved".to_owned(), damaged);
        obj.insert(
            "preserved".to_owned(),
            serde_json::Value::Object(replacement),
        );
    }
    if !obj.contains_key("preserved") {
        obj.insert(
            "preserved".to_owned(),
            serde_json::Value::Object(serde_json::Map::new()),
        );
    }
    obj.get_mut("preserved")
        .and_then(serde_json::Value::as_object_mut)
        .expect("preserved object was just inserted")
}

pub(crate) fn preserve_unknown_keys(
    obj: &mut serde_json::Map<String, serde_json::Value>,
    known_keys: &[&str],
) {
    let unknown: Vec<(String, serde_json::Value)> = obj
        .iter()
        .filter(|(key, _)| !known_keys.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if unknown.is_empty() {
        return;
    }
    for (key, _) in &unknown {
        obj.remove(key);
    }
    let preserved = preserved_map_mut(obj);
    for (key, value) in unknown {
        if !preserved.contains_key(&key) {
            preserved.insert(key, value);
        } else {
            preserved.insert(format!("unknown.{key}"), value);
        }
    }
}

pub(crate) fn parse_uuid_value(value: Option<&serde_json::Value>) -> Option<uuid::Uuid> {
    value.and_then(|v| serde_json::from_value::<uuid::Uuid>(v.clone()).ok())
}

pub(crate) fn unavailable_item_name(original: &serde_json::Value, fallback: &str) -> String {
    let base = original
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback);
    if base.starts_with("Unavailable:") {
        base.to_owned()
    } else {
        format!("Unavailable: {base}")
    }
}

pub(crate) fn preserved_original_map(
    original: &serde_json::Value,
) -> BTreeMap<String, serde_json::Value> {
    let mut preserved = BTreeMap::new();
    preserved.insert("damaged_payload".to_owned(), original.clone());
    preserved
}

pub(crate) fn serialized<T: Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or(serde_json::Value::Null)
}

pub(crate) fn damaged_layer_value(original: &serde_json::Value) -> serde_json::Value {
    let plugin_type = original
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .filter(|kind| !kind.is_empty())
        .unwrap_or("damaged")
        .to_owned();
    let mut layer = Layer::new(
        unavailable_item_name(original, "layer"),
        LayerKind::Plugin {
            plugin_type,
            payload: original.clone(),
        },
        [1920, 1080],
    );
    if let Some(id) = parse_uuid_value(original.get("id")) {
        layer.id = id;
    }
    layer.preserved = preserved_original_map(original);
    serialized(&layer)
}

pub(crate) fn damaged_effect_value(original: &serde_json::Value) -> serde_json::Value {
    let effect_id = original
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .filter(|kind| !kind.is_empty())
        .unwrap_or("damaged")
        .to_owned();
    let effect = EffectInstance {
        id: parse_uuid_value(original.get("id")).unwrap_or_else(uuid::Uuid::new_v4),
        name: unavailable_item_name(original, "effect"),
        kind: EffectKind::Plugin {
            plugin_id: "unavailable".to_owned(),
            effect_id,
        },
        enabled: PropertyTrack::option(0),
        params: BTreeMap::new(),
        preserved: preserved_original_map(original),
    };
    serialized(&effect)
}

pub(crate) fn damaged_object_value(original: &serde_json::Value) -> serde_json::Value {
    let original_type = original
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .filter(|kind| !kind.is_empty())
        .map(str::to_owned);
    let mut object = Object3D::new(
        unavailable_item_name(original, "3D object"),
        Object3DKind::Dummy {
            original_type,
            payload: original
                .get("kind")
                .cloned()
                .unwrap_or(serde_json::Value::Null),
        },
    );
    if let Some(id) = parse_uuid_value(original.get("id")) {
        object.id = id;
    }
    object.enabled = PropertyTrack::option(0);
    object.preserved = preserved_original_map(original);
    serialized(&object)
}

pub(crate) fn damaged_material_value(original: &serde_json::Value) -> serde_json::Value {
    let material_type = original
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .filter(|kind| !kind.is_empty())
        .unwrap_or("damaged");
    serde_json::json!({
        "kind": "unknown",
        "material_type": material_type,
        "payload": original,
    })
}

pub(crate) fn damaged_video_clip_value(original: &serde_json::Value) -> serde_json::Value {
    let length = original
        .get("length")
        .and_then(serde_json::Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0);
    let layer_original = original
        .get("layer")
        .cloned()
        .unwrap_or_else(|| original.clone());
    serde_json::json!({
        "id": parse_uuid_value(original.get("id")).unwrap_or_else(uuid::Uuid::new_v4),
        "name": unavailable_item_name(original, "clip"),
        "start": original.get("start").and_then(serde_json::Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0),
        "length": length,
        "link": original.get("link").cloned().unwrap_or(serde_json::Value::Null),
        "media": original.get("media").cloned().unwrap_or(serde_json::Value::Null),
        "time_curve": serialized(&PropertyTrack::linear_time_curve(length, 30)),
        "layer": damaged_layer_value(&layer_original),
        "preserved": preserved_original_map(original),
    })
}

pub(crate) fn damaged_audio_clip_value(original: &serde_json::Value) -> serde_json::Value {
    let length = original
        .get("length")
        .and_then(serde_json::Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0);
    let audio = AudioClipData {
        name: unavailable_item_name(original, "audio"),
        preserved: preserved_original_map(original),
        ..AudioClipData::default()
    };
    serde_json::json!({
        "id": parse_uuid_value(original.get("id")).unwrap_or_else(uuid::Uuid::new_v4),
        "name": unavailable_item_name(original, "audio clip"),
        "start": original.get("start").and_then(serde_json::Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0),
        "length": length,
        "link": original.get("link").cloned().unwrap_or(serde_json::Value::Null),
        "media": original.get("media").cloned().unwrap_or(serde_json::Value::Null),
        "time_curve": serialized(&PropertyTrack::linear_time_curve(length, 30)),
        "audio": serialized(&audio),
        "preserved": preserved_original_map(original),
    })
}

pub(crate) fn damaged_track_value(original: &serde_json::Value, video: bool) -> serde_json::Value {
    if video {
        let track = VideoTrack {
            id: parse_uuid_value(original.get("id")).unwrap_or_else(uuid::Uuid::new_v4),
            name: unavailable_item_name(original, "video track"),
            enabled: false,
            solo: false,
            locked: false,
            is_3d: false,
            clips: Vec::new(),
            preserved: preserved_original_map(original),
        };
        serialized(&track)
    } else {
        let track = AudioTrack {
            id: parse_uuid_value(original.get("id")).unwrap_or_else(uuid::Uuid::new_v4),
            name: unavailable_item_name(original, "audio track"),
            enabled: false,
            muted: true,
            solo: false,
            locked: false,
            clips: Vec::new(),
            preserved: preserved_original_map(original),
        };
        serialized(&track)
    }
}

pub(crate) fn json_array_mut_or_replaced<'a>(
    obj: &'a mut serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Option<&'a mut Vec<serde_json::Value>> {
    let wrong_type = obj.get(key).is_some_and(|value| !value.is_array());
    if wrong_type {
        let damaged = obj.remove(key).unwrap_or(serde_json::Value::Null);
        preserved_map_mut(obj).insert(format!("damaged_{key}"), damaged);
        obj.insert(key.to_owned(), serde_json::Value::Array(Vec::new()));
    }
    obj.get_mut(key).and_then(serde_json::Value::as_array_mut)
}

pub(crate) fn preprocess_sequence_value(sequence: &mut serde_json::Value) {
    let Some(obj) = sequence.as_object_mut() else {
        return;
    };
    preserve_unknown_keys(
        obj,
        &[
            "id",
            "name",
            "resolution",
            "fps",
            "length_frames",
            "background_color",
            "motion_blur",
            "markers",
            "controls",
            "video_tracks",
            "audio_tracks",
            "clip_links",
            "exact_fps",
            "layer_masks",
            "precomp_offsets",
            "camera_layer_objects",
            "scene_backdrops",
            "layer_3d_props",
            "track_layer_input_ids",
            "bypassed_effects",
            "preserved",
        ],
    );
    if let Some(tracks) = json_array_mut_or_replaced(obj, "video_tracks") {
        for track in tracks {
            preprocess_track_value(track, true);
            if serde_json::from_value::<VideoTrack>(track.clone()).is_err() {
                *track = damaged_track_value(track, true);
            }
        }
    }
    if let Some(tracks) = json_array_mut_or_replaced(obj, "audio_tracks") {
        for track in tracks {
            preprocess_track_value(track, false);
            if serde_json::from_value::<AudioTrack>(track.clone()).is_err() {
                *track = damaged_track_value(track, false);
            }
        }
    }
    if let Some(objects) = obj
        .get_mut("camera_layer_objects")
        .and_then(serde_json::Value::as_object_mut)
    {
        for object_list in objects.values_mut() {
            if let Some(items) = object_list.as_array_mut() {
                for object in items {
                    preprocess_object_or_placeholder(object);
                }
            }
        }
    }
}

pub(crate) fn preprocess_track_value(track: &mut serde_json::Value, video: bool) {
    let Some(obj) = track.as_object_mut() else {
        return;
    };
    if video {
        preserve_unknown_keys(
            obj,
            &[
                "id",
                "name",
                "enabled",
                "solo",
                "locked",
                "is_3d",
                "clips",
                "preserved",
            ],
        );
    } else {
        preserve_unknown_keys(
            obj,
            &[
                "id",
                "name",
                "enabled",
                "muted",
                "solo",
                "locked",
                "clips",
                "preserved",
            ],
        );
    }
    if let Some(clips) = json_array_mut_or_replaced(obj, "clips") {
        for clip in clips {
            preprocess_clip_value(clip, video);
            let valid = if video {
                serde_json::from_value::<VideoClip>(clip.clone()).is_ok()
            } else {
                serde_json::from_value::<AudioClip>(clip.clone()).is_ok()
            };
            if !valid {
                *clip = if video {
                    damaged_video_clip_value(clip)
                } else {
                    damaged_audio_clip_value(clip)
                };
            }
        }
    }
}

pub(crate) fn preprocess_clip_value(clip: &mut serde_json::Value, video: bool) {
    let Some(obj) = clip.as_object_mut() else {
        return;
    };
    preserve_unknown_keys(
        obj,
        &[
            "id",
            "name",
            "start",
            "length",
            "link",
            "media",
            "time_curve",
            if video { "layer" } else { "audio" },
            "effects",
            "preserved",
        ],
    );
    // Audio clips carry their plugin effect chain directly on the clip; the chain uses the
    // same `EffectInstance` model (and the same damaged-on-load policy) as layer effects.
    if let Some(effects) = obj
        .get_mut("effects")
        .and_then(serde_json::Value::as_array_mut)
    {
        for effect in effects {
            preprocess_effect_or_placeholder(effect);
        }
    }
    if video {
        if let Some(layer) = obj.get_mut("layer") {
            preprocess_layer_or_placeholder(layer);
        }
    } else if let Some(audio) = obj.get_mut("audio")
        && serde_json::from_value::<AudioClipData>(audio.clone()).is_err()
    {
        let original = audio.clone();
        let repaired = AudioClipData {
            name: unavailable_item_name(&original, "audio"),
            preserved: preserved_original_map(&original),
            ..AudioClipData::default()
        };
        *audio = serialized(&repaired);
    }
}

pub(crate) fn preprocess_layer_value(layer: &mut serde_json::Value) {
    let Some(obj) = layer.as_object_mut() else {
        return;
    };
    preserve_unknown_keys(
        obj,
        &[
            "id",
            "name",
            "kind",
            "resolution",
            "position",
            "scale",
            "rotation",
            "anchor",
            "opacity",
            "blending",
            "effects",
            "preserved",
        ],
    );
    if let Some(effects) = json_array_mut_or_replaced(obj, "effects") {
        for effect in effects {
            preprocess_effect_or_placeholder(effect);
        }
    }

    let layer_type = obj
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    const KNOWN_LAYER_TYPES: &[&str] = &[
        "video",
        "adjustment",
        "composite",
        "image",
        "scene3_d",
        "scene3d",
        "scene_3d",
        "generator",
        "shape2_d",
        "shape2d",
        "shape_2d",
        "text2_d",
        "text2d",
        "text_2d",
        "preset_shape2_d",
        "preset_shape2d",
        "preset_shape_2d",
        "camera_layer",
        "precomp_ref",
        "plugin",
    ];
    if !layer_type.is_empty()
        && !KNOWN_LAYER_TYPES.contains(&layer_type.as_str())
        && let Some(kind) = obj
            .get_mut("kind")
            .and_then(serde_json::Value::as_object_mut)
    {
        let original = serde_json::Value::Object(kind.clone());
        kind.clear();
        kind.insert(
            "type".to_owned(),
            serde_json::Value::String("plugin".to_owned()),
        );
        kind.insert(
            "plugin_type".to_owned(),
            serde_json::Value::String(layer_type.clone()),
        );
        kind.insert("payload".to_owned(), original);
    }

    if let Some(kind) = obj.get_mut("kind") {
        match layer_type.as_str() {
            "composite" => {
                if let Some(children) = kind
                    .get_mut("layers")
                    .and_then(serde_json::Value::as_array_mut)
                {
                    for child in children {
                        preprocess_layer_or_placeholder(child);
                    }
                }
            }
            "scene3_d" | "scene3d" | "scene_3d" => {
                if let Some(objects) = kind
                    .get_mut("objects")
                    .and_then(serde_json::Value::as_array_mut)
                {
                    for object in objects {
                        preprocess_object_or_placeholder(object);
                    }
                }
            }
            "camera_layer" => {
                if let Some(camera) = kind.get_mut("camera") {
                    preprocess_nested_value_objects(camera);
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn preprocess_effect_value(effect: &mut serde_json::Value) {
    let Some(obj) = effect.as_object_mut() else {
        return;
    };
    preserve_unknown_keys(
        obj,
        &["id", "name", "kind", "enabled", "params", "preserved"],
    );
    let effect_type = obj
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    let replacement_kind = if !effect_type.is_empty()
        && !matches!(
            effect_type.as_str(),
            "standard" | "custom_shader" | "effect_group" | "plugin"
        ) {
        let original = obj.get("kind").cloned().unwrap_or(serde_json::Value::Null);
        preserved_map_mut(obj).insert("kind_payload".to_owned(), original);
        Some(serde_json::json!({
            "type": "plugin",
            "plugin_id": "unknown",
            "effect_id": effect_type,
        }))
    } else {
        None
    };
    if let Some(replacement) = replacement_kind
        && let Some(kind) = obj.get_mut("kind")
    {
        *kind = replacement;
    }
    if let Some(children) = obj
        .get_mut("kind")
        .and_then(|kind| kind.get_mut("children"))
        .and_then(serde_json::Value::as_array_mut)
    {
        for child in children {
            preprocess_effect_or_placeholder(child);
        }
    }
}

pub(crate) fn preprocess_object_value(object: &mut serde_json::Value) {
    let Some(obj) = object.as_object_mut() else {
        return;
    };
    preserve_unknown_keys(
        obj,
        &[
            "id",
            "name",
            "enabled",
            "position",
            "rotation",
            "scale",
            "euler_order",
            "kind",
            "material",
            "material_slots",
            "constraints",
            "zoidium_uv_mode",
            "zoidium_shadow_mode",
            "preserved",
        ],
    );
    if let Some(material) = obj.get_mut("material") {
        preprocess_material_value(material);
    }
    if let Some(slots) = obj
        .get_mut("material_slots")
        .and_then(serde_json::Value::as_object_mut)
    {
        for material in slots.values_mut() {
            preprocess_material_value(material);
        }
    }

    let object_type = obj
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    const KNOWN_OBJECT_TYPES: &[&str] = &[
        "group",
        "text3_d",
        "text3d",
        "text_3d",
        "shape3_d",
        "shape3d",
        "shape_3d",
        "light",
        "camera",
        "particles",
        "model",
        "dummy",
    ];
    if !object_type.is_empty()
        && !KNOWN_OBJECT_TYPES.contains(&object_type.as_str())
        && let Some(kind) = obj
            .get_mut("kind")
            .and_then(serde_json::Value::as_object_mut)
    {
        let original = serde_json::Value::Object(kind.clone());
        kind.clear();
        kind.insert(
            "type".to_owned(),
            serde_json::Value::String("dummy".to_owned()),
        );
        kind.insert(
            "original_type".to_owned(),
            serde_json::Value::String(object_type.clone()),
        );
        kind.insert("payload".to_owned(), original);
    }
    if object_type == "group"
        && let Some(children) = obj
            .get_mut("kind")
            .and_then(|kind| kind.get_mut("children"))
            .and_then(serde_json::Value::as_array_mut)
    {
        for child in children {
            preprocess_object_or_placeholder(child);
        }
    }
}

pub(crate) fn preprocess_material_value(material: &mut serde_json::Value) {
    if !material.is_object() {
        *material = damaged_material_value(material);
        return;
    }
    {
        let obj = material
            .as_object_mut()
            .expect("object checked before material preprocessing");
        let material_kind = obj
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned();
        if !material_kind.is_empty()
            && !matches!(
                material_kind.as_str(),
                "single_color"
                    | "texture"
                    | "video"
                    | "custom_pbr"
                    | "custom_shader"
                    | "pbr_plus"
                    | "matcap"
                    | "image_plus"
                    | "node_material"
                    | "unknown"
            )
        {
            let original = serde_json::Value::Object(obj.clone());
            obj.clear();
            obj.insert(
                "kind".to_owned(),
                serde_json::Value::String("unknown".to_owned()),
            );
            obj.insert(
                "material_type".to_owned(),
                serde_json::Value::String(material_kind),
            );
            obj.insert("payload".to_owned(), original);
        }
    }
    if serde_json::from_value::<MaterialSpec>(material.clone()).is_err() {
        *material = damaged_material_value(material);
    }
}

pub(crate) fn preprocess_layer_or_placeholder(layer: &mut serde_json::Value) {
    preprocess_layer_value(layer);
    if serde_json::from_value::<Layer>(layer.clone()).is_err() {
        *layer = damaged_layer_value(layer);
    }
}

pub(crate) fn preprocess_effect_or_placeholder(effect: &mut serde_json::Value) {
    preprocess_effect_value(effect);
    if serde_json::from_value::<EffectInstance>(effect.clone()).is_err() {
        *effect = damaged_effect_value(effect);
    }
}

pub(crate) fn preprocess_object_or_placeholder(object: &mut serde_json::Value) {
    preprocess_object_value(object);
    if serde_json::from_value::<Object3D>(object.clone()).is_err() {
        *object = damaged_object_value(object);
    }
}

pub(crate) fn preprocess_nested_value_objects(value: &mut serde_json::Value) {
    let is_object3d = value.as_object().is_some_and(|obj| {
        obj.contains_key("kind") && obj.contains_key("position") && obj.contains_key("scale")
    });
    if is_object3d {
        preprocess_object_value(value);
        return;
    }
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                preprocess_nested_value_objects(item);
            }
        }
        serde_json::Value::Object(obj) => {
            for child in obj.values_mut() {
                preprocess_nested_value_objects(child);
            }
        }
        _ => {}
    }
}

pub(crate) fn prepare_project_document_for_load(
    bytes: &[u8],
) -> Result<serde_json::Value, ProjectError> {
    let mut document: serde_json::Value = serde_json::from_slice(bytes)?;
    let Some(obj) = document.as_object_mut() else {
        return Err(ProjectError::UnsupportedFormat(
            "project.json must contain a JSON object".to_owned(),
        ));
    };
    preserve_unknown_keys(
        obj,
        &[
            "version",
            "name",
            "assets",
            "media",
            "sequence",
            "compositions",
            "composition_ids",
            "plugin_requirements",
            "plugin_versions",
            "imported_from_pz_version",
            "preserved",
        ],
    );
    if let Some(assets) = obj
        .get_mut("assets")
        .and_then(serde_json::Value::as_object_mut)
    {
        for asset in assets.values_mut() {
            if let Some(asset_obj) = asset.as_object_mut() {
                preserve_unknown_keys(
                    asset_obj,
                    &[
                        "id",
                        "kind",
                        "source",
                        "filename",
                        "url",
                        "external",
                        "missing",
                        "sha256",
                        "size",
                        "preserved",
                    ],
                );
            }
        }
    }
    if let Some(media) = obj
        .get_mut("media")
        .and_then(serde_json::Value::as_array_mut)
    {
        for item in media {
            if let Some(item_obj) = item.as_object_mut() {
                preserve_unknown_keys(item_obj, &["id", "name", "asset_id", "kind", "preserved"]);
            }
        }
    }
    if let Some(sequence) = obj.get_mut("sequence") {
        preprocess_sequence_value(sequence);
    }
    if let Some(compositions) = obj
        .get_mut("compositions")
        .and_then(serde_json::Value::as_object_mut)
    {
        for sequence in compositions.values_mut() {
            preprocess_sequence_value(sequence);
        }
    }
    Ok(document)
}

pub(crate) fn sanitize_layer(layer: &mut Layer) {
    layer.resolution[0] = layer.resolution[0].max(1);
    layer.resolution[1] = layer.resolution[1].max(1);
    if let LayerKind::Composite { layers } = &mut layer.kind {
        for child in layers {
            sanitize_layer(child);
        }
    }
}

pub(crate) fn sanitize_sequence(seq: &mut Sequence) {
    seq.fps = seq.fps.clamp(1, 240);
    seq.resolution[0] = seq.resolution[0].max(1);
    seq.resolution[1] = seq.resolution[1].max(1);
    if !seq.length_frames.is_finite() || seq.length_frames < 1.0 {
        seq.length_frames = 1.0;
    }
    for track in &mut seq.video_tracks {
        for clip in &mut track.clips {
            sanitize_layer(&mut clip.layer);
        }
    }
}

pub(crate) fn map_limit_err(
    err: ProjectError,
    exceeded: &AtomicBool,
    raw_exceeded: &AtomicBool,
    max_uncompressed: u64,
) -> ProjectError {
    if exceeded.load(Ordering::SeqCst) || raw_exceeded.load(Ordering::SeqCst) {
        ProjectError::ArchiveTooLarge {
            limit_bytes: max_uncompressed,
        }
    } else {
        err
    }
}
