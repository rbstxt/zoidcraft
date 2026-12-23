use super::*;

#[test]
pub(crate) fn safe_guides_geometry_computes_exact_action_title_thirds_and_center() {
    let canvas = Rect::from_min_size(pos2(100.0, 50.0), vec2(960.0, 540.0));
    let g = compute_safe_guides(canvas);
    assert!((g.action_safe.width() - 960.0 * 0.90).abs() < 1e-3);
    assert!((g.action_safe.height() - 540.0 * 0.90).abs() < 1e-3);
    assert!((g.title_safe.width() - 960.0 * 0.80).abs() < 1e-3);
    assert!((g.title_safe.height() - 540.0 * 0.80).abs() < 1e-3);
    assert!((g.center.x - 580.0).abs() < 1e-3);
    assert!((g.center.y - 320.0).abs() < 1e-3);
    assert!((g.thirds_x[0] - (100.0 + 320.0)).abs() < 1e-3);
    assert!((g.thirds_x[1] - (100.0 + 640.0)).abs() < 1e-3);
    assert!((g.thirds_y[0] - (50.0 + 180.0)).abs() < 1e-3);
    assert!((g.thirds_y[1] - (50.0 + 360.0)).abs() < 1e-3);
}

#[test]
pub(crate) fn gizmo_3d_and_wireframes_hidden_when_editing_camera_is_off() {
    let mut session = Session::new();
    let vtrack = session.document().video_tracks[0].id.clone();
    let clip_id = session
        .execute(Command::AddClip {
            track_id: vtrack,
            kind: "scene".to_owned(),
            name: Some("Scene".to_owned()),
            start: 0.0,
            length: 120.0,
        })
        .unwrap()["clip_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let text_id = session
        .execute(Command::AddObject3D {
            clip_id: clip_id.clone(),
            kind: "Text3D".to_owned(),
            name: Some("Text".to_owned()),
            parent_id: None,
        })
        .unwrap()["object_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let _ = session.selection.select_clip(clip_id, Some("scene"), false);
    let _ = session
        .selection
        .select_object_3d(text_id.clone(), "Text3D", false);

    // Editing Camera OFF (clean final preview mode): 3D gizmos must NOT appear or respond to drag.
    session.playback.editing_camera = false;
    let ctx = egui::Context::default();
    let mut vp = ViewportState::new();
    let palette = ThemePalette::default();
    let panel_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 450.0));
    let mut raw = egui::RawInput {
        screen_rect: Some(panel_rect),
        ..Default::default()
    };
    let mut out_off = ctx.run_ui(raw.clone(), |ui| {
        let _ = show_viewport(ui, &mut session, &mut vp, None, &palette);
    });
    out_off.textures_delta.clear();
    let has_gizmo_axis_label_off = out_off.shapes.iter().any(|cs| {
        matches!(&cs.shape, Shape::Text(ts) if matches!(ts.galley.text(), "X" | "Y" | "Z" | "W" | "World"))
    });
    assert!(
        !has_gizmo_axis_label_off,
        "3D gizmo arrows and W/World HUD must NOT render when Editing Camera is OFF"
    );

    // Editing Camera ON: 3D gizmo arrows and W/World HUD MUST render.
    session.playback.editing_camera = true;
    raw.time = Some(0.1);
    let mut out_on = ctx.run_ui(raw, |ui| {
        let _ = show_viewport(ui, &mut session, &mut vp, None, &palette);
    });
    out_on.textures_delta.clear();
    let has_gizmo_axis_label_on = out_on.shapes.iter().any(|cs| {
        matches!(&cs.shape, Shape::Text(ts) if matches!(ts.galley.text(), "X" | "Y" | "Z" | "W"))
    });
    assert!(
        has_gizmo_axis_label_on,
        "3D gizmo arrows and W HUD must render when Editing Camera is ON"
    );
}

#[test]
pub(crate) fn editor_cam_dropdown_opens_on_primary_click_without_double_toggle() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session.selection.select_clip(clip_id, Some("scene"), false);
    session.playback.editing_camera = true;

    let mut state = ViewportState::new();
    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 450.0));
    // Camera Switcher button sits at x = 8 + 72 + 1 + 46 + 1 = 128..242, y = 8..30.
    let cam_btn = pos2(180.0, 19.0);

    let run =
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
            full.shapes
        };

    let _ = run(
        &mut session,
        &mut state,
        0.0,
        vec![egui::Event::PointerMoved(cam_btn)],
    );
    let _ = run(
        &mut session,
        &mut state,
        0.02,
        vec![
            egui::Event::PointerMoved(cam_btn),
            egui::Event::PointerButton {
                pos: cam_btn,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let _ = run(
        &mut session,
        &mut state,
        0.04,
        vec![
            egui::Event::PointerMoved(cam_btn),
            egui::Event::PointerButton {
                pos: cam_btn,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    // egui::Popup runs an invisible sizing pass on the opening frame and paints visibly on the next frame.
    let shapes = run(
        &mut session,
        &mut state,
        0.06,
        vec![egui::Event::PointerMoved(cam_btn)],
    );
    let has_menu_item = shapes.iter().any(|cs| {
        matches!(&cs.shape, Shape::Text(ts) if ts.galley.text().contains("Active Scene Camera"))
    });
    assert!(
        has_menu_item,
        "Clicking Editor Cam dropdown must open Camera Switcher menu"
    );
}

#[test]
pub(crate) fn force_refresh_and_fps_overlay_and_safe_guides_individual_toggles() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session.selection.select_clip(clip_id, Some("scene"), false);
    session.playback.editing_camera = true;
    session.playback.speed = 1.0;

    let mut state = ViewportState::new();
    assert!(state.show_fps_overlay, "show_fps_overlay defaults true");

    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 450.0));
    let run = |session: &mut Session, state: &mut ViewportState, time: f64| {
        let raw = egui::RawInput {
            screen_rect: Some(screen_rect),
            time: Some(time),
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
        (action, full.shapes)
    };

    let (_, shapes_fps_on) = run(&mut session, &mut state, 0.0);
    assert!(
        shapes_fps_on
            .iter()
            .any(|cs| matches!(&cs.shape, Shape::Text(ts) if ts.galley.text().contains("fps"))),
        "FPS badge renders when show_fps_overlay is true"
    );

    // Toggle Editing Camera OFF and hide FPS overlay.
    session.playback.editing_camera = false;
    session.playback.speed = 0.0;
    state.show_fps_overlay = false;
    let (act_toggle, shapes_fps_off) = run(&mut session, &mut state, 0.05);
    assert!(
        act_toggle.force_refresh,
        "Toggling Editing Camera must set action.force_refresh = true"
    );
    assert!(
        !shapes_fps_off
            .iter()
            .any(|cs| matches!(&cs.shape, Shape::Text(ts) if ts.galley.text().contains("fps"))),
        "FPS badge must hide when show_fps_overlay is false"
    );

    // Individual Action Safe (90%) guide renders without Title Safe (80%) and label sits at bottom-left.
    state.show_safe_guides = true;
    state.safe_guides = SafeGuideOptions {
        action_safe: true,
        title_safe: false,
        rule_of_thirds: false,
        center_crosshair: false,
    };
    let (_, shapes_guides) = run(&mut session, &mut state, 0.10);
    let mut found_90 = false;
    let mut found_80 = false;
    for cs in &shapes_guides {
        if let Shape::Text(ts) = &cs.shape {
            if ts.galley.text() == "90%" {
                found_90 = true;
                assert!(
                    ts.pos.y > 100.0,
                    "90% Action Safe label must sit clear of the top-left HUD bar (y={})",
                    ts.pos.y
                );
            }
            if ts.galley.text() == "80%" {
                found_80 = true;
            }
        }
    }
    assert!(
        found_90,
        "Action Safe 90% guide label must render when enabled"
    );
    assert!(
        !found_80,
        "Title Safe 80% guide label must stay hidden when individually disabled"
    );
}
