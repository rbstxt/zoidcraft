//! Inspector of ExpressText+ objects. Effector rows come from the evaluator's parameter table;
//! the container lists its effectors in the order they apply.

use zc_expr::expresstext::{
    EffectorKind, EtInput, EtParam, LETTERS_MODE_KEY, ROTATION_ORDER_KEY, ROTATION_ORDERS,
};

use super::property_rows::{
    eval_prop_value, lookup_session_prop_ref, panel_property_row, show_session_number_prop,
    show_session_option_prop_ex, show_session_text_prop, show_session_vec3_prop,
};
use super::*;

const PLUGIN_PREFIX: &str = "zoidium:expresstext-plus/";
/// Range of rows with no natural limit.
const ANY: f64 = 1.0e6;

/// An effector row being dragged to a new place in the list.
struct EffectorDrag(String);

/// Is `key` a property this inspector (or an older version of it) owns?
pub(super) fn is_expresstext_property(key: &str) -> bool {
    matches!(
        key,
        LETTERS_MODE_KEY
            | ROTATION_ORDER_KEY
            | "lettersVersion"
            | "voronoiDistance"
            // Written by earlier versions and never read.
            | "delayFrames"
            | "splineAmplitude"
            | "randomPosition"
            | "randomRotation"
            | "repeaterCount"
    ) || EffectorKind::ALL
        .iter()
        .any(|kind| kind.params().any(|p| p.key == key))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show_expresstext_props(
    ui: &mut Ui,
    session: &mut Session,
    obj: &SessionObject3D,
    local_frame: f64,
    clip_start: f64,
    viewport_rect: Rect,
    state: &mut PanelsState,
    theme: &Cm3Theme,
    actions: &mut Vec<PanelAction>,
) {
    // The container's tail ("expresstext") is not an effector name.
    let Some(kind) = EffectorKind::from_name(&obj.kind) else {
        show_container(ui, session, obj, local_frame, viewport_rect, state, theme);
        return;
    };
    for param in kind.params() {
        // Field placement only matters once a field shape is chosen.
        let field = param
            .key
            .strip_suffix("Position")
            .or_else(|| param.key.strip_suffix("Scale"))
            .filter(|field| field.ends_with("Field"));
        if field.is_some_and(|key| {
            eval_prop_value(lookup_session_prop_ref(session, &obj.id, key), local_frame)
                .and_then(|v| v.as_f64())
                .is_none_or(|v| v.round() == 0.0)
        }) {
            continue;
        }
        let hovered = ui.scope(|ui| {
            show_param(
                ui,
                session,
                obj,
                param,
                local_frame,
                clip_start,
                viewport_rect,
                state,
                theme,
                actions,
            );
        });
        if !param.hint.is_empty() {
            hovered.response.on_hover_text(param.hint);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn show_param(
    ui: &mut Ui,
    session: &mut Session,
    obj: &SessionObject3D,
    param: &EtParam,
    local_frame: f64,
    clip_start: f64,
    viewport_rect: Rect,
    state: &mut PanelsState,
    theme: &Cm3Theme,
    actions: &mut Vec<PanelAction>,
) {
    // Older objects store the Voronoi distance under its former name.
    let key = if param.key == "voronoiExplode"
        && !obj.properties.contains_key(param.key)
        && obj.properties.contains_key("voronoiDistance")
    {
        "voronoiDistance"
    } else {
        param.key
    };
    let [default, ..] = param.default;
    let degrees = std::f64::consts::PI / 180.0;
    match param.input {
        EtInput::Toggle => show_session_option_prop_ex(
            ui,
            session,
            &obj.id,
            key,
            param.label,
            &["Off", "On"],
            default as u32,
            false,
            local_frame,
            clip_start,
            viewport_rect,
            state,
            theme,
            actions,
        ),
        EtInput::Choice(options) => show_session_option_prop_ex(
            ui,
            session,
            &obj.id,
            key,
            param.label,
            options,
            default as u32,
            false,
            local_frame,
            clip_start,
            viewport_rect,
            state,
            theme,
            actions,
        ),
        EtInput::Number(min, max) => {
            let whole = matches!(key, "voronoiChunks" | "voronoiSeed" | "repeaterCopies");
            let (step, decimals) = if whole { (1.0, 0) } else { (0.5, 2) };
            show_session_number_prop(
                ui,
                session,
                &obj.id,
                key,
                param.label,
                default,
                ScrubConfig::new(min, max, step, decimals),
                local_frame,
                clip_start,
                viewport_rect,
                state,
                theme,
                actions,
            );
        }
        EtInput::Degrees => show_session_number_prop(
            ui,
            session,
            &obj.id,
            key,
            param.label,
            default,
            ScrubConfig::new(-ANY, ANY, 1.0, 1).with_scale_factor(degrees),
            local_frame,
            clip_start,
            viewport_rect,
            state,
            theme,
            actions,
        ),
        EtInput::Vector | EtInput::Rotation | EtInput::Scale => {
            let config = match param.input {
                EtInput::Rotation => ScrubConfig::new(-ANY, ANY, 1.0, 1).with_scale_factor(degrees),
                EtInput::Scale => ScrubConfig::new(-ANY, ANY, 0.01, 2),
                _ => ScrubConfig::new(-ANY, ANY, 0.5, 2),
            };
            show_session_vec3_prop(
                ui,
                session,
                &obj.id,
                key,
                param.label,
                param.default,
                config,
                param.input == EtInput::Scale,
                local_frame,
                clip_start,
                viewport_rect,
                state,
                theme,
                actions,
            );
        }
        EtInput::Text(default_text) => show_session_text_prop(
            ui,
            session,
            &obj.id,
            key,
            param.label,
            default_text,
            local_frame,
            state,
            theme,
        ),
    }
}

/// A container setting chosen from a list. Returns the new index when the user picks one.
#[allow(clippy::too_many_arguments)]
fn setting_row(
    ui: &mut Ui,
    obj_id: &str,
    key: &str,
    label: &str,
    hint: &str,
    mut index: usize,
    options: &[&str],
    viewport_rect: Rect,
    state: &PanelsState,
    theme: &Cm3Theme,
) -> Option<usize> {
    let row = ui.scope(|ui| {
        panel_property_row(
            ui,
            label,
            true,
            state,
            theme,
            |_| {},
            |ui| {
                cm3_dropdown(
                    ui,
                    Id::unique((obj_id, key)),
                    &mut index,
                    options,
                    false,
                    viewport_rect,
                    theme,
                )
            },
        )
    });
    row.response.on_hover_text(hint);
    row.inner.then_some(index)
}

#[allow(clippy::too_many_arguments)]
fn show_container(
    ui: &mut Ui,
    session: &mut Session,
    obj: &SessionObject3D,
    local_frame: f64,
    viewport_rect: Rect,
    state: &PanelsState,
    theme: &Cm3Theme,
) {
    // Imported projects may store either setting as a number or as its name.
    let saved = |session: &Session, key: &str| {
        eval_prop_value(lookup_session_prop_ref(session, &obj.id, key), local_frame)
    };

    let across = saved(session, LETTERS_MODE_KEY).is_some_and(|v| match v.as_str() {
        Some(name) => name.to_ascii_lowercase().contains("across") || name == "1",
        None => v.as_f64().is_some_and(|n| n.round() != 0.0),
    });
    if let Some(index) = setting_row(
        ui,
        &obj.id,
        LETTERS_MODE_KEY,
        "Letters",
        "Per text numbers the letters of each text on its own. Across texts numbers them on \
         through every text in this container",
        usize::from(across),
        &["Per text", "Across texts"],
        viewport_rect,
        state,
        theme,
    ) {
        let _ = session.execute(Command::SetPropertyValue {
            target_id: obj.id.clone(),
            property: LETTERS_MODE_KEY.to_owned(),
            value: json!(index),
        });
    }

    let index = saved(session, ROTATION_ORDER_KEY)
        .and_then(|v| match v.as_str() {
            Some(name) => ROTATION_ORDERS.iter().position(|o| *o == name),
            None => v.as_f64().map(|n| n.round() as usize),
        })
        .filter(|&i| i < ROTATION_ORDERS.len())
        .unwrap_or(0);
    if let Some(index) = setting_row(
        ui,
        &obj.id,
        ROTATION_ORDER_KEY,
        "Rotation order",
        "Order in which each letter's X, Y and Z rotations apply",
        index,
        &ROTATION_ORDERS,
        viewport_rect,
        state,
        theme,
    ) {
        let _ = session.execute(Command::SetPropertyValue {
            target_id: obj.id.clone(),
            property: ROTATION_ORDER_KEY.to_owned(),
            value: json!(ROTATION_ORDERS[index]),
        });
    }

    show_effector_list(ui, session, obj, viewport_rect, state, theme);
}

fn show_effector_list(
    ui: &mut Ui,
    session: &mut Session,
    obj: &SessionObject3D,
    viewport_rect: Rect,
    state: &PanelsState,
    theme: &Cm3Theme,
) {
    let document = session.document();
    let Some(clip) = document
        .video_tracks
        .iter()
        .flat_map(|t| &t.clips)
        .find(|c| c.objects_3d.iter().any(|o| o.id == obj.id))
    else {
        return;
    };
    let clip_id = clip.id.clone();
    // (id, name, position in the clip's flat object list)
    let effectors: Vec<(String, String, usize)> = clip
        .objects_3d
        .iter()
        .enumerate()
        .filter(|(_, o)| {
            o.parent_id.as_deref() == Some(obj.id.as_str())
                && o.kind.starts_with(PLUGIN_PREFIX)
                && EffectorKind::from_name(&o.kind).is_some()
        })
        .map(|(i, o)| (o.id.clone(), o.name.clone(), i))
        .collect();

    let mut command = None;
    let mut select = None;
    for (row, (id, name, flat)) in effectors.iter().enumerate() {
        panel_property_row(
            ui,
            if row == 0 { "Effectors" } else { "" },
            true,
            state,
            theme,
            |_| {},
            |ui| {
                ui.horizontal(|ui| {
                    let size = Vec2::new((ui.available_width() - 64.0).max(40.0), 18.0);
                    let label = ui
                        .add_sized(
                            size,
                            egui::Label::new(name.as_str()).sense(Sense::click_and_drag()),
                        )
                        .on_hover_text("Drag to reorder; effectors apply from top to bottom");
                    if label.drag_started() {
                        label.dnd_set_drag_payload(EffectorDrag(id.clone()));
                    }
                    if label.clicked() {
                        select = Some(id.clone());
                    }
                    if label.dnd_hover_payload::<EffectorDrag>().is_some() {
                        ui.painter().rect_stroke(
                            label.rect,
                            CornerRadius::ZERO,
                            Stroke::new(1.0, Color32::from_white_alpha(96)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if let Some(drag) = label.dnd_release_payload::<EffectorDrag>()
                        && let Some((from_row, from)) = effectors
                            .iter()
                            .enumerate()
                            .find_map(|(i, e)| (e.0 == drag.0).then_some((i, e.2)))
                        && from_row != row
                    {
                        // The index counts the list without the dragged object.
                        let at = flat - usize::from(from < *flat);
                        command = Some(Command::ReorderObject3D {
                            clip_id: clip_id.clone(),
                            object_id: drag.0.clone(),
                            parent_id: Some(obj.id.clone()),
                            index: at + usize::from(from_row < row),
                        });
                    }
                    if ui.small_button("Remove").clicked() {
                        command = Some(Command::DeleteObject3D {
                            clip_id: clip_id.clone(),
                            object_id: id.clone(),
                        });
                    }
                });
            },
        );
    }

    let mut options = vec!["Choose..."];
    options.extend(EffectorKind::ALL.iter().map(|k| k.label()));
    if let Some(index) = setting_row(
        ui,
        &obj.id,
        "expresstextAddEffector",
        "Add effector",
        "Adds an effector at the end of the list",
        0,
        &options,
        viewport_rect,
        state,
        theme,
    ) && let Some(kind) = index.checked_sub(1).and_then(|i| EffectorKind::ALL.get(i))
    {
        command = Some(Command::AddObject3D {
            clip_id: clip_id.clone(),
            kind: format!("{PLUGIN_PREFIX}{}", kind.as_str()),
            name: Some(kind.label().to_owned()),
            parent_id: Some(obj.id.clone()),
        });
    }

    if let Some(command) = command {
        let _ = session.execute(command);
    } else if let Some(id) = select {
        let _ = session.selection.select_object_3d(id, "group", false);
    }
}
