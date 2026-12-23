//! project export tests.

use super::*;

#[test]
fn disconnected_export_worker_reports_error_and_unblocks_session() {
    let (tx, rx) = mpsc::channel::<ExportWorkerEvent>();
    let cancel = Arc::new(AtomicBool::new(false));
    let handle = thread::spawn(move || {
        let _tx = tx;
        // Simulate abrupt worker exit/panic without sending ExportWorkerEvent::Finished.
    });
    let _ = handle.join();

    let job = ActiveExportJob {
        cancel,
        rx,
        handle: None,
        started_at: Instant::now(),
        queue_job_id: None,
        label: "test export".to_owned(),
        bitrate_context: None,
    };
    let mut status = ExportStatus {
        exporting: true,
        ..ExportStatus::default()
    };
    let res = poll_export_job(&job, &mut status);
    assert!(
        matches!(res, Some(Err(ref msg)) if msg.contains("terminated unexpectedly")),
        "expected disconnected worker error, got {res:?}"
    );
}

/// Waits for the background save as the window would.
fn finish_project_save(app: &mut ZoidCraftApp) {
    let ctx = egui::Context::default();
    let started = Instant::now();
    while app.pending_project_save.is_some() {
        assert!(started.elapsed() < Duration::from_secs(60), "save hangs");
        app.poll_pending_project_save(&ctx);
        thread::sleep(Duration::from_millis(2));
    }
}

fn rename_project(app: &mut ZoidCraftApp, name: &str) {
    let name = name.to_owned();
    app.session
        .execute(Command::SetProjectName { name })
        .unwrap();
}

#[test]
fn a_save_that_ends_after_another_project_opened_leaves_that_one_alone() {
    let dir = std::env::temp_dir().join(format!("zc_save_detach_{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let (first, second) = (dir.join("first.zcraft"), dir.join("second.zcraft"));
    let mut app = make_headless_app_for_test();
    assert!(app.start_project_save_to_path(&first, true));
    app.load_project_into_session(Session::new().to_project(), Some(second.clone()));
    finish_project_save(&mut app);
    assert!(first.is_file(), "the first project is still written");
    assert_eq!(app.current_file.as_deref(), Some(second.as_path()));

    assert!(app.start_project_save_to_path(&first, true));
    app.perform_new_project();
    finish_project_save(&mut app);
    assert_eq!(app.current_file, None);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn editing_during_a_save_keeps_the_save_and_the_unsaved_mark() {
    let dir = std::env::temp_dir().join(format!("zc_save_edit_{}", Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("project.zcraft");
    let mut app = make_headless_app_for_test();
    rename_project(&mut app, "saved");
    assert!(app.start_project_save_to_path(&path, true));
    rename_project(&mut app, "later");
    finish_project_save(&mut app);
    assert_eq!(app.current_file.as_deref(), Some(path.as_path()));
    assert!(app.session.is_dirty(), "the later edit is not in the file");
    assert_eq!(load_zcraft(&path).unwrap().name, "saved");
    app.session.execute(Command::Undo).unwrap();
    assert!(!app.session.is_dirty(), "undo returns to the saved state");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn save_without_assets_rejects_overwriting_current_project_file() {
    let dir = std::env::temp_dir();
    let current = dir.join("zoidcraft_current_test.zcraft");
    let separate = dir.join("zoidcraft_current_test-no-assets.zcraft");

    assert!(
        validate_save_without_assets_target(Some(&current), &current).is_err(),
        "saving without assets over the active project file must be refused"
    );
    assert!(
        validate_save_without_assets_target(Some(&current), &separate).is_ok(),
        "saving without assets to a distinct path must be allowed"
    );
    assert!(
        validate_save_without_assets_target(None, &current).is_ok(),
        "saving without assets when no current file exists must be allowed"
    );
}

#[test]
fn media_import_transaction_marks_session_dirty_and_undoes_cleanly() {
    let mut session = Session::new();
    session.mark_saved();
    assert!(!session.is_dirty());

    session
        .begin_transaction("Import logo.png")
        .expect("begin import tx");
    let asset_id =
        session
            .project
            .insert_binary_asset(AssetKind::Image, "logo.png", vec![1, 2, 3, 4]);
    session.project.media.push(MediaItem {
        id: Uuid::new_v4(),
        name: "logo.png".to_owned(),
        asset_id: Some(asset_id.clone()),
        kind: AssetKind::Image,
        preserved: BTreeMap::new(),
    });
    assert!(session.commit_transaction(true).expect("commit import tx"));

    assert!(
        session.is_dirty(),
        "media-only import must mark session dirty so unsaved-changes prompt triggers"
    );
    assert!(session.project.assets.contains_key(&asset_id));

    session.execute(Command::Undo).expect("undo media import");
    assert!(!session.is_dirty());
    assert!(!session.project.assets.contains_key(&asset_id));
}

#[test]
fn destructive_action_backup_writes_verified_restore_point_off_ui_thread() {
    let mut app = make_headless_app_for_test();
    let dir = std::env::temp_dir().join(format!("zoidcraft-backup-test-{}", Uuid::new_v4()));
    app.recovery_dir = dir.clone();
    app.session
        .execute(Command::SetProjectName {
            name: "Important work".to_owned(),
        })
        .expect("mark project dirty");

    assert!(
        app.backup_before_unsaved_action(PendingUnsavedAction::NewProject),
        "dirty replacement must start a restore-point backup"
    );
    let pending = app
        .pending_restore_point_backup
        .take()
        .expect("backup worker state");
    assert!(matches!(
        pending.continuation,
        RestorePointContinuation::UnsavedAction(PendingUnsavedAction::NewProject)
    ));
    let info = pending
        .rx
        .recv_timeout(Duration::from_secs(5))
        .expect("backup worker completes")
        .expect("backup snapshot writes");
    assert!(info.filename.starts_with("autosave-"));
    assert!(info.path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn active_export_bounded_cancel_never_hangs_on_stalled_worker() {
    let (_tx, rx) = mpsc::channel::<ExportWorkerEvent>();
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = Arc::clone(&cancel);
    let handle = thread::spawn(move || {
        // Simulate a stalled worker that ignores cancel for 300ms.
        let _ = cancel_worker;
        thread::sleep(Duration::from_millis(300));
    });
    let mut job = ActiveExportJob {
        cancel: Arc::clone(&cancel),
        rx,
        handle: Some(handle),
        started_at: Instant::now(),
        queue_job_id: None,
        label: "test export".to_owned(),
        bitrate_context: None,
    };
    let started = Instant::now();
    let joined = job.cancel_and_join_bounded(Duration::from_millis(25));
    assert!(cancel.load(Ordering::Acquire), "cancel flag must be set");
    assert!(!joined, "stalled worker should detach after bounded wait");
    assert!(
        started.elapsed() < Duration::from_millis(200),
        "bounded teardown must not block UI thread for the full stall duration"
    );
}

#[test]
fn classify_dropped_path_recognizes_projects_and_media() {
    assert_eq!(
        classify_dropped_path(Path::new("/tmp/demo.pz")),
        DroppedFileKind::Project
    );
    assert_eq!(
        classify_dropped_path(Path::new("/tmp/Demo.ZCRAFT")),
        DroppedFileKind::Project
    );
    for media in [
        "a.png", "b.jpg", "c.mp4", "d.wav", "e.mp3", "f.ogg", "g.ttf", "h.otf", "i.obj", "j.glb",
        "k.cube",
    ] {
        assert_eq!(
            classify_dropped_path(Path::new(media)),
            DroppedFileKind::Media,
            "{media} should classify as Media"
        );
    }
    assert_eq!(
        classify_dropped_path(Path::new("/tmp/readme.txt")),
        DroppedFileKind::Unsupported
    );
}

#[test]
fn convert_export_settings_maps_gif_wav_m4a_and_transparent_alpha() {
    // GIF: maps to Gif, disables audio, preserves transparent_alpha, ignores stale video_codec
    let gif_ui = UiExportSettings {
        container: UiExportContainer::Gif,
        video_codec: ExportVideoCodec::Png,
        audio_codec: ExportAudioCodec::AacLc,
        transparent_alpha: true,
        width: 320,
        height: 180,
        fps: 15.0,
        ..UiExportSettings::default()
    };
    let gif_core = convert_export_settings(&gif_ui, 30.0, 0, 60, PathBuf::from("anim.gif"))
        .expect("gif settings convert");
    assert_eq!(gif_core.container, CoreExportContainer::Gif);
    assert_eq!(gif_core.audio_codec, AudioCodec::None);
    assert!(gif_core.transparent_alpha);
    assert_eq!(gif_core.end_frame, 30);
    gif_core.validate().expect("gif settings validate");

    // WAV: audio-only fast path, forces PCM, clears transparent_alpha, keeps exact sequence duration
    let wav_ui = UiExportSettings {
        container: UiExportContainer::Wav,
        video_codec: ExportVideoCodec::Png,
        audio_codec: ExportAudioCodec::None,
        transparent_alpha: true,
        fps: 60.0,
        sample_rate_hz: 44_100,
        ..UiExportSettings::default()
    };
    let wav_core = convert_export_settings(&wav_ui, 30.0, 10, 40, PathBuf::from("out.wav"))
        .expect("wav settings convert");
    assert_eq!(wav_core.container, CoreExportContainer::Wav);
    assert!(wav_core.container.is_audio_only());
    assert_eq!(wav_core.audio_codec, AudioCodec::Pcm);
    assert!(!wav_core.transparent_alpha);
    assert_eq!(wav_core.fps, 30.0);
    assert_eq!(wav_core.end_frame, 30);
    assert_eq!(wav_core.sample_rate, 44_100);
    wav_core.validate().expect("wav settings validate");

    // M4A: audio-only fast path, forces AAC, clears transparent_alpha, preserves bitrate & sample rate
    let m4a_ui = UiExportSettings {
        container: UiExportContainer::M4a,
        video_codec: ExportVideoCodec::Png,
        audio_codec: ExportAudioCodec::None,
        audio_bitrate_kbps: 256,
        sample_rate_hz: 48_000,
        transparent_alpha: true,
        ..UiExportSettings::default()
    };
    let m4a_core = convert_export_settings(&m4a_ui, 24.0, 0, 48, PathBuf::from("out.m4a"))
        .expect("m4a settings convert");
    assert_eq!(m4a_core.container, CoreExportContainer::M4a);
    assert!(m4a_core.container.is_audio_only());
    assert_eq!(m4a_core.audio_codec, AudioCodec::Aac);
    assert!(!m4a_core.transparent_alpha);
    assert_eq!(m4a_core.audio_bitrate_kbps, 256);
    assert_eq!(m4a_core.fps, 24.0);
    assert_eq!(m4a_core.end_frame, 48);
    m4a_core.validate().expect("m4a settings validate");

    // WebM/MKV VP9 transparent alpha propagates and validates cleanly
    for (ui_c, core_c, ac) in [
        (
            UiExportContainer::WebM,
            CoreExportContainer::Webm,
            ExportAudioCodec::Opus,
        ),
        (
            UiExportContainer::Mkv,
            CoreExportContainer::Mkv,
            ExportAudioCodec::PcmS16Le,
        ),
    ] {
        let ui = UiExportSettings {
            container: ui_c,
            video_codec: ExportVideoCodec::Vp9,
            audio_codec: ac,
            transparent_alpha: true,
            ..UiExportSettings::default()
        };
        let core = convert_export_settings(&ui, 30.0, 0, 30, PathBuf::from("alpha.out"))
            .expect("vp9 alpha convert");
        assert_eq!(core.container, core_c);
        assert_eq!(core.video_codec, VideoCodec::Vp9);
        assert!(core.transparent_alpha);
        core.validate().expect("vp9 alpha validates");
    }

    // MP4 rejects PNG video codec and rejects transparent_alpha
    let mp4_png = UiExportSettings {
        container: UiExportContainer::Mp4,
        video_codec: ExportVideoCodec::Png,
        ..UiExportSettings::default()
    };
    assert!(convert_export_settings(&mp4_png, 30.0, 0, 30, PathBuf::from("bad.mp4")).is_err());

    let mp4_alpha = UiExportSettings {
        container: UiExportContainer::Mp4,
        video_codec: ExportVideoCodec::Vp9,
        transparent_alpha: true,
        ..UiExportSettings::default()
    };
    let mp4_core = convert_export_settings(&mp4_alpha, 30.0, 0, 30, PathBuf::from("bad.mp4"))
        .expect("convert mp4");
    assert!(mp4_core.validate().is_err());

    // File-save dialog filters for GIF / WAV / M4A
    assert_eq!(
        export_file_dialog_filter(UiExportContainer::Gif),
        ("GIF Animation", "gif")
    );
    assert_eq!(
        export_file_dialog_filter(UiExportContainer::Wav),
        ("WAV Audio", "wav")
    );
    assert_eq!(
        export_file_dialog_filter(UiExportContainer::M4a),
        ("M4A Audio", "m4a")
    );
}

#[test]
fn readback_export_frame_propagates_transparent_alpha_background() {
    let Ok(mut engine) = ProjectRenderEngine::new_headless() else {
        // Skip GPU readback assertion on headless environments without an adapter.
        return;
    };
    let mut session = Session::new();
    // Clear video clips so the canvas background is directly visible.
    session.project.sequence.video_tracks.clear();

    for transparent in [true, false] {
        engine.set_transparent_background(transparent);
        let mut readback = zc_render::FrameReadback::new(
            &engine.ctx,
            (16, 16),
            (16, 16),
            zc_render::FrameFormat::Rgba8,
            transparent,
        )
        .expect("create readback");
        engine
            .render_frame_to_readback(&session.project, &session.plugins, 0.0, &mut readback)
            .expect("queue frame render");
        let mut rgba = Vec::new();
        readback.receive(&mut rgba).expect("receive frame");
        assert_eq!(rgba.len(), 16 * 16 * 4);
        if transparent {
            assert!(
                rgba.as_chunks::<4>().0.iter().all(|&px| px == [0, 0, 0, 0]),
                "transparent export background must be [0, 0, 0, 0], got first px {:?}",
                &rgba[..4]
            );
        } else {
            assert!(
                rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255),
                "opaque export background must have alpha 255, got first px {:?}",
                &rgba[..4]
            );
        }
    }
}

#[test]
fn prepare_project_for_pz_export_round_trips_via_export_and_import_pz() {
    let mut session = Session::new();
    session
        .execute(Command::SetProjectName {
            name: "Export Demo".to_owned(),
        })
        .expect("rename project");

    let prepared = prepare_project_for_pz_export(&session);
    let tmp_dir = std::env::temp_dir().join(format!(
        "zoidcraft_gui_export_pz_test_{}",
        std::process::id()
    ));
    let _ = fs::create_dir_all(&tmp_dir);
    let out_path = tmp_dir.join(format!("{}.pz", sanitize_filename(&prepared.name)));

    export_pz(&prepared, &out_path).expect("export_pz must succeed");
    let reimported = import_pz(&out_path).expect("import_pz must read exported archive");
    let _ = fs::remove_dir_all(&tmp_dir);

    assert_eq!(reimported.project.name, "Export Demo");
    assert_eq!(
        reimported.project.sequence.resolution,
        prepared.sequence.resolution
    );
    assert_eq!(reimported.project.sequence.fps, prepared.sequence.fps);
}

#[test]
fn autosave_snapshot_save_list_and_prune_in_temp_dir() {
    let dir = std::env::temp_dir().join(format!(
        "zoidcraft_autosave_test_{}_{}",
        std::process::id(),
        Uuid::new_v4()
    ));
    let _ = fs::remove_dir_all(&dir);

    let mut project = Project::new_cm3_default();
    project.name = "Recovery Test Project".to_owned();

    // Save 5 snapshots with max_keep = 3; older ones must be pruned automatically.
    for idx in 0..5 {
        project.name = format!("Recovery Snapshot {idx}");
        let saved = save_recovery_snapshot_to_dir(&project, &dir, 3)
            .expect("save recovery snapshot must succeed");
        assert!(saved.path.is_file());
        assert!(saved.size_bytes > 0);
        assert!(saved.filename.starts_with("autosave-"));
        assert!(saved.filename.ends_with(".zcraft"));
    }

    let listed = list_recovery_snapshots_in_dir(&dir);
    assert_eq!(
        listed.len(),
        3,
        "pruning must retain only the newest 3 recovery snapshots"
    );
    // Latest snapshot must be readable via load_zcraft and preserve project data.
    let restored = load_zcraft(&listed[0].path).expect("restored snapshot must load cleanly");
    assert!(restored.name.starts_with("Recovery Snapshot"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn export_queue_add_reorder_status_progression_and_eta_formatting() {
    let mut queue = Vec::new();
    let cfg_a = UiExportSettings {
        container: UiExportContainer::Mp4,
        width: 1920,
        height: 1080,
        fps: 60.0,
        ..UiExportSettings::default()
    };
    let cfg_b = UiExportSettings {
        container: UiExportContainer::WebM,
        width: 1280,
        height: 720,
        fps: 30.0,
        ..UiExportSettings::default()
    };

    queue_add_job(
        &mut queue,
        1,
        format_export_job_label("Intro", &cfg_a),
        PathBuf::from("/tmp/intro.mp4"),
        cfg_a,
    );
    queue_add_job(
        &mut queue,
        2,
        format_export_job_label("Teaser", &cfg_b),
        PathBuf::from("/tmp/teaser.webm"),
        cfg_b,
    );
    assert_eq!(queue.len(), 2);
    assert_eq!(queue_next_pending_index(&queue), Some(0));

    // Reorder job 2 above job 1.
    assert!(queue_move_job(&mut queue, 1, -1));
    assert_eq!(queue[0].id, 2);
    assert_eq!(queue[1].id, 1);

    // Running job cannot be reordered; status progression selects next Queued item.
    queue[0].status = ExportJobStatus::Running;
    assert!(!queue_move_job(&mut queue, 0, 1));
    assert_eq!(queue_next_pending_index(&queue), Some(1));
    queue[0].status = ExportJobStatus::Completed;
    queue[1].status = ExportJobStatus::Completed;
    assert_eq!(queue_next_pending_index(&queue), None);

    // Live FPS & ETA calculations + formatting.
    let (fps, eta) = compute_export_fps_and_eta(50, 300, 2.0);
    assert!((fps.unwrap() - 25.0).abs() < 1e-6);
    assert!((eta.unwrap() - 10.0).abs() < 1e-6);
    assert_eq!(format_eta_mm_ss(10.0), "00:10");
    assert_eq!(format_eta_mm_ss(125.0), "02:05");
    assert_eq!(format_eta_mm_ss(3665.0), "1:01:05");
    assert_eq!(compute_export_fps_and_eta(0, 300, 2.0), (None, None));
}

#[test]
fn queued_export_snapshot_preserves_original_project_across_project_switch_and_cleanup() {
    let mut app = make_headless_app_for_test();

    // Configure Project A with a distinct name, fps, and active composition.
    app.session
        .execute(Command::SetProjectName {
            name: "Project Alpha".to_owned(),
        })
        .expect("rename project A");
    app.session
        .execute(Command::SetFps { fps: 60.0 })
        .expect("set project A fps");
    let comp_res = app
        .session
        .execute(Command::CreateComposition {
            name: "Alpha Subcomp".to_owned(),
            resolution: [1280, 720],
            fps: 48,
            length_frames: 120,
        })
        .expect("create comp");
    let comp_id_str = comp_res["comp_id"].as_str().unwrap().to_owned();
    let comp_uuid = Uuid::parse_str(&comp_id_str).unwrap();
    app.session
        .execute(Command::SetActiveComposition {
            comp_id: Some(comp_uuid),
        })
        .expect("activate comp");
    let cfg_a = UiExportSettings {
        container: UiExportContainer::Mp4,
        width: 1280,
        height: 720,
        fps: 48.0,
        ..UiExportSettings::default()
    };
    let job_a = app.enqueue_export_job(cfg_a, PathBuf::from("/tmp/alpha_out.mp4"));

    // Switch the active session to a completely different Project B.
    app.perform_new_project();
    app.session
        .execute(Command::SetProjectName {
            name: "Project Beta".to_owned(),
        })
        .expect("rename project B");
    app.session
        .execute(Command::SetFps { fps: 24.0 })
        .expect("set project B fps");

    // Resolving Job A's snapshot MUST return Project A (not Project B!).
    let snap_a = app
        .export_queue_snapshots
        .get(&job_a)
        .expect("job A snapshot must survive project switch");
    assert_eq!(snap_a.project.name, "Project Alpha");
    assert_eq!(
        snap_a.active_composition_id.as_deref(),
        Some(comp_id_str.as_str())
    );
    assert!((snap_a.effective_fps() - 48.0).abs() < 1e-6);
    assert_eq!(app.session.document().project_name, "Project Beta");

    // Enqueue jobs for Project B and verify Remove & Clear Finished clean up snapshots.
    let job_b = app.enqueue_export_job(
        UiExportSettings::default(),
        PathBuf::from("/tmp/beta_remove.mp4"),
    );
    let job_c = app.enqueue_export_job(
        UiExportSettings::default(),
        PathBuf::from("/tmp/beta_finished.mp4"),
    );
    assert_eq!(app.export_queue_snapshots.len(), 3);

    app.remove_export_queue_job(job_b);
    assert!(!app.export_queue_snapshots.contains_key(&job_b));
    assert_eq!(app.export_queue_snapshots.len(), 2);

    if let Some(job) = app
        .workspace
        .panels
        .export_queue
        .iter_mut()
        .find(|j| j.id == job_c)
    {
        job.status = ExportJobStatus::Completed;
    }
    app.clear_finished_export_queue();
    assert!(!app.export_queue_snapshots.contains_key(&job_c));
    assert!(app.export_queue_snapshots.contains_key(&job_a));
    assert_eq!(app.export_queue_snapshots.len(), 1);
}

#[test]
fn queued_export_from_child_composition_promotes_and_mixes_child_not_root() {
    use zc_project::{
        AudioClip, AudioClipData, AudioTrack, Layer, PropertyTrack, Sequence, VideoClip, VideoTrack,
    };

    let sr = STANDARD_SAMPLE_RATE;
    let mut project = Project::new_cm3_default();
    project.name = "Child Comp Export Test".to_owned();
    project.sequence.name = "Root Comp".to_owned();
    project.sequence.fps = 30;
    project.sequence.exact_fps = None;
    project.sequence.length_frames = 60.0;
    let root_id = project.sequence.id;

    let root_wav = zc_audio::encode_wav_pcm16_stereo(&vec![[0.80, 0.80]; sr as usize * 2], sr);
    let child_wav = zc_audio::encode_wav_pcm16_stereo(&vec![[0.25, 0.25]; sr as usize * 2], sr);
    let root_audio_id =
        project.insert_binary_asset(AssetKind::Av, "root.wav".to_owned(), root_wav.clone());
    let child_audio_id =
        project.insert_binary_asset(AssetKind::Av, "child.wav".to_owned(), child_wav.clone());
    let root_decoded =
        Arc::new(decode_audio_bytes(&root_wav, Some("wav")).expect("decode root wav"));
    let child_decoded =
        Arc::new(decode_audio_bytes(&child_wav, Some("wav")).expect("decode child wav"));

    // Root sequence has distinct video clip ("Root Video") and loud audio (0.80).
    project.sequence.video_tracks = vec![VideoTrack {
        id: Uuid::new_v4(),
        name: "V1".to_owned(),
        enabled: true,
        solo: false,
        locked: false,
        is_3d: false,
        clips: vec![VideoClip {
            id: Uuid::new_v4(),
            name: "Root Video".to_owned(),
            start: 0.0,
            length: 60.0,
            link: None,
            media: None,
            time_curve: PropertyTrack::linear_time_curve(60.0, 30),
            layer: Layer::new(
                "Root Video",
                LayerKind::Shape2D { shapes: Vec::new() },
                [1920, 1080],
            ),
            preserved: BTreeMap::new(),
        }],
        preserved: BTreeMap::new(),
    }];
    project.sequence.audio_tracks = vec![AudioTrack {
        id: Uuid::new_v4(),
        name: "A1".to_owned(),
        enabled: true,
        muted: false,
        solo: false,
        locked: false,
        clips: vec![AudioClip {
            id: Uuid::new_v4(),
            name: "Root Audio".to_owned(),
            start: 0.0,
            length: 60.0,
            link: None,
            media: Some(root_audio_id.clone()),
            time_curve: PropertyTrack::linear_time_curve(60.0, 30),
            audio: AudioClipData::default(),
            effects: Vec::new(),
            preserved: BTreeMap::new(),
        }],
        preserved: BTreeMap::new(),
    }];

    // Child composition has different FPS (48), distinct video ("Child Video"), and quieter audio (0.25).
    let child_comp_id = Uuid::new_v4();
    let child_seq = Sequence {
        id: child_comp_id,
        name: "Child Comp".to_owned(),
        resolution: [1280, 720],
        fps: 48,
        exact_fps: Some(48.0),
        length_frames: 48.0,
        video_tracks: vec![VideoTrack {
            id: Uuid::new_v4(),
            name: "V1".to_owned(),
            enabled: true,
            solo: false,
            locked: false,
            is_3d: false,
            clips: vec![VideoClip {
                id: Uuid::new_v4(),
                name: "Child Video".to_owned(),
                start: 0.0,
                length: 48.0,
                link: None,
                media: None,
                time_curve: PropertyTrack::linear_time_curve(48.0, 48),
                layer: Layer::new(
                    "Child Video",
                    LayerKind::Shape2D { shapes: Vec::new() },
                    [1280, 720],
                ),
                preserved: BTreeMap::new(),
            }],
            preserved: BTreeMap::new(),
        }],
        audio_tracks: vec![AudioTrack {
            id: Uuid::new_v4(),
            name: "A1".to_owned(),
            enabled: true,
            muted: false,
            solo: false,
            locked: false,
            clips: vec![AudioClip {
                id: Uuid::new_v4(),
                name: "Child Audio".to_owned(),
                start: 0.0,
                length: 48.0,
                link: None,
                media: Some(child_audio_id.clone()),
                time_curve: PropertyTrack::linear_time_curve(48.0, 48),
                audio: AudioClipData::default(),
                effects: Vec::new(),
                preserved: BTreeMap::new(),
            }],
            preserved: BTreeMap::new(),
        }],
        ..Sequence::default()
    };
    project.compositions.insert(child_comp_id, child_seq);

    let mut app = make_headless_app_for_test();
    app.session = Session::from_project(project, PluginRegistry::new());
    app.decoded_audio
        .insert(root_audio_id.clone(), root_decoded);
    app.decoded_audio
        .insert(child_audio_id.clone(), child_decoded);

    // Activate child composition and enqueue export job.
    app.session
        .execute(Command::SetActiveComposition {
            comp_id: Some(child_comp_id),
        })
        .expect("activate child composition");
    let ui_cfg = UiExportSettings {
        container: UiExportContainer::Wav,
        sample_rate_hz: sr,
        fps: 48.0,
        start_frame: 0.0,
        end_frame: 24.0,
        ..UiExportSettings::default()
    };
    let job_id = app.enqueue_export_job(ui_cfg.clone(), PathBuf::from("/tmp/child_export.wav"));
    let snap = app
        .export_queue_snapshots
        .remove(&job_id)
        .expect("captured snapshot");

    let seq_fps = snap.effective_fps();
    assert!((seq_fps - 48.0).abs() < 1e-6);

    let mut export_project = snap.project;
    promote_active_composition_for_export(
        &mut export_project,
        snap.active_composition_id.as_deref(),
    );

    // Promoted export project must render child composition (not root), while retaining root in compositions.
    assert_eq!(export_project.sequence.id, child_comp_id);
    assert_eq!(export_project.sequence.name, "Child Comp");
    assert_eq!(export_project.sequence.fps, 48);
    assert_eq!(
        export_project.sequence.video_tracks[0].clips[0].name,
        "Child Video"
    );
    assert!(
        export_project.compositions.contains_key(&root_id),
        "previous root sequence must be preserved in compositions map"
    );

    let core_settings = convert_export_settings(
        &ui_cfg,
        seq_fps,
        0,
        24,
        PathBuf::from("/tmp/child_export.wav"),
    )
    .expect("core export settings");

    // Audio arc collection must pick only child_audio (not root_audio).
    let export_audio_buffers = collect_in_range_audio_arcs_for_project(
        &export_project,
        snap.plugins.is_enabled("precomp-plus"),
        &snap.decoded_audio,
        &core_settings,
        0,
        24,
    );
    assert!(export_audio_buffers.contains_key(&child_audio_id));
    assert!(!export_audio_buffers.contains_key(&root_audio_id));

    // Offline audio mix must come from child composition (~0.25) at 48 fps (24/48 = 0.5s = 24_000 samples).
    let export_session = Session::from_project(export_project, snap.plugins);
    let mixed = build_offline_export_audio(
        &export_session,
        &export_audio_buffers,
        &core_settings,
        seq_fps,
        0,
        24,
    )
    .expect("offline audio mix succeeds")
    .expect("offline audio produces stereo samples");
    assert_eq!(
        mixed.len(),
        (sr / 2) as usize,
        "24 frames at 48 fps must produce 0.5s of audio samples"
    );
    let mid = mixed[mixed.len() / 2];
    assert!(
        (mid[0] - 0.25).abs() < 0.02 && (mid[1] - 0.25).abs() < 0.02,
        "exported audio must mix child composition (~0.25), not root (~0.80), got {mid:?}"
    );
}

#[test]
fn promote_active_composition_preserves_root_only_controls_as_fallback() {
    let mut project = Project::new_cm3_default();
    let root_ctrl = zc_project::SequenceControl {
        id: "ctl-global-gain".to_owned(),
        name: "GlobalGain".to_owned(),
        kind: zc_project::SequenceControlKind::Slider,
        track: zc_project::PropertyTrack::constant(zc_project::PropertyValue::Number(0.75)),
        preserved: BTreeMap::new(),
    };
    project.sequence.controls.push(root_ctrl);

    let mut child = Project::new_cm3_default().sequence;
    let child_id = Uuid::new_v4();
    child.id = child_id;
    child.name = "Child".to_owned();
    child.controls.clear();
    project.compositions.insert(child_id, child);

    promote_active_composition_for_export(&mut project, Some(&child_id.to_string()));
    assert_eq!(project.sequence.id, child_id);
    assert!(
        project
            .sequence
            .controls
            .iter()
            .any(|c| c.id == "ctl-global-gain" && c.name == "GlobalGain"),
        "promoted child export must retain root-only sequence controls as fallbacks"
    );
}

#[test]
fn video_import_creates_new_track_above_at_playhead_when_v1_overlaps() {
    let mut app = make_headless_app_for_test();
    app.session.playback.current_frame = 12.0;

    // V1 already has the default Scene clip spanning [0, 300), so no existing video track is free at frame 12.
    assert!(choose_free_video_track_at(&app.session, 12.0, 150.0).is_none());

    // Write a tiny valid 2x2 PNG to temp dir and import it via `import_media_from_path`.
    let png_bytes = encode_png(&[255u8; 2 * 2 * 4], 2, 2).expect("encode tiny png");
    let tmp_png = std::env::temp_dir().join("zoidcraft_qa_import_overlap_test.png");
    fs::write(&tmp_png, &png_bytes).expect("write tiny png");

    let msg = app
        .import_media_from_path_with_placement(&tmp_png, true)
        .expect("import image at overlapping playhead");
    let _ = fs::remove_file(&tmp_png);
    assert!(msg.contains("Imported"), "unexpected toast: {msg}");

    // Must have created V2 above V1 and placed the new image clip right at frame 12!
    assert_eq!(
        app.session.document().video_tracks.len(),
        2,
        "overlapping import must create a new video track above V1"
    );
    let v2_clips = &app.session.document().video_tracks[1].clips;
    assert_eq!(v2_clips.len(), 1);
    assert_eq!(v2_clips[0].kind, "image");
    assert!(
        (v2_clips[0].start - 12.0).abs() < 1e-6,
        "newly imported image clip must start at current_frame=12, got {}",
        v2_clips[0].start
    );
    assert_eq!(
        app.session.selection.clip_ids.first().map(String::as_str),
        Some(v2_clips[0].id.as_str())
    );
}

#[test]
fn video_import_renders_visible_animated_frames_on_gpu() {
    let ffmpeg_bin = zc_render::video::resolve_ffmpeg_binary_path();
    if !ProcessCommand::new(&ffmpeg_bin)
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
    {
        return;
    }
    let require_gpu = std::env::var("ZOIDCRAFT_REQUIRE_GPU").as_deref() == Ok("1");
    let mut engine = match ProjectRenderEngine::new_headless() {
        Ok(e) => e,
        Err(RenderError::NoAdapter(_)) if !require_gpu => return,
        Err(err) => panic!("failed to init headless engine: {err}"),
    };

    // Generate a 1.5s MP4 that transitions from bright red (t=0) to bright green (t=0.8s).
    let tmp_mp4 = std::env::temp_dir().join(format!(
        "zoidcraft_e2e_video_render_{}.mp4",
        std::process::id()
    ));
    let mut encoded = false;
    for codec in ["libx264", "mpeg4"] {
        let mut cmd = ProcessCommand::new(&ffmpeg_bin);
        cmd.args([
            "-y",
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=320x180:r=30:d=0.6",
            "-f",
            "lavfi",
            "-i",
            "color=c=lime:s=320x180:r=30:d=0.9",
            "-filter_complex",
            "[0:v][1:v]concat=n=2:v=1:a=0[v]",
            "-map",
            "[v]",
            "-c:v",
            codec,
            "-pix_fmt",
            "yuv420p",
        ]);
        if codec == "libx264" {
            cmd.args(["-preset", "ultrafast"]);
        }
        cmd.arg(&tmp_mp4)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if cmd.status().is_ok_and(|s| s.success()) && tmp_mp4.is_file() {
            encoded = true;
            break;
        }
    }
    if !encoded {
        let _ = fs::remove_file(&tmp_mp4);
        return;
    }

    let mut app = make_headless_app_for_test();
    app.session.playback.current_frame = 0.0;
    let msg = app
        .import_media_from_path_with_placement(&tmp_mp4, true)
        .expect("import mp4 video");
    assert!(
        msg.contains("320x180"),
        "expected probed dims in toast: {msg}"
    );
    assert_eq!(app.session.project.sequence.video_tracks.len(), 2);

    let f0 = engine
        .render_frame_rgba8(&app.session.project, &app.session.plugins, 0.0, 160, 90)
        .expect("render imported video frame 0");
    let f30 = engine
        .render_frame_rgba8(&app.session.project, &app.session.plugins, 30.0, 160, 90)
        .expect("render imported video frame 30");
    let _ = fs::remove_file(&tmp_mp4);

    let center_idx = ((45 * 160) + 80) * 4;
    assert!(
        f0[center_idx] > 180 && f0[center_idx + 1] < 80 && f0[center_idx + 3] > 240,
        "frame 0 must render bright red video pixels over V1 scene, got RGBA={:?}",
        &f0[center_idx..center_idx + 4]
    );
    assert!(
        f30[center_idx + 1] > 180 && f30[center_idx] < 80 && f30[center_idx + 3] > 240,
        "frame 30 must advance to bright green video pixels, got RGBA={:?}",
        &f30[center_idx..center_idx + 4]
    );
}

#[test]
fn enabled_required_plugins_persist_across_zcraft_save_and_reload_without_polluting_pz() {
    let mut app = make_headless_app_for_test();
    app.session
        .project
        .plugin_requirements
        .insert("camera-plus".to_owned());
    app.session
        .project
        .plugin_requirements
        .insert("light-plus".to_owned());
    app.session
        .project
        .plugin_requirements
        .insert("graph-plus".to_owned());
    app.cached_missing_plugins_revision = None;

    let missing = app.visible_missing_required_plugins();
    assert_eq!(missing.len(), 3);

    // 1. Enable required plugins (simulating "Enable Required Plugins" banner click).
    app.enable_required_plugins(&missing);
    assert!(app.visible_missing_required_plugins().is_empty());
    assert!(app.session.plugins.is_enabled("camera-plus"));
    assert!(app.session.plugins.is_enabled("light-plus"));
    assert!(app.session.plugins.is_enabled("graph-plus"));

    // 2. Save `.zcraft` via real GUI save helper.
    let tmp_dir = std::env::temp_dir().join(format!("zoidcraft_plugin_persist_{}", Uuid::new_v4()));
    fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let zcraft_path = tmp_dir.join("persisted_plugins.zcraft");
    assert!(
        app.save_project_to_path(&zcraft_path, true),
        "saving .zcraft with enabled plugins must succeed"
    );

    // Vanilla `.pz` export preparation must NOT leak `zoidcraftEnabledPlugins`.
    let pz_proj = prepare_project_for_pz_export(&app.session);
    assert!(
        !pz_proj
            .sequence
            .preserved
            .contains_key(ZOIDCRAFT_ENABLED_PLUGINS_KEY),
        ".pz export must not be polluted with ZoidCraft-only persisted plugin state"
    );

    // 3. Reopen the saved `.zcraft` in a completely fresh ZoidCraftApp (vanilla startup state).
    let mut fresh_app = make_headless_app_for_test();
    assert!(!fresh_app.session.plugins.is_enabled("camera-plus"));
    assert!(!fresh_app.session.plugins.is_enabled("light-plus"));
    assert!(!fresh_app.session.plugins.is_enabled("graph-plus"));

    fresh_app.open_project_from_path(&zcraft_path);
    assert!(
        fresh_app.session.plugins.is_enabled("camera-plus"),
        "camera-plus must stay enabled after reload"
    );
    assert!(
        fresh_app.session.plugins.is_enabled("light-plus"),
        "light-plus must stay enabled after reload"
    );
    assert!(
        fresh_app.session.plugins.is_enabled("graph-plus"),
        "graph-plus must stay enabled after reload"
    );
    assert!(
        fresh_app.visible_missing_required_plugins().is_empty(),
        "reopening saved .zcraft must produce zero missing-plugin banner warnings"
    );
    assert!(
        fresh_app.workspace.panels.plugin_notice.is_none(),
        "plugin_notice must stay None when saved enabled plugins are restored"
    );

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn video_extensions_and_drop_classification_support_all_common_containers() {
    for ext in [
        "mp4", "mov", "mkv", "webm", "m4v", "avi", "MP4", "MOV", "MKV",
    ] {
        assert!(
            is_video_extension(ext),
            "expected '{ext}' to be recognized as a video extension"
        );
        let path = PathBuf::from(format!("clip.{ext}"));
        assert_eq!(
            classify_dropped_path(&path),
            DroppedFileKind::Media,
            "expected '{}' to classify as Media",
            path.display()
        );
        assert!(is_video_path(&path));
    }
    for non_video in ["png", "jpg", "wav", "mp3", "zcraft", "pz", "txt"] {
        assert!(
            !is_video_extension(non_video),
            "expected '{non_video}' not to be treated as video"
        );
    }
    let id1 = compute_external_asset_id("/tmp/clip.mov", 1_000_000_000, 42, b"header-a");
    let id2 = compute_external_asset_id("/tmp/clip.mov", 1_000_000_000, 42, b"header-a");
    let id3 = compute_external_asset_id("/tmp/clip.mov", 1_000_000_000, 43, b"header-a");
    assert_eq!(id1.len(), 64);
    assert_eq!(id1, id2);
    assert_ne!(id1, id3);
}

#[test]
fn autosave_recovery_snapshot_externalizes_large_local_assets_without_mutating_session() {
    let mut session = Session::new();

    // 1. Large (> 8 MiB) asset WITH local URL -> externalized in recovery copy only.
    let large_bytes = vec![0xAB; AUTOSAVE_EXTERNALIZE_THRESHOLD_BYTES + 1024];
    let large_local_id =
        session
            .project
            .insert_binary_asset(AssetKind::Av, "large.mov".to_owned(), large_bytes);
    session
        .project
        .assets
        .get_mut(&large_local_id)
        .expect("large asset")
        .url = Some("/tmp/large.mov".to_owned());

    // 2. Small (<= 8 MiB) asset WITH local URL -> stays embedded in recovery copy.
    let small_local_id = session.project.insert_binary_asset(
        AssetKind::Image,
        "thumb.png".to_owned(),
        vec![1, 2, 3, 4],
    );
    session
        .project
        .assets
        .get_mut(&small_local_id)
        .expect("small asset")
        .url = Some("/tmp/thumb.png".to_owned());

    // 3. Large (> 8 MiB) asset WITHOUT local URL -> stays embedded (cannot externalize).
    let large_mem_id = session.project.insert_binary_asset(
        AssetKind::Av,
        "in_memory.mp4".to_owned(),
        vec![0xCD; AUTOSAVE_EXTERNALIZE_THRESHOLD_BYTES + 512],
    );

    let recovery = prepare_project_for_autosave(&session);

    let rec_large_local = recovery
        .assets
        .get(&large_local_id)
        .expect("recovery large");
    assert!(rec_large_local.external);
    assert!(rec_large_local.bytes.is_none());
    assert_eq!(rec_large_local.url.as_deref(), Some("/tmp/large.mov"));

    let rec_small_local = recovery
        .assets
        .get(&small_local_id)
        .expect("recovery small");
    assert!(!rec_small_local.external);
    assert_eq!(rec_small_local.bytes.as_deref(), Some(&[1, 2, 3, 4][..]));

    let rec_large_mem = recovery.assets.get(&large_mem_id).expect("recovery mem");
    assert!(!rec_large_mem.external);
    assert!(rec_large_mem.bytes.is_some());

    // Original session.project must remain completely untouched!
    let orig_large_local = session
        .project
        .assets
        .get(&large_local_id)
        .expect("orig large");
    assert!(!orig_large_local.external);
    assert_eq!(
        orig_large_local.bytes.as_deref().map(<[u8]>::len),
        Some(AUTOSAVE_EXTERNALIZE_THRESHOLD_BYTES + 1024)
    );
}

#[test]
fn missing_imported_pack_shows_required_plugin_notice_without_mutating_project() {
    let tmp_dir = std::env::temp_dir().join(format!("zc_pack_portable_{}", Uuid::new_v4()));
    fs::create_dir_all(&tmp_dir).expect("create temp dir");
    let packs_dir = tmp_dir.join("packs");

    let shader = r#"
precision highp float;
varying vec2 vUvScaled;
uniform sampler2D tDiffuse;
uniform float Mix;
void main() {
    vec4 bg = texture2D(tDiffuse, vUvScaled);
    gl_FragColor = vec4(bg.rgb * Mix, bg.a);
}
"#;
    let manifest = serde_json::to_vec(&json!({
        "schemaVersion": 1,
        "id": "portable-pack",
        "name": "Portable Pack",
        "author": "Tester",
        "version": "1.0.0",
        "effects": [{
            "id": "dimmer",
            "name": "Dimmer",
            "shader": "shaders/dimmer.glsl",
            "preset": "effects/dimmer.json"
        }]
    }))
    .unwrap();
    let preset = serde_json::to_vec(&json!({
        "type": 1,
        "properties": { "name": "Dimmer" },
        "customProperties": [{
            "type": { "custom": true, "dynamic": true, "type": 0 },
            "properties": { "name": "Mix" },
            "animated": false,
            "keyframes": [{ "frame": 0, "value": 0.5, "tween": 1 }]
        }]
    }))
    .unwrap();
    let zip = zc_plugin::write_zip_entries(
        &[
            ("manifest.json", &manifest),
            ("shaders/dimmer.glsl", shader.as_bytes()),
            ("effects/dimmer.json", &preset),
        ],
        true,
    );

    let mut author_app = make_headless_app_for_test();
    author_app.shader_packs.packs_dir = packs_dir.clone();
    author_app.import_shader_pack_from_zip_bytes(&zip, "portable-pack.zip");
    assert!(author_app.session.plugins.is_imported_pack("portable-pack"));

    let clip_id = author_app.session.document().video_tracks[0].clips[0]
        .id
        .clone();
    author_app
        .session
        .execute(Command::AddEffect {
            clip_id,
            kind: "zoidcraft:portable-pack/dimmer".to_owned(),
            name: None,
        })
        .expect("add imported effect");

    let zcraft_path = tmp_dir.join("portable.zcraft");
    assert!(author_app.save_project_to_path(&zcraft_path, true));

    // Open in a fresh app without `portable-pack` installed.
    let mut other_app = make_headless_app_for_test();
    other_app.shader_packs.packs_dir = tmp_dir.join("empty-packs");
    other_app.open_project_from_path(&zcraft_path);

    let missing = other_app.visible_missing_required_plugins();
    assert!(
        missing.contains(&"portable-pack".to_owned()),
        "uninstalled pack must appear in required plugin notice: {missing:?}"
    );
    assert!(
        other_app
            .workspace
            .panels
            .plugin_notice
            .as_deref()
            .is_some_and(|n| n.contains("portable-pack"))
    );

    // Project must remain untouched with its carried shader and custom property intact.
    let effects = &other_app.session.document().video_tracks[0].clips[0].effects;
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].kind, "customshader");
    assert_eq!(effects[0].name, "Dimmer");
    assert_eq!(effects[0].properties["Mix"].default_value, json!(0.5));
    assert!(
        effects[0].properties["fragShader"]
            .default_value
            .as_str()
            .is_some_and(|s| s.contains("Mix"))
    );

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn export_bitrate_report_computes_total_average_and_requested_comparison() {
    // 10 seconds (300 frames @ 30 fps) with 5,250,000 bytes => 4.2 Mbps total.
    let report = compute_export_bitrate_report(
        Some(5_250_000),
        300,
        Some(ExportBitrateContext {
            fps: 30.0,
            requested_video_kbps: Some(12_000),
        }),
    )
    .expect("valid video export produces bitrate report");
    assert!((report.measured_total_bps - 4_200_000.0).abs() < 1.0);
    assert_eq!(report.requested_video_bps, Some(12_000_000.0));
    assert_eq!(
        report.summary_text(),
        "Avg bitrate: 4.2 Mbps total (requested 12 Mbps)"
    );
    assert!(report.is_notably_below_requested());

    // CRF video export (no requested bitrate) still reports total average bitrate in kbps when < 1 Mbps.
    let crf_report = compute_export_bitrate_report(
        Some(80_000),
        30,
        Some(ExportBitrateContext {
            fps: 30.0,
            requested_video_kbps: None,
        }),
    )
    .expect("crf video export produces bitrate report");
    assert_eq!(crf_report.summary_text(), "Avg bitrate: 640 kbps total");
    assert!(!crf_report.is_notably_below_requested());

    // Zero bytes, zero frames, or missing bitrate context return None.
    assert!(
        compute_export_bitrate_report(
            Some(0),
            300,
            Some(ExportBitrateContext {
                fps: 30.0,
                requested_video_kbps: Some(12_000),
            })
        )
        .is_none()
    );
    assert!(
        compute_export_bitrate_report(
            Some(1_000_000),
            0,
            Some(ExportBitrateContext {
                fps: 30.0,
                requested_video_kbps: Some(12_000),
            })
        )
        .is_none()
    );
    assert!(compute_export_bitrate_report(Some(1_000_000), 300, None).is_none());
}

#[test]
fn poll_export_worker_shows_total_and_requested_bitrate_for_video_exports() {
    let mut app = make_headless_app_for_test();
    let ctx = egui::Context::default();

    // 1. Video export with requested bitrate: finished message includes measured total and requested bitrate.
    let (tx, rx) = mpsc::channel::<ExportWorkerEvent>();
    tx.send(ExportWorkerEvent::Finished(Ok(ExportFinishedReport {
        report: ExportReport {
            frames_exported: 60,
            output_width: 1920,
            output_height: 1080,
            audio_samples_written: 96_000,
            output_path: PathBuf::from("render.mp4"),
        },
        // 2 seconds @ 30 fps, 2,500,000 bytes => 10 Mbps total.
        output_bytes: Some(2_500_000),
    })))
    .expect("send finished event");
    app.active_export = Some(ActiveExportJob {
        cancel: Arc::new(AtomicBool::new(false)),
        rx,
        handle: None,
        started_at: Instant::now(),
        queue_job_id: None,
        label: "Demo (MP4)".to_owned(),
        bitrate_context: Some(ExportBitrateContext {
            fps: 30.0,
            requested_video_kbps: Some(12_000),
        }),
    });

    app.poll_export_worker(&ctx);
    let msg = &app.workspace.panels.export_status.status_message;
    assert!(
        msg.contains("10 Mbps total") && msg.contains("requested 12 Mbps"),
        "expected measured total and requested bitrate in completion message, got: {msg}"
    );
    assert!(
        app.workspace
            .panels
            .export_status
            .last_bitrate_report
            .is_some()
    );

    // 2. Audio-only export clears bitrate report and omits bitrate text.
    let (tx2, rx2) = mpsc::channel::<ExportWorkerEvent>();
    tx2.send(ExportWorkerEvent::Finished(Ok(ExportFinishedReport {
        report: ExportReport {
            frames_exported: 0,
            output_width: 0,
            output_height: 0,
            audio_samples_written: 48_000,
            output_path: PathBuf::from("mix.wav"),
        },
        output_bytes: None,
    })))
    .expect("send audio finished event");
    app.active_export = Some(ActiveExportJob {
        cancel: Arc::new(AtomicBool::new(false)),
        rx: rx2,
        handle: None,
        started_at: Instant::now(),
        queue_job_id: None,
        label: "Demo (WAV)".to_owned(),
        bitrate_context: None,
    });

    app.poll_export_worker(&ctx);
    let msg2 = &app.workspace.panels.export_status.status_message;
    assert!(
        msg2.contains("Audio export complete") && !msg2.contains("bitrate"),
        "audio-only completion should not show video bitrate: {msg2}"
    );
    assert!(
        app.workspace
            .panels
            .export_status
            .last_bitrate_report
            .is_none()
    );
}

#[test]
fn newer_plugin_version_notice_shows_once_without_mutating_project_and_keeps_unknown_data() {
    let tmp_dir =
        std::env::temp_dir().join(format!("zoidcraft-newer-plugin-test-{}", Uuid::new_v4()));
    fs::create_dir_all(&tmp_dir).expect("create temp dir");

    // 1. Save a .zcraft project with a newer enabled plugin version, an unknown version string,
    //    an older version, and unknown preserved project data.
    let mut saved_project = Project::new_cm3_default();
    saved_project
        .plugin_requirements
        .insert("expressions-plus".to_owned());
    saved_project
        .plugin_requirements
        .insert("shape-plus".to_owned());
    saved_project
        .plugin_versions
        .insert("expressions-plus".to_owned(), "2.3.0".to_owned());
    saved_project
        .plugin_versions
        .insert("shape-plus".to_owned(), "dev-custom".to_owned());
    saved_project
        .plugin_versions
        .insert("native-fx".to_owned(), "0.9.0".to_owned());
    saved_project.preserved.insert(
        "futurePluginPayload".to_owned(),
        json!({ "extraMode": "v2", "weights": [1, 2, 3] }),
    );
    let zcraft_path = tmp_dir.join("future-plugin.zcraft");
    save_zcraft(&saved_project, &zcraft_path).expect("save zcraft");

    let mut app = make_headless_app_for_test();
    app.open_project_from_path(&zcraft_path);

    // Only the enabled plugin with a valid newer semver triggers a notice.
    let visible = app.visible_newer_plugin_versions();
    assert_eq!(
        visible.len(),
        1,
        "expected 1 newer plugin notice: {visible:?}"
    );
    assert_eq!(visible[0].id, "expressions-plus");
    assert_eq!(visible[0].saved_version, "2.3.0");
    assert_eq!(visible[0].installed_version, "1.0.0");
    assert!(
        !app.session.is_dirty(),
        "opening a project with a newer plugin version must not modify the project"
    );
    assert_eq!(
        app.session.project.preserved.get("futurePluginPayload"),
        Some(&json!({ "extraMode": "v2", "weights": [1, 2, 3] })),
        "unknown saved data must stay intact"
    );

    // Dismissing hides the notice for the rest of this project.
    app.dismiss_newer_plugin_versions_banner();
    assert!(app.visible_newer_plugin_versions().is_empty());

    // Re-saving preserves both unknown saved data and the newer plugin version marker.
    let resaved_path = tmp_dir.join("resaved.zcraft");
    assert!(app.save_project_to_path(&resaved_path, true));
    let reloaded = load_zcraft(&resaved_path).expect("reload resaved zcraft");
    assert_eq!(
        reloaded
            .plugin_versions
            .get("expressions-plus")
            .map(String::as_str),
        Some("2.3.0")
    );
    assert_eq!(
        reloaded.preserved.get("futurePluginPayload"),
        Some(&json!({ "extraMode": "v2", "weights": [1, 2, 3] }))
    );

    // 2. Opening a .pz archive with a newer plugin version in `project.plugins` also triggers once,
    //    and creating a new project clears the notice.
    let mut pz_project = Project::new_cm3_default();
    pz_project
        .plugin_requirements
        .insert("expressions-plus".to_owned());
    pz_project
        .plugin_versions
        .insert("expressions-plus".to_owned(), "3.0.0".to_owned());
    let pz_path = tmp_dir.join("future-plugin.pz");
    export_pz(&pz_project, &pz_path).expect("export pz");
    app.open_project_from_path(&pz_path);
    let pz_visible = app.visible_newer_plugin_versions();
    assert_eq!(pz_visible.len(), 1);
    assert_eq!(pz_visible[0].id, "expressions-plus");
    assert_eq!(pz_visible[0].saved_version, "3.0.0");

    app.handle_new_project();
    assert!(app.visible_newer_plugin_versions().is_empty());

    let _ = fs::remove_dir_all(&tmp_dir);
}

#[test]
fn web_export_preview_throttle_caps_thumbnails_to_two_per_second_and_feeds_panel() {
    let mut throttle = ExportPreviewThrottle::new(WEB_EXPORT_PREVIEW_INTERVAL);
    let t0 = Instant::now();
    let frame_a = vec![40u8; 640 * 360 * 4];
    let frame_b = vec![200u8; 640 * 360 * 4];

    // First rendered frame immediately emits a downsampled preview thumbnail.
    let first = throttle
        .maybe_build_rgba_event(t0, &frame_a, 640, 360)
        .expect("first frame must emit preview thumbnail");
    match &first {
        ExportWorkerEvent::PreviewFrame {
            width,
            height,
            rgba,
        } => {
            assert_eq!(*width, EXPORT_PREVIEW_MAX_WIDTH);
            assert_eq!(*height, 135);
            assert_eq!(rgba.len(), (*width as usize) * (*height as usize) * 4);
            assert_eq!(rgba[0], 40);
        }
        _ => panic!("expected PreviewFrame event"),
    }

    // Frames within 500ms are skipped so browser export emits at most ~2 previews/sec.
    assert!(
        throttle
            .maybe_build_rgba_event(t0 + Duration::from_millis(100), &frame_b, 640, 360)
            .is_none()
    );
    assert!(
        throttle
            .maybe_build_rgba_event(t0 + Duration::from_millis(499), &frame_b, 640, 360)
            .is_none()
    );

    // At >= 500ms the next thumbnail is emitted and received by poll_export_job_with_preview.
    let second = throttle
        .maybe_build_rgba_event(t0 + Duration::from_millis(500), &frame_b, 640, 360)
        .expect("frame after 500ms must emit next preview thumbnail");
    let (tx, rx) = mpsc::channel::<ExportWorkerEvent>();
    tx.send(first).expect("send first preview");
    tx.send(second).expect("send second preview");

    let job = ActiveExportJob {
        cancel: Arc::new(AtomicBool::new(false)),
        rx,
        handle: None,
        started_at: t0,
        queue_job_id: None,
        label: "Web MP4".to_owned(),
        bitrate_context: None,
    };
    let mut status = ExportStatus {
        exporting: true,
        ..ExportStatus::default()
    };
    let mut preview_slot = None;
    let res = poll_export_job_with_preview(&job, &mut status, Some(&mut preview_slot));
    assert!(res.is_none());
    let (pw, ph, prgba) = preview_slot.expect("panel preview slot populated");
    assert_eq!((pw, ph), (EXPORT_PREVIEW_MAX_WIDTH, 135));
    assert_eq!(prgba[0], 200);
}

#[test]
fn zoidium_integer_plugin_version_gives_no_notice_and_survives_zcraft_and_pz_export() {
    let tmp_dir =
        std::env::temp_dir().join(format!("zoidcraft-zoidium-ver-test-{}", Uuid::new_v4()));
    fs::create_dir_all(&tmp_dir).expect("create temp dir");

    // 1. Export a .pz whose manifest has {"id":"native-fx","version":"57"} (Zoidium integer scheme).
    let mut zoidium_proj = Project::new_cm3_default();
    zoidium_proj
        .plugin_requirements
        .insert("native-fx".to_owned());
    zoidium_proj
        .plugin_versions
        .insert("native-fx".to_owned(), "57".to_owned());
    let in_pz = tmp_dir.join("zoidium-native-fx.pz");
    export_pz(&zoidium_proj, &in_pz).expect("export zoidium .pz");

    // Opening in ZoidCraft (with native-fx enabled at "1.0.0") must produce NO notice.
    let mut app = make_headless_app_for_test();
    app.session
        .plugins
        .enable("native-fx")
        .expect("enable native-fx");
    assert!(app.session.plugins.is_enabled("native-fx"));
    app.open_project_from_path(&in_pz);
    assert!(
        app.visible_newer_plugin_versions().is_empty(),
        "Zoidium bare-integer version '57' must not trigger a newer-plugin notice"
    );
    assert_eq!(
        app.session
            .project
            .plugin_versions
            .get("native-fx")
            .map(String::as_str),
        Some("57")
    );

    // Saving as .zcraft must keep Zoidium's "57" rather than overwriting it with "1.0.0".
    let prepared_zcraft = prepare_project_for_zcraft_save(&app.session);
    assert_eq!(
        prepared_zcraft
            .plugin_versions
            .get("native-fx")
            .map(String::as_str),
        Some("57")
    );

    // Exporting back to .pz must preserve {"id":"native-fx","version":"57"} in the manifest.
    let out_pz = tmp_dir.join("roundtrip-native-fx.pz");
    let prepared_pz = prepare_project_for_pz_export(&app.session);
    export_pz(&prepared_pz, &out_pz).expect("re-export .pz");
    let reimported = import_pz(&out_pz).expect("re-import .pz");
    assert_eq!(
        reimported
            .project
            .plugin_versions
            .get("native-fx")
            .map(String::as_str),
        Some("57")
    );
    let preserved_plugins = reimported
        .project
        .preserved
        .get("plugins")
        .and_then(Value::as_array)
        .expect("exported .pz must include plugins manifest");
    assert!(
        preserved_plugins.iter().any(|entry| {
            entry.get("id").and_then(Value::as_str) == Some("native-fx")
                && entry.get("version").and_then(Value::as_str) == Some("57")
        }),
        "exported .pz manifest must still carry native-fx version '57': {preserved_plugins:?}"
    );

    // 2. A ZoidCraft-authored project with installed version "1.0.0" must not emit "version": "1.0.0" into .pz.
    let mut zc_proj = Project::new_cm3_default();
    zc_proj
        .plugin_requirements
        .insert("expressions-plus".to_owned());
    zc_proj
        .plugin_versions
        .insert("expressions-plus".to_owned(), "1.0.0".to_owned());
    let zc_pz = tmp_dir.join("zc-authored.pz");
    export_pz(&zc_proj, &zc_pz).expect("export zc .pz");
    let reimported_zc = import_pz(&zc_pz).expect("re-import zc .pz");
    assert!(
        !reimported_zc
            .project
            .plugin_versions
            .contains_key("expressions-plus"),
        "export_pz must not write ZoidCraft's default 1.0.0 version into a .pz manifest"
    );

    let _ = fs::remove_dir_all(&tmp_dir);
}
