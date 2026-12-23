use super::*;

pub(crate) fn parse_shapes2d(val: Option<&Value>) -> Vec<Shape2DNode> {
    let Some(arr) = val.and_then(Value::as_array) else {
        return Vec::new();
    };
    arr.iter().map(parse_shape2d_node).collect()
}

pub(crate) fn parse_shape2d_node(val: &Value) -> Shape2DNode {
    let Some(obj) = val.as_object() else {
        return Shape2DNode {
            id: Uuid::new_v4(),
            name: "Shape".to_owned(),
            kind: Shape2DKind::Group {
                children: Vec::new(),
            },
            position: PropertyTrack::vec2([0.0, 0.0]),
            rotation: PropertyTrack::number(0.0),
            scale: PropertyTrack::vec2([1.0, 1.0]),
            operations: Vec::new(),
            preserved: BTreeMap::new(),
        };
    };

    let props = obj.get("properties").and_then(Value::as_object);
    let shape_type = obj.get("type").and_then(value_as_u32).unwrap_or(0);
    let kind = if shape_type == 1 {
        let raw_path = obj.get("path").cloned().unwrap_or(Value::Null);
        let path = if raw_path.is_null() {
            // CM3 Shape2D `type: 1` rectangle node with `size: [w, h]` or `width`/`height`
            // (without explicit SVG/path commands): synthesize closed rectangle path.
            let rect_size = props
                .and_then(|p| prop_vec2(p, "size"))
                .or_else(|| obj.get("size").and_then(value_as_f64_array::<2>))
                .or_else(|| {
                    let w = props
                        .and_then(|p| prop_f64(p, "width"))
                        .or_else(|| obj.get("width").and_then(value_as_f64))?;
                    let h = props
                        .and_then(|p| prop_f64(p, "height"))
                        .or_else(|| obj.get("height").and_then(value_as_f64))
                        .unwrap_or(w);
                    Some([w, h])
                });
            if let Some([w, h]) = rect_size {
                let hw = (w.abs() * 0.5).max(0.5);
                let hh = (h.abs() * 0.5).max(0.5);
                serde_json::json!({
                    "commands": [
                        { "type": "M", "x": -hw, "y": -hh },
                        { "type": "L", "x": hw, "y": -hh },
                        { "type": "L", "x": hw, "y": hh },
                        { "type": "L", "x": -hw, "y": hh },
                        { "type": "Z" }
                    ]
                })
            } else {
                raw_path
            }
        } else {
            raw_path
        };
        Shape2DKind::Path { path }
    } else {
        Shape2DKind::Group {
            children: parse_shapes2d(obj.get("objects")),
        }
    };

    let name = props
        .and_then(|p| prop_str(p, "name"))
        .unwrap_or_else(|| if shape_type == 1 { "Path" } else { "Group" }.to_owned());
    let position = props.and_then(|p| p.get("position")).map_or_else(
        || PropertyTrack::vec2([0.0, 0.0]),
        |v| parse_property_track(v, PropertyValue::Vec2([0.0, 0.0])),
    );
    let rotation = props.and_then(|p| p.get("rotation")).map_or_else(
        || PropertyTrack::number(0.0),
        |v| parse_property_track(v, PropertyValue::Number(0.0)),
    );
    let scale = props.and_then(|p| p.get("scale")).map_or_else(
        || PropertyTrack::vec2([1.0, 1.0]),
        |v| parse_property_track(v, PropertyValue::Vec2([1.0, 1.0])),
    );

    let mut operations = Vec::new();
    if let Some(ops) = obj.get("operations").and_then(Value::as_array) {
        for op in ops {
            if let Some(parsed) = parse_draw_op(op) {
                operations.push(parsed);
            }
        }
    }
    if operations.is_empty()
        && let Some(color_val) = props
            .and_then(|p| {
                p.get("color")
                    .or_else(|| p.get("fill"))
                    .or_else(|| p.get("fillColor"))
            })
            .or_else(|| obj.get("color"))
    {
        operations.push(DrawOp::Fill {
            color: parse_property_track(color_val, PropertyValue::Color([1.0, 1.0, 1.0])),
        });
    }

    let mut preserved = BTreeMap::new();
    if let Some(p) = props {
        for (k, v) in p {
            if !matches!(k.as_str(), "name" | "position" | "rotation" | "scale") {
                preserved.insert(format!("property.{k}"), v.clone());
            }
        }
    }
    for (k, v) in obj {
        if !matches!(
            k.as_str(),
            "type" | "properties" | "objects" | "path" | "operations"
        ) {
            preserved.insert(k.clone(), v.clone());
        }
    }

    Shape2DNode {
        id: Uuid::new_v4(),
        name,
        kind,
        position,
        rotation,
        scale,
        operations,
        preserved,
    }
}

/// Parses `draw.fill` (`0`) and `draw.stroke` (`1`).
/// Strictly maps color channels by array index `[0]=R, [1]=G, [2]=B` (ignoring CM3's swapped UI labels).
pub(crate) fn parse_draw_op(val: &Value) -> Option<DrawOp> {
    let obj = val.as_object()?;
    let op_type = obj.get("type").and_then(value_as_u32)?;
    let props = obj.get("properties").and_then(Value::as_object);

    match op_type {
        0 => {
            let color = props.and_then(|p| p.get("color")).map_or_else(
                || PropertyTrack::color([1.0, 1.0, 1.0]),
                |v| parse_property_track(v, PropertyValue::Color([1.0, 1.0, 1.0])),
            );
            Some(DrawOp::Fill { color })
        }
        1 => {
            let color = props.and_then(|p| p.get("color")).map_or_else(
                || PropertyTrack::color([0.0, 0.0, 0.0]),
                |v| parse_property_track(v, PropertyValue::Color([0.0, 0.0, 0.0])),
            );
            let size = props.and_then(|p| p.get("size")).map_or_else(
                || PropertyTrack::number(1.0),
                |v| parse_property_track(v, PropertyValue::Number(1.0)),
            );
            let opacity = props.and_then(|p| p.get("opacity")).map_or_else(
                || PropertyTrack::number(1.0),
                |v| parse_property_track(v, PropertyValue::Number(1.0)),
            );
            Some(DrawOp::Stroke {
                color,
                size,
                opacity,
            })
        }
        _ => None,
    }
}
