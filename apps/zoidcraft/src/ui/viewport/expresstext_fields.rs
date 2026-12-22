//! Wire outlines of the ExpressText+ fields that act on the selection, placed where the renderer
//! measures them.

use zc_expr::expresstext::EffectorKind;

use super::*;

const PREFIX: &str = "zoidium:expresstext-plus/";
const CONTAINER: &str = "zoidium:expresstext-plus/expresstext";

fn effector_kind(obj: &SessionObject3D) -> Option<EffectorKind> {
    obj.kind
        .starts_with(PREFIX)
        .then(|| EffectorKind::from_name(&obj.kind))
        .flatten()
}

fn is_text(obj: &SessionObject3D) -> bool {
    matches!(obj.kind.as_str(), "text" | "text_3d" | "text3d")
}

/// Is `id` somewhere above `obj`?
fn is_under(
    objects: &[SessionObject3D],
    index: &HashMap<&str, usize>,
    obj: &SessionObject3D,
    id: &str,
) -> bool {
    let mut parent = obj.parent_id.as_deref();
    for _ in 0..32 {
        let Some(p) = parent else { break };
        if p == id {
            return true;
        }
        parent = index.get(p).and_then(|&i| objects[i].parent_id.as_deref());
    }
    false
}

/// Space the letters of a text are measured in: its position and rotation, without its scale.
fn text_space(
    objects: &[SessionObject3D],
    index: &HashMap<&str, usize>,
    text: &SessionObject3D,
    local_frame: f64,
) -> Mat4 {
    let world = compute_object_3d_world_matrix_indexed(objects, index, &text.id, local_frame);
    let scale = text
        .properties
        .get("scale")
        .map_or(Vec3::ONE, |p| eval_prop_vec3(p, local_frame, Vec3::ONE));
    if scale.abs().min_element() > 1e-6 {
        world * Mat4::from_scale(scale.recip())
    } else {
        world
    }
}

pub(super) fn paint_expresstext_fields(
    painter: &egui::Painter,
    cam: &ResolvedCamera3D,
    canvas_rect: Rect,
    selected: &[String],
    objects: &[SessionObject3D],
    local_frame: f64,
) {
    if selected.is_empty() || !objects.iter().any(|o| effector_kind(o).is_some()) {
        return;
    }
    let index = build_object_3d_index(objects);
    let is_selected = |o: &SessionObject3D| selected.contains(&o.id);
    let stroke = Stroke::new(1.4, COLOR_WIRE_FIELD_AMBER);

    for effector in objects {
        let Some(kind) = effector_kind(effector) else {
            continue;
        };
        let prop = |suffix: &str| {
            effector
                .properties
                .get(&format!("{}Field{suffix}", kind.as_str()))
        };
        let shape = prop("").map_or(0, |p| eval_prop_scalar(p, local_frame, 0.0).round() as i32);
        if shape <= 0 {
            continue;
        }

        // Effectors holding texts act on those; the others act on every text of their container.
        let mut texts: Vec<&SessionObject3D> = objects
            .iter()
            .filter(|o| is_text(o) && is_under(objects, &index, o, &effector.id))
            .collect();
        let container = effector
            .parent_id
            .as_deref()
            .and_then(|p| index.get(p))
            .map(|&i| &objects[i])
            .filter(|p| texts.is_empty() && p.kind == CONTAINER);
        if let Some(container) = container {
            texts = objects
                .iter()
                .filter(|o| is_text(o) && is_under(objects, &index, o, &container.id))
                .collect();
        }

        let whole = is_selected(effector) || container.is_some_and(is_selected);
        if !whole && !texts.iter().any(|t| is_selected(t)) {
            continue;
        }

        let across = texts.len() >= 2
            && container
                .and_then(|c| c.properties.get("lettersMode"))
                .is_some_and(|p| eval_prop_scalar(p, local_frame, 0.0) >= 0.5);
        let world = |o: &SessionObject3D| {
            compute_object_3d_world_matrix_indexed(objects, &index, &o.id, local_frame)
        };
        let spaces: Vec<Mat4> = match container {
            Some(container) if across => vec![world(container)],
            _ if texts.is_empty() => vec![world(container.unwrap_or(effector))],
            _ => texts
                .iter()
                .filter(|t| whole || is_selected(t))
                .map(|t| text_space(objects, &index, t, local_frame))
                .collect(),
        };

        let position =
            prop("Position").map_or(Vec3::ZERO, |p| eval_prop_vec3(p, local_frame, Vec3::ZERO));
        let size = prop("Scale").map_or(Vec3::splat(100.0), |p| {
            eval_prop_vec3(p, local_frame, Vec3::splat(100.0))
        });
        let half = size.abs() * 0.5;
        for space in spaces {
            let field = space * Mat4::from_translation(position);
            // 3 is a sphere (an ellipsoid when the sizes differ); 1 and 2 fill a box.
            if shape == 3 {
                let center = field.w_axis.truncate();
                let x = field.transform_vector3(Vec3::X * half.x);
                let y = field.transform_vector3(Vec3::Y * half.y);
                let z = field.transform_vector3(Vec3::Z * half.z);
                for (u, v) in [(x, y), (x, z), (y, z)] {
                    draw_3d_circle(painter, cam, canvas_rect, center, u, v, 1.0, 32, stroke);
                }
            } else {
                draw_3d_box_wireframe(painter, cam, canvas_rect, field, half, stroke);
            }
        }
    }
}
