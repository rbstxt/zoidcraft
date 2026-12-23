use super::edit_tab::show_preset_shape_kind_row;
use super::effects_inspector::oversized_text_summary;
use super::property_rows::{
    lookup_session_prop_ref, show_session_color_prop, show_session_number_prop,
    show_session_option_prop_ex, show_session_text_prop_ex,
};
use super::shape_plus_panel::*;
use super::shared_widgets::{
    empty_panel_message, find_project_video_clip, humanize_prop_label, paint_crisp_panel_border,
    panel_top_header, show_font_selector_row,
};
use super::state::{
    WidgetTxTracker, apply_widget_tx_command, copy_pz_json_to_clipboard,
    header_compact_action_button, paste_pz_json_from_clipboard,
};
use super::*;

// ---------------------------------------------------------------------------
// 4. Non-3D Objects Tab (Shape+ 21-Kind Tree + SVG, PresetShape2D, Text2D + Text+ 2D)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub(super) fn show_non_scene_objects_tab(
    ui: &mut Ui,
    panel_rect: Rect,
    viewport_rect: Rect,
    clip: &SessionClip,
    session: &mut Session,
    theme: &Cm3Theme,
    state: &mut PanelsState,
    actions: &mut Vec<PanelAction>,
) -> bool {
    let is_shape_plus = clip.kind == "zoidium:shape-plus/shape-layer"
        || find_project_video_clip(session, &clip.id).is_some_and(|vc| {
            matches!(
                &vc.layer.kind,
                LayerKind::Plugin { plugin_type, .. }
                    if plugin_type == "zoidium:shape-plus/shape-layer"
            )
        });
    if is_shape_plus {
        show_shape_plus_objects_tab(
            ui,
            panel_rect,
            viewport_rect,
            clip,
            session,
            theme,
            state,
            actions,
        );
        return true;
    }

    if clip.kind == "text" || clip.kind == "text_2d" {
        show_text2d_objects_tab(
            ui,
            panel_rect,
            viewport_rect,
            clip,
            session,
            theme,
            state,
            actions,
        );
        return true;
    }

    if clip.kind == "preset_shape" || clip.kind == "shape" {
        ScrollArea::vertical()
            .id_salt("preset_shape_objects_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                panel_top_header(ui, &clip.name, theme);
                let local_frame = session.playback.current_frame - clip.start;
                if clip.kind == "preset_shape" {
                    show_preset_shape_kind_row(ui, session, &clip.id, viewport_rect, state, theme);
                }
                show_session_color_prop(
                    ui,
                    session,
                    &clip.id,
                    "fillColor",
                    "Fill color",
                    [1.0, 1.0, 1.0],
                    local_frame,
                    clip.start,
                    viewport_rect,
                    state,
                    theme,
                    actions,
                );
                show_session_color_prop(
                    ui,
                    session,
                    &clip.id,
                    "strokeColor",
                    "Stroke color",
                    [0.0, 0.0, 0.0],
                    local_frame,
                    clip.start,
                    viewport_rect,
                    state,
                    theme,
                    actions,
                );
                show_session_number_prop(
                    ui,
                    session,
                    &clip.id,
                    "strokeWidth",
                    "Stroke width",
                    0.0,
                    ScrubConfig::new(0.0, 200.0, 1.0, 1),
                    local_frame,
                    clip.start,
                    viewport_rect,
                    state,
                    theme,
                    actions,
                );
                show_clip_track_matte_rows(ui, session, &clip.id, viewport_rect, state, theme);
            });
        return true;
    }

    if matches!(
        clip.kind.as_str(),
        "video" | "image" | "composite" | "adjustment"
    ) {
        ScrollArea::vertical()
            .id_salt(("visual_clip_objects_scroll", &clip.id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                panel_top_header(ui, &clip.name, theme);
                show_clip_track_matte_rows(ui, session, &clip.id, viewport_rect, state, theme);
            });
        return true;
    }

    false
}

#[allow(clippy::too_many_arguments)]
fn show_text2d_objects_tab(
    ui: &mut Ui,
    _panel_rect: Rect,
    viewport_rect: Rect,
    clip: &SessionClip,
    session: &mut Session,
    theme: &Cm3Theme,
    state: &mut PanelsState,
    actions: &mut Vec<PanelAction>,
) {
    let local_frame = session.playback.current_frame - clip.start;
    let cid = Uuid::parse_str(&clip.id).ok();

    ScrollArea::vertical()
        .id_salt("text2d_objects_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            panel_top_header(ui, &clip.name, theme);
            show_session_text_prop_ex(
                ui,
                session,
                &clip.id,
                "text",
                "Text",
                "Text",
                true,
                local_frame,
                state,
                theme,
            );
            show_font_selector_row(
                ui,
                session,
                &clip.id,
                "text2d_obj_font",
                local_frame,
                viewport_rect,
                state,
                theme,
                actions,
            );
            show_session_number_prop(
                ui,
                session,
                &clip.id,
                "fontSize",
                "Font size",
                72.0,
                ScrubConfig::new(4.0, 1000.0, 1.0, 0),
                local_frame,
                clip.start,
                viewport_rect,
                state,
                theme,
                actions,
            );
            show_session_color_prop(
                ui,
                session,
                &clip.id,
                "color",
                "Fill color",
                [1.0, 1.0, 1.0],
                local_frame,
                clip.start,
                viewport_rect,
                state,
                theme,
                actions,
            );
            show_session_color_prop(
                ui,
                session,
                &clip.id,
                "strokeColor",
                "Stroke color",
                [0.0, 0.0, 0.0],
                local_frame,
                clip.start,
                viewport_rect,
                state,
                theme,
                actions,
            );
            show_session_number_prop(
                ui,
                session,
                &clip.id,
                "strokeWidth",
                "Stroke width",
                0.0,
                ScrubConfig::new(0.0, 100.0, 0.5, 1),
                local_frame,
                clip.start,
                viewport_rect,
                state,
                theme,
                actions,
            );
            show_session_option_prop_ex(
                ui,
                session,
                &clip.id,
                "align",
                "Alignment",
                &["Left", "Center", "Right"],
                1,
                false,
                local_frame,
                clip.start,
                viewport_rect,
                state,
                theme,
                actions,
            );
            show_clip_track_matte_rows(ui, session, &clip.id, viewport_rect, state, theme);

            // Text+ 2D 3-Stack Character Animators (`zoidiumTextPlus2D`)
            if let Some(clip_uuid) = cid {
                let easing_plus_enabled = session.plugins.is_enabled("easing-plus");
                let expr_open_id = Id::unique(("tp2d_expr_open_set", &clip.id));
                let mut expr_open_set: BTreeSet<(String, String)> = ui
                    .data_mut(|d| d.get_temp::<BTreeSet<(String, String)>>(expr_open_id))
                    .unwrap_or_default();
                let mut pending_seek_frame: Option<f64> = None;

                cm3_collapsible_section(
                    ui,
                    Id::unique(("text2d_plus_animators", &clip.id)),
                    "Text+ 2D Character Animators",
                    true,
                    theme,
                    |ui| {
                        let mut root = find_project_video_clip(session, &clip.id)
                            .and_then(|vc| vc.layer.preserved.get("zoidiumTextPlus2D").cloned())
                            .filter(Value::is_object)
                            .unwrap_or_else(default_text_plus_2d_root);

                        // 3-Stack tabs: Char 1 | Char 2 | Char 3 (compact padding, zero right-edge clipping)
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.spacing_mut().button_padding = Vec2::new(6.0, 2.0);
                            for (idx, lbl) in ["Char 1", "Char 2", "Char 3"].iter().enumerate() {
                                if ui
                                    .selectable_label(
                                        state.text2d_animator_tab == idx,
                                        egui::RichText::new(*lbl).font(theme.font(FONT_SMALL)),
                                    )
                                    .clicked()
                                {
                                    state.text2d_animator_tab = idx;
                                }
                            }
                        });
                        ui.add_space(4.0);

                        if let Some(obj) = root.as_object_mut() {
                            obj.entry("schemaVersion").or_insert_with(|| json!(1));
                        }

                        let slot_scope_id =
                            format!("{}#tp2d_{}", clip.id, state.text2d_animator_tab);
                        let slot_obj = text_plus_2d_slot_mut(&mut root, state.text2d_animator_tab);

                        let mut dirty = false;
                        if let Some(slot) = slot_obj {
                            const MODES: &[&str] = &[
                                "None",
                                "Character Transform",
                                "Gradient Transform",
                                "Character Shake",
                                "Selected Transform",
                                "Selected Shake",
                                "Random Scatter",
                            ];
                            const DELAY_ORDERS: &[&str] = &["Start", "End", "Middle", "Random"];
                            let mut mode = tp2d_read_mode(slot);
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Mode")
                                        .font(theme.font(FONT_SMALL))
                                        .color(TEXT_PRIMARY),
                                );
                                if cm3_dropdown(
                                    ui,
                                    Id::unique((
                                        "text2d_anim_mode",
                                        &clip.id,
                                        state.text2d_animator_tab,
                                    )),
                                    &mut mode,
                                    MODES,
                                    false,
                                    viewport_rect,
                                    theme,
                                ) {
                                    slot.insert("mode".to_owned(), json!(mode));
                                    dirty = true;
                                }
                            });

                            // Character range / indices input for Selected Transform (4) & Selected Shake (5)
                            if matches!(mode, 4 | 5) {
                                let mut chars_str = tp2d_read_str(slot, "characterNumbers", "1");
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new("Characters")
                                            .font(theme.font(FONT_COMPACT))
                                            .color(TEXT_MUTED),
                                    );
                                    if ui
                                        .add(
                                            TextEdit::singleline(&mut chars_str)
                                                .hint_text("1, 3, 5")
                                                .font(theme.font(FONT_COMPACT))
                                                .desired_width(
                                                    (ui.available_width() - 6.0).max(60.0),
                                                ),
                                        )
                                        .on_hover_text("1-based character indices (e.g. 1, 2, 4)")
                                        .changed()
                                    {
                                        slot.insert(
                                            "characterNumbers".to_owned(),
                                            json!(chars_str),
                                        );
                                        dirty = true;
                                    }
                                });
                            }

                            let mut tx_tracker = WidgetTxTracker::default();
                            match mode {
                                // Character Transform (1) & Selected Transform (4)
                                1 | 4 => {
                                    dirty |= show_tp2d_vec2_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "charPosition",
                                        ("offsetX", "offsetY"),
                                        "Position",
                                        [0.0, 0.0],
                                        1.0,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_vec2_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "charScale",
                                        ("scaleX", "scaleY"),
                                        "Scale",
                                        [1.0, 1.0],
                                        0.02,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "charRotation",
                                        &["rotation"],
                                        "Rotation",
                                        0.0,
                                        SpNumberMeta {
                                            is_radians: true,
                                            suffix: "°",
                                            speed: 1.0,
                                            range: None,
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "charOpacity",
                                        &["opacity"],
                                        "Opacity",
                                        1.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 0.01,
                                            range: Some((0.0, 1.0)),
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "delayPerCharacter",
                                        &["delay"],
                                        "Char delay",
                                        0.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 0.25,
                                            range: Some((0.0, 1000.0)),
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_option_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "delayOrder",
                                        "Delay order",
                                        DELAY_ORDERS,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "randomSeed",
                                        &["seed"],
                                        "Random seed",
                                        1.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 1.0,
                                            range: None,
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                }
                                // Gradient Transform (2)
                                2 => {
                                    dirty |= show_tp2d_vec2_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "firstPosition",
                                        ("offsetX", "offsetY"),
                                        "First pos",
                                        [0.0, 0.0],
                                        1.0,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_vec2_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "lastPosition",
                                        ("offsetX", "offsetY"),
                                        "Last pos",
                                        [0.0, 0.0],
                                        1.0,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_vec2_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "firstScale",
                                        ("scaleX", "scaleY"),
                                        "First scale",
                                        [1.0, 1.0],
                                        0.02,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_vec2_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "lastScale",
                                        ("scaleX", "scaleY"),
                                        "Last scale",
                                        [1.0, 1.0],
                                        0.02,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "firstRotation",
                                        &[],
                                        "First rot",
                                        0.0,
                                        SpNumberMeta {
                                            is_radians: true,
                                            suffix: "°",
                                            speed: 1.0,
                                            range: None,
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "lastRotation",
                                        &["rotation"],
                                        "Last rot",
                                        0.0,
                                        SpNumberMeta {
                                            is_radians: true,
                                            suffix: "°",
                                            speed: 1.0,
                                            range: None,
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "firstOpacity",
                                        &[],
                                        "First opacity",
                                        1.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 0.01,
                                            range: Some((0.0, 1.0)),
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "lastOpacity",
                                        &["opacity"],
                                        "Last opacity",
                                        1.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 0.01,
                                            range: Some((0.0, 1.0)),
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                }
                                // Character Shake (3) & Selected Shake (5)
                                3 | 5 => {
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "shakeAmplitude",
                                        &["amount"],
                                        "Amplitude",
                                        0.25,
                                        SpNumberMeta {
                                            is_radians: true,
                                            suffix: "°",
                                            speed: 1.0,
                                            range: None,
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "shakePeriod",
                                        &["speed"],
                                        "Period (frames)",
                                        24.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 0.5,
                                            range: Some((0.1, 10_000.0)),
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "shakePhase",
                                        &[],
                                        "Phase",
                                        0.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 0.25,
                                            range: None,
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "shakeDelayPerCharacter",
                                        &["delay"],
                                        "Char delay",
                                        0.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 0.25,
                                            range: Some((0.0, 1000.0)),
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_option_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "shakeDelayOrder",
                                        "Delay order",
                                        DELAY_ORDERS,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "shakeRandomSeed",
                                        &["seed"],
                                        "Random seed",
                                        1.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 1.0,
                                            range: None,
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                }
                                // Random Scatter (6)
                                6 => {
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "amount",
                                        &[],
                                        "Amount",
                                        1.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 0.02,
                                            range: Some((0.0, 100.0)),
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_vec2_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "positionMin",
                                        ("offsetX", "offsetY"),
                                        "Pos min",
                                        [-10.0, -10.0],
                                        1.0,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_vec2_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "positionMax",
                                        ("offsetX", "offsetY"),
                                        "Pos max",
                                        [10.0, 10.0],
                                        1.0,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "rotationMin",
                                        &[],
                                        "Rot min",
                                        0.0,
                                        SpNumberMeta {
                                            is_radians: true,
                                            suffix: "°",
                                            speed: 1.0,
                                            range: None,
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "rotationMax",
                                        &["rotation"],
                                        "Rot max",
                                        0.0,
                                        SpNumberMeta {
                                            is_radians: true,
                                            suffix: "°",
                                            speed: 1.0,
                                            range: None,
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_vec2_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "scaleMin",
                                        ("scaleX", "scaleY"),
                                        "Scale min",
                                        [1.0, 1.0],
                                        0.02,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_vec2_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "scaleMax",
                                        ("scaleX", "scaleY"),
                                        "Scale max",
                                        [1.0, 1.0],
                                        0.02,
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                    dirty |= show_tp2d_number_row(
                                        ui,
                                        slot,
                                        &slot_scope_id,
                                        "seed",
                                        &[],
                                        "Seed",
                                        1.0,
                                        SpNumberMeta {
                                            is_radians: false,
                                            suffix: "",
                                            speed: 1.0,
                                            range: None,
                                        },
                                        local_frame,
                                        clip.start,
                                        easing_plus_enabled,
                                        viewport_rect,
                                        theme,
                                        &mut tx_tracker,
                                        &mut expr_open_set,
                                        &mut pending_seek_frame,
                                    );
                                }
                                _ => {}
                            }
                            if dirty {
                                tx_tracker.changed = true;
                            }
                            apply_widget_tx_command(
                                ui,
                                session,
                                state,
                                &clip.id,
                                "text2d_animator",
                                "edit text2d animator",
                                tx_tracker,
                                |session| {
                                    let _ = session.execute(Command::UpdateLayerPreserved {
                                        clip_id: clip_uuid,
                                        key: "zoidiumTextPlus2D".to_owned(),
                                        value: Some(root),
                                    });
                                },
                            );
                        }
                    },
                );
                ui.data_mut(|d| d.insert_temp(expr_open_id, expr_open_set));
                if let Some(target_f) = pending_seek_frame {
                    let _ = session.execute(Command::SetFrame { frame: target_f });
                }
            }
        });
}

// ---------------------------------------------------------------------------
// Track Matte Controls (Clip / Layer Inspector: Video, Image, Shape, Text, Scene)
// ---------------------------------------------------------------------------

const TRACK_MATTE_LABELS: [&str; 5] = ["None", "Alpha", "Alpha Inverted", "Luma", "Luma Inverted"];

const TRACK_MATTE_TOKENS: [Option<&str>; 5] = [
    None,
    Some("alpha"),
    Some("alpha_inverted"),
    Some("luma"),
    Some("luma_inverted"),
];

fn parse_track_matte_mode_idx(val: &Value) -> Option<usize> {
    if let Some(n) = val.as_u64() {
        return (n <= 4).then_some(n as usize);
    }
    if let Some(n) = val.as_i64() {
        return (0..=4).contains(&n).then_some(n as usize);
    }
    if let Some(f) = val.as_f64().filter(|x| x.is_finite()) {
        let r = f.round() as i64;
        return (0..=4).contains(&r).then_some(r as usize);
    }
    if let Some(s) = val.as_str() {
        let norm: String = s
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| !matches!(c, ' ' | '-' | '_'))
            .collect();
        return match norm.as_str() {
            "" | "0" | "none" | "off" => Some(0),
            "1" | "alpha" | "alphamatte" => Some(1),
            "2" | "alphainverted" | "alphainv" | "invertedalpha" => Some(2),
            "3" | "luma" | "lumamatte" | "luminance" => Some(3),
            "4" | "lumainverted" | "lumainv" | "invertedluma" | "luminanceinverted" => Some(4),
            _ => None,
        };
    }
    val.get("value").and_then(parse_track_matte_mode_idx)
}

/// Reads the effective Track Matte mode index (`0..=4`) for a visual clip.
pub(super) fn read_clip_track_matte_mode(session: &Session, clip_id: &str) -> usize {
    for prop_key in ["matteType", "trackMatte"] {
        if let Some(prop) = lookup_session_prop_ref(session, clip_id, prop_key) {
            let v = prop
                .keyframes
                .first()
                .map(|k| &k.value)
                .unwrap_or(&prop.default_value);
            if let Some(idx) = parse_track_matte_mode_idx(v)
                && (idx > 0 || prop_key == "matteType")
            {
                return idx;
            }
        }
    }
    if let Some(vc) = find_project_video_clip(session, clip_id) {
        for map in [&vc.preserved, &vc.layer.preserved] {
            for key in ["trackMatte", "matteType", "track_matte", "matte_type"] {
                if let Some(v) = map.get(key)
                    && let Some(idx) = parse_track_matte_mode_idx(v)
                {
                    return idx;
                }
            }
        }
    }
    0
}

/// Reads an explicit matte source video-track index for a visual clip (`None` = Auto / Track Above).
pub(super) fn read_clip_matte_source_index(session: &Session, clip_id: &str) -> Option<usize> {
    let vc = find_project_video_clip(session, clip_id)?;
    let seq = session.active_sequence();
    for map in [&vc.preserved, &vc.layer.preserved] {
        for key in ["matteTrackIndex", "trackMatteIndex", "matte_track_index"] {
            if let Some(val) = map.get(key) {
                if let Some(n) = val.as_u64() {
                    return usize::try_from(n).ok();
                }
                if let Some(n) = val.as_i64()
                    && n >= 0
                {
                    return usize::try_from(n).ok();
                }
                if let Some(f) = val.as_f64()
                    && f.is_finite()
                    && f >= 0.0
                {
                    return Some(f.round() as usize);
                }
                if let Some(s) = val.as_str() {
                    let trimmed = s.trim();
                    if let Ok(idx) = trimmed.parse::<usize>() {
                        return Some(idx);
                    }
                    if let Some(pos) = seq
                        .video_tracks
                        .iter()
                        .position(|t| t.id.to_string() == trimmed || t.name == trimmed)
                    {
                        return Some(pos);
                    }
                }
            }
        }
    }
    None
}

/// Writes Track Matte mode (`matteType` + `trackMatte`) and optional explicit source track index
/// (`matteTrackIndex`) onto a clip in a single undo transaction.
pub(super) fn set_clip_track_matte(
    session: &mut Session,
    clip_id: &str,
    mode_idx: usize,
    source_track_idx: Option<usize>,
) {
    let clamped = mode_idx.min(TRACK_MATTE_LABELS.len() - 1);
    let started_tx = if !session.history.is_in_transaction() {
        session.begin_transaction("Set track matte").is_ok()
    } else {
        false
    };
    let _ = session.execute(Command::SetPropertyValue {
        target_id: clip_id.to_owned(),
        property: "matteType".to_owned(),
        value: json!(clamped),
    });
    let _ = session.execute(Command::SetPropertyValue {
        target_id: clip_id.to_owned(),
        property: "trackMatte".to_owned(),
        value: TRACK_MATTE_TOKENS[clamped].map_or(Value::Null, |tok| json!(tok)),
    });
    if let Ok(clip_uuid) = Uuid::parse_str(clip_id) {
        let matte_idx_val = if clamped == 0 {
            None
        } else {
            source_track_idx.map(|i| json!(i))
        };
        let _ = session.execute(Command::UpdateLayerPreserved {
            clip_id: clip_uuid,
            key: "matteTrackIndex".to_owned(),
            value: matte_idx_val,
        });
    }
    if started_tx && session.history.is_in_transaction() {
        let _ = session.commit_transaction(true);
    }
}

/// Renders `"Track Matte"` mode selector (`None` / `Alpha` / `Alpha Inverted` / `Luma` /
/// `Luma Inverted`) and `"Matte source"` video-track selector for any visual clip.
pub(super) fn show_clip_track_matte_rows(
    ui: &mut Ui,
    session: &mut Session,
    clip_id: &str,
    viewport_rect: Rect,
    state: &mut PanelsState,
    theme: &Cm3Theme,
) {
    let own_track_idx = session
        .document()
        .video_tracks
        .iter()
        .position(|t| t.clips.iter().any(|c| c.id == clip_id));
    let Some(own_track_idx) = own_track_idx else {
        return;
    };

    let mut mode_idx = read_clip_track_matte_mode(session, clip_id);
    let current_source = read_clip_matte_source_index(session, clip_id)
        .filter(|&i| i < session.document().video_tracks.len() && i != own_track_idx);

    let mode_changed = cm3_property_row_aligned(
        ui,
        "Track Matte",
        true,
        state.prop_columns,
        theme,
        |_| {},
        |ui| {
            cm3_dropdown(
                ui,
                Id::unique(("clip_track_matte_mode", clip_id)),
                &mut mode_idx,
                &TRACK_MATTE_LABELS,
                false,
                viewport_rect,
                theme,
            )
        },
    );
    if mode_changed {
        set_clip_track_matte(session, clip_id, mode_idx, current_source);
    }

    if mode_idx > 0 {
        let mut source_choices: Vec<(Option<usize>, String)> =
            vec![(None, "Auto (Track Above)".to_owned())];
        for (idx, tr) in session.document().video_tracks.iter().enumerate() {
            if idx == own_track_idx {
                continue;
            }
            let lbl = if tr.name.trim().is_empty() {
                format!("V{}", idx + 1)
            } else {
                format!("V{} — {}", idx + 1, tr.name)
            };
            source_choices.push((Some(idx), lbl));
        }
        let mut src_pick = source_choices
            .iter()
            .position(|(opt_idx, _)| *opt_idx == current_source)
            .unwrap_or(0);
        let src_labels: Vec<&str> = source_choices.iter().map(|(_, s)| s.as_str()).collect();
        let src_changed = cm3_property_row_aligned(
            ui,
            "Matte source",
            true,
            state.prop_columns,
            theme,
            |_| {},
            |ui| {
                cm3_dropdown(
                    ui,
                    Id::unique(("clip_track_matte_source", clip_id)),
                    &mut src_pick,
                    &src_labels,
                    false,
                    viewport_rect,
                    theme,
                )
            },
        );
        if src_changed {
            let next_src = source_choices
                .get(src_pick)
                .and_then(|(opt_idx, _)| *opt_idx);
            set_clip_track_matte(session, clip_id, mode_idx, next_src);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn show_tp2d_number_row(
    ui: &mut Ui,
    slot: &mut serde_json::Map<String, Value>,
    scope_id: &str,
    canonical_key: &str,
    legacy_keys: &[&str],
    label: &str,
    default_val: f64,
    meta: SpNumberMeta,
    local_frame: f64,
    clip_start: f64,
    easing_plus_enabled: bool,
    viewport_rect: Rect,
    theme: &Cm3Theme,
    tx_tracker: &mut WidgetTxTracker,
    expr_open_set: &mut BTreeSet<(String, String)>,
    pending_seek_frame: &mut Option<f64>,
) -> bool {
    let mut prop_val = slot
        .get(canonical_key)
        .cloned()
        .unwrap_or_else(|| json!(tp2d_read_f64(slot, canonical_key, legacy_keys, default_val)));
    let changed = show_sp_number_row(
        ui,
        scope_id,
        canonical_key,
        label,
        meta,
        &mut prop_val,
        local_frame,
        clip_start,
        easing_plus_enabled,
        PropertyColumnState::default(),
        viewport_rect,
        theme,
        tx_tracker,
        expr_open_set,
        pending_seek_frame,
    );
    if changed {
        slot.insert(canonical_key.to_owned(), prop_val);
    }
    changed
}

#[allow(clippy::too_many_arguments)]
fn show_tp2d_vec2_row(
    ui: &mut Ui,
    slot: &mut serde_json::Map<String, Value>,
    scope_id: &str,
    canonical_key: &str,
    legacy_xy: (&str, &str),
    label: &str,
    default_val: [f64; 2],
    speed: f64,
    local_frame: f64,
    clip_start: f64,
    easing_plus_enabled: bool,
    viewport_rect: Rect,
    theme: &Cm3Theme,
    tx_tracker: &mut WidgetTxTracker,
    expr_open_set: &mut BTreeSet<(String, String)>,
    pending_seek_frame: &mut Option<f64>,
) -> bool {
    let mut prop_val = slot.get(canonical_key).cloned().unwrap_or_else(|| {
        let v = tp2d_read_vec2(slot, canonical_key, legacy_xy, default_val);
        json!([v[0], v[1]])
    });
    let mut dirty = false;
    let cur = sp_eval_vec2(Some(&prop_val), local_frame, default_val);
    let mut x = cur[0];
    let mut y = cur[1];
    let animated = sp_prop_is_animated(&prop_val);
    let has_expr = sp_prop_expression(&prop_val).is_some();
    let expr_key = (scope_id.to_owned(), canonical_key.to_owned());
    let expr_open = expr_open_set.contains(&expr_key);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let sw = cm3_stopwatch_button(ui, canonical_key, animated, has_expr, theme);
        if sw.toggled {
            sp_prop_toggle_animated(&mut prop_val, local_frame, json!([cur[0], cur[1]]), 1);
            dirty = true;
        }
        if sw.alt_expression && !expr_open_set.remove(&expr_key) {
            expr_open_set.insert(expr_key.clone());
        }
        ui.label(
            egui::RichText::new(label)
                .font(theme.font(FONT_SMALL))
                .color(TEXT_PRIMARY),
        );
        let cx = ui.add(egui::DragValue::new(&mut x).speed(speed).prefix("X "));
        let cy = ui.add(egui::DragValue::new(&mut y).speed(speed).prefix("Y "));
        let ch_x = tx_tracker.observe(&cx);
        let ch_y = tx_tracker.observe(&cy);
        if ch_x || ch_y {
            sp_prop_set_value(&mut prop_val, local_frame, json!([x, y]), 1);
            dirty = true;
        }
        if show_sp_fx_button(ui, has_expr, expr_open, theme) && !expr_open_set.remove(&expr_key) {
            expr_open_set.insert(expr_key.clone());
        }
    });

    let cur_now = sp_eval_vec2(Some(&prop_val), local_frame, [x, y]);
    if show_sp_kf_and_expr_subrows(
        ui,
        scope_id,
        canonical_key,
        &mut prop_val,
        &json!([cur_now[0], cur_now[1]]),
        1,
        true,
        local_frame,
        clip_start,
        easing_plus_enabled,
        viewport_rect,
        theme,
        expr_open_set,
        pending_seek_frame,
    ) {
        dirty = true;
    }
    if dirty {
        slot.insert(canonical_key.to_owned(), prop_val);
    }
    dirty
}

fn tp2d_eval_order_at_frame(val: Option<&Value>, frame: f64, max_opts: usize) -> usize {
    let Some(v) = val else {
        return 0;
    };
    let max_idx = max_opts.saturating_sub(1);
    let has_kfs = v
        .get("keyframes")
        .and_then(Value::as_array)
        .is_some_and(|a| !a.is_empty());
    if !has_kfs
        && let Some(s) = v
            .as_str()
            .or_else(|| v.get("value").and_then(Value::as_str))
    {
        return match s.trim().to_ascii_lowercase().as_str() {
            "1" | "end" | "reverse" => 1.min(max_idx),
            "2" | "middle" | "center out" | "center-out" => 2.min(max_idx),
            "3" | "random" => 3.min(max_idx),
            _ => 0,
        };
    }
    let idx = sp_eval_f64(Some(v), frame, 0.0).round() as i64;
    idx.clamp(0, max_idx as i64) as usize
}

#[allow(clippy::too_many_arguments)]
fn show_tp2d_option_row(
    ui: &mut Ui,
    slot: &mut serde_json::Map<String, Value>,
    scope_id: &str,
    canonical_key: &str,
    label: &str,
    options: &[&str],
    local_frame: f64,
    clip_start: f64,
    easing_plus_enabled: bool,
    viewport_rect: Rect,
    theme: &Cm3Theme,
    expr_open_set: &mut BTreeSet<(String, String)>,
    pending_seek_frame: &mut Option<f64>,
) -> bool {
    let mut prop_val = slot.get(canonical_key).cloned().unwrap_or_else(|| json!(0));
    let mut dirty = false;
    let mut idx = tp2d_eval_order_at_frame(Some(&prop_val), local_frame, options.len());
    let animated = sp_prop_is_animated(&prop_val);
    let has_expr = sp_prop_expression(&prop_val).is_some();
    let expr_key = (scope_id.to_owned(), canonical_key.to_owned());
    let expr_open = expr_open_set.contains(&expr_key);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let sw = cm3_stopwatch_button(ui, canonical_key, animated, has_expr, theme);
        if sw.toggled {
            sp_prop_toggle_animated(&mut prop_val, local_frame, json!(idx), 0);
            dirty = true;
        }
        if sw.alt_expression && !expr_open_set.remove(&expr_key) {
            expr_open_set.insert(expr_key.clone());
        }
        ui.label(
            egui::RichText::new(label)
                .font(theme.font(FONT_SMALL))
                .color(TEXT_PRIMARY),
        );
        if cm3_dropdown(
            ui,
            Id::unique(("tp2d_opt", scope_id, canonical_key)),
            &mut idx,
            options,
            false,
            viewport_rect,
            theme,
        ) {
            sp_prop_set_value(&mut prop_val, local_frame, json!(idx), 0);
            dirty = true;
        }
        if show_sp_fx_button(ui, has_expr, expr_open, theme) && !expr_open_set.remove(&expr_key) {
            expr_open_set.insert(expr_key.clone());
        }
    });

    let cur_idx = tp2d_eval_order_at_frame(Some(&prop_val), local_frame, options.len());
    if show_sp_kf_and_expr_subrows(
        ui,
        scope_id,
        canonical_key,
        &mut prop_val,
        &json!(cur_idx),
        0,
        false,
        local_frame,
        clip_start,
        easing_plus_enabled,
        viewport_rect,
        theme,
        expr_open_set,
        pending_seek_frame,
    ) {
        dirty = true;
    }
    if dirty {
        slot.insert(canonical_key.to_owned(), prop_val);
    }
    dirty
}

pub(super) fn default_text_plus_2d_root() -> Value {
    json!({
        "schemaVersion": 1,
        "characterProperties": { "mode": 0 },
        "extraCharacterProperties": [{ "mode": 0 }, { "mode": 0 }]
    })
}

pub(super) fn text_plus_2d_slot_mut(
    root: &mut Value,
    tab_idx: usize,
) -> Option<&mut serde_json::Map<String, Value>> {
    match tab_idx {
        0 => root.as_object_mut().and_then(|o| {
            o.entry("characterProperties")
                .or_insert_with(|| json!({ "mode": 0 }))
                .as_object_mut()
        }),
        n => {
            let extra_idx = n - 1;
            root.as_object_mut().and_then(|o| {
                let arr = o
                    .entry("extraCharacterProperties")
                    .or_insert_with(|| json!([{ "mode": 0 }, { "mode": 0 }]))
                    .as_array_mut()?;
                while arr.len() <= extra_idx {
                    arr.push(json!({ "mode": 0 }));
                }
                arr[extra_idx].as_object_mut()
            })
        }
    }
}

fn tp2d_unwrap_scalar_f64(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    if let Some(inner) = v.get("value") {
        return tp2d_unwrap_scalar_f64(inner);
    }
    if let Some(arr) = v.as_array()
        && let Some(first) = arr.first()
    {
        return tp2d_unwrap_scalar_f64(first);
    }
    None
}

fn tp2d_read_mode(slot: &serde_json::Map<String, Value>) -> usize {
    let Some(v) = slot.get("mode") else {
        return 0;
    };
    if let Some(s) = v
        .as_str()
        .or_else(|| v.get("value").and_then(Value::as_str))
    {
        return match s.trim().to_ascii_lowercase().as_str() {
            "1" | "character-transform" | "character transform" => 1,
            "2" | "gradient-transform" | "gradient transform" => 2,
            "3" | "character-shake" | "character shake" => 3,
            "4" | "selected-transform" | "selected character transform" => 4,
            "5" | "selected-shake" | "selected character shake" => 5,
            "6" | "random-scatter" | "random scatter" => 6,
            _ => 0,
        };
    }
    (tp2d_unwrap_scalar_f64(v).unwrap_or(0.0).round() as i64).clamp(0, 6) as usize
}

fn tp2d_read_str(slot: &serde_json::Map<String, Value>, key: &str, default: &str) -> String {
    let Some(v) = slot.get(key) else {
        return default.to_owned();
    };
    if let Some(s) = v.as_str() {
        return s.to_owned();
    }
    if let Some(s) = v.get("value").and_then(Value::as_str) {
        return s.to_owned();
    }
    default.to_owned()
}

pub(super) fn tp2d_read_f64(
    slot: &serde_json::Map<String, Value>,
    canonical_key: &str,
    legacy_keys: &[&str],
    default: f64,
) -> f64 {
    if let Some(n) = slot.get(canonical_key).and_then(tp2d_unwrap_scalar_f64) {
        return n;
    }
    for &lk in legacy_keys {
        if let Some(n) = slot.get(lk).and_then(tp2d_unwrap_scalar_f64) {
            return n;
        }
    }
    default
}

pub(super) fn tp2d_write_f64(
    slot: &mut serde_json::Map<String, Value>,
    canonical_key: &str,
    val: f64,
) {
    slot.insert(canonical_key.to_owned(), json!(val));
}

fn tp2d_unwrap_vec2(v: &Value, default: [f64; 2]) -> Option<[f64; 2]> {
    if let Some(arr) = v.as_array()
        && arr.len() >= 2
    {
        return Some([
            arr[0]
                .as_f64()
                .filter(|x| x.is_finite())
                .unwrap_or(default[0]),
            arr[1]
                .as_f64()
                .filter(|x| x.is_finite())
                .unwrap_or(default[1]),
        ]);
    }
    if let Some(objs) = v.get("objects").and_then(Value::as_array)
        && objs.len() >= 2
    {
        return Some([
            tp2d_unwrap_scalar_f64(&objs[0]).unwrap_or(default[0]),
            tp2d_unwrap_scalar_f64(&objs[1]).unwrap_or(default[1]),
        ]);
    }
    if let Some(inner) = v.get("value") {
        return tp2d_unwrap_vec2(inner, default);
    }
    None
}

pub(super) fn tp2d_read_vec2(
    slot: &serde_json::Map<String, Value>,
    canonical_key: &str,
    legacy_xy: (&str, &str),
    default: [f64; 2],
) -> [f64; 2] {
    if let Some(v) = slot
        .get(canonical_key)
        .and_then(|val| tp2d_unwrap_vec2(val, default))
    {
        return v;
    }
    let lx = slot.get(legacy_xy.0).and_then(tp2d_unwrap_scalar_f64);
    let ly = slot.get(legacy_xy.1).and_then(tp2d_unwrap_scalar_f64);
    if lx.is_some() || ly.is_some() {
        return [lx.unwrap_or(default[0]), ly.unwrap_or(default[1])];
    }
    default
}

pub(super) fn tp2d_write_vec2(
    slot: &mut serde_json::Map<String, Value>,
    canonical_key: &str,
    val: [f64; 2],
) {
    slot.insert(canonical_key.to_owned(), json!([val[0], val[1]]));
}

#[cfg(test)]
mod shape_plus_ui_tests {
    use super::*;

    #[test]
    fn shape_plus_paint_scope_hints_follow_group_stack_rules() {
        let payload = json!({
            "schemaVersion": 1,
            "renderVersion": 1,
            "nextId": 10,
            "contents": [
                {
                    "id": "g1",
                    "kind": "group",
                    "properties": { "name": "Group 1", "enabled": 1 },
                    "contents": [
                        { "id": "p_top", "kind": "fill", "properties": { "enabled": 1 } },
                        { "id": "r1", "kind": "rectangle", "properties": { "enabled": 1 } },
                        { "id": "f1", "kind": "fill", "properties": { "enabled": 1 } },
                        { "id": "e_unpainted", "kind": "ellipse", "properties": { "enabled": 1 } },
                        { "id": "f_disabled", "kind": "stroke", "properties": { "enabled": 0 } }
                    ]
                },
                {
                    "id": "ta_orphan",
                    "kind": "textAnimator",
                    "properties": { "enabled": 1 }
                },
                {
                    "id": "t1",
                    "kind": "text",
                    "properties": { "enabled": 1 }
                },
                {
                    "id": "ta_ok",
                    "kind": "textAnimator",
                    "properties": { "enabled": 1 }
                },
                {
                    "id": "f_root",
                    "kind": "fill",
                    "properties": { "enabled": 1 }
                }
            ]
        });
        let doc = parse_shape_plus_document(&payload);
        let scope = compute_shape_plus_paint_scope(&doc.contents, 0.0);

        let g1 = &doc.contents[0];
        // p_top is above every geometry item -> "no paths above"
        assert_eq!(
            shape_plus_scope_hint(&scope, &g1.contents[0]),
            Some("no paths above")
        );
        // r1 is painted by f1 below it -> None
        assert_eq!(shape_plus_scope_hint(&scope, &g1.contents[1]), None);
        // f1 sees r1 above it -> None
        assert_eq!(shape_plus_scope_hint(&scope, &g1.contents[2]), None);
        // e_unpainted is painted by root f_root (group paths propagate up to parent paints!)
        assert_eq!(shape_plus_scope_hint(&scope, &g1.contents[3]), None);
        // f_disabled is disabled -> None
        assert_eq!(shape_plus_scope_hint(&scope, &g1.contents[4]), None);
        // ta_orphan has no text above it -> "no text above"
        assert_eq!(
            shape_plus_scope_hint(&scope, &doc.contents[1]),
            Some("no text above")
        );
        // t1 is painted by f_root -> None
        assert_eq!(shape_plus_scope_hint(&scope, &doc.contents[2]), None);
        // ta_ok has t1 above it -> None
        assert_eq!(shape_plus_scope_hint(&scope, &doc.contents[3]), None);
        // f_root sees g1's paths and t1 -> None
        assert_eq!(shape_plus_scope_hint(&scope, &doc.contents[4]), None);

        // Without root fill, e_unpainted has only a disabled stroke below it -> "no fill or stroke"
        let mut payload_no_root_fill = payload.clone();
        payload_no_root_fill["contents"]
            .as_array_mut()
            .unwrap()
            .pop();
        let doc2 = parse_shape_plus_document(&payload_no_root_fill);
        let scope2 = compute_shape_plus_paint_scope(&doc2.contents, 0.0);
        assert_eq!(
            shape_plus_scope_hint(&scope2, &doc2.contents[0].contents[3]),
            Some("no fill or stroke")
        );
    }

    #[test]
    fn shape_plus_keyframe_toggle_insert_sort_and_eval_roundtrip() {
        let mut prop = json!(10.0);
        assert!(!sp_prop_is_animated(&prop));

        // Toggle stopwatch ON at frame 0 -> inserts keyframe at frame 0
        sp_prop_toggle_animated(&mut prop, 0.0, json!(10.0), 1);
        assert!(sp_prop_is_animated(&prop));
        assert_eq!(sp_prop_keyframe_frames(&prop), vec![0.0]);

        // Edit at frame 30 -> appends keyframe at 30
        sp_prop_set_value(&mut prop, 30.0, json!(40.0), 1);
        assert_eq!(sp_prop_keyframe_frames(&prop), vec![0.0, 30.0]);

        // Edit at frame 10 -> inserts in sorted order between 0 and 30
        sp_prop_set_value(&mut prop, 10.0, json!(20.0), 1);
        assert_eq!(sp_prop_keyframe_frames(&prop), vec![0.0, 10.0, 30.0]);

        // Midpoint between 10 (20.0) and 30 (40.0) evaluates to 30.0 via zc_render::shape_plus::eval_prop_f64
        let mid = zc_render::shape_plus::eval_prop_f64(Some(&prop), 20.0, 0.0, None);
        assert!((mid - 30.0).abs() < 1e-6, "expected 30.0, got {mid}");

        // Toggle keyframe OFF at frame 10 removes that keyframe
        sp_prop_toggle_keyframe(&mut prop, 10.0, json!(20.0), 1);
        assert_eq!(sp_prop_keyframe_frames(&prop), vec![0.0, 30.0]);

        // Toggle stopwatch OFF at frame 15 bakes evaluated value (25.0) and clears keyframes
        let baked = zc_render::shape_plus::eval_prop_f64(Some(&prop), 15.0, 0.0, None);
        assert!((baked - 25.0).abs() < 1e-6);
        sp_prop_toggle_animated(&mut prop, 15.0, json!(baked), 1);
        assert!(!sp_prop_is_animated(&prop));
        assert!(sp_prop_keyframe_frames(&prop).is_empty());
        assert!(
            (zc_render::shape_plus::eval_prop_f64(Some(&prop), 0.0, 0.0, None) - 25.0).abs() < 1e-6
        );
    }

    #[test]
    fn shape_plus_expression_set_clear_and_preserves_animation() {
        let mut prop = json!(5.0);
        sp_prop_set_expression(&mut prop, json!(5.0), Some("Math.sin(time) * 50"));
        assert_eq!(sp_prop_expression(&prop), Some("Math.sin(time) * 50"));
        assert!(!sp_prop_is_animated(&prop));

        // Clearing expression on unanimated property unwraps back to plain value
        sp_prop_set_expression(&mut prop, json!(5.0), None);
        assert_eq!(sp_prop_expression(&prop), None);
        assert_eq!(prop, json!(5.0));

        // Setting & clearing expression on an animated property preserves keyframes
        sp_prop_toggle_animated(&mut prop, 0.0, json!(5.0), 1);
        sp_prop_set_value(&mut prop, 20.0, json!(15.0), 1);
        sp_prop_set_expression(&mut prop, json!(5.0), Some("value + 1"));
        assert_eq!(sp_prop_expression(&prop), Some("value + 1"));
        assert!(sp_prop_is_animated(&prop));
        sp_prop_set_expression(&mut prop, json!(5.0), None);
        assert_eq!(sp_prop_expression(&prop), None);
        assert!(sp_prop_is_animated(&prop));
        assert_eq!(sp_prop_keyframe_frames(&prop), vec![0.0, 20.0]);
    }

    #[test]
    fn shape_plus_angle_unit_meta_matches_geometry_and_raster() {
        assert!(shape_plus_number_meta("group", "rotation").is_radians);
        assert!(shape_plus_number_meta("polystar", "rotation").is_radians);
        assert!(shape_plus_number_meta("twist", "angle").is_radians);
        assert!(shape_plus_number_meta("group", "skew").is_radians);
        assert!(shape_plus_number_meta("group", "skewAxis").is_radians);
        assert!(shape_plus_number_meta("gradientFill", "highlightAngle").is_radians);

        let trim_off = shape_plus_number_meta("trim", "offset");
        assert!(!trim_off.is_radians);
        assert_eq!(trim_off.suffix, "°");

        let rep_off = shape_plus_number_meta("repeater", "offset");
        assert!(!rep_off.is_radians);
        assert_eq!(rep_off.suffix, "");
    }

    #[test]
    fn shape_plus_prop_classification_covers_all_types() {
        assert_eq!(
            classify_shape_plus_prop("path", "path", &json!([0.0, 0.0, 0.0, 0.0, 0.0, 0.0])),
            ShapePlusPropKind::Path
        );
        assert_eq!(
            classify_shape_plus_prop("path", "closed", &json!(true)),
            ShapePlusPropKind::Bool
        );
        assert_eq!(
            classify_shape_plus_prop("gradientFill", "stops", &json!([])),
            ShapePlusPropKind::GradientStops
        );
        assert_eq!(
            classify_shape_plus_prop("stroke", "dashes", &json!([10.0, 5.0])),
            ShapePlusPropKind::Dashes
        );
        assert_eq!(
            classify_shape_plus_prop(
                "rectangle",
                "size",
                &json!({ "animated": true, "keyframes": [{ "frame": 0.0, "value": [100.0, 50.0], "tween": 1 }] })
            ),
            ShapePlusPropKind::Vec2
        );
        assert_eq!(
            classify_shape_plus_prop(
                "fill",
                "color",
                &json!({ "value": [1.0, 0.5, 0.25], "animated": false, "keyframes": [] })
            ),
            ShapePlusPropKind::Rgb
        );
    }

    #[test]
    fn text_plus_2d_animated_delay_order_and_track_matte_roundtrip() {
        let mut delay_prop = json!(0.0);
        sp_prop_toggle_animated(&mut delay_prop, 0.0, json!(0.0), 1);
        sp_prop_set_value(&mut delay_prop, 20.0, json!(10.0), 1);
        assert!(sp_prop_is_animated(&delay_prop));
        assert!((sp_eval_f64(Some(&delay_prop), 10.0, 0.0) - 5.0).abs() < 1e-6);

        let mut order_prop = json!("end");
        assert_eq!(tp2d_eval_order_at_frame(Some(&order_prop), 0.0, 4), 1);
        sp_prop_toggle_animated(&mut order_prop, 0.0, json!(1), 0);
        sp_prop_set_value(&mut order_prop, 15.0, json!(3), 0);
        assert_eq!(tp2d_eval_order_at_frame(Some(&order_prop), 5.0, 4), 1);
        assert_eq!(tp2d_eval_order_at_frame(Some(&order_prop), 15.0, 4), 3);

        // Track Matte write + read round-trip on a clip
        let mut session = Session::new();
        let t0 = session.document().video_tracks[0].id.clone();
        let _ = session.execute(Command::AddVideoTrack {
            name: Some("Matte Track".to_owned()),
        });
        let clip_id = session
            .execute(Command::AddClip {
                track_id: t0,
                kind: "text".to_owned(),
                name: Some("Title".to_owned()),
                start: 0.0,
                length: 60.0,
            })
            .expect("add text clip")["clip_id"]
            .as_str()
            .expect("clip_id")
            .to_owned();

        assert_eq!(read_clip_track_matte_mode(&session, &clip_id), 0);
        assert_eq!(read_clip_matte_source_index(&session, &clip_id), None);

        set_clip_track_matte(&mut session, &clip_id, 3, Some(1));
        assert_eq!(read_clip_track_matte_mode(&session, &clip_id), 3);
        assert_eq!(read_clip_matte_source_index(&session, &clip_id), Some(1));

        set_clip_track_matte(&mut session, &clip_id, 0, None);
        assert_eq!(read_clip_track_matte_mode(&session, &clip_id), 0);
        assert_eq!(read_clip_matte_source_index(&session, &clip_id), None);
    }
}
