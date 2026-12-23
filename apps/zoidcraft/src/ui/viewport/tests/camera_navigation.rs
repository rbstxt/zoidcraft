use super::*;

#[test]
pub(crate) fn aspect_fit_canvas_rect_centers_16_9_in_wide_and_tall_viewports() {
    let wide = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 540.0));
    let c = compute_canvas_rect(wide, 1920, 1080);
    assert!((c.width() - 960.0).abs() < 1.0);
    assert!((c.height() - 540.0).abs() < 1.0);
    assert!((c.left() - 120.0).abs() < 1.0);

    let tall = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 800.0));
    let c2 = compute_canvas_rect(tall, 1920, 1080);
    assert!((c2.width() - 640.0).abs() < 1.0);
    assert!((c2.height() - 360.0).abs() < 1.0);
    assert!((c2.top() - 220.0).abs() < 1.0);
}

#[test]
pub(crate) fn editor_camera_orbit_pan_dolly_and_projection() {
    let mut cam = EditorCameraState::new();
    let initial_dist = cam.distance();
    cam.orbit(40.0, -20.0, 1.0);
    assert!((cam.distance() - initial_dist).abs() < 1e-3);

    cam.dolly(-100.0, 1.0);
    assert!(cam.distance() < initial_dist);

    cam.pan(25.0, 15.0, 1.0);
    assert!(cam.target.length() > 0.0);

    cam.reset();
    let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
    let origin_screen = cam
        .project_world_point(Vec3::ZERO, canvas)
        .expect("origin projects in front of default camera");
    assert!((origin_screen.x - 480.0).abs() < 1.0);
    assert!((origin_screen.y - 270.0).abs() < 1.0);
}

#[test]
pub(crate) fn exponential_dolly_clamps_and_pan_is_world_scale() {
    let mut cam = EditorCameraState::new();
    let d0 = cam.distance();
    // Extreme scroll spike clamps factor to 0.5x rather than collapsing to near plane.
    cam.dolly(-10_000.0, 1.0);
    assert!((cam.distance() - d0 * 0.5).abs() < 1e-3);

    cam.reset();
    let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
    let before = cam
        .project_world_point(Vec3::ZERO, canvas)
        .expect("origin projects");
    cam.pan_viewport(40.0, -25.0, canvas.height(), 1.0);
    let after = cam
        .project_world_point(Vec3::ZERO, canvas)
        .expect("origin still projects");
    assert!((after.x - before.x - 40.0).abs() < 1.0);
    assert!((after.y - before.y - (-25.0)).abs() < 1.0);
}

#[test]
pub(crate) fn unwrapped_rotation_crosses_negative_x_without_360_jump() {
    let v_above = vec2(-100.0, -1.0);
    let v_below = vec2(-100.0, 1.0);
    let delta_ccw = unwrapped_rotation_delta(v_above, v_below).expect("non-degenerate");
    assert!(delta_ccw > 0.0 && delta_ccw < 0.05);

    let delta_cw = unwrapped_rotation_delta(v_below, v_above).expect("non-degenerate");
    assert!(delta_cw < 0.0 && delta_cw > -0.05);
}

#[test]
pub(crate) fn negative_scale_and_shift_vertical_proportional_scale_work() {
    // Negative X scale: dragging Right handle right makes |scale.x| larger (more negative),
    // without shrinking or flipping inside-out.
    let s = compute_scaled_2d(
        Transform2DHandle::Right,
        vec2(48.0, 0.0),
        GeomVec2::new(-1.0, 1.0),
        0.0,
        GeomVec2::ZERO,
        1920.0,
        1080.0,
        0.5,
        false,
    );
    assert!((s.x - (-1.1)).abs() < 1e-3);
    assert!((s.y - 1.0).abs() < 1e-3);

    // Shift + vertical drag on BottomRight corner scales both axes proportionally.
    let p = compute_scaled_2d(
        Transform2DHandle::BottomRight,
        vec2(0.0, 135.0),
        GeomVec2::new(1.0, 1.0),
        0.0,
        GeomVec2::ZERO,
        1920.0,
        1080.0,
        0.5,
        true,
    );
    assert!((p.x - 1.5).abs() < 1e-3);
    assert!((p.y - 1.5).abs() < 1e-3);
}

#[test]
pub(crate) fn eval_prop_scalar_interpolates_bezier_segments() {
    let bezier_tween = (1u16 << 8) | 1u16; // InterpolationMode::Bezier
    let prop = SessionProperty {
        animated: true,
        expression: None,
        default_value: json!(0.0),
        keyframes: vec![
            SessionKeyframe {
                frame: 0.0,
                value: json!(0.0),
                tween: 1,
                control_points: [[-10.0, 0.0], [10.0, 80.0]],
                continuous_tangent: true,
                value_kind: None,
            },
            SessionKeyframe {
                frame: 30.0,
                value: json!(100.0),
                tween: bezier_tween,
                control_points: [[-10.0, 0.0], [10.0, 0.0]],
                continuous_tangent: true,
                value_kind: None,
            },
        ],
    };
    let mid = eval_prop_scalar(&prop, 15.0, 0.0);
    // Steep positive outgoing tangent pushes midpoint significantly above linear 50.0.
    assert!(
        mid > 65.0 && mid < 95.0,
        "expected bezier curve > 65, got {mid}"
    );
}

#[test]
pub(crate) fn eval_prop_helpers_use_default_value_when_keyframes_empty() {
    let scalar_prop = SessionProperty {
        animated: false,
        expression: None,
        default_value: json!(42.5),
        keyframes: Vec::new(),
    };
    assert!((eval_prop_scalar(&scalar_prop, 10.0, 0.0) - 42.5).abs() < 1e-6);

    let vec2_prop = SessionProperty {
        animated: false,
        expression: None,
        default_value: json!([120.0, -45.0]),
        keyframes: Vec::new(),
    };
    let v2 = eval_prop_vec2(&vec2_prop, 10.0, GeomVec2::ZERO);
    assert!((v2.x - 120.0).abs() < 1e-4 && (v2.y - (-45.0)).abs() < 1e-4);

    let vec3_prop = SessionProperty {
        animated: false,
        expression: None,
        default_value: json!([10.0, 20.0, 30.0]),
        keyframes: Vec::new(),
    };
    let v3 = eval_prop_vec3(&vec3_prop, 10.0, Vec3::ZERO);
    assert!((v3.x - 10.0).abs() < 1e-4 && (v3.y - 20.0).abs() < 1e-4 && (v3.z - 30.0).abs() < 1e-4);
}

#[test]
pub(crate) fn double_click_resets_editing_camera_even_with_transform_2d_enabled() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session.selection.select_clip(clip_id, Some("scene"), false);
    session.playback.editing_camera = true;
    session.playback.transform_controls_2d = true;

    let mut state = ViewportState::new();
    state.camera.orbit(60.0, -25.0, 1.0);
    assert_ne!(state.camera, EditorCameraState::new());

    let click_pos = pos2(320.0, 180.0);
    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    let mut step = |time: f64, events: Vec<egui::Event>| -> ViewportAction {
        let mut raw = egui::RawInput {
            screen_rect: Some(screen_rect),
            time: Some(time),
            events,
            ..Default::default()
        };
        raw.focused = true;
        let mut action = ViewportAction::default();
        let mut full = ctx.run_ui(raw, |ui| {
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    action = show_viewport(ui, &mut session, &mut state, None, &palette);
                });
        });
        full.textures_delta.clear();
        action
    };

    // Frame 0: initial layout so layer hit-test knows viewport layer.
    step(0.0, vec![egui::Event::PointerMoved(click_pos)]);
    // Click 1 press + release.
    step(
        0.05,
        vec![
            egui::Event::PointerMoved(click_pos),
            egui::Event::PointerButton {
                pos: click_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    step(
        0.10,
        vec![
            egui::Event::PointerMoved(click_pos),
            egui::Event::PointerButton {
                pos: click_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    // Click 2 press + release (double-click).
    step(
        0.15,
        vec![
            egui::Event::PointerMoved(click_pos),
            egui::Event::PointerButton {
                pos: click_pos,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let release2 = step(
        0.20,
        vec![
            egui::Event::PointerMoved(click_pos),
            egui::Event::PointerButton {
                pos: click_pos,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );

    assert!(
        release2.camera_changed,
        "double-click release must reset editing camera even when 2D transform overlay is active"
    );
    assert_eq!(state.camera, EditorCameraState::new());
    assert!(!session.history.is_in_transaction());
}

#[test]
pub(crate) fn exponential_dolly_has_zero_roundtrip_drift() {
    let mut cam = EditorCameraState::new();
    let d0 = cam.distance();
    for _ in 0..40 {
        cam.dolly(12.0, 1.0);
        cam.dolly(-12.0, 1.0);
    }
    assert!(
        (cam.distance() - d0).abs() < 1e-3,
        "back-and-forth exponential dolly must not drift: before={d0}, after={}",
        cam.distance()
    );
}

#[test]
pub(crate) fn viewport_2d_zoom_at_preserves_anchor_and_reset_restores_fit() {
    let panel = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 450.0));
    let fit = compute_canvas_rect(panel, 1920, 1080);
    let anchor = pos2(600.0, 150.0);

    let mut state = ViewportState::new();
    let norm_before = vec2(
        (anchor.x - fit.center().x) / fit.width(),
        (anchor.y - fit.center().y) / fit.height(),
    );
    state.zoom_2d_at(panel, anchor, 2.0);
    assert!((state.zoom_2d - 2.0).abs() < 1e-4);
    assert!(state.is_2d_view_transformed());

    let zoomed_rect =
        Rect::from_center_size(fit.center() + state.pan_2d, fit.size() * state.zoom_2d);
    let norm_after = vec2(
        (anchor.x - zoomed_rect.center().x) / zoomed_rect.width(),
        (anchor.y - zoomed_rect.center().y) / zoomed_rect.height(),
    );
    assert!(
        (norm_before - norm_after).length() < 1e-3,
        "anchor normalized canvas coords must stay fixed across 2D zoom: before={norm_before:?}, after={norm_after:?}"
    );

    state.reset_2d_view();
    assert!((state.zoom_2d - 1.0).abs() < 1e-6);
    assert_eq!(state.pan_2d, Vec2::ZERO);
    assert!(!state.is_2d_view_transformed());
}

#[test]
pub(crate) fn headless_viewport_2d_pinch_cmd_scroll_trackpad_pan_and_cmd0_reset() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    session.playback.editing_camera = false;
    let mut state = ViewportState::new();
    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(640.0, 360.0));
    let hover = pos2(440.0, 120.0);

    let step = |session: &mut Session,
                state: &mut ViewportState,
                time: f64,
                modifiers: egui::Modifiers,
                mut events: Vec<egui::Event>|
     -> ViewportAction {
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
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

    // Frame 0: prime layer hit-test.
    let a0 = step(
        &mut session,
        &mut state,
        0.0,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(hover)],
    );
    let fit = a0.canvas_rect.expect("fit rect");

    // 1. Trackpad pinch zooms 2D canvas around hover anchor.
    let _ = step(
        &mut session,
        &mut state,
        0.016,
        egui::Modifiers::NONE,
        vec![egui::Event::PointerMoved(hover), egui::Event::Zoom(1.5)],
    );
    assert!((state.zoom_2d - 1.5).abs() < 1e-3);
    assert!(
        state.pan_2d.length() > 1.0,
        "off-center pinch must shift pan_2d to preserve anchor"
    );

    // 2. Cmd+Scroll zooms 2D canvas further (egui 0.37 folds into zoom_delta).
    let z_before_cmd = state.zoom_2d;
    let _ = step(
        &mut session,
        &mut state,
        0.032,
        egui::Modifiers::COMMAND,
        vec![
            egui::Event::PointerMoved(hover),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: vec2(0.0, 1.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::COMMAND,
            },
        ],
    );
    assert!(
        state.zoom_2d > z_before_cmd,
        "Cmd+Scroll must zoom 2D canvas in"
    );

    // 3. Two-finger trackpad scroll pans 2D canvas smoothly in X and Y.
    let pan_before = state.pan_2d;
    let z_before_pan = state.zoom_2d;
    let _ = step(
        &mut session,
        &mut state,
        0.050,
        egui::Modifiers::NONE,
        vec![
            egui::Event::PointerMoved(hover),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(18.0, -12.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Trackpad,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        (state.zoom_2d - z_before_pan).abs() < 1e-4,
        "trackpad pan must not zoom"
    );
    assert!((state.pan_2d.x - pan_before.x - 18.0).abs() < 1.0);
    assert!((state.pan_2d.y - pan_before.y - (-12.0)).abs() < 1.0);

    // 4. Cmd+0 resets 2D view back to fit.
    let a_reset = step(
        &mut session,
        &mut state,
        0.070,
        egui::Modifiers::COMMAND,
        vec![
            egui::Event::PointerMoved(hover),
            egui::Event::Key {
                key: egui::Key::Num0,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            },
        ],
    );
    assert!((state.zoom_2d - 1.0).abs() < 1e-5);
    assert_eq!(state.pan_2d, Vec2::ZERO);
    assert_eq!(a_reset.canvas_rect, Some(fit));
}
