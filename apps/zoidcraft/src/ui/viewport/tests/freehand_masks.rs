use super::*;

#[test]
pub(crate) fn freehand_mask_auto_closes_and_coalesced_vertex_drag_updates_mask() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session
        .selection
        .select_clip(clip_id.clone(), Some("scene"), false);
    session.playback.editing_camera = false;

    let mut state = ViewportState::new();
    state.active_draw_tool = Some(2); // Freehand / Quick Shape tool
    state.quick_shape_kind = QuickShapeKind::Freehand;

    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    let step = |session: &mut Session,
                state: &mut ViewportState,
                time: f64,
                events: Vec<egui::Event>|
     -> ViewportAction {
        let raw = egui::RawInput {
            screen_rect: Some(screen_rect),
            time: Some(time),
            events,
            focused: true,
            ..Default::default()
        };
        let mut action = ViewportAction::default();
        let mut full = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    action = show_viewport(ui, session, state, None, &palette);
                });
        });
        full.textures_delta.clear();
        action
    };

    // Draw an OPEN freehand stroke on a non-Shape+ layer (endpoints far apart).
    let p0 = pos2(150.0, 120.0);
    let p1 = pos2(260.0, 120.0);
    let p2 = pos2(260.0, 220.0);
    step(
        &mut session,
        &mut state,
        0.0,
        vec![egui::Event::PointerMoved(p0)],
    );
    step(
        &mut session,
        &mut state,
        0.02,
        vec![
            egui::Event::PointerMoved(p0),
            egui::Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    step(
        &mut session,
        &mut state,
        0.04,
        vec![egui::Event::PointerMoved(p1)],
    );
    step(
        &mut session,
        &mut state,
        0.06,
        vec![egui::Event::PointerMoved(p2)],
    );
    let commit_act = step(
        &mut session,
        &mut state,
        0.08,
        vec![
            egui::Event::PointerMoved(p2),
            egui::Event::PointerButton {
                pos: p2,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(commit_act.transform_modified);
    let contours = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
    assert_eq!(contours.len(), 1);
    assert!(
        contours[0].closed,
        "Freehand Layer Mask must auto-close on commit so it forms a valid filled mask"
    );

    // Switch to Bezier vertex edit tool and perform a coalesced press+move drag on vertex 0.
    state.active_draw_tool = Some(1);
    let v0_before = contours[0].vertices[0].point;
    let v0_screen = pos2((v0_before[0] / 3.0) as f32, (v0_before[1] / 3.0) as f32);
    let drag_to = pos2(v0_screen.x + 30.0, v0_screen.y + 18.0);
    step(
        &mut session,
        &mut state,
        0.10,
        vec![egui::Event::PointerMoved(v0_screen)],
    );
    let coalesced_act = step(
        &mut session,
        &mut state,
        0.12,
        vec![
            egui::Event::PointerButton {
                pos: v0_screen,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerMoved(drag_to),
        ],
    );
    step(
        &mut session,
        &mut state,
        0.14,
        vec![egui::Event::PointerButton {
            pos: drag_to,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(coalesced_act.transform_modified);
    let after = collect_editable_contours_for_clip(&session, &clip_id, 0.0);
    let v0_after = after[0].vertices[0].point;
    assert!(
        (v0_after[0] - v0_before[0] - 90.0).abs() < 4.0
            && (v0_after[1] - v0_before[1] - 54.0).abs() < 4.0,
        "Layer mask vertex must move cleanly on coalesced press+drag (before={v0_before:?}, after={v0_after:?})"
    );
}

#[test]
pub(crate) fn discrete_wheel_2d_zoom_step_is_gentle() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    session.playback.editing_camera = false;
    let mut state = ViewportState::new();
    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 450.0));
    let hover = pos2(400.0, 225.0);

    let step =
        |session: &mut Session, state: &mut ViewportState, time: f64, events: Vec<egui::Event>| {
            let raw = egui::RawInput {
                screen_rect: Some(screen_rect),
                time: Some(time),
                events,
                focused: true,
                ..Default::default()
            };
            let mut full = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let _ = show_viewport(ui, session, state, None, &palette);
                    });
            });
            full.textures_delta.clear();
        };

    step(
        &mut session,
        &mut state,
        0.0,
        vec![egui::Event::PointerMoved(hover)],
    );
    step(
        &mut session,
        &mut state,
        0.02,
        vec![
            egui::Event::PointerMoved(hover),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        state.zoom_2d > 1.02 && state.zoom_2d <= 1.25,
        "Single discrete wheel tick must zoom gently (~1.05x-1.22x), got {:.3}x",
        state.zoom_2d
    );
}

#[test]
pub(crate) fn freehand_mask_commit_preserves_single_active_tool_without_dual_highlight() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session
        .selection
        .select_clip(clip_id.clone(), Some("scene"), false);
    session.playback.editing_camera = false;
    // Start with 2D transform controls enabled to ensure entering/committing Freehand
    // never leaves both 2D Transform and Freehand highlighted simultaneously.
    session.playback.transform_controls_2d = true;

    let mut state = ViewportState::new();
    state.active_draw_tool = Some(2);
    state.quick_shape_kind = QuickShapeKind::Freehand;

    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    let step = |session: &mut Session,
                state: &mut ViewportState,
                time: f64,
                events: Vec<egui::Event>|
     -> ViewportAction {
        let raw = egui::RawInput {
            screen_rect: Some(screen_rect),
            time: Some(time),
            events,
            focused: true,
            ..Default::default()
        };
        let mut action = ViewportAction::default();
        let mut full = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    action = show_viewport(ui, session, state, None, &palette);
                });
        });
        full.textures_delta.clear();
        action
    };

    let p0 = pos2(160.0, 120.0);
    let p1 = pos2(260.0, 140.0);
    let p2 = pos2(220.0, 220.0);
    step(
        &mut session,
        &mut state,
        0.0,
        vec![egui::Event::PointerMoved(p0)],
    );
    step(
        &mut session,
        &mut state,
        0.02,
        vec![
            egui::Event::PointerMoved(p0),
            egui::Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    step(
        &mut session,
        &mut state,
        0.04,
        vec![egui::Event::PointerMoved(p1)],
    );
    let act = step(
        &mut session,
        &mut state,
        0.06,
        vec![
            egui::Event::PointerMoved(p2),
            egui::Event::PointerButton {
                pos: p2,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(act.transform_modified);
    assert_eq!(
        state.active_draw_tool,
        Some(2),
        "Freehand commit must stay cleanly on Freehand tool (`Some(2)`)"
    );
    assert!(
        !session.playback.transform_controls_2d,
        "2D transform controls must not stay dual-highlighted alongside active Freehand tool"
    );
    assert!(
        state.selected_path_vertex.is_none(),
        "Freehand commit must not leave Bezier-edit vertex handles active while in Freehand mode"
    );

    // Re-enabling 2D transform controls must cleanly exit the draw tool (mutually exclusive).
    session.playback.transform_controls_2d = true;
    step(&mut session, &mut state, 0.08, vec![]);
    assert_eq!(state.active_draw_tool, None);
    assert!(session.playback.transform_controls_2d);
}
