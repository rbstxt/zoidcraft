//! ZoidCraft application shell (L5).
//!
//! Wires all 8 ClipMaker 3 / Zoidium UI modules (`theme`, `controls`, `panels`,
//! `layout`, `timeline`, `graph_editor`, `viewport`, `shortcuts`) to the L4
//! `zc-session` engine, zero-copy `egui-wgpu` `zc-render::ProjectRenderEngine`
//! viewport pipeline, `zc-audio` waveform/meter/mixer subsystem, and background
//! `zc-export` FFmpeg worker.

#![forbid(unsafe_code)]

mod asset_audio;
mod audio_playback;
mod export_worker;
#[cfg(not(target_arch = "wasm32"))]
mod ffmpeg_setup;
#[cfg(not(target_arch = "wasm32"))]
mod media_clipboard;
mod media_import;
#[cfg(not(target_arch = "wasm32"))]
mod media_sequence;
mod plugin_commands;
mod preferences;
mod preview_cache;
mod preview_worker;
mod project_io;
mod shader_packs;
mod theme_files;
mod ui;
#[cfg(not(target_arch = "wasm32"))]
mod update_check;
mod viewport_presenter;
mod viewport_renderer;
mod whats_new;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod app_tests;
#[cfg(target_arch = "wasm32")]
mod web;

use asset_audio::*;
use audio_playback::*;
use export_worker::*;
#[cfg(not(target_arch = "wasm32"))]
use ffmpeg_setup::*;
use media_import::*;
#[cfg(not(target_arch = "wasm32"))]
use media_sequence::*;
use plugin_commands::PluginCommandDialogState;
use preferences::{
    UserPreferences, apply_default_project_fps, default_preferences_path, preferences_fingerprint,
};
use project_io::*;
use shader_packs::*;
#[cfg(not(target_arch = "wasm32"))]
use update_check::*;
use viewport_presenter::*;
use viewport_renderer::*;
use whats_new::*;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[cfg(not(target_arch = "wasm32"))]
use std::fs;

use std::path::{Path, PathBuf};

#[cfg(not(target_arch = "wasm32"))]
use std::process::{Command as ProcessCommand, Stdio};

use std::sync::Arc;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use std::sync::mpsc::{self, Receiver, TryRecvError};

#[cfg(not(target_arch = "wasm32"))]
use std::thread::{self, JoinHandle};

use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Instant, SystemTime, UNIX_EPOCH};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use eframe::egui;

use egui::{Align2, Area, Color32, CornerRadius, Frame, Id, Key, Order, Pos2, Rect, Stroke, Vec2};

use serde_json::{Value, json};

use zc_anim::{BezierSegment, InterpolationMode, eval_easing, eval_segment_bezier};

#[cfg(test)]
use zc_audio::decode_audio_bytes;
use zc_audio::{
    AudioBuffer, AudioError, AudioMixWindow, AudioOutputHandle, FlattenedAudioClip,
    MasterPlaybackClock, STANDARD_SAMPLE_RATE, WaveformPeaks, apply_gain_and_pan,
    collect_flattened_audio_clips_with_precomp, decode_audio_shared, mix_flattened_audio_clips,
};
#[cfg(not(target_arch = "wasm32"))]
use zc_audio::{MAX_DECODED_AUDIO_SAMPLES, decode_audio_file};

use zc_export::{
    AudioCodec, ExportContainer as CoreExportContainer, ExportProgress, ExportReport,
    ExportSettings as CoreExportSettings, QualityMode, VideoCodec,
};

#[cfg(not(target_arch = "wasm32"))]
use zc_export::{ExportError, export_video_with_progress, probe_ffmpeg};

use zc_geom::{EulerOrder as GeomEulerOrder, Mat4, Transform3D, Vec3};

use zc_plugin::PluginRegistry;

use zc_project::{
    AssetKind, AssetRecord, AssetSource, LayerKind, MediaItem, Project, Uuid, sha256_hex,
};

#[cfg(not(target_arch = "wasm32"))]
use zc_project::{export_pz, import_pz, load_zcraft, save_zcraft, write_atomic};

use zc_render::scene3d::mat4_perspective_rh;

#[cfg(test)]
use zc_render::RenderError;
#[cfg(any(test, target_arch = "wasm32"))]
use zc_render::encode_png;
use zc_render::{CameraParams, ProjectRenderEngine, RenderOverrides, RenderTarget};

#[cfg(not(target_arch = "wasm32"))]
use zc_render::{readback_rgba8, unpremultiply_rgba8};

use zc_session::{Command, Session, SessionClip, SessionObject3D, SessionProperty, TrackKind};

use ui::graph_editor::{GraphDragState, GraphEditorState, show_graph_editor_window};

use ui::layout::{Cm3Workspace, PanelFocus, UiAction};

use ui::panels::{
    ExportAudioCodec, ExportBitrateReport, ExportCm3Preset, ExportContainer as UiExportContainer,
    ExportJobStatus, ExportMode, ExportQueueJob, ExportRateControl,
    ExportSettings as UiExportSettings, ExportStatus, ExportVideoCodec, PanelsState, ProjectAction,
    RecoverySnapshotInfo, SideTab,
};

use ui::pro_editors::show_pro_editor_windows;

use ui::shortcuts::{dispatch_shortcuts_with_context, selected_clip_is_scene3d};

use ui::theme::{
    BG_BUTTON, BG_PANEL, BG_SUNKEN, BG_TITLE, BORDER_PANEL, Cm3Theme, FONT_COMPACT, FONT_SMALL,
    TEXT_BRIGHT, TEXT_PRIMARY, WARNING_BAR, apply_cm3_style, install_cm3_fonts,
};

use ui::timeline::{AudioWaveformPeaks, TimelineDragState, TimelineViewState, show_timeline};

use ui::viewport::{EditorCameraState, ViewportDragState, ViewportState, show_viewport};

const CLEAR_BG_RGBA: [f32; 4] = [29.0 / 255.0, 29.0 / 255.0, 29.0 / 255.0, 1.0];

struct ZoidCraftApp {
    session: Session,
    theme: Cm3Theme,
    applied_theme: Option<Cm3Theme>,
    workspace: Cm3Workspace,
    timeline: TimelineViewState,
    /// Clip created by an imported OS-file drop whose inspector should be shown after the UI pass.
    pending_open_edit_clip_id: Option<String>,
    graph_editor: GraphEditorState,
    viewport: ViewportState,
    renderer: Option<ViewportGpuPresenter>,
    current_file: Option<PathBuf>,
    preferences_path: Option<PathBuf>,
    /// Fingerprint and success status of the last preference write, or the startup baseline.
    last_preferences_write: Option<(u64, bool)>,
    /// Decoded audio buffers keyed by project `asset_id` (shared zero-copy across split/duplicated clips and exports).
    decoded_audio: HashMap<String, Arc<AudioBuffer>>,
    /// Precomputed waveform peaks keyed by project `asset_id`.
    asset_waveform_peaks: HashMap<String, Arc<AudioWaveformPeaks>>,
    /// Audio of the opened project that is still being decoded.
    #[cfg(not(target_arch = "wasm32"))]
    pending_audio_decodes: Option<Receiver<DecodeResult>>,
    /// Sample-accurate playback clock driving live CPAL audio output when available.
    audio_clock: MasterPlaybackClock,
    /// Active OS audio output stream (kept alive while audio playback is active).
    audio_output: Option<AudioOutputHandle>,
    /// Cheap `Arc` handle to the currently active pre-mixed stereo PCM window (drives O(1) live meter).
    active_audio_window: Option<AudioMixWindow>,
    /// Monotonic generation for in-flight background live audio mix jobs (discards stale completions).
    audio_mix_generation: u64,
    /// In-flight background live audio window mixer running off the UI thread.
    pending_audio_mix: Option<(u64, Receiver<AudioMixJobResult>)>,
    /// Target `(mix_hash, win_start, win_end)` of the currently in-flight background audio mix job.
    pending_audio_mix_target: Option<(u64, u32, u32)>,
    /// Cached `((revision, decoded_audio.len(), fps_bits, seq_len_bits, precomp_plus), mix_hash)`.
    cached_audio_mix_hash: Option<(AudioMixHashCacheKey, u64)>,
    /// Fingerprint of the timeline audio mix currently loaded into `audio_output`.
    audio_mix_hash: u64,
    /// Inclusive start and exclusive end frames currently mixed inside `audio_output`.
    audio_window_start: u32,
    audio_window_end: u32,
    /// Last mix fingerprint for which opening `audio_output` was attempted (avoids retry storms on headless devices).
    audio_stream_attempted_hash: u64,
    /// Latch preventing repeated CPAL retries across 60s windows and toast spam when audio output is unavailable.
    audio_failure_latch: AudioOutputFailureLatch,
    last_audio_epoch: u64,
    last_audio_playing: bool,
    /// When playback last stopped with the output stream open.
    audio_idle_since: Instant,
    last_audio_speed: f64,
    last_audio_frame: f64,
    last_audio_loop: bool,
    last_audio_fps: f64,
    last_audio_seq_len: f64,
    /// Non-blocking startup `ffmpeg -version` probe channel.
    #[cfg(not(target_arch = "wasm32"))]
    ffmpeg_probe_rx: Option<Receiver<Result<String, ExportError>>>,
    /// On-demand "No FFmpeg Inside" setup banner, modal dialog, and background installer state.
    #[cfg(not(target_arch = "wasm32"))]
    ffmpeg_setup: FfmpegSetupState,
    /// Non-blocking GitHub Releases update checker banner, modal, and background worker state.
    #[cfg(not(target_arch = "wasm32"))]
    update_check: UpdateCheckState,
    /// Offline post-update What's New notice and release-history dialog state.
    whats_new: WhatsNewState,
    /// In-flight background video imports processed off the UI thread.
    pending_media_imports: Vec<PendingMediaImport>,
    /// Background shader pack startup scanner, lazy loader, and importer state.
    #[cfg(not(target_arch = "wasm32"))]
    shader_packs: ShaderPackWorkerState,
    /// Confirmed numbered-image sequences being encoded as APNG off the UI thread.
    #[cfg(not(target_arch = "wasm32"))]
    pending_image_sequence_imports: Vec<PendingImageSequenceImport>,
    /// Numbered images waiting for the user's sequence/separate import choice.
    #[cfg(not(target_arch = "wasm32"))]
    image_sequence_import: Option<ImageSequenceImportState>,
    #[cfg(target_arch = "wasm32")]
    web: web::AppState,
    active_export: Option<ActiveExportJob>,
    /// Cancelled export workers from previous projects being reaped asynchronously without touching the current project's `export_status`.
    retired_exports: Vec<ActiveExportJob>,
    /// Monotonic identifier counter for queued export jobs.
    next_export_job_id: u64,
    /// Captured project/plugin snapshots keyed by `ExportQueueJob::id`.
    export_queue_snapshots: HashMap<u64, ExportQueueSnapshot>,
    /// Directory storing periodic `.zcraft` autosave recovery snapshots.
    #[cfg(not(target_arch = "wasm32"))]
    recovery_dir: PathBuf,
    /// Timestamp of the last autosave tick.
    #[cfg(not(target_arch = "wasm32"))]
    last_autosave_at: Instant,
    /// Session revision captured by the most recent disk autosave snapshot.
    #[cfg(not(target_arch = "wasm32"))]
    last_autosave_revision: u64,
    /// In-flight background periodic autosave worker channel returning the saved revision.
    #[cfg(not(target_arch = "wasm32"))]
    pending_autosave: Option<Receiver<Result<u64, String>>>,
    /// In-flight background explicit project save. Completion is applied on the UI thread.
    #[cfg(not(target_arch = "wasm32"))]
    pending_project_save: Option<PendingProjectSave>,
    /// Destructive action deferred until a background save from the unsaved-changes dialog finishes.
    #[cfg(not(target_arch = "wasm32"))]
    pending_post_save_action: Option<PendingUnsavedAction>,
    /// In-flight restore point captured before replacing dirty in-memory work.
    #[cfg(not(target_arch = "wasm32"))]
    pending_restore_point_backup: Option<PendingRestorePointBackup>,
    /// Backup failure waiting for the user's keep/continue choice.
    #[cfg(not(target_arch = "wasm32"))]
    failed_restore_point_backup: Option<(String, RestorePointContinuation)>,
    /// Optional non-blocking crash-recovery banner offered on launch when a recovery snapshot exists.
    startup_recovery_banner: Option<RecoverySnapshotInfo>,
    /// Whether `egui-winit`'s in-memory clipboard stub has been seeded with `CLIPBOARD_SENTINEL`.
    #[cfg(not(target_arch = "wasm32"))]
    clipboard_bridge_seeded: bool,
    /// Revision & peak-asset-count guard preventing per-frame `ac.id.to_string()` scans in `sync_timeline_audio_peaks`.
    last_audio_peaks_sync_rev: Option<u64>,
    last_audio_peaks_asset_count: usize,
    /// Cached `session.revision()` for `cached_missing_plugins`.
    cached_missing_plugins_revision: Option<u64>,
    /// Disabled built-in plugin IDs currently required by the open project.
    cached_missing_plugins: Vec<String>,
    /// Disabled required plugin IDs dismissed by the user for the current project session.
    dismissed_missing_plugins: BTreeSet<String>,
    /// Enabled plugins for which the opened project was saved with a newer semver version.
    newer_plugin_versions_banner: Vec<zc_plugin::NewerPluginVersion>,
    /// Whether the newer-plugin-version notice has been dismissed for the current project.
    newer_plugin_versions_dismissed: bool,
    pending_eyedropper: Option<(String, String)>,
    /// Property waiting for the color the eyedropper picked.
    #[cfg(not(target_arch = "wasm32"))]
    pending_color_sample: Option<PendingColorSample>,
    /// Still image being rendered and written in the background.
    #[cfg(not(target_arch = "wasm32"))]
    pending_frame_export: Option<Receiver<Result<PathBuf, String>>>,
    eyedropper_swallow_pointer: bool,
    pending_unsaved_dialog: Option<PendingUnsavedAction>,
    /// API-1 plugin removal waiting for confirmation because the open project uses it.
    pending_remove_api_plugin: Option<String>,
    /// Property dialog for an API-1 plugin command.
    pending_plugin_command_dialog: Option<PluginCommandDialogState>,
    /// Session-scoped remembered inputs keyed by `(plugin id, command id)`.
    plugin_command_memory: HashMap<(String, String), BTreeMap<String, Value>>,
    allow_close_now: bool,
    last_canvas_rect: Option<Rect>,
    last_viewport_rect: Option<Rect>,
    force_single_render: bool,
    /// Time of the last input event, in egui's clock.
    last_input_at: f64,
    last_tick: Instant,
    last_title: String,
    status_toast: Option<(String, Instant)>,
    /// Last GPU viewport render error emitted (throttles stderr spam and UI error toasts until error changes or clears).
    last_viewport_render_error: Option<String>,
}

impl Drop for ZoidCraftApp {
    fn drop(&mut self) {
        self.save_user_preferences(true);
        self.reset_live_audio_output();
        if let Some(mut job) = self.active_export.take() {
            let _ = job.cancel_and_join_bounded(EXPORT_SHUTDOWN_JOIN_TIMEOUT);
        }
        for mut job in self.retired_exports.drain(..) {
            let _ = job.cancel_and_join_bounded(Duration::from_millis(50));
        }
        self.renderer = None;
        // A panic also drops the app, and then the backups must be offered on the next start.
        #[cfg(not(target_arch = "wasm32"))]
        if !std::thread::panicking() {
            write_clean_shutdown_marker(&self.recovery_dir);
        }
    }
}

impl eframe::App for ZoidCraftApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        CLEAR_BG_RGBA
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        #[cfg(not(target_arch = "wasm32"))]
        ui::clipboard::bridge_raw_input_paste(raw_input, &mut ui::clipboard::read_system_clipboard);
        #[cfg(target_arch = "wasm32")]
        ui::clipboard::bridge_web_paste(raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        ui::controls::reset_transient_popover_escape_flag(&ctx);

        // 0. Seed `egui-winit`'s in-memory clipboard stub once on launch with a non-empty
        //    sentinel (without touching the user's real OS clipboard) so `Cmd/Ctrl+V` always
        //    emits `Event::Paste` that `raw_input_hook` refreshes from the live OS clipboard.
        #[cfg(not(target_arch = "wasm32"))]
        if !self.clipboard_bridge_seeded {
            self.clipboard_bridge_seeded = true;
            ctx.copy_text(ui::clipboard::CLIPBOARD_SENTINEL.to_owned());
        }

        // 1. Live theme & history-budget sync (only updates when values changed).
        ui::theme_library::sync_plugin_themes(&mut self.theme, &self.session.plugins);
        if self.applied_theme.as_ref() != Some(&self.theme) {
            apply_cm3_style(&ctx, &self.theme);
            self.applied_theme = Some(self.theme.clone());
        }
        let (undo_entries, undo_bytes) = self.workspace.panels.app_settings.undo_limits();
        if self.session.history.max_entries() != undo_entries
            || self.session.history.max_bytes() != undo_bytes
        {
            self.session.history.set_limits(undo_entries, undo_bytes);
        }

        // 2. Real-time playback tick, audio peak sync, close guard, drag-drop, and export worker polling.
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.poll_pending_restore_point_backup(&ctx);
            self.poll_pending_project_save(&ctx);
        }
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close_now {
            #[cfg(not(target_arch = "wasm32"))]
            let restore_backup_busy = self.pending_restore_point_backup.is_some()
                || self.failed_restore_point_backup.is_some();
            #[cfg(target_arch = "wasm32")]
            let restore_backup_busy = false;
            #[cfg(not(target_arch = "wasm32"))]
            let saving = self.pending_project_save.is_some()
                && !restore_backup_busy
                && self.active_export.is_none();
            #[cfg(target_arch = "wasm32")]
            let saving = false;
            if saving {
                // Quitting now would drop the file that is being written.
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.pending_unsaved_dialog = None;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.pending_post_save_action = Some(PendingUnsavedAction::CloseWindow);
                }
            } else if restore_backup_busy || self.needs_confirmation_before_replace_or_close() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                #[cfg(not(target_arch = "wasm32"))]
                if let Some(pending) = self.pending_restore_point_backup.as_mut() {
                    pending.continuation =
                        RestorePointContinuation::UnsavedAction(PendingUnsavedAction::CloseWindow);
                }
                if !restore_backup_busy {
                    self.pending_unsaved_dialog = Some(PendingUnsavedAction::CloseWindow);
                }
            }
        }
        self.workspace.suppress_shortcuts = self.pending_unsaved_dialog.is_some()
            || self.pending_remove_api_plugin.is_some()
            || self.pending_plugin_command_dialog.is_some()
            || self.whats_new.dialog_open;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.workspace.suppress_shortcuts |= self.pending_restore_point_backup.is_some();
            self.workspace.suppress_shortcuts |= self.failed_restore_point_backup.is_some();
            self.workspace.suppress_shortcuts |= self.ffmpeg_setup.open;
            self.workspace.suppress_shortcuts |= self.update_check.dialog_open;
            self.workspace.suppress_shortcuts |= self.image_sequence_import.is_some();
            self.poll_ffmpeg_probe(&ctx);
            self.poll_ffmpeg_install(&ctx);
            self.poll_update_check(&ctx);
        }
        #[cfg(target_arch = "wasm32")]
        self.poll_web_tasks(&ctx);
        // An import ends the open undo step, which would cut a drag in two.
        if self.session.history.is_in_transaction() && ctx.input(|i| i.pointer.any_down()) {
            ctx.request_repaint_after(Duration::from_millis(33));
        } else {
            self.poll_pending_media_imports(&ctx);
            #[cfg(not(target_arch = "wasm32"))]
            self.poll_pending_image_sequence_imports(&ctx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.poll_audio_decodes(&ctx);
        self.sync_timeline_audio_peaks();
        self.tick_playback_and_meter(&ctx);
        let was_playing = self.session.playback.is_playing();
        self.poll_export_worker(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.poll_frame_export(&ctx);
            self.poll_viewport_color();
        }
        #[cfg(not(target_arch = "wasm32"))]
        self.poll_shader_pack_workers(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        self.maybe_periodic_autosave(&ctx);

        #[cfg(target_arch = "wasm32")]
        if self.pending_unsaved_dialog.is_none() {
            self.handle_web_drops(&ctx);
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.pending_unsaved_dialog.is_none() {
            let dropped_paths: Vec<PathBuf> = ctx.input(|i| {
                i.raw
                    .dropped_files
                    .iter()
                    .map(|f| f.path().to_path_buf())
                    .collect()
            });
            if !dropped_paths.is_empty() {
                let drop_target = ctx
                    .input(|i| i.pointer.hover_pos().or_else(|| i.pointer.latest_pos()))
                    .and_then(|pointer| {
                        crate::ui::timeline::file_drop_target_from_state(
                            &self.timeline,
                            pointer,
                            self.session.document().fps,
                        )
                    });
                self.handle_dropped_files_with_target(dropped_paths, drop_target);
            }
        }

        let eyedropper_cancelled = self.handle_eyedropper_click(&ctx);

        // 3. Dispatch full keyboard shortcuts (respecting Timeline focus for C/L,
        //    reporting floating-window Undo/Redo errors, and handling LIFO Escape while
        //    yielding Escape to any open foreground transient popover like Color Picker).
        if let Some(ref fid) = self.workspace.panels.floating_windows.focused_id
            && !self.workspace.panels.floating_windows.is_open(fid)
        {
            self.workspace.panels.floating_windows.clear_focus();
        }
        if !self.workspace.suppress_shortcuts
            && !ctx.egui_wants_keyboard_input()
            && !ctx.text_edit_focused()
        {
            let open_palette = ctx.input_mut(|i| {
                i.consume_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    Key::K,
                )) || i
                    .consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::CTRL, Key::K))
            });
            if open_palette {
                self.workspace.command_palette_open = true;
                self.workspace.command_palette_state.query.clear();
                self.workspace.command_palette_state.active_index = 0;
                self.workspace.command_palette_state.just_opened = true;
            }
        }
        let transient_popover_owns_esc = ui::controls::is_transient_popover_open(&ctx)
            || ui::controls::transient_popover_consumed_escape(&ctx);
        if !eyedropper_cancelled && self.pending_unsaved_dialog.is_none() {
            if let Some(focused_win_id) = self.workspace.panels.floating_windows.focused_id.clone()
            {
                if !ui::shortcuts::shortcut_input_blocked(&ctx) {
                    let in_shader_editor = focused_win_id == "shader_editor";
                    // The Theme Editor has its own undo history for theme edits.
                    let in_theme_editor = focused_win_id == ui::panels::THEME_EDITOR_WINDOW_ID;
                    let (undo, redo, save_with_assets, save_no_assets, esc) = ctx.input(|i| {
                        let ctrl = i.modifiers.ctrl || i.modifiers.command;
                        let shift = i.modifiers.shift;
                        let alt = i.modifiers.alt;
                        (
                            ctrl && !alt && !shift && !in_theme_editor && i.key_pressed(Key::Z),
                            ctrl && !alt
                                && !in_theme_editor
                                && (i.key_pressed(Key::Y) || (shift && i.key_pressed(Key::Z))),
                            ctrl && !alt && !shift && !in_shader_editor && i.key_pressed(Key::S),
                            ctrl && !alt && shift && !in_shader_editor && i.key_pressed(Key::S),
                            !ctrl && !alt && !shift && i.key_pressed(Key::Escape),
                        )
                    });
                    if redo {
                        let key = if ctx.input(|i| i.key_pressed(Key::Y)) {
                            Key::Y
                        } else {
                            Key::Z
                        };
                        if let Err(err) = self.session.execute(Command::Redo) {
                            self.show_toast(err.to_string());
                        }
                        consume_dispatched_shortcut_keys(&ctx, &[key]);
                    } else if undo {
                        if let Err(err) = self.session.execute(Command::Undo) {
                            self.show_toast(err.to_string());
                        }
                        consume_dispatched_shortcut_keys(&ctx, &[Key::Z]);
                    } else if save_with_assets || save_no_assets {
                        let _ = self.handle_save_project(save_with_assets);
                        consume_dispatched_shortcut_keys(&ctx, &[Key::S]);
                    } else if esc && !transient_popover_owns_esc {
                        // Close only the topmost focused floating window in LIFO order,
                        // transferring focus to the next highest open window.
                        self.workspace
                            .panels
                            .floating_windows
                            .close(&focused_win_id);
                        if self.workspace.panels.floating_windows.focused_id.is_none()
                            && self.graph_editor.open
                        {
                            self.graph_editor.window_focused = true;
                        }
                        consume_dispatched_shortcut_keys(&ctx, &[Key::Escape]);
                    }
                }
            } else {
                #[cfg(not(target_arch = "wasm32"))]
                self.try_import_os_clipboard_media(&ctx);

                // Guard unmodified `C` when Timeline has focus (and Graph Editor is not focused)
                // so Timeline's razor/cut shortcut is not hijacked by the global Editing Camera toggle.
                let graph_editor_focused =
                    self.graph_editor.open && self.graph_editor.window_focused;
                let stashed_timeline_keys = if self.workspace.focused_panel == PanelFocus::Timeline
                    && !graph_editor_focused
                {
                    let mut stashed = Vec::new();
                    ctx.input_mut(|i| {
                        i.events.retain(|ev| {
                            let is_unmodified_c = matches!(
                                ev,
                                egui::Event::Key {
                                    key: Key::C,
                                    pressed: true,
                                    modifiers,
                                    ..
                                } if !modifiers.ctrl && !modifiers.command && !modifiers.alt && !modifiers.shift
                            );
                            if is_unmodified_c {
                                stashed.push(ev.clone());
                                false
                            } else {
                                true
                            }
                        });
                    });
                    stashed
                } else {
                    Vec::new()
                };

                let shortcut_outcome = dispatch_shortcuts_with_context(
                    &ctx,
                    &mut self.session,
                    &mut self.timeline,
                    &mut self.graph_editor,
                    &mut self.viewport,
                    self.workspace.focused_panel,
                    self.workspace.context_tab(),
                );
                if !shortcut_outcome.handled_keys.is_empty()
                    || shortcut_outcome.consumed_clipboard_events
                {
                    consume_dispatched_shortcut_events(
                        &ctx,
                        &shortcut_outcome.handled_keys,
                        shortcut_outcome.consumed_clipboard_events,
                    );
                }
                if !stashed_timeline_keys.is_empty() {
                    ctx.input_mut(|i| i.events.extend(stashed_timeline_keys));
                }
                if shortcut_outcome.new_project_requested {
                    self.handle_new_project();
                }
                if shortcut_outcome.open_project_requested {
                    self.handle_open_project();
                }
                if shortcut_outcome.save_project_requested {
                    let _ = self.handle_save_project(!shortcut_outcome.save_without_assets);
                }
                if let Some(err) = shortcut_outcome.last_error {
                    self.show_toast(err);
                } else if let Some(msg) = shortcut_outcome.status_message {
                    self.show_toast(msg);
                }
            }
        }

        // Keep `editing_camera` synced with selection so the toolbar button and Camera Switcher
        // never indicate Editing Camera ON while the viewport renders Preview mode.
        if self.session.playback.editing_camera && !selected_clip_is_scene3d(&self.session) {
            self.session.playback.editing_camera = false;
        }

        // 4. Viewport picture, preview worker & cache telemetry sync.
        self.update_viewport_gpu(&ctx);
        let (viewport_tex, cached_used_bytes) = if let Some(r) = self.renderer.as_mut() {
            let spans = r.preview_cache_spans();
            if self.timeline.cached_frame_spans.as_slice() != spans {
                self.timeline.cached_frame_spans.clear();
                self.timeline.cached_frame_spans.extend_from_slice(spans);
            }
            (r.texture_id(), r.preview_cache_used_bytes())
        } else {
            self.timeline.cached_frame_spans.clear();
            (None, 0_u64)
        };
        ctx.data_mut(|d| {
            d.insert_temp(Id::unique("zc_preview_cache_used_bytes"), cached_used_bytes);
        });

        // 5. Render pixel-exact Workspace shell inside CentralPanel (eframe 0.37 API).
        let mut ui_actions = Vec::new();
        let mut open_graph_target: Option<(String, String)> = None;
        let mut vp_edit_text_clip: Option<String> = None;
        let mut vp_open_edit_clip: Option<String> = None;
        let mut tl_edit_text_clip: Option<(String, bool)> = None;
        let mut tl_open_edit_clip: Option<String> = None;
        let mut canvas_rect_this_frame: Option<Rect> = None;
        let mut viewport_rect_this_frame: Option<Rect> = None;
        let mut viewport_force_refresh = false;

        // Sync shortcuts -> toolbar before workspace renders so toolbar reflects V/P/Q immediately.
        let draw_tool_before_ui = self.viewport.active_draw_tool;
        self.workspace.viewport_draw_tool = draw_tool_before_ui;
        self.workspace.external_shortcuts_dispatched = true;
        let fps_overlay_before_ui = self.workspace.panels.app_settings.show_fps_overlay;
        self.viewport.show_fps_overlay = fps_overlay_before_ui;
        let graph_focused_for_timeline = self.graph_editor.open && self.graph_editor.window_focused;

        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(BG_SUNKEN))
            .show(ui, |ui| {
                let palette = self.theme.palette;
                self.timeline.clip_type_colors = self.theme.clip_type_colors();
                self.viewport.transparency_grid = self.workspace.transparency_grid;
                self.viewport.motion_path_visible = self.workspace.motion_path_visible;
                self.workspace.graph_open = self.graph_editor.open;
                let viewport_state = &mut self.viewport;
                let timeline_state = &mut self.timeline;

                ui_actions = self.workspace.show(
                    ui,
                    &mut self.session,
                    &mut self.theme,
                    |vp_ui, vp_rect, _focused, session| {
                        let vp_action =
                            show_viewport(vp_ui, session, viewport_state, viewport_tex, &palette);
                        viewport_rect_this_frame = vp_action.panel_rect.or(Some(vp_rect));
                        canvas_rect_this_frame = vp_action.canvas_rect;
                        if vp_action.force_refresh {
                            viewport_force_refresh = true;
                        }
                        if let Some(cid) = vp_action.edit_text_clip_id {
                            vp_edit_text_clip = Some(cid);
                        }
                        if let Some(cid) = vp_action.open_edit_clip_id {
                            vp_open_edit_clip = Some(cid);
                        }
                    },
                    |tl_ui, _tl_rect, focused, session| {
                        timeline_state.focused = focused && !graph_focused_for_timeline;
                        let tl_action = show_timeline(tl_ui, session, timeline_state, &palette);
                        if tl_action.open_graph_editor_for.is_some() {
                            open_graph_target = tl_action.open_graph_editor_for;
                        }
                        if let Some(cid) = tl_action.edit_text_clip_id {
                            tl_edit_text_clip = Some((cid, true));
                        } else if let Some(cid) = tl_action.selected_text_clip_id {
                            tl_edit_text_clip = Some((cid, false));
                        }
                        if let Some(cid) = tl_action.open_edit_clip_id {
                            tl_open_edit_clip = Some(cid);
                        }
                    },
                );
            });

        let settings_visible = self.workspace.is_tab_shown(SideTab::Settings)
            && !matches!(
                self.workspace.maximized_panel,
                Some(PanelFocus::Viewport | PanelFocus::Timeline)
            );
        self.workspace
            .panels
            .commit_default_fps_on_blur(&ctx, &mut self.session, settings_visible);
        if viewport_force_refresh {
            self.force_single_render = true;
        }

        // Bidirectional FPS badge sync: Settings toggle propagates into viewport, while clicking
        // the viewport FPS badge to hide it propagates back into AppSettings (and persists via save_user_preferences).
        if self.workspace.panels.app_settings.show_fps_overlay != fps_overlay_before_ui {
            self.viewport.show_fps_overlay = self.workspace.panels.app_settings.show_fps_overlay;
            ctx.request_repaint();
        } else if self.viewport.show_fps_overlay != fps_overlay_before_ui {
            self.workspace.panels.app_settings.show_fps_overlay = self.viewport.show_fps_overlay;
            ctx.request_repaint();
        }

        // Bidirectional draw-tool sync: toolbar clicks propagate into viewport; viewport mutations propagate back.
        if self.workspace.viewport_draw_tool != draw_tool_before_ui {
            self.viewport.active_draw_tool = self.workspace.viewport_draw_tool;
            ctx.request_repaint();
        } else if self.viewport.active_draw_tool != draw_tool_before_ui {
            self.workspace.viewport_draw_tool = self.viewport.active_draw_tool;
        }

        self.last_canvas_rect = canvas_rect_this_frame;
        self.last_viewport_rect = viewport_rect_this_frame;
        self.prune_export_queue_snapshots();

        // 6. Process bubbled workspace/panel/timeline actions.
        let fw_focus_before_graph = self.workspace.panels.floating_windows.focused_id.clone();
        if let Some((target_id, prop)) = open_graph_target {
            self.graph_editor.focused_property = Some((target_id, prop));
            self.graph_editor.follow_selection = false;
            self.graph_editor.open = true;
            self.graph_editor.window_focused = true;
            self.workspace.panels.floating_windows.clear_focus();
        }

        if vp_open_edit_clip.is_some()
            || tl_open_edit_clip.is_some()
            || self.pending_open_edit_clip_id.take().is_some()
        {
            self.workspace.open_tab(SideTab::Edit);
        }
        let edit_text_clip = vp_edit_text_clip
            .map(|cid| (cid, true))
            .or(tl_edit_text_clip);
        if let Some((cid, focus_text)) = edit_text_clip {
            if focus_text || self.workspace.is_tab_shown(SideTab::Media) {
                self.workspace.open_tab(SideTab::Edit);
            }
            if focus_text {
                self.workspace.panels.pending_focus_text_clip_id = Some(cid);
            }
        }

        for action in ui_actions {
            match action {
                UiAction::NewProject => self.handle_new_project(),
                UiAction::OpenPluginTemplate {
                    plugin_id,
                    template_id,
                } => self.handle_open_plugin_template(&plugin_id, &template_id),
                UiAction::OpenProject => self.handle_open_project(),
                UiAction::DisablePlugins(plugin_ids) => self.handle_disable_plugins(plugin_ids),
                UiAction::DisableAllOptionalPlugins => self.handle_disable_all_optional_plugins(),
                UiAction::ImportEffectPackZip => self.handle_import_effect_pack_zip(),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::ImportEffectPackFolder => self.handle_import_effect_pack_folder(),
                UiAction::ImportApiPluginArchive => self.handle_import_api_plugin_archive(),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::ImportApiPluginFolder => self.handle_import_api_plugin_folder(),
                UiAction::RemoveEffectPack(pack_id) => self.handle_remove_effect_pack(&pack_id),
                UiAction::RemoveApiPlugin(plugin_id) => self.handle_remove_api_plugin(&plugin_id),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::ShowApiPluginInFinder(plugin_id) => {
                    self.handle_show_api_plugin_in_finder(&plugin_id);
                }
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::ReloadApiPlugin(plugin_id) => self.handle_reload_api_plugin(&plugin_id),
                UiAction::RunApiPluginCommand {
                    plugin_id,
                    command_id,
                } => self.handle_run_api_plugin_command(&plugin_id, &command_id),
                UiAction::OpenPluginsTab => self.workspace.open_tab(SideTab::Plugins),
                UiAction::SaveProject { include_assets } => {
                    let _ = self.handle_save_project(include_assets);
                }
                UiAction::ImportMedia => self.handle_import_media(),
                UiAction::PickAssetForProperty {
                    target_id,
                    property,
                    is_lut,
                } => self.handle_pick_asset_for_property(target_id, property, is_lut),
                #[cfg(target_arch = "wasm32")]
                UiAction::RelinkWebAsset(asset_id) => {
                    self.pick_web_file("", web::FileAction::Relink { asset_id });
                }
                #[cfg(target_arch = "wasm32")]
                UiAction::ImportWebSvg(clip_id) => {
                    self.pick_web_file(".svg", web::FileAction::ImportSvg { clip_id });
                }
                UiAction::OpenGraphEditor => {
                    if self.graph_editor.open {
                        self.graph_editor
                            .cancel_active_interaction(&mut self.session);
                        self.graph_editor.open = false;
                    } else {
                        self.graph_editor.open = true;
                        self.graph_editor.window_focused = true;
                        self.workspace.panels.floating_windows.clear_focus();
                    }
                }
                UiAction::OpenGraphForProperty {
                    target_id,
                    property,
                } => {
                    self.graph_editor.focused_property = Some((target_id, property));
                    self.graph_editor.follow_selection = false;
                    self.graph_editor.open = true;
                    self.graph_editor.window_focused = true;
                    self.workspace.panels.floating_windows.clear_focus();
                }
                UiAction::EditPath { clip_id, source } => {
                    self.viewport.active_draw_tool = Some(1);
                    self.workspace.viewport_draw_tool = Some(1);
                    self.viewport.select_single_path_vertex(clip_id, source, 0);
                }
                UiAction::OpenTextInspector {
                    clip_id,
                    focus_text,
                } => {
                    self.workspace.open_tab(SideTab::Edit);
                    if focus_text {
                        self.workspace.panels.pending_focus_text_clip_id = Some(clip_id);
                    }
                }
                UiAction::OpenSideTab(tab) => self.workspace.open_tab(tab),
                UiAction::StartExport(cfg) => self.handle_start_export(cfg),
                UiAction::AddToExportQueue(cfg) => self.handle_add_to_export_queue(cfg),
                UiAction::RunExportQueue => self.handle_run_export_queue(),
                UiAction::CancelExport => self.cancel_active_export(),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::OpenOutputFolder(path) => self.handle_open_output_folder(&path),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::OpenFfmpegSetup => self.open_ffmpeg_setup_modal(),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::BrowseFfmpegBinary => self.handle_browse_ffmpeg_binary(),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::ClearFfmpegBinary => self.handle_clear_ffmpeg_binary(),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::ReprobeFfmpeg => self.trigger_ffmpeg_reprobe(),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::SaveRecoverySnapshotNow => self.handle_save_recovery_snapshot_now(),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::RestoreRecoverySnapshot(path) => {
                    self.handle_restore_recovery_snapshot(&path);
                }
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::DeleteRecoverySnapshot(path) => {
                    self.handle_delete_recovery_snapshot(&path);
                }
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::CheckForUpdates => self.trigger_update_check(true),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::OpenUpdateDetails => self.open_update_details_modal(),
                #[cfg(not(target_arch = "wasm32"))]
                UiAction::ClearSkippedUpdate => self.clear_skipped_update_version(),
                UiAction::OpenWhatsNew => self.open_whats_new_modal(true),
                UiAction::EyedropperActivate {
                    target_id,
                    property,
                } => {
                    self.pending_eyedropper = Some((target_id, property));
                }
                UiAction::SingleFrameRender => {
                    self.force_single_render = true;
                }
                UiAction::CreateFullLayerShapeOrMask => {
                    let mut action = ui::viewport::ViewportAction::default();
                    let kind = self.viewport.quick_shape_kind;
                    if ui::viewport::create_full_layer_shape_or_mask(
                        &mut self.session,
                        &mut self.viewport,
                        kind,
                        &mut action,
                    ) {
                        self.workspace.viewport_draw_tool = self.viewport.active_draw_tool;
                        self.force_single_render = true;
                    }
                }
                UiAction::StatusMessage(msg) => self.show_toast(msg),
                UiAction::ImportThemeFile => self.handle_import_theme_file(),
                UiAction::ExportThemeFile { file_name, json } => {
                    self.handle_export_theme_file(&file_name, &json);
                }
            }
        }

        for project_action in self.workspace.panels.take_project_actions() {
            match project_action {
                ProjectAction::ExportPz => {
                    let _ = self.handle_export_pz();
                }
            }
        }

        // 7. Floating dual-mode Graph Editor / Graph Editor 2 + Easing+ window.
        let graph_open_before_window = self.graph_editor.open;
        let graph_focused_before_window = self.graph_editor.window_focused;
        if self.graph_editor.open {
            let _ = show_graph_editor_window(
                &ctx,
                &mut self.session,
                &mut self.graph_editor,
                &self.theme.palette,
            );
            if self.graph_editor.window_focused && !graph_focused_before_window {
                self.workspace.panels.floating_windows.clear_focus();
            }
        }
        self.workspace.graph_open = self.graph_editor.open;
        if self.graph_editor.open != graph_open_before_window {
            ctx.request_repaint();
        }

        // Keep Pro Editor floating windows (Node Graph Editor & Color Looks Setup) rendered
        // even when Viewport or Timeline is maximized and `show_side_panel` is skipped.
        if matches!(
            self.workspace.maximized_panel,
            Some(PanelFocus::Viewport | PanelFocus::Timeline)
        ) {
            let screen_rect = ctx.input(|i| i.viewport_rect());
            show_pro_editor_windows(
                &ctx,
                screen_rect,
                &mut self.workspace.panels.floating_windows,
                &mut self.workspace.panels.node_graph_editor,
                &mut self.workspace.panels.looks_editor,
                &mut self.workspace.panels.effect_setup_editor,
                &mut self.workspace.panels.lens_flare_options,
                &mut self.workspace.panels.particle_designer,
                &mut self.session,
                &self.theme,
            );
        }
        if self.workspace.panels.floating_windows.focused_id != fw_focus_before_graph
            && self.workspace.panels.floating_windows.focused_id.is_some()
        {
            self.graph_editor.window_focused = false;
        }

        // 8. Post-UI repaint scheduling & transport synchronization so UI mutations
        //    never stall behind idle repaint sleep.
        if self.session.playback.is_playing() != was_playing {
            self.tick_playback_and_meter(&ctx);
            ctx.request_repaint();
        }
        if self.active_export.is_some()
            || !self.retired_exports.is_empty()
            || !self.pending_media_imports.is_empty()
        {
            ctx.request_repaint_after(Duration::from_millis(33));
        }
        if self.viewport_needs_update() {
            ctx.request_repaint();
        }

        // 9. Modals, status overlays, native window title sync, and OS clipboard mirroring.
        // (The single canonical FPS pill lives in `viewport.rs` and is driven by
        // `self.viewport.show_fps_overlay`.)
        self.show_unsaved_changes_modal(&ctx);
        self.show_remove_api_plugin_modal(&ctx);
        self.show_plugin_command_dialog(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.show_restore_point_backup_modals(&ctx);
            self.show_project_save_progress(&ctx);
        }
        self.show_status_overlays(&ctx);
        self.show_whats_new_banner(&ctx);
        self.show_whats_new_modal(&ctx);
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.show_ffmpeg_setup_banner(&ctx);
            self.show_ffmpeg_setup_modal(&ctx);
            self.show_update_banner(&ctx);
            self.show_update_modal(&ctx);
            self.show_image_sequence_import_modal(&ctx);
            self.show_image_sequence_import_progress(&ctx);
        }
        self.update_window_title(&ctx);
        self.save_user_preferences(false);
        #[cfg(target_arch = "wasm32")]
        web::poll_video_repaint(&ctx);

        // Mirror `Cmd+C`/`Cmd+X` from any focused `TextEdit` widget (Expression Editor,
        // Shader Editor, 2D Text, etc.) to the native OS clipboard.
        let output_commands = ctx.output(|o| o.commands.clone());
        ui::clipboard::mirror_output_copy_commands(
            &output_commands,
            &mut ui::clipboard::write_os_clipboard_raw,
        );
    }
}

// ---------------------------------------------------------------------------
// Shortcut Deduplication & Selection Helpers
// ---------------------------------------------------------------------------

fn consume_dispatched_shortcut_keys(ctx: &egui::Context, handled_keys: &[Key]) {
    consume_dispatched_shortcut_events(ctx, handled_keys, false);
}

fn consume_dispatched_shortcut_events(
    ctx: &egui::Context,
    handled_keys: &[Key],
    consume_clipboard: bool,
) {
    if handled_keys.is_empty() && !consume_clipboard {
        return;
    }
    ctx.input_mut(|i| {
        i.events.retain(|ev| {
            if consume_clipboard && matches!(ev, egui::Event::Copy | egui::Event::Paste(_)) {
                return false;
            }
            !matches!(
                ev,
                egui::Event::Key {
                    key,
                    pressed: true,
                    ..
                } if handled_keys.contains(key)
            )
        });
    });
}

// ---------------------------------------------------------------------------
// Native Entry Point
// ---------------------------------------------------------------------------

/// Launches the desktop editor with native graphics and OS integration.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_desktop() -> eframe::Result {
    tracing_subscriber::fmt::init();

    let initial_project = std::env::args_os()
        .skip(1)
        .find(|arg| !arg.to_string_lossy().starts_with('-'))
        .map(PathBuf::from)
        .filter(|path| path.is_file());

    // An empty icon keeps the sharper bundled .icns in the macOS Dock; without one eframe shows its own logo.
    let icon = if cfg!(target_os = "macos") {
        egui::IconData::default()
    } else {
        eframe::icon_data::from_png_bytes(include_bytes!(
            "../../../packaging/icons/zoidcraft-256.png"
        ))
        .expect("bundled icon is a valid PNG")
    };

    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(icon)
            // Matches zoidcraft.desktop, which is where Wayland gets the icon from.
            .with_app_id("zoidcraft")
            .with_inner_size([1280.0, 720.0])
            .with_min_inner_size([800.0, 540.0])
            .with_title("ZoidCraft"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    if let egui_wgpu::WgpuSetup::CreateNew(ref mut create_new) = options.wgpu_options.wgpu_setup {
        let base_descriptor = Arc::clone(&create_new.device_descriptor);
        create_new.device_descriptor = Arc::new(move |adapter| {
            let mut descriptor = base_descriptor(adapter);
            descriptor.required_features |= adapter.features()
                & (wgpu::Features::TIMESTAMP_QUERY
                    | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
            descriptor
        });
    }

    eframe::run_native(
        "ZoidCraft",
        options,
        Box::new(move |cc| {
            let mut app = ZoidCraftApp::new(cc);
            if let Some(ref path) = initial_project {
                app.open_project_from_path(path);
                // When opening a project directly via CLI, keep focus on the opened project
                // instead of showing a stale autosave recovery banner over it.
                app.startup_recovery_banner = None;
            }
            Ok(Box::new(app))
        }),
    )
}

impl ZoidCraftApp {
    pub(crate) fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Keep Cmd/Ctrl + 0 / + / - for ZoidCraft's viewport & timeline zoom rather than
        // globally rescaling egui's entire UI chrome.
        cc.egui_ctx.options_mut(|o| {
            o.zoom_with_keyboard = false;
        });
        install_cm3_fonts(&cc.egui_ctx);

        let preferences_path = default_preferences_path();
        let mut session = Session::new();
        let mut workspace = Cm3Workspace::new();
        #[cfg(not(target_arch = "wasm32"))]
        let mut saved_enabled_plugins = BTreeSet::new();
        let mut has_saved_preferences = false;
        let theme = if let Some(preferences) = UserPreferences::load(&preferences_path) {
            has_saved_preferences = true;
            #[cfg(not(target_arch = "wasm32"))]
            {
                saved_enabled_plugins = preferences.enabled_plugins.iter().cloned().collect();
            }
            preferences.restore_plugins(&mut session.plugins);
            workspace.panels.app_settings = preferences.app_settings;
            workspace.player_plus.preview_quality = preferences.preview_quality;
            preferences.workspace.apply(&mut workspace);
            preferences.theme
        } else {
            Cm3Theme::default()
        };
        let (undo_entries, undo_bytes) = workspace.panels.app_settings.undo_limits();
        session.history.set_limits(undo_entries, undo_bytes);
        apply_default_project_fps(&mut session, workspace.panels.app_settings.default_fps);
        auto_select_default_scene_clip(&mut session);
        session.playback.editing_camera = false;
        apply_cm3_style(&cc.egui_ctx, &theme);
        let pre_whats_new_fp = preferences_fingerprint(&workspace, &session.plugins, &theme);
        let (whats_new, next_last_seen) = WhatsNewState::from_startup(
            has_saved_preferences,
            workspace.panels.app_settings.last_seen_version.as_deref(),
            env!("CARGO_PKG_VERSION"),
        );
        workspace.panels.app_settings.last_seen_version = next_last_seen;
        let post_whats_new_fp = preferences_fingerprint(&workspace, &session.plugins, &theme);
        let last_preferences_write = if pre_whats_new_fp == post_whats_new_fp {
            Some((pre_whats_new_fp, true))
        } else {
            None
        };
        sync_export_settings_from_session(&session, &mut workspace.panels.export_settings);

        #[cfg(not(target_arch = "wasm32"))]
        let probe_rx = {
            let custom_ffmpeg = workspace
                .panels
                .app_settings
                .ffmpeg_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
            let custom_ffprobe = workspace
                .panels
                .app_settings
                .ffprobe_path
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
            zc_render::video::set_custom_media_tool_paths(custom_ffmpeg, custom_ffprobe);
            workspace.panels.export_status.ffmpeg_available = false;
            workspace.panels.export_status.ffmpeg_version = "checking...".to_owned();
            let (tx, rx) = mpsc::channel::<Result<String, ExportError>>();
            thread::spawn(move || {
                let _ = tx.send(probe_ffmpeg(None));
            });
            rx
        };
        #[cfg(target_arch = "wasm32")]
        web::configure_export_status(&mut workspace.panels.export_status);

        let init_fps = session.document().fps.max(1.0);
        let init_seq_len = session.document().sequence_length.max(1.0);
        let audio_clock = MasterPlaybackClock::new(init_fps, init_seq_len);
        audio_clock.set_loop(session.playback.looping);

        let renderer = match cc.wgpu_render_state.clone() {
            Some(render_state) => Some(ViewportGpuPresenter::from_eframe(
                render_state,
                &cc.egui_ctx,
            )),
            None => {
                tracing::warn!("eframe started without wgpu_render_state; viewport GPU disabled");
                None
            }
        };

        let init_epoch = session.playback.epoch_id;
        let init_loop = session.playback.looping;
        #[cfg(not(target_arch = "wasm32"))]
        let init_revision = session.revision();

        #[cfg(not(target_arch = "wasm32"))]
        let (recovery_dir, startup_recovery_banner) = {
            let dir = default_recovery_dir();
            let snapshots = list_recovery_snapshots_in_dir(&dir);
            let banner = latest_crash_recovery_snapshot_in_dir(&dir);
            workspace.panels.recovery_snapshots = snapshots;
            (dir, banner)
        };
        #[cfg(target_arch = "wasm32")]
        let startup_recovery_banner = None;

        let mut viewport = ViewportState::new();
        viewport.show_fps_overlay = workspace.panels.app_settings.show_fps_overlay;

        #[allow(unused_mut)]
        let mut app = Self {
            session,
            theme: theme.clone(),
            applied_theme: Some(theme),
            workspace,
            timeline: TimelineViewState::new(),
            pending_open_edit_clip_id: None,
            graph_editor: GraphEditorState::new(),
            viewport,
            renderer,
            current_file: None,
            preferences_path: Some(preferences_path),
            last_preferences_write,
            decoded_audio: HashMap::new(),
            asset_waveform_peaks: HashMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            pending_audio_decodes: None,
            audio_clock,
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
            last_audio_fps: init_fps,
            last_audio_seq_len: init_seq_len,
            #[cfg(not(target_arch = "wasm32"))]
            ffmpeg_probe_rx: Some(probe_rx),
            #[cfg(not(target_arch = "wasm32"))]
            ffmpeg_setup: FfmpegSetupState::default(),
            #[cfg(not(target_arch = "wasm32"))]
            update_check: UpdateCheckState::default(),
            whats_new,
            pending_media_imports: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            shader_packs: ShaderPackWorkerState::new_idle(
                default_shader_packs_dir(),
                saved_enabled_plugins,
                has_saved_preferences,
            ),
            #[cfg(not(target_arch = "wasm32"))]
            pending_image_sequence_imports: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            image_sequence_import: None,
            #[cfg(target_arch = "wasm32")]
            web: web::AppState::default(),
            active_export: None,
            retired_exports: Vec::new(),
            next_export_job_id: 1,
            export_queue_snapshots: HashMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            recovery_dir,
            #[cfg(not(target_arch = "wasm32"))]
            last_autosave_at: Instant::now(),
            #[cfg(not(target_arch = "wasm32"))]
            last_autosave_revision: init_revision,
            #[cfg(not(target_arch = "wasm32"))]
            pending_autosave: None,
            #[cfg(not(target_arch = "wasm32"))]
            pending_project_save: None,
            #[cfg(not(target_arch = "wasm32"))]
            pending_post_save_action: None,
            #[cfg(not(target_arch = "wasm32"))]
            pending_restore_point_backup: None,
            #[cfg(not(target_arch = "wasm32"))]
            failed_restore_point_backup: None,
            startup_recovery_banner,
            #[cfg(not(target_arch = "wasm32"))]
            clipboard_bridge_seeded: false,
            last_audio_peaks_sync_rev: None,
            last_audio_peaks_asset_count: 0,
            cached_missing_plugins_revision: None,
            cached_missing_plugins: Vec::new(),
            dismissed_missing_plugins: BTreeSet::new(),
            newer_plugin_versions_banner: Vec::new(),
            newer_plugin_versions_dismissed: false,
            pending_eyedropper: None,
            #[cfg(not(target_arch = "wasm32"))]
            pending_color_sample: None,
            #[cfg(not(target_arch = "wasm32"))]
            pending_frame_export: None,
            eyedropper_swallow_pointer: false,
            pending_unsaved_dialog: None,
            pending_remove_api_plugin: None,
            pending_plugin_command_dialog: None,
            plugin_command_memory: HashMap::new(),
            allow_close_now: false,
            last_canvas_rect: None,
            last_viewport_rect: None,
            force_single_render: true,
            last_input_at: 0.0,
            last_tick: Instant::now(),
            last_title: String::new(),
            status_toast: None,
            last_viewport_render_error: None,
        };
        #[cfg(all(not(target_arch = "wasm32"), not(test)))]
        app.spawn_startup_shader_pack_scan();
        #[cfg(all(not(target_arch = "wasm32"), not(test)))]
        if app.workspace.panels.app_settings.check_updates_on_startup {
            app.trigger_update_check(false);
        }
        app
    }
}
