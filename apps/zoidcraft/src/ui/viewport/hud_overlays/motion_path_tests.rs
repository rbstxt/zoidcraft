#![cfg(test)]

use super::*;

pub(crate) fn test_static_prop(v: Value) -> SessionProperty {
    SessionProperty {
        animated: false,
        expression: None,
        default_value: v,
        keyframes: Vec::new(),
    }
}

#[test]
pub(crate) fn frustum_segment_clipping_handles_front_crossing_behind_and_non_finite() {
    let cam_state = EditorCameraState::new();
    let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
    let cam = ResolvedCamera3D::from_editor_camera(&cam_state, canvas.width() / canvas.height());

    // 1. Both points in front of camera project identically to `project_world_point`.
    let a = Vec3::new(-10.0, 0.0, 0.0);
    let b = Vec3::new(10.0, 5.0, 0.0);
    let [pa, pb] = clip_and_project_3d_segment(cam.view_proj, a, b, canvas)
        .expect("in-front segment must project");
    let exp_a = cam.project_world_point(a, canvas).expect("a projects");
    let exp_b = cam.project_world_point(b, canvas).expect("b projects");
    assert!(pa.distance(exp_a) < 1e-2);
    assert!(pb.distance(exp_b) < 1e-2);

    // 2. Segment crossing behind the camera (`clip_z <= 0`) clips cleanly without NaN/Inf.
    let front = Vec3::ZERO;
    let behind = cam.eye - cam.forward * 40.0;
    assert!(cam.project_world_point(behind, canvas).is_none());
    let [p_front, p_clipped] = clip_and_project_3d_segment(cam.view_proj, front, behind, canvas)
        .expect("crossing segment must clip to near plane instead of disappearing");
    assert!(p_front.x.is_finite() && p_front.y.is_finite());
    assert!(p_clipped.x.is_finite() && p_clipped.y.is_finite());
    let exp_front = cam
        .project_world_point(front, canvas)
        .expect("front projects");
    assert!(p_front.distance(exp_front) < 1e-2);

    // 3. Both endpoints behind the camera are rejected cleanly.
    let behind_a = cam.eye - cam.forward * 15.0;
    let behind_b = cam.eye - cam.forward * 60.0;
    assert!(clip_and_project_3d_segment(cam.view_proj, behind_a, behind_b, canvas).is_none());

    // 4. Non-finite inputs never panic.
    assert!(clip_and_project_3d_segment(cam.view_proj, Vec3::NAN, b, canvas).is_none());
    assert!(clip_and_project_3d_segment(cam.view_proj, a, Vec3::INFINITY, canvas).is_none());
}

#[test]
pub(crate) fn camera_plane_unprojection_drag_delta_tracks_screen_delta_and_parent_transform() {
    let canvas = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, 540.0));
    let editor_cam = ResolvedCamera3D::from_editor_camera(
        &EditorCameraState::new(),
        canvas.width() / canvas.height(),
    );

    // Identity parent transform: dragging in screen space maps back to exact target pixels.
    let orig_local = Vec3::new(12.0, -5.0, 8.0);
    let start_px = editor_cam
        .project_world_point(orig_local, canvas)
        .expect("orig projects");
    let end_px = start_px + vec2(48.0, -30.0);
    let delta = unproject_motion_path_drag_3d(
        &editor_cam,
        Mat4::IDENTITY,
        orig_local,
        start_px,
        end_px,
        canvas,
    )
    .expect("unprojection succeeds");
    let moved_px = editor_cam
        .project_world_point(orig_local + delta, canvas)
        .expect("moved projects");
    assert!(
        moved_px.distance(end_px) < 0.5,
        "expected {end_px:?}, got {moved_px:?}"
    );

    // Nested rotated + scaled parent group transform.
    let parent_world = Transform3D {
        position: Vec3::new(10.0, 4.0, -6.0),
        rotation: Vec3::new(0.2, PI * 0.5, -0.15),
        scale: Vec3::new(2.0, 1.5, 0.75),
        euler_order: GeomEulerOrder::YXZ,
    }
    .to_matrix();
    let world_orig = parent_world.transform_point3(orig_local);
    let p_start = editor_cam
        .project_world_point(world_orig, canvas)
        .expect("parented orig projects");
    let p_end = p_start + vec2(-36.0, 22.0);
    let local_delta = unproject_motion_path_drag_3d(
        &editor_cam,
        parent_world,
        orig_local,
        p_start,
        p_end,
        canvas,
    )
    .expect("parented unprojection succeeds");
    let world_moved = parent_world.transform_point3(orig_local + local_delta);
    let p_moved = editor_cam
        .project_world_point(world_moved, canvas)
        .expect("parented moved projects");
    assert!(
        p_moved.distance(p_end) < 0.5,
        "parented drag mismatch: expected {p_end:?}, got {p_moved:?}"
    );

    // Scene camera (orthographic) unprojection also tracks screen delta accurately.
    let mut cam_props = BTreeMap::new();
    cam_props.insert("enabled".to_owned(), test_static_prop(json!(1)));
    cam_props.insert("active".to_owned(), test_static_prop(json!(1)));
    cam_props.insert("camera.kind".to_owned(), test_static_prop(json!(1)));
    cam_props.insert(
        "position".to_owned(),
        test_static_prop(json!([0.0, 0.0, 80.0])),
    );
    cam_props.insert(
        "rotation".to_owned(),
        test_static_prop(json!([0.0, 0.0, 0.0])),
    );
    cam_props.insert("scale".to_owned(), test_static_prop(json!([1.0, 1.0, 1.0])));
    cam_props.insert("zoom".to_owned(), test_static_prop(json!(1.0)));
    let ortho_clip = SessionClip {
        id: "clip-ortho".to_owned(),
        kind: "scene".to_owned(),
        name: "Scene".to_owned(),
        start: 0.0,
        length: 120.0,
        time_start: 0.0,
        time_end: 120.0,
        time_animated: false,
        media_length: None,
        source_clip_id: None,
        cut: [0.0; 2],
        properties: BTreeMap::new(),
        objects_3d: vec![SessionObject3D {
            id: "ortho-cam".to_owned(),
            parent_id: None,
            kind: "camera".to_owned(),
            name: "Ortho".to_owned(),
            source_id: None,
            properties: cam_props,
        }],
        effects: Vec::new(),
    };
    let scene_cam = ResolvedCamera3D::from_scene_clip(&ortho_clip, 0.0, 1920.0, 1080.0);
    let o_start = scene_cam
        .project_world_point(orig_local, canvas)
        .expect("ortho orig projects");
    let o_end = o_start + vec2(30.0, 18.0);
    let o_delta = unproject_motion_path_drag_3d(
        &scene_cam,
        Mat4::IDENTITY,
        orig_local,
        o_start,
        o_end,
        canvas,
    )
    .expect("ortho unprojection succeeds");
    let o_moved = scene_cam
        .project_world_point(orig_local + o_delta, canvas)
        .expect("ortho moved projects");
    assert!(o_moved.distance(o_end) < 0.5);

    // Singular parent matrix returns `None` cleanly.
    let singular = Mat4::from_scale(Vec3::ZERO);
    assert!(
        unproject_motion_path_drag_3d(&editor_cam, singular, orig_local, start_px, end_px, canvas)
            .is_none()
    );

    // Shift axis constraint locks strictly to dominant axis.
    let (c3, ax3) = constrain_motion_path_delta(Vec3::new(3.0, -12.0, 5.0), true, true);
    assert_eq!(ax3, Some(1));
    assert_eq!(c3, Vec3::new(0.0, -12.0, 0.0));
    let (c2, ax2) = constrain_motion_path_delta(Vec3::new(9.0, -4.0, 20.0), false, true);
    assert_eq!(ax2, Some(0));
    assert_eq!(c2, Vec3::new(9.0, 0.0, 0.0));
}

#[test]
pub(crate) fn motion_path_sample_density_and_velocity_tick_spacing() {
    // Exact per-frame tick dots for normal spans (strictly interior to `(0, 30)`).
    let ticks_30 = motion_path_tick_frames(0.0, 30.0, 30.0);
    assert_eq!(ticks_30.len(), 29);
    assert!((ticks_30[0] - 1.0).abs() < 1e-9);
    assert!((ticks_30[28] - 29.0).abs() < 1e-9);

    // Long spans remain strictly bounded to `MOTION_PATH_MAX_TICKS` / `MOTION_PATH_MAX_SAMPLES`.
    let long_ticks = motion_path_tick_frames(0.0, 2400.0, 2400.0);
    assert!(!long_ticks.is_empty() && long_ticks.len() <= MOTION_PATH_MAX_TICKS);
    let long_samples = motion_path_sample_frames(0.0, 2400.0, 2400.0);
    assert!(long_samples.len() <= MOTION_PATH_MAX_SAMPLES + 1);
    assert!((long_samples[0] - 0.0).abs() < 1e-9);
    assert!((long_samples[long_samples.len() - 1] - 2400.0).abs() < 1e-9);

    // Eased/Bezier curve produces non-uniform spacing between per-frame dots (speed visualization).
    let bezier_tween = to_bezier_tween(1);
    let kfs = vec![
        MotionPathKeyframe {
            frame: 0.0,
            value: Vec3::ZERO,
            tween: 1,
            control_points: [[-10.0, 0.0], [22.0, 0.0]],
            continuous_tangent: true,
        },
        MotionPathKeyframe {
            frame: 30.0,
            value: Vec3::new(100.0, 0.0, 0.0),
            tween: bezier_tween,
            control_points: [[-2.0, 0.0], [10.0, 0.0]],
            continuous_tangent: true,
        },
    ];
    let p0 = eval_motion_path_at(&kfs, 0.0).expect("p0");
    let p1 = eval_motion_path_at(&kfs, 1.0).expect("p1");
    let p28 = eval_motion_path_at(&kfs, 28.0).expect("p28");
    let p29 = eval_motion_path_at(&kfs, 29.0).expect("p29");
    let slow_step = (p1 - p0).length();
    let fast_step = (p29 - p28).length();
    assert!(
        fast_step > slow_step * 2.0,
        "ease-in curve must space late ticks much wider than early ticks: slow={slow_step}, fast={fast_step}"
    );
}

#[test]
pub(crate) fn collect_motion_path_handles_clip_start_offset_and_all_3d_object_kinds() {
    let mut session = Session::new();
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session.execute(Command::MoveClip {
        clip_id: clip_id.clone(),
        target_track_id: None,
        start: 24.0,
    });
    let _ = session
        .selection
        .select_clip(clip_id.clone(), Some("scene"), false);

    // Add parent Group + animated child Camera, Light, Text3D.
    let group_id = session
        .execute(Command::AddObject3D {
            clip_id: clip_id.clone(),
            parent_id: None,
            kind: "group".to_owned(),
            name: Some("Rig".to_owned()),
        })
        .expect("add group")["object_id"]
        .as_str()
        .expect("group id")
        .to_owned();
    let cam_id = session
        .execute(Command::AddObject3D {
            clip_id: clip_id.clone(),
            parent_id: Some(group_id.clone()),
            kind: "camera".to_owned(),
            name: Some("OrbitCam".to_owned()),
        })
        .expect("add camera")["object_id"]
        .as_str()
        .expect("cam id")
        .to_owned();
    let _ = session.execute(Command::SetKeyframe {
        target_id: cam_id.clone(),
        property: "position".to_owned(),
        frame: 0.0,
        value: json!([0.0, 10.0, 50.0]),
        tween: Some(1),
    });
    let _ = session.execute(Command::SetKeyframe {
        target_id: cam_id.clone(),
        property: "position".to_owned(),
        frame: 30.0,
        value: json!([30.0, 10.0, 50.0]),
        tween: Some(1),
    });
    let _ = session
        .selection
        .select_object_3d(cam_id.clone(), "camera", false);

    // Before clip start (frame 10 < 24): path is hidden for inactive clip.
    session.playback.current_frame = 10.0;
    assert!(collect_active_motion_path(&session).is_none());

    // Inside clip span (frame 36 -> local 12): path is collected with exact `frame_offset = 24`.
    session.playback.current_frame = 36.0;
    let target = collect_active_motion_path(&session).expect("active 3D camera path");
    assert!(target.is_3d);
    assert_eq!(target.target_id, cam_id);
    assert_eq!(target.parent_id.as_deref(), Some(group_id.as_str()));
    assert!((target.frame_offset - 24.0).abs() < 1e-9);
    assert_eq!(target.keyframes.len(), 2);
}

#[test]
pub(crate) fn headless_motion_path_3d_click_to_seek_and_undoable_keyframe_drag() {
    let ctx = egui::Context::default();
    let palette = ThemePalette::default();
    let mut session = Session::new();
    let _ = session.execute(Command::EnablePlugin {
        plugin_id: "motion-path".to_owned(),
    });
    let clip_id = session.document().video_tracks[0].clips[0].id.clone();
    let _ = session.execute(Command::MoveClip {
        clip_id: clip_id.clone(),
        target_track_id: None,
        start: 10.0,
    });
    session.playback.current_frame = 10.0;
    let _ = session
        .selection
        .select_clip(clip_id.clone(), Some("scene"), false);
    session.playback.editing_camera = true;

    let obj_id = session
        .execute(Command::AddObject3D {
            clip_id: clip_id.clone(),
            parent_id: None,
            kind: "box".to_owned(),
            name: Some("AnimatedCube".to_owned()),
        })
        .expect("add box")["object_id"]
        .as_str()
        .expect("obj id")
        .to_owned();
    let _ = session.execute(Command::SetKeyframe {
        target_id: obj_id.clone(),
        property: "position".to_owned(),
        frame: 0.0,
        value: json!([0.0, 0.0, 0.0]),
        tween: Some(1),
    });
    let _ = session.execute(Command::SetKeyframe {
        target_id: obj_id.clone(),
        property: "position".to_owned(),
        frame: 30.0,
        value: json!([20.0, 0.0, 0.0]),
        tween: Some(1),
    });
    let _ = session
        .selection
        .select_object_3d(obj_id.clone(), "box", false);

    let mut state = ViewportState::new();
    state.motion_path_visible = true;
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

    let cam = ResolvedCamera3D::from_editor_camera(&state.camera, 640.0 / 360.0);
    let kf30_screen = cam
        .project_world_point(Vec3::new(20.0, 0.0, 0.0), screen_rect)
        .expect("kf30 projects");

    // Prime layout.
    step(
        &mut session,
        &mut state,
        0.0,
        vec![egui::Event::PointerMoved(kf30_screen)],
    );

    // 1. Plain click on F30 keyframe diamond jumps playhead to `clip.start (10) + 30 = 40`.
    step(
        &mut session,
        &mut state,
        0.02,
        vec![
            egui::Event::PointerMoved(kf30_screen),
            egui::Event::PointerButton {
                pos: kf30_screen,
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
        vec![
            egui::Event::PointerMoved(kf30_screen),
            egui::Event::PointerButton {
                pos: kf30_screen,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(
        (session.playback.current_frame - 40.0).abs() < 1e-6,
        "clicking keyframe diamond must seek to timeline frame 40, got {}",
        session.playback.current_frame
    );
    assert!(!session.history.is_in_transaction());

    // 2. Drag F30 keyframe diamond in Editing Camera mode and verify undo restores `[20, 0, 0]`.
    let drag_end = kf30_screen + vec2(36.0, -24.0);
    step(
        &mut session,
        &mut state,
        0.06,
        vec![
            egui::Event::PointerMoved(kf30_screen),
            egui::Event::PointerButton {
                pos: kf30_screen,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let drag_act = step(
        &mut session,
        &mut state,
        0.08,
        vec![egui::Event::PointerMoved(drag_end)],
    );
    assert!(drag_act.transform_modified);
    step(
        &mut session,
        &mut state,
        0.10,
        vec![
            egui::Event::PointerMoved(drag_end),
            egui::Event::PointerButton {
                pos: drag_end,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    assert!(!session.history.is_in_transaction());

    let after_drag = collect_active_motion_path(&session)
        .expect("path after drag")
        .keyframes[1]
        .value;
    assert!(
        (after_drag - Vec3::new(20.0, 0.0, 0.0)).length() > 1.0,
        "3D keyframe drag must move position, got {after_drag:?}"
    );

    let _ = session.execute(Command::Undo);
    let after_undo = collect_active_motion_path(&session)
        .expect("path after undo")
        .keyframes[1]
        .value;
    assert!(
        (after_undo - Vec3::new(20.0, 0.0, 0.0)).length() < 1e-3,
        "undo must restore original keyframe [20, 0, 0], got {after_undo:?}"
    );

    // 3. Also verify active Scene Camera projection + keyframe drag (`editing_camera = false`).
    session.playback.editing_camera = false;
    let clip_ref = &session.document().video_tracks[0].clips[0];
    let scene_cam = ResolvedCamera3D::from_scene_clip(clip_ref, 30.0, 1920.0, 1080.0);
    let scene_kf30 = scene_cam
        .project_world_point(Vec3::new(20.0, 0.0, 0.0), screen_rect)
        .expect("kf30 projects through scene camera");
    let scene_drag_end = scene_kf30 + vec2(30.0, 18.0);
    step(
        &mut session,
        &mut state,
        0.12,
        vec![egui::Event::PointerMoved(scene_kf30)],
    );
    step(
        &mut session,
        &mut state,
        0.14,
        vec![
            egui::Event::PointerMoved(scene_kf30),
            egui::Event::PointerButton {
                pos: scene_kf30,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let scene_drag_act = step(
        &mut session,
        &mut state,
        0.16,
        vec![egui::Event::PointerMoved(scene_drag_end)],
    );
    assert!(scene_drag_act.transform_modified);
    step(
        &mut session,
        &mut state,
        0.18,
        vec![
            egui::Event::PointerMoved(scene_drag_end),
            egui::Event::PointerButton {
                pos: scene_drag_end,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ],
    );
    let after_scene_drag = collect_active_motion_path(&session)
        .expect("path after scene cam drag")
        .keyframes[1]
        .value;
    assert!(
        (after_scene_drag - Vec3::new(20.0, 0.0, 0.0)).length() > 1.0,
        "Scene Camera 3D keyframe drag must move position, got {after_scene_drag:?}"
    );
    assert!(!session.history.is_in_transaction());
}
