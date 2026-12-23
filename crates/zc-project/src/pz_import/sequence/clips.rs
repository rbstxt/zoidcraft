use super::*;

#[allow(clippy::too_many_arguments)]
pub(crate) fn parse_video_clip(
    val: &Value,
    seq_res: [u32; 2],
    fps: u32,
    comp_ids: &BTreeMap<String, Uuid>,
    side_tables: &mut SequenceSideTables,
    plugins: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) -> Option<VideoClip> {
    let obj = val.as_object();
    let raw_start = obj
        .and_then(|o| o.get("start"))
        .and_then(value_as_f64)
        .unwrap_or(0.0);
    let raw_length = obj
        .and_then(|o| o.get("length"))
        .and_then(value_as_f64)
        .unwrap_or(0.0);
    let (start, length) = if raw_start < 0.0 {
        let remaining = raw_length + raw_start;
        if remaining <= 0.0 {
            warnings.push(format!(
                "dropped video clip ending at or before frame 0 (start={raw_start}, length={raw_length})"
            ));
            return None;
        }
        warnings.push(format!(
            "normalized negative video clip start ({raw_start}) to 0.0"
        ));
        (0.0, remaining)
    } else {
        (raw_start, raw_length.max(0.0))
    };
    let link = obj.and_then(|o| o.get("link")).and_then(value_as_u32);
    let props = obj
        .and_then(|o| o.get("properties"))
        .and_then(Value::as_object);

    let name = props
        .and_then(|p| prop_str(p, "name"))
        .or_else(|| {
            obj.and_then(|o| o.get("name"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| "Clip".to_owned());
    let media = props
        .and_then(|p| p.get("media"))
        .or_else(|| obj.and_then(|o| o.get("media")))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let mut time_curve = props.and_then(|p| p.get("time")).map_or_else(
        || build_fallback_time_curve(obj, raw_length, fps),
        |v| parse_property_track(v, PropertyValue::Number(0.0)),
    );
    if raw_start < 0.0 {
        rebase_time_curve_for_clipped_prefix(&mut time_curve, -raw_start, length, fps);
    }
    time_curve.static_behavior = StaticBehavior::Linear;

    let mut layer = obj.and_then(|o| o.get("object")).map_or_else(
        || Layer::new("Layer", LayerKind::Generator, seq_res),
        |layer_val| {
            parse_layer(
                layer_val,
                seq_res,
                media.clone(),
                comp_ids,
                side_tables,
                plugins,
                warnings,
            )
        },
    );
    if raw_start < 0.0 {
        shift_layer(&mut layer, raw_start, side_tables);
    }

    let mut preserved = BTreeMap::new();
    if let Some(p) = props {
        for (k, v) in p {
            if !matches!(
                k.as_str(),
                "name" | "media" | "time" | "zoidiumClockOffset" | "zoidiumClockEnd"
            ) {
                preserved.insert(format!("property.{k}"), v.clone());
            }
        }
    }
    if let Some(o) = obj {
        for (k, v) in o {
            if !matches!(
                k.as_str(),
                "start" | "length" | "link" | "properties" | "object" | CLIP_CUT_KEY
            ) {
                preserved.insert(k.clone(), v.clone());
            }
        }
    }

    let clipped_prefix = if raw_start < 0.0 { -raw_start } else { 0.0 };
    let cut = parse_pz_clip_cut(obj, props, raw_length, clipped_prefix);
    set_clip_cut(&mut preserved, cut);

    Some(VideoClip {
        id: Uuid::new_v4(),
        name,
        start,
        length,
        link,
        media,
        time_curve,
        layer,
        preserved,
    })
}

/// Decodes Zoidium's `zoidiumClockOffset` / `zoidiumClockEnd` clip clock fields (or legacy
/// `zoidcraftCut`) into ZoidCraft's `[head, tail]` cut representation.
pub(crate) fn parse_pz_clip_cut(
    obj: Option<&Map<String, Value>>,
    props: Option<&Map<String, Value>>,
    raw_length: f64,
    clipped_prefix: f64,
) -> [f64; 2] {
    let prop_offset = props
        .and_then(|p| p.get("zoidiumClockOffset"))
        .and_then(value_as_f64);
    let prop_end = props
        .and_then(|p| p.get("zoidiumClockEnd"))
        .and_then(value_as_f64);

    let (base_head, base_tail) = if prop_offset.is_some() || prop_end.is_some() {
        let head = prop_offset.unwrap_or(0.0);
        let tail = prop_end
            .filter(|&end| end > 0.0)
            .map_or(0.0, |end| (end - head - raw_length.max(0.0)).max(0.0));
        (head, tail)
    } else if let Some(cut_arr) = obj.and_then(|o| o.get(CLIP_CUT_KEY)) {
        let at = |i: usize| cut_arr.get(i).and_then(value_as_f64).unwrap_or(0.0);
        (at(0), at(1).max(0.0))
    } else {
        // Fallback for Zoidium audio clips or older files where `zoidiumClockOffset` was saved
        // only on child expression properties / effects / objects.
        let nested_offset = obj
            .and_then(find_nested_zoidium_clock_offset)
            .unwrap_or(0.0);
        (nested_offset, 0.0)
    };

    [base_head + clipped_prefix, base_tail]
}

pub(crate) fn find_nested_zoidium_clock_offset(map: &Map<String, Value>) -> Option<f64> {
    if let Some(v) = map.get("zoidiumClockOffset").and_then(value_as_f64)
        && v.abs() >= 1e-9
    {
        return Some(v);
    }
    for (k, child) in map {
        if k == "zoidiumClockOffset" {
            continue;
        }
        match child {
            Value::Object(m) => {
                if let Some(found) = find_nested_zoidium_clock_offset(m) {
                    return Some(found);
                }
            }
            Value::Array(items) => {
                for item in items {
                    if let Some(m) = item.as_object()
                        && let Some(found) = find_nested_zoidium_clock_offset(m)
                    {
                        return Some(found);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

pub(crate) fn parse_audio_clip(
    val: &Value,
    fps: u32,
    warnings: &mut Vec<String>,
) -> Option<AudioClip> {
    let obj = val.as_object();
    let raw_start = obj
        .and_then(|o| o.get("start"))
        .and_then(value_as_f64)
        .unwrap_or(0.0);
    let raw_length = obj
        .and_then(|o| o.get("length"))
        .and_then(value_as_f64)
        .unwrap_or(0.0);
    let (start, length) = if raw_start < 0.0 {
        let remaining = raw_length + raw_start;
        if remaining <= 0.0 {
            warnings.push(format!(
                "dropped audio clip ending at or before frame 0 (start={raw_start}, length={raw_length})"
            ));
            return None;
        }
        warnings.push(format!(
            "normalized negative audio clip start ({raw_start}) to 0.0"
        ));
        (0.0, remaining)
    } else {
        (raw_start, raw_length.max(0.0))
    };
    let link = obj.and_then(|o| o.get("link")).and_then(value_as_u32);
    let props = obj
        .and_then(|o| o.get("properties"))
        .and_then(Value::as_object);

    let name = props
        .and_then(|p| prop_str(p, "name"))
        .or_else(|| {
            obj.and_then(|o| o.get("name"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .unwrap_or_else(|| "Audio Clip".to_owned());
    let media = props
        .and_then(|p| p.get("media"))
        .or_else(|| obj.and_then(|o| o.get("media")))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let mut time_curve = props.and_then(|p| p.get("time")).map_or_else(
        || build_fallback_time_curve(obj, raw_length, fps),
        |v| parse_property_track(v, PropertyValue::Number(0.0)),
    );
    if raw_start < 0.0 {
        rebase_time_curve_for_clipped_prefix(&mut time_curve, -raw_start, length, fps);
    }
    time_curve.static_behavior = StaticBehavior::Linear;

    let mut audio = AudioClipData::default();
    if let Some(audio_obj) = obj.and_then(|o| o.get("object")).and_then(Value::as_object) {
        if let Some(audio_props) = audio_obj.get("properties").and_then(Value::as_object) {
            if let Some(n) = prop_str(audio_props, "name") {
                audio.name = n;
            }
            if let Some(v) = audio_props.get("volume") {
                audio.volume = parse_property_track(v, PropertyValue::Number(1.0));
            }
            if let Some(p) = audio_props.get("pan") {
                audio.pan = parse_property_track(p, PropertyValue::Number(0.0));
            }
            for (k, v) in audio_props {
                if !matches!(k.as_str(), "name" | "volume" | "pan") {
                    audio.preserved.insert(k.clone(), v.clone());
                }
            }
        }
        // Preserve non-`properties` fields on `audio_clip.object` (P2-4).
        for (k, v) in audio_obj {
            if k != "properties" {
                audio.preserved.insert(format!("object.{k}"), v.clone());
            }
        }
    }
    if raw_start < 0.0 {
        shift_audio_clip_data(&mut audio, raw_start);
    }

    let mut preserved = BTreeMap::new();
    if let Some(p) = props {
        for (k, v) in p {
            if !matches!(
                k.as_str(),
                "name" | "media" | "time" | "zoidiumClockOffset" | "zoidiumClockEnd"
            ) {
                preserved.insert(format!("property.{k}"), v.clone());
            }
        }
    }
    if let Some(o) = obj {
        for (k, v) in o {
            if !matches!(
                k.as_str(),
                "start" | "length" | "link" | "properties" | "object" | CLIP_CUT_KEY
            ) {
                preserved.insert(k.clone(), v.clone());
            }
        }
    }

    let clipped_prefix = if raw_start < 0.0 { -raw_start } else { 0.0 };
    let cut = parse_pz_clip_cut(obj, props, raw_length, clipped_prefix);
    set_clip_cut(&mut preserved, cut);

    Some(AudioClip {
        id: Uuid::new_v4(),
        name,
        start,
        length,
        link,
        media,
        time_curve,
        audio,
        preserved,
    })
}
