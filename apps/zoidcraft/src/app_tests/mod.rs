//! Unit-test suites split by subsystem.

use super::*;

mod audio;
mod media_dnd;
mod plugin_modules;
mod practical_intro;
mod preferences;
mod preview;
mod project_export;
mod shader_packs;
mod ui_tour;
mod viewport_ui;

pub(crate) fn make_headless_app_for_test() -> ZoidCraftApp {
    let session = Session::new();
    let fps = session.document().fps.max(1.0);
    let seq_len = session.document().sequence_length.max(1.0);
    let init_epoch = session.playback.epoch_id;
    let init_loop = session.playback.looping;
    ZoidCraftApp {
        plugin_geometry_provider: Arc::new(zc_session::PluginModuleGeometryProvider::new()),
        session,
        theme: Cm3Theme::default(),
        applied_theme: None,
        workspace: Cm3Workspace::new(),
        timeline: TimelineViewState::new(),
        pending_open_edit_clip_id: None,
        graph_editor: GraphEditorState::new(),
        viewport: ViewportState::new(),
        renderer: None,
        current_file: None,
        preferences_path: None,
        last_preferences_write: None,
        decoded_audio: HashMap::new(),
        asset_waveform_peaks: HashMap::new(),
        pending_audio_decodes: None,
        audio_clock: MasterPlaybackClock::new(fps, seq_len),
        audio_output: None,
        active_audio_window: None,
        audio_mix_generation: 0,
        pending_audio_mix: None,
        pending_audio_mix_target: None,
        cached_audio_mix_hash: None,
        audio_mix_hash: 0,
        audio_window_start: 0,
        audio_window_end: 0,
        audio_stream_attempted_hash: 0,
        audio_failure_latch: AudioOutputFailureLatch::default(),
        last_audio_epoch: init_epoch,
        last_audio_playing: false,
        audio_idle_since: Instant::now(),
        last_audio_speed: 0.0,
        last_audio_frame: 0.0,
        last_audio_loop: init_loop,
        last_audio_fps: fps,
        last_audio_seq_len: seq_len,
        ffmpeg_probe_rx: None,
        ffmpeg_setup: FfmpegSetupState::default(),
        update_check: UpdateCheckState::default(),
        whats_new: WhatsNewState::default(),
        pending_media_imports: Vec::new(),
        pending_plugin_imports: Vec::new(),
        shader_packs: ShaderPackWorkerState::new_idle(
            std::env::temp_dir().join("zoidcraft-test-shader-packs"),
            BTreeSet::new(),
            false,
        ),
        pending_image_sequence_imports: Vec::new(),
        image_sequence_import: None,
        active_export: None,
        retired_exports: Vec::new(),
        next_export_job_id: 1,
        export_queue_snapshots: HashMap::new(),
        recovery_dir: std::env::temp_dir().join("zoidcraft-test-recovery"),
        last_autosave_at: Instant::now(),
        last_autosave_revision: 0,
        pending_autosave: None,
        pending_project_save: None,
        pending_post_save_action: None,
        pending_restore_point_backup: None,
        failed_restore_point_backup: None,
        startup_recovery_banner: None,
        clipboard_bridge_seeded: false,
        last_audio_peaks_sync_rev: None,
        last_audio_peaks_asset_count: 0,
        cached_missing_plugins_revision: None,
        cached_missing_plugins: Vec::new(),
        dismissed_missing_plugins: BTreeSet::new(),
        newer_plugin_versions_banner: Vec::new(),
        newer_plugin_versions_dismissed: false,
        pending_eyedropper: None,
        pending_color_sample: None,
        pending_frame_export: None,
        eyedropper_swallow_pointer: false,
        pending_unsaved_dialog: None,
        pending_remove_api_plugin: None,
        allow_close_now: false,
        last_canvas_rect: None,
        last_viewport_rect: None,
        force_single_render: true,
        last_input_at: 0.0,
        last_tick: Instant::now(),
        last_title: String::new(),
        status_toast: None,
        last_viewport_render_error: None,
    }
}
