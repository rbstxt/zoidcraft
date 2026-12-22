//! Moves the keyframes a project stores outside the session model (layer payloads, masks and
//! other per-layer side tables) together with their clip when it is cut or rate-stretched.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Maps every keyframe in `item` from `frame` to `frame * scale + shift`.
pub(crate) fn retime<T: Serialize + DeserializeOwned>(item: &mut T, (scale, shift): (f64, f64)) {
    let Ok(mut value) = serde_json::to_value(&*item) else {
        return;
    };
    retime_value(&mut value, scale, shift);
    if let Ok(retimed) = serde_json::from_value(value) {
        *item = retimed;
    }
}

/// Typed tracks and plugin payloads both keep their keys in `keyframes: [{ frame, .. }]`.
fn retime_value(value: &mut Value, scale: f64, shift: f64) {
    match value {
        Value::Array(items) => {
            for item in items {
                retime_value(item, scale, shift);
            }
        }
        Value::Object(map) => {
            for (name, child) in map {
                match child {
                    Value::Array(keys) if name == "keyframes" => {
                        for key in keys {
                            retime_key(key, scale, shift);
                        }
                    }
                    _ => retime_value(child, scale, shift),
                }
            }
        }
        _ => {}
    }
}

fn retime_key(key: &mut Value, scale: f64, shift: f64) {
    let Some(key) = key.as_object_mut() else {
        return;
    };
    let Some(frame) = key.get("frame").and_then(Value::as_f64) else {
        return;
    };
    key.insert("frame".to_owned(), json!(frame * scale + shift));
    if (scale - 1.0).abs() < 1e-12 {
        return;
    }
    // Bezier handle X offsets are frames too.
    for name in ["control_points", "controlPoints"] {
        let Some(handles) = key.get_mut(name).and_then(Value::as_array_mut) else {
            continue;
        };
        for handle in handles {
            if let Some(x) = handle.get_mut(0)
                && let Some(frames) = x.as_f64()
            {
                *x = json!(frames * scale);
            }
        }
    }
}
