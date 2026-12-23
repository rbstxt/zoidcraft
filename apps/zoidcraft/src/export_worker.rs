//! Background export worker, queue/snapshot management, progress polling,
//! and export settings conversion.

use super::*;

#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicU8, AtomicU64};

#[cfg(not(target_arch = "wasm32"))]
static EXPORT_HW_ACCEL_IDX: AtomicU8 = AtomicU8::new(0);
#[cfg(not(target_arch = "wasm32"))]
static EXPORT_SPEED_PRESET_IDX: AtomicU8 = AtomicU8::new(1);
#[cfg(not(target_arch = "wasm32"))]
static HW_PROBE_STARTED: AtomicBool = AtomicBool::new(false);
#[cfg(not(target_arch = "wasm32"))]
static HW_PROBE_BITS: AtomicU64 = AtomicU64::new(0);

/// Bit 32 flags a completed probe; the low 32 bits are the opaque `AvailableHwEncoders` bitset.
#[cfg(not(target_arch = "wasm32"))]
const HW_BIT_PROBED: u64 = 1 << 32;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn export_hardware_acceleration() -> zc_export::HardwareAcceleration {
    match EXPORT_HW_ACCEL_IDX.load(Ordering::Relaxed) {
        1 => zc_export::HardwareAcceleration::Auto,
        2 => zc_export::HardwareAcceleration::VideoToolbox,
        3 => zc_export::HardwareAcceleration::Nvenc,
        4 => zc_export::HardwareAcceleration::Vaapi,
        5 => zc_export::HardwareAcceleration::Qsv,
        6 => zc_export::HardwareAcceleration::Amf,
        _ => zc_export::HardwareAcceleration::Off,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn set_export_hardware_acceleration(hw: zc_export::HardwareAcceleration) {
    let idx = match hw {
        zc_export::HardwareAcceleration::Off => 0,
        zc_export::HardwareAcceleration::Auto => 1,
        zc_export::HardwareAcceleration::VideoToolbox => 2,
        zc_export::HardwareAcceleration::Nvenc => 3,
        zc_export::HardwareAcceleration::Vaapi => 4,
        zc_export::HardwareAcceleration::Qsv => 5,
        zc_export::HardwareAcceleration::Amf => 6,
    };
    EXPORT_HW_ACCEL_IDX.store(idx, Ordering::Relaxed);
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn export_speed_preset() -> zc_export::EncoderSpeedPreset {
    match EXPORT_SPEED_PRESET_IDX.load(Ordering::Relaxed) {
        0 => zc_export::EncoderSpeedPreset::Fast,
        2 => zc_export::EncoderSpeedPreset::Slow,
        _ => zc_export::EncoderSpeedPreset::Balanced,
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn set_export_speed_preset(preset: zc_export::EncoderSpeedPreset) {
    let idx = match preset {
        zc_export::EncoderSpeedPreset::Fast => 0,
        zc_export::EncoderSpeedPreset::Balanced => 1,
        zc_export::EncoderSpeedPreset::Slow => 2,
    };
    EXPORT_SPEED_PRESET_IDX.store(idx, Ordering::Relaxed);
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn ensure_hw_encoders_probed(
    ffmpeg_path: Option<&Path>,
) -> Option<zc_export::AvailableHwEncoders> {
    let bits = HW_PROBE_BITS.load(Ordering::Acquire);
    if bits & HW_BIT_PROBED != 0 {
        return Some(zc_export::AvailableHwEncoders::from_bits(bits as u32));
    }
    if !HW_PROBE_STARTED.swap(true, Ordering::AcqRel) {
        let owned_path = ffmpeg_path.map(Path::to_path_buf);
        let _ = thread::Builder::new()
            .name("zc-hw-encoder-probe".to_owned())
            .spawn(move || {
                let probed = zc_export::probe_hardware_encoders(owned_path.as_deref());
                HW_PROBE_BITS.store(
                    u64::from(probed.to_bits()) | HW_BIT_PROBED,
                    Ordering::Release,
                );
            });
    }
    None
}

// ---------------------------------------------------------------------------
// Background Export Worker (Zero-Leak Cooperative Cancel + Join on Drop)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct ExportFinishedReport {
    pub(crate) report: ExportReport,
    /// Final output file size in bytes when measurable (video container files).
    pub(crate) output_bytes: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ExportBitrateContext {
    pub(crate) fps: f64,
    pub(crate) requested_video_kbps: Option<u32>,
}

pub(crate) enum ExportWorkerEvent {
    Progress(ExportProgress),
    PreviewFrame {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    Finished(Result<ExportFinishedReport, String>),
}

pub(crate) const EXPORT_SHUTDOWN_JOIN_TIMEOUT: Duration = Duration::from_millis(250);

pub(crate) struct ActiveExportJob {
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) rx: Receiver<ExportWorkerEvent>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) handle: Option<JoinHandle<()>>,
    pub(crate) started_at: Instant,
    pub(crate) queue_job_id: Option<u64>,
    pub(crate) label: String,
    pub(crate) bitrate_context: Option<ExportBitrateContext>,
}

impl ActiveExportJob {
    pub(crate) fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn is_finished(&self) -> bool {
        self.handle.as_ref().is_none_or(JoinHandle::is_finished)
    }

    pub(crate) fn try_reap_finished(&mut self) -> bool {
        #[cfg(target_arch = "wasm32")]
        {
            loop {
                match self.rx.try_recv() {
                    Ok(ExportWorkerEvent::Progress(_) | ExportWorkerEvent::PreviewFrame { .. }) => {
                    }
                    Ok(ExportWorkerEvent::Finished(_)) | Err(TryRecvError::Disconnected) => {
                        return true;
                    }
                    Err(TryRecvError::Empty) => return false,
                }
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            if !self.is_finished() {
                return false;
            }
            if let Some(handle) = self.handle.take() {
                let _ = handle.join();
            }
            true
        }
    }

    /// Signals cooperative cancellation and waits up to `timeout` for the worker thread
    /// to finish cleanly, avoiding an indefinite UI-thread freeze if an encoder or frame stalls.
    /// Returns `true` if the worker finished and was joined within `timeout`.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn cancel_and_join_bounded(&mut self, _timeout: Duration) -> bool {
        self.request_cancel();
        self.try_reap_finished()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn cancel_and_join_bounded(&mut self, timeout: Duration) -> bool {
        self.request_cancel();
        let Some(handle) = self.handle.take() else {
            return true;
        };
        let deadline = Instant::now() + timeout;
        while !handle.is_finished() {
            let now = Instant::now();
            if now >= deadline {
                // Detach the handle instead of blocking the UI thread indefinitely; the cancel
                // flag remains set so the worker terminates as soon as its current call returns.
                drop(handle);
                return false;
            }
            thread::sleep(Duration::from_millis(5).min(deadline.saturating_duration_since(now)));
        }
        let _ = handle.join();
        true
    }
}

impl Drop for ActiveExportJob {
    fn drop(&mut self) {
        let _ = self.cancel_and_join_bounded(EXPORT_SHUTDOWN_JOIN_TIMEOUT);
    }
}

/// Immutable project & plugin state captured at the moment a job is added to the export queue
/// so switching projects later cannot cause a queued job to export the wrong project.
#[derive(Clone)]
pub(crate) struct ExportQueueSnapshot {
    pub(crate) project: Project,
    pub(crate) plugins: PluginRegistry,
    pub(crate) active_composition_id: Option<String>,
    pub(crate) decoded_audio: HashMap<String, Arc<AudioBuffer>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) hw_accel: zc_export::HardwareAcceleration,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) speed_preset: zc_export::EncoderSpeedPreset,
}

impl ExportQueueSnapshot {
    pub(crate) fn effective_fps(&self) -> f64 {
        let seq = self
            .active_composition_id
            .as_deref()
            .and_then(|id| Uuid::parse_str(id).ok())
            .and_then(|uuid| self.project.compositions.get(&uuid))
            .unwrap_or(&self.project.sequence);
        seq.exact_fps
            .unwrap_or_else(|| f64::from(seq.fps.max(1)))
            .max(1.0)
    }
}

/// Promotes `active_composition_id` (when present in `project.compositions`) into
/// `project.sequence`, moving the previous root sequence into `project.compositions`
/// under its original `Uuid`. This ensures both `ProjectRenderEngine` and `zc_audio`
/// render and mix the target child composition while preserving nested composition links.
pub(crate) fn promote_active_composition_for_export(
    project: &mut Project,
    active_composition_id: Option<&str>,
) {
    let Some(comp_id) = active_composition_id.and_then(|s| Uuid::parse_str(s).ok()) else {
        return;
    };
    let Some(mut comp_seq) = project.compositions.remove(&comp_id) else {
        return;
    };
    // Preserve root-only sequence controls as fallbacks so child expressions referencing
    // root controls by stable ID or name continue to resolve after swapping `project.sequence`.
    for root_ctl in &project.sequence.controls {
        let already_defined = comp_seq
            .controls
            .iter()
            .any(|c| c.id == root_ctl.id || c.name == root_ctl.name);
        if !already_defined {
            comp_seq.controls.push(root_ctl.clone());
        }
    }
    let prev_root = std::mem::replace(&mut project.sequence, comp_seq);
    project.compositions.insert(prev_root.id, prev_root);
}

// ---------------------------------------------------------------------------
// Export & Audio Mixing Helpers (Spec 04 §4.1 & §4.2 Parity with CLI)
// ---------------------------------------------------------------------------

pub(crate) const EXPORT_PREVIEW_MAX_WIDTH: u32 = 240;

#[cfg(any(target_arch = "wasm32", test))]
pub(crate) const WEB_EXPORT_PREVIEW_INTERVAL: Duration = Duration::from_millis(500);

/// Rate-limits live export preview thumbnails so the Export tab updates smoothly without
/// slowing down rendering or encoding.
pub(crate) struct ExportPreviewThrottle {
    interval: Duration,
    last_emitted_at: Option<Instant>,
}

impl ExportPreviewThrottle {
    pub(crate) const fn new(interval: Duration) -> Self {
        Self {
            interval,
            last_emitted_at: None,
        }
    }

    pub(crate) fn should_emit_at(&mut self, now: Instant) -> bool {
        let emit = self
            .last_emitted_at
            .is_none_or(|prev| now.saturating_duration_since(prev) >= self.interval);
        if emit {
            self.last_emitted_at = Some(now);
        }
        emit
    }

    #[cfg(any(target_arch = "wasm32", test))]
    pub(crate) fn maybe_build_rgba_event(
        &mut self,
        now: Instant,
        rgba: &[u8],
        width: u32,
        height: u32,
    ) -> Option<ExportWorkerEvent> {
        if !self.should_emit_at(now) {
            return None;
        }
        let (tw, th, thumb_rgba) =
            zc_export::downsample_rgba_thumbnail(rgba, width, height, EXPORT_PREVIEW_MAX_WIDTH);
        (tw > 0 && th > 0).then_some(ExportWorkerEvent::PreviewFrame {
            width: tw,
            height: th,
            rgba: thumb_rgba,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
struct PreviewFrameProvider<P> {
    inner: P,
    events: mpsc::Sender<ExportWorkerEvent>,
    width: u32,
    height: u32,
    throttle: ExportPreviewThrottle,
}

#[cfg(not(target_arch = "wasm32"))]
impl<P> PreviewFrameProvider<P> {
    fn new(inner: P, events: mpsc::Sender<ExportWorkerEvent>, width: u32, height: u32) -> Self {
        Self {
            inner,
            events,
            width,
            height,
            throttle: ExportPreviewThrottle::new(Duration::from_millis(250)),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<P> zc_export::FrameProvider for PreviewFrameProvider<P>
where
    P: zc_export::FrameProvider,
{
    fn frame_format(&self) -> zc_render::FrameFormat {
        self.inner.frame_format()
    }

    fn prepare_frame(&mut self, frame_index: u32) -> Result<(), ExportError> {
        self.inner.prepare_frame(frame_index)
    }

    fn render_frame(&mut self, frame_index: u32, out: &mut Vec<u8>) -> Result<(), ExportError> {
        self.inner.render_frame(frame_index, out)?;
        if self.throttle.should_emit_at(Instant::now()) {
            let (tw, th, thumb_rgba) = match self.inner.frame_format() {
                zc_render::FrameFormat::Rgba8 => zc_export::downsample_rgba_thumbnail(
                    out,
                    self.width,
                    self.height,
                    EXPORT_PREVIEW_MAX_WIDTH,
                ),
                zc_render::FrameFormat::Yuv420 => zc_export::downsample_yuv420_thumbnail(
                    out,
                    self.width,
                    self.height,
                    EXPORT_PREVIEW_MAX_WIDTH,
                ),
            };
            if tw > 0 && th > 0 {
                let _ = self.events.send(ExportWorkerEvent::PreviewFrame {
                    width: tw,
                    height: th,
                    rgba: thumb_rgba,
                });
            }
        }
        Ok(())
    }
}

pub(crate) fn sync_export_settings_from_session(
    session: &Session,
    settings: &mut UiExportSettings,
) {
    let [w, h] = session.document().resolution;
    settings.width = w;
    settings.height = h;
    settings.fps = session.document().fps;
    settings.start_frame = 0.0;
    settings.end_frame = session.document().sequence_length.max(1.0);
    settings.range_custom = false;
}

pub(crate) fn export_file_dialog_filter(
    container: UiExportContainer,
) -> (&'static str, &'static str) {
    match container {
        UiExportContainer::Mp4 => ("MP4 Video", "mp4"),
        UiExportContainer::WebM => ("WebM Video", "webm"),
        UiExportContainer::Mkv => ("MKV Video", "mkv"),
        UiExportContainer::PngSequence => ("PNG Sequence", "png"),
        UiExportContainer::Gif => ("GIF Animation", "gif"),
        UiExportContainer::Wav => ("WAV Audio", "wav"),
        UiExportContainer::M4a => ("M4A Audio", "m4a"),
    }
}

pub(crate) fn convert_export_settings(
    ui: &UiExportSettings,
    seq_fps: f64,
    start_seq_frame: u32,
    end_seq_frame: u32,
    output_path: PathBuf,
) -> Result<CoreExportSettings, String> {
    let container = match ui.container {
        UiExportContainer::Mp4 => CoreExportContainer::Mp4,
        UiExportContainer::WebM => CoreExportContainer::Webm,
        UiExportContainer::Mkv => CoreExportContainer::Mkv,
        UiExportContainer::PngSequence => CoreExportContainer::PngSequence,
        UiExportContainer::Gif => CoreExportContainer::Gif,
        UiExportContainer::Wav => CoreExportContainer::Wav,
        UiExportContainer::M4a => CoreExportContainer::M4a,
    };
    let video_codec = if !ui.container.uses_video_codec() {
        VideoCodec::H264
    } else {
        match ui.video_codec {
            ExportVideoCodec::H264 => VideoCodec::H264,
            ExportVideoCodec::H265 => VideoCodec::H265,
            ExportVideoCodec::Vp9 => VideoCodec::Vp9,
            ExportVideoCodec::Vp8 => VideoCodec::Vp8,
            ExportVideoCodec::Av1 => VideoCodec::Av1,
            ExportVideoCodec::Png => {
                return Err(
                    "PNG video codec is only supported with the PNG Sequence container.".to_owned(),
                );
            }
        }
    };
    let audio_codec = match container {
        CoreExportContainer::PngSequence | CoreExportContainer::Gif => AudioCodec::None,
        CoreExportContainer::Wav => AudioCodec::Pcm,
        CoreExportContainer::M4a => AudioCodec::Aac,
        CoreExportContainer::Mp4 | CoreExportContainer::Webm | CoreExportContainer::Mkv => {
            match ui.audio_codec {
                ExportAudioCodec::AacLc => AudioCodec::Aac,
                ExportAudioCodec::Opus => AudioCodec::Opus,
                ExportAudioCodec::PcmS16Le => AudioCodec::Pcm,
                ExportAudioCodec::None => AudioCodec::None,
            }
        }
    };
    let quality = match ui.rate_control {
        ExportRateControl::Crf => QualityMode::Crf(ui.crf.min(63) as u8),
        ExportRateControl::Bitrate => {
            QualityMode::BitrateKbps((ui.bitrate_mbps * 1000.0).round().max(100.0) as u32)
        }
        ExportRateControl::Cm3Preset => {
            let crf = match ui.cm3_preset {
                ExportCm3Preset::Fastest => 28,
                ExportCm3Preset::Fast => 23,
                ExportCm3Preset::Balanced => 18,
                ExportCm3Preset::Good => 14,
                ExportCm3Preset::Extreme => 8,
            };
            QualityMode::Crf(crf)
        }
    };

    let safe_seq_fps = seq_fps.max(1.0);
    let seq_frame_span = end_seq_frame.saturating_sub(start_seq_frame).max(1);
    let (export_fps, output_frame_count) = if container.is_audio_only() {
        (safe_seq_fps, seq_frame_span)
    } else {
        let efps = ui.fps.max(1.0);
        let count = ((f64::from(seq_frame_span) * (efps / safe_seq_fps))
            .round()
            .max(1.0)) as u32;
        (efps, count)
    };
    let transparent_alpha = if container.is_audio_only() {
        false
    } else {
        ui.transparent_alpha
    };

    Ok(CoreExportSettings {
        width: ui.width.max(2),
        height: ui.height.max(2),
        fps: export_fps,
        start_frame: 0,
        end_frame: output_frame_count,
        container,
        video_codec,
        audio_codec,
        quality,
        audio_bitrate_kbps: ui.audio_bitrate_kbps.max(32),
        sample_rate: ui.sample_rate_hz.max(8_000),
        transparent_alpha,
        output_path,
        ffmpeg_binary: None,
    })
}

pub(crate) fn compute_export_fps_and_eta(
    completed_frames: u32,
    total_frames: u32,
    elapsed_secs: f64,
) -> (Option<f64>, Option<f64>) {
    if completed_frames == 0 || !elapsed_secs.is_finite() || elapsed_secs <= 1e-4 {
        return (None, None);
    }
    let fps = f64::from(completed_frames) / elapsed_secs;
    if !fps.is_finite() || fps <= 0.0 {
        return (None, None);
    }
    let remaining = total_frames.saturating_sub(completed_frames);
    let eta = (f64::from(remaining) / fps).max(0.0);
    (Some(fps), Some(eta))
}

pub(crate) fn format_eta_mm_ss(eta_secs: f64) -> String {
    let total = eta_secs.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub(crate) fn format_export_job_label(project_name: &str, cfg: &UiExportSettings) -> String {
    let (_, ext) = export_file_dialog_filter(cfg.container);
    if cfg.container.is_audio_only() {
        format!(
            "{project_name} ({} · {} Hz)",
            ext.to_ascii_uppercase(),
            cfg.sample_rate_hz
        )
    } else {
        format!(
            "{project_name} ({} · {}x{} @ {:.0}fps)",
            ext.to_ascii_uppercase(),
            cfg.width,
            cfg.height,
            cfg.fps
        )
    }
}

pub(crate) fn queue_add_job(
    queue: &mut Vec<ExportQueueJob>,
    id: u64,
    label: String,
    output_path: PathBuf,
    settings: UiExportSettings,
) {
    queue.push(ExportQueueJob {
        id,
        label,
        output_path,
        settings,
        status: ExportJobStatus::Queued,
    });
}

#[cfg(test)]
pub(crate) fn queue_move_job(queue: &mut [ExportQueueJob], index: usize, delta: isize) -> bool {
    let Some(target) = index.checked_add_signed(delta) else {
        return false;
    };
    if index >= queue.len() || target >= queue.len() || index == target {
        return false;
    }
    if queue[index].status == ExportJobStatus::Running
        || queue[target].status == ExportJobStatus::Running
    {
        return false;
    }
    queue.swap(index, target);
    true
}

pub(crate) fn queue_next_pending_index(queue: &[ExportQueueJob]) -> Option<usize> {
    queue
        .iter()
        .position(|job| job.status == ExportJobStatus::Queued)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_output_folder_in_os(path: &Path) -> Result<(), String> {
    let folder = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    };
    #[cfg(target_os = "macos")]
    let res = ProcessCommand::new("open").arg(&folder).spawn();
    #[cfg(target_os = "windows")]
    let res = ProcessCommand::new("explorer").arg(&folder).spawn();
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let res = ProcessCommand::new("xdg-open").arg(&folder).spawn();

    res.map(|_| ()).map_err(|e| e.to_string())
}

pub(crate) fn compute_export_bitrate_report(
    output_bytes: Option<u64>,
    frames_exported: u32,
    bitrate_context: Option<ExportBitrateContext>,
) -> Option<ExportBitrateReport> {
    let bytes = output_bytes.filter(|&b| b > 0)?;
    let ctx = bitrate_context?;
    if frames_exported == 0 || !ctx.fps.is_finite() || ctx.fps <= 0.0 {
        return None;
    }
    let duration_secs = f64::from(frames_exported) / ctx.fps;
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return None;
    }
    let measured_total_bps = (bytes as f64) * 8.0 / duration_secs;
    if !measured_total_bps.is_finite() || measured_total_bps <= 0.0 {
        return None;
    }
    let requested_video_bps = ctx
        .requested_video_kbps
        .filter(|&kbps| kbps > 0)
        .map(|kbps| f64::from(kbps) * 1000.0);
    Some(ExportBitrateReport {
        measured_total_bps,
        requested_video_bps,
    })
}

pub(crate) fn format_export_complete_message(
    report: &ExportReport,
    bitrate: Option<ExportBitrateReport>,
) -> String {
    if report.frames_exported == 0 && report.audio_samples_written > 0 {
        format!(
            "Audio export complete: {} samples -> {}",
            report.audio_samples_written,
            report.output_path.display()
        )
    } else if let Some(br) = bitrate {
        format!(
            "Export complete: {} frames -> {} · {}",
            report.frames_exported,
            report.output_path.display(),
            br.summary_text()
        )
    } else {
        format!(
            "Export complete: {} frames -> {}",
            report.frames_exported,
            report.output_path.display()
        )
    }
}

#[cfg(test)]
pub(crate) fn poll_export_job(
    job: &ActiveExportJob,
    status: &mut ExportStatus,
) -> Option<Result<ExportFinishedReport, String>> {
    poll_export_job_with_preview(job, status, None)
}

pub(crate) fn poll_export_job_with_preview(
    job: &ActiveExportJob,
    status: &mut ExportStatus,
    mut preview_out: Option<&mut Option<(u32, u32, Vec<u8>)>>,
) -> Option<Result<ExportFinishedReport, String>> {
    let mut finished_result: Option<Result<ExportFinishedReport, String>> = None;
    let mut disconnected = false;
    loop {
        match job.rx.try_recv() {
            Ok(ExportWorkerEvent::Progress(p)) => {
                let frac = if p.total_frames > 0 {
                    (p.completed_frames as f32 / p.total_frames as f32).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let elapsed = job.started_at.elapsed().as_secs_f64();
                let (live_fps, eta_secs) =
                    compute_export_fps_and_eta(p.completed_frames, p.total_frames, elapsed);
                status.exporting = true;
                status.progress = frac;
                status.live_fps = live_fps;
                status.eta_secs = eta_secs;
                status.status_message = match (live_fps, eta_secs) {
                    (Some(fps), Some(eta)) => format!(
                        "Rendering frame {} / {} · {:.1} fps · ETA {}",
                        p.completed_frames,
                        p.total_frames,
                        fps,
                        format_eta_mm_ss(eta),
                    ),
                    _ => format!(
                        "Rendering frame {} / {}",
                        p.completed_frames, p.total_frames
                    ),
                };
            }
            Ok(ExportWorkerEvent::PreviewFrame {
                width,
                height,
                rgba,
            }) => {
                if let Some(slot) = preview_out.as_deref_mut()
                    && width > 0
                    && height > 0
                    && rgba.len() == (width as usize) * (height as usize) * 4
                {
                    *slot = Some((width, height, rgba));
                }
            }
            Ok(ExportWorkerEvent::Finished(res)) => {
                finished_result = Some(res);
            }
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                disconnected = true;
                break;
            }
        }
    }
    if finished_result.is_none() && disconnected {
        finished_result = Some(Err("export worker terminated unexpectedly".to_owned()));
    }
    finished_result
}

impl ZoidCraftApp {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_ffmpeg_probe(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.ffmpeg_probe_rx.as_ref() else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(version)) => {
                self.workspace.panels.export_status.ffmpeg_available = true;
                self.workspace.panels.export_status.ffmpeg_version = version;
                let resolved = zc_render::video::resolve_ffmpeg_binary_path();
                self.workspace.panels.export_status.ffmpeg_resolved_path =
                    Some(resolved.to_string_lossy().into_owned());
                self.ffmpeg_setup.banner_visible = false;
                self.ffmpeg_probe_rx = None;
            }
            Ok(Err(err)) => {
                self.workspace.panels.export_status.ffmpeg_available = false;
                self.workspace.panels.export_status.ffmpeg_version = format!("unavailable ({err})");
                self.workspace.panels.export_status.ffmpeg_resolved_path = None;
                if !self.workspace.panels.app_settings.ffmpeg_setup_dismissed {
                    self.ffmpeg_setup.banner_visible = true;
                }
                self.ffmpeg_probe_rx = None;
            }
            Err(TryRecvError::Disconnected) => {
                self.workspace.panels.export_status.ffmpeg_available = false;
                self.workspace.panels.export_status.ffmpeg_version =
                    "unavailable (probe aborted)".to_owned();
                self.workspace.panels.export_status.ffmpeg_resolved_path = None;
                if !self.workspace.panels.app_settings.ffmpeg_setup_dismissed {
                    self.ffmpeg_setup.banner_visible = true;
                }
                self.ffmpeg_probe_rx = None;
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    pub(crate) fn poll_export_worker(&mut self, ctx: &egui::Context) {
        // Reap any cancelled workers from previous projects without blocking or mutating
        // the active project's `export_status`.
        self.retired_exports
            .retain_mut(|job| !job.try_reap_finished());

        let finished_result = if let Some(job) = &self.active_export {
            let res = poll_export_job_with_preview(
                job,
                &mut self.workspace.panels.export_status,
                Some(&mut self.workspace.panels.export_preview_rgba),
            );
            if res.is_none() {
                ctx.request_repaint_after(Duration::from_millis(33));
            }
            res
        } else {
            None
        };

        if let Some(res) = finished_result {
            self.workspace.panels.export_preview_rgba = None;
            let mut finished_label = None;
            let mut finished_bitrate_context = None;
            let finished_queue_id = if let Some(job) = self.active_export.take() {
                finished_label = Some(job.label.clone());
                finished_bitrate_context = job.bitrate_context;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let mut job = job;
                    if let Some(handle) = job.handle.take() {
                        let _ = handle.join();
                    }
                    job.queue_job_id
                }
                #[cfg(target_arch = "wasm32")]
                job.queue_job_id
            } else {
                None
            };
            self.workspace.panels.export_preview_rgba = None;
            self.workspace.panels.export_status.exporting = false;
            self.workspace.panels.export_status.live_fps = None;
            self.workspace.panels.export_status.eta_secs = None;
            let mut was_cancelled = false;
            match res {
                Ok(finished) => {
                    let report = finished.report;
                    let bitrate_report = compute_export_bitrate_report(
                        finished.output_bytes,
                        report.frames_exported,
                        finished_bitrate_context,
                    );
                    self.workspace.panels.export_status.progress = 1.0;
                    self.workspace.panels.export_status.last_job_label = finished_label;
                    self.workspace.panels.export_status.last_completed_output =
                        Some(report.output_path.clone());
                    self.workspace.panels.export_status.last_bitrate_report = bitrate_report;
                    if let Some(qid) = finished_queue_id
                        && let Some(qjob) = self
                            .workspace
                            .panels
                            .export_queue
                            .iter_mut()
                            .find(|j| j.id == qid)
                    {
                        qjob.status = ExportJobStatus::Completed;
                    }
                    let msg = format_export_complete_message(&report, bitrate_report);
                    self.workspace.panels.export_status.status_message = msg.clone();
                    self.show_toast(msg);
                }
                Err(err) => {
                    self.workspace.panels.export_status.progress = 0.0;
                    self.workspace.panels.export_status.last_bitrate_report = None;
                    was_cancelled = err.to_ascii_lowercase().contains("cancel");
                    if let Some(qid) = finished_queue_id
                        && let Some(qjob) = self
                            .workspace
                            .panels
                            .export_queue
                            .iter_mut()
                            .find(|j| j.id == qid)
                    {
                        qjob.status = if was_cancelled {
                            ExportJobStatus::Cancelled
                        } else {
                            ExportJobStatus::Failed(err.clone())
                        };
                    }
                    if was_cancelled {
                        self.workspace.panels.export_queue_running = false;
                    }
                    let msg = format!("Export stopped: {err}");
                    self.workspace.panels.export_status.status_message = msg.clone();
                    self.show_toast(msg);
                }
            }

            if self.workspace.panels.export_queue_running && !was_cancelled {
                self.start_next_queued_export();
            }
        }
    }

    /// Reports a still image that finished in the background.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn poll_frame_export(&mut self, ctx: &egui::Context) {
        let Some(receiver) = &self.pending_frame_export else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("the renderer stopped".to_owned()),
        };
        self.pending_frame_export = None;
        let message = match result {
            Ok(path) => {
                let format = path
                    .extension()
                    .map(|ext| ext.to_string_lossy().to_ascii_uppercase())
                    .unwrap_or_default();
                let message = format!("Exported {format} frame -> {}", path.display());
                self.workspace.panels.export_status.last_completed_output = Some(path);
                message
            }
            Err(err) => format!("Frame export failed: {err}"),
        };
        self.workspace.panels.export_status.status_message = message.clone();
        self.show_toast(message);
    }

    pub(crate) fn handle_start_export(&mut self, ui_cfg: UiExportSettings) {
        if self.active_export.is_some() {
            return;
        }

        // Single-frame image snapshot mode (PNG / JPEG / WebP + aspect-ratio fit).
        #[cfg(not(target_arch = "wasm32"))]
        if ui_cfg.mode == ExportMode::Frame {
            if self.pending_frame_export.is_some() {
                return;
            }
            self.pause_playback_for_modal_dialog();
            let frame_fmt = self.workspace.panels.export_frame_format;
            let aspect_mode = self.workspace.panels.export_aspect_mode;
            let (fmt_label, fmt_ext) = match frame_fmt {
                1 => ("JPEG Image", "jpg"),
                2 => ("WebP Image", "webp"),
                _ => ("PNG Image", "png"),
            };
            let default_name = format!(
                "{}_frame_{}.{fmt_ext}",
                sanitize_filename(&self.session.document().project_name),
                self.session.playback.current_frame.round() as i64
            );
            let chosen = rfd::FileDialog::new()
                .add_filter(fmt_label, &[fmt_ext])
                .set_file_name(default_name)
                .save_file();
            self.last_tick = Instant::now();
            let Some(path) = chosen else {
                return;
            };

            let frame = self.session.playback.current_frame;
            let seq_res = self.session.document().resolution;
            let (render_w, render_h) = zc_export::compute_aspect_fit_render_size(
                seq_res,
                ui_cfg.width,
                ui_cfg.height,
                aspect_mode,
            );
            let mut project = self.session.project.clone();
            let composition = self
                .session
                .document()
                .active_composition_id
                .map(|id| id.to_string());
            promote_active_composition_for_export(&mut project, composition.as_deref());
            let plugins = self.session.plugins.clone();
            let export = move |engine: &mut ProjectRenderEngine| {
                let premul = engine
                    .render_frame_rgba8(&project, &plugins, frame, render_w, render_h)
                    .map_err(|err| err.to_string())?;
                let mut pixels = unpremultiply_rgba8(&premul);
                if (render_w, render_h) != (ui_cfg.width, ui_cfg.height) {
                    let mut fitted = Vec::new();
                    zc_export::fit_rgba_frame_into(
                        &pixels,
                        (render_w, render_h),
                        (ui_cfg.width, ui_cfg.height),
                        ui_cfg.transparent_alpha,
                        &mut fitted,
                    );
                    pixels = fitted;
                }
                let bytes = zc_export::encode_single_frame_image(
                    &pixels,
                    ui_cfg.width,
                    ui_cfg.height,
                    frame_fmt,
                )
                .map_err(|err| err.to_string())?;
                write_atomic(&path, &bytes).map_err(|err| err.to_string())?;
                Ok(path)
            };

            let (tx, rx) = mpsc::channel();
            if let Some(renderer) = &self.renderer {
                renderer.run(move |engine| {
                    let _ = tx.send(export(engine));
                });
            } else {
                let provider = Arc::clone(&self.plugin_geometry_provider)
                    as Arc<dyn zc_render::PluginGeometryProvider>;
                thread::spawn(move || {
                    let result = ProjectRenderEngine::new_headless()
                        .map_err(|err| err.to_string())
                        .map(|mut engine| {
                            engine.set_plugin_geometry_provider(Some(provider));
                            engine
                        })
                        .and_then(|mut engine| export(&mut engine));
                    let _ = tx.send(result);
                });
            }
            self.pending_frame_export = Some(rx);
            self.workspace.panels.export_status.status_message = "Exporting frame...".to_owned();
            return;
        }

        // Video or PNG Sequence background export mode:
        // Pre-validate codec/settings and FFmpeg availability BEFORE opening the native file dialog.
        if let Err(msg) = self.validate_export_pre_dialog(&ui_cfg) {
            self.workspace.panels.export_status.status_message = msg.clone();
            self.show_toast(msg);
            #[cfg(not(target_arch = "wasm32"))]
            if ui_cfg.container.requires_ffmpeg()
                && !self.workspace.panels.export_status.ffmpeg_available
                && self.ffmpeg_probe_rx.is_none()
            {
                self.open_ffmpeg_setup_modal();
            }
            return;
        }

        let Some(output_path) = self.prompt_export_output_path(&ui_cfg) else {
            return;
        };

        self.workspace.panels.export_queue_running = false;
        if let Err(msg) = self.spawn_background_export(&ui_cfg, output_path, None, None) {
            self.workspace.panels.export_status.status_message = msg.clone();
            self.show_toast(msg);
        }
    }

    pub(crate) fn validate_export_pre_dialog(
        &self,
        ui_cfg: &UiExportSettings,
    ) -> Result<(), String> {
        #[cfg(target_arch = "wasm32")]
        let frame_settings;
        #[cfg(target_arch = "wasm32")]
        let ui_cfg = if ui_cfg.mode == ExportMode::Frame {
            frame_settings =
                web::frame_export_settings(ui_cfg, self.session.playback.current_frame);
            &frame_settings
        } else {
            ui_cfg
        };
        let seq_fps = self.session.document().fps.max(1.0);
        let start_seq_frame = ui_cfg.start_frame.round().max(0.0) as u32;
        let end_seq_frame = (ui_cfg
            .end_frame
            .round()
            .max(f64::from(start_seq_frame) + 1.0)) as u32;
        let core_settings = convert_export_settings(
            ui_cfg,
            seq_fps,
            start_seq_frame,
            end_seq_frame,
            PathBuf::from("zoidcraft_export_preview"),
        )
        .map_err(|err| format!("Invalid export settings: {err}"))?;
        core_settings
            .validate()
            .map_err(|err| format!("Invalid export settings: {err}"))?;
        #[cfg(target_arch = "wasm32")]
        return self.validate_web_export(&core_settings);
        #[cfg(not(target_arch = "wasm32"))]
        {
            let needs_ffmpeg = !matches!(
                core_settings.container,
                CoreExportContainer::PngSequence | CoreExportContainer::Wav
            );
            if needs_ffmpeg && !self.workspace.panels.export_status.ffmpeg_available {
                return Err(if self.ffmpeg_probe_rx.is_some() {
                    "Still checking FFmpeg availability; please try exporting again in a moment."
                        .to_owned()
                } else {
                    format!(
                        "Cannot start export: FFmpeg is unavailable ({}).",
                        self.workspace.panels.export_status.ffmpeg_version
                    )
                });
            }
            Ok(())
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn prompt_export_output_path(
        &mut self,
        ui_cfg: &UiExportSettings,
    ) -> Option<PathBuf> {
        self.pause_playback_for_modal_dialog();
        let chosen = if ui_cfg.container == UiExportContainer::PngSequence {
            rfd::FileDialog::new().pick_folder()
        } else {
            let (label, ext) = export_file_dialog_filter(ui_cfg.container);
            let default_name = format!(
                "{}.{ext}",
                sanitize_filename(&self.session.document().project_name)
            );
            rfd::FileDialog::new()
                .add_filter(label, &[ext])
                .set_file_name(default_name)
                .save_file()
        };
        self.last_tick = Instant::now();
        chosen
    }

    pub(crate) fn capture_export_queue_snapshot(&mut self) -> ExportQueueSnapshot {
        let project = self.session.to_project();
        let plugins = self.session.plugins.clone();
        let active_composition_id = self
            .session
            .document()
            .active_composition_id
            .map(|id| id.to_string());
        let decoded_audio = self
            .decoded_audio
            .iter()
            .filter(|(asset_id, _)| project.assets.contains_key(*asset_id))
            .map(|(asset_id, buf)| (asset_id.clone(), Arc::clone(buf)))
            .collect();
        ExportQueueSnapshot {
            project,
            plugins,
            active_composition_id,
            decoded_audio,
            #[cfg(not(target_arch = "wasm32"))]
            hw_accel: export_hardware_acceleration(),
            #[cfg(not(target_arch = "wasm32"))]
            speed_preset: export_speed_preset(),
        }
    }

    pub(crate) fn enqueue_export_job(
        &mut self,
        ui_cfg: UiExportSettings,
        output_path: PathBuf,
    ) -> u64 {
        let snapshot = self.capture_export_queue_snapshot();
        let label = format_export_job_label(&snapshot.project.name, &ui_cfg);
        let id = self.next_export_job_id;
        self.next_export_job_id = self.next_export_job_id.saturating_add(1);
        self.export_queue_snapshots.insert(id, snapshot);
        queue_add_job(
            &mut self.workspace.panels.export_queue,
            id,
            label,
            output_path,
            ui_cfg,
        );
        id
    }

    pub(crate) fn prune_export_queue_snapshots(&mut self) {
        let queued_ids: HashSet<u64> = self
            .workspace
            .panels
            .export_queue
            .iter()
            .filter(|job| job.status == ExportJobStatus::Queued)
            .map(|job| job.id)
            .collect();
        self.export_queue_snapshots
            .retain(|job_id, _| queued_ids.contains(job_id));
    }

    #[cfg(test)]
    pub(crate) fn remove_export_queue_job(&mut self, job_id: u64) {
        if let Some(pos) = self
            .workspace
            .panels
            .export_queue
            .iter()
            .position(|j| j.id == job_id && j.status != ExportJobStatus::Running)
        {
            self.workspace.panels.export_queue.remove(pos);
        }
        self.export_queue_snapshots.remove(&job_id);
    }

    #[cfg(test)]
    pub(crate) fn clear_finished_export_queue(&mut self) {
        self.workspace
            .panels
            .export_queue
            .retain(|j| matches!(j.status, ExportJobStatus::Queued | ExportJobStatus::Running));
        self.prune_export_queue_snapshots();
    }

    pub(crate) fn handle_add_to_export_queue(&mut self, ui_cfg: UiExportSettings) {
        if let Err(msg) = self.validate_export_pre_dialog(&ui_cfg) {
            self.workspace.panels.export_status.status_message = msg.clone();
            self.show_toast(msg);
            return;
        }
        let Some(output_path) = self.prompt_export_output_path(&ui_cfg) else {
            return;
        };
        let label = format_export_job_label(&self.session.document().project_name, &ui_cfg);
        let _ = self.enqueue_export_job(ui_cfg, output_path);
        self.show_toast(format!("Added to export queue: {label}"));
    }

    pub(crate) fn handle_run_export_queue(&mut self) {
        if self.active_export.is_some() {
            return;
        }
        self.workspace.panels.export_queue_running = true;
        self.start_next_queued_export();
    }

    pub(crate) fn start_next_queued_export(&mut self) {
        while let Some(idx) = queue_next_pending_index(&self.workspace.panels.export_queue) {
            let (job_id, output_path, ui_cfg) = {
                let job = &mut self.workspace.panels.export_queue[idx];
                job.status = ExportJobStatus::Running;
                (job.id, job.output_path.clone(), job.settings.clone())
            };
            let snapshot = self.export_queue_snapshots.remove(&job_id);
            let launch_result = match snapshot {
                Some(snap) => {
                    self.spawn_background_export(&ui_cfg, output_path, Some(job_id), Some(snap))
                }
                None => Err(format!(
                    "Queued export job #{job_id} is missing its captured project snapshot."
                )),
            };
            match launch_result {
                Ok(()) => return,
                Err(err) => {
                    if let Some(job) = self
                        .workspace
                        .panels
                        .export_queue
                        .iter_mut()
                        .find(|j| j.id == job_id)
                    {
                        job.status = ExportJobStatus::Failed(err.clone());
                    }
                    self.show_toast(err);
                }
            }
        }
        self.workspace.panels.export_queue_running = false;
        self.show_toast("Export queue finished");
    }

    pub(crate) fn spawn_background_export(
        &mut self,
        ui_cfg: &UiExportSettings,
        output_path: PathBuf,
        queue_job_id: Option<u64>,
        queued_snapshot: Option<ExportQueueSnapshot>,
    ) -> Result<(), String> {
        #[cfg(not(target_arch = "wasm32"))]
        let (hw_accel, speed_preset) = queued_snapshot.as_ref().map_or_else(
            || (export_hardware_acceleration(), export_speed_preset()),
            |snap| (snap.hw_accel, snap.speed_preset),
        );

        let (seq_fps, mut export_project, export_plugins, active_composition_id, audio_source) =
            if let Some(snap) = queued_snapshot {
                let fps = snap.effective_fps();
                (
                    fps,
                    snap.project,
                    snap.plugins,
                    snap.active_composition_id,
                    Some(snap.decoded_audio),
                )
            } else {
                let project = self.session.to_project();
                let plugins = self.session.plugins.clone();
                let active_comp = self
                    .session
                    .document()
                    .active_composition_id
                    .map(|id| id.to_string());
                let active_seq = active_comp
                    .as_deref()
                    .and_then(|id| Uuid::parse_str(id).ok())
                    .and_then(|uuid| project.compositions.get(&uuid))
                    .unwrap_or(&project.sequence);
                let fps = active_seq
                    .exact_fps
                    .unwrap_or_else(|| f64::from(active_seq.fps.max(1)))
                    .max(1.0);
                (fps, project, plugins, active_comp, None)
            };

        promote_active_composition_for_export(
            &mut export_project,
            active_composition_id.as_deref(),
        );

        #[cfg(target_arch = "wasm32")]
        let frame_settings;
        #[cfg(target_arch = "wasm32")]
        let (ui_cfg, single_frame) = if ui_cfg.mode == ExportMode::Frame {
            let frame = self.session.playback.current_frame;
            frame_settings = web::frame_export_settings(ui_cfg, frame);
            (&frame_settings, Some(frame))
        } else {
            (ui_cfg, None)
        };

        let start_seq_frame = ui_cfg.start_frame.round().max(0.0) as u32;
        let end_seq_frame = (ui_cfg
            .end_frame
            .round()
            .max(f64::from(start_seq_frame) + 1.0)) as u32;
        let core_settings =
            convert_export_settings(ui_cfg, seq_fps, start_seq_frame, end_seq_frame, output_path)
                .map_err(|err| format!("Invalid export settings: {err}"))?;
        #[cfg(target_arch = "wasm32")]
        let core_settings = if single_frame.is_some() {
            CoreExportSettings {
                end_frame: 1,
                ..core_settings
            }
        } else {
            core_settings
        };
        core_settings
            .validate()
            .map_err(|err| format!("Invalid export settings: {err}"))?;

        #[cfg(target_arch = "wasm32")]
        self.validate_web_export(&core_settings)?;
        #[cfg(not(target_arch = "wasm32"))]
        {
            let needs_ffmpeg = !matches!(
                core_settings.container,
                CoreExportContainer::PngSequence | CoreExportContainer::Wav
            );
            if needs_ffmpeg && !self.workspace.panels.export_status.ffmpeg_available {
                return Err(format!(
                    "Cannot start export: FFmpeg is unavailable ({}).",
                    self.workspace.panels.export_status.ffmpeg_version
                ));
            }
        }

        // Share only in-range decoded audio Arcs (zero PCM deep-copy) from the snapshot or live session.
        let audio_cache = audio_source.as_ref().unwrap_or(&self.decoded_audio);
        let export_audio_buffers = collect_in_range_audio_arcs_for_project(
            &export_project,
            export_plugins.is_enabled("precomp-plus"),
            audio_cache,
            &core_settings,
            start_seq_frame,
            end_seq_frame,
        );

        let is_video_export = matches!(
            core_settings.container,
            CoreExportContainer::Mp4 | CoreExportContainer::Webm | CoreExportContainer::Mkv
        );
        #[cfg(target_arch = "wasm32")]
        let is_video_export = is_video_export && single_frame.is_none();
        let bitrate_context = is_video_export.then_some(ExportBitrateContext {
            fps: core_settings.fps,
            requested_video_kbps: match core_settings.quality {
                QualityMode::BitrateKbps(kbps) if kbps > 0 => Some(kbps),
                _ => None,
            },
        });

        let label = format_export_job_label(&export_project.name, ui_cfg);
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel::<ExportWorkerEvent>();

        #[cfg(target_arch = "wasm32")]
        web::launch_export(
            self.renderer.as_ref(),
            web::BrowserExport {
                settings: core_settings,
                project: export_project,
                plugins: export_plugins,
                audio_buffers: export_audio_buffers,
                seq_fps,
                start_seq_frame,
                end_seq_frame,
                single_frame,
                frame_format: self.workspace.panels.export_frame_format,
                aspect_mode: self.workspace.panels.export_aspect_mode,
                cancel: cancel_worker,
                events: tx,
                plugin_geometry_provider: Arc::clone(&self.plugin_geometry_provider)
                    as Arc<dyn zc_render::PluginGeometryProvider>,
            },
        )?;

        #[cfg(not(target_arch = "wasm32"))]
        let aspect_mode = self.workspace.panels.export_aspect_mode;
        #[cfg(not(target_arch = "wasm32"))]
        let datamosh_mode = if export_plugins.is_enabled("openzoid-legacy") {
            zc_export::DatamoshMode::from_index(ui_cfg.datamosh_mode)
        } else {
            zc_export::DatamoshMode::Off
        };
        #[cfg(not(target_arch = "wasm32"))]
        let cut_times_ms: Vec<u64> = {
            let start_f = f64::from(start_seq_frame);
            let end_f = f64::from(end_seq_frame);
            let mut cuts = Vec::new();
            for track in &export_project.sequence.video_tracks {
                for clip in &track.clips {
                    for edge in [clip.start, clip.start + clip.length] {
                        if edge > start_f + 1e-3 && edge < end_f - 1e-3 {
                            let ms = (((edge - start_f) / seq_fps.max(1.0)) * 1000.0).round();
                            if ms.is_finite() && ms >= 0.0 {
                                cuts.push(ms as u64);
                            }
                        }
                    }
                }
            }
            cuts.sort_unstable();
            cuts.dedup();
            cuts
        };

        #[cfg(not(target_arch = "wasm32"))]
        let plugin_geometry_provider = Arc::clone(&self.plugin_geometry_provider);
        #[cfg(not(target_arch = "wasm32"))]
        let handle = thread::Builder::new()
            .name("zc-export-worker".to_owned())
            .spawn(move || {
                let export_session = Session::from_project(export_project, export_plugins);
                let audio_mix = match build_offline_export_audio(
                    &export_session,
                    &export_audio_buffers,
                    &core_settings,
                    seq_fps,
                    start_seq_frame,
                    end_seq_frame,
                ) {
                    Ok(mix) => mix,
                    Err(err) => {
                        let _ = tx.send(ExportWorkerEvent::Finished(Err(err)));
                        return;
                    }
                };

                // Audio-only fast path (WAV / M4A): skip headless GPU renderer initialization.
                if core_settings.container.is_audio_only() {
                    let result = export_video_with_progress(
                        &core_settings,
                        audio_mix.as_deref(),
                        &cancel_worker,
                        |_output_step, _rgba_out: &mut Vec<u8>| Ok(()),
                        |progress| {
                            let _ = tx.send(ExportWorkerEvent::Progress(progress));
                        },
                    )
                    .map(|report| ExportFinishedReport {
                        report,
                        output_bytes: None,
                    })
                    .map_err(|err| err.to_string());
                    let _ = tx.send(ExportWorkerEvent::Finished(result));
                    return;
                }

                // Spec 04 §4.1: sequence frame advance per output frame = seq_fps / export_fps.
                let frame_advance = seq_fps / core_settings.fps.max(1.0);
                let result = ProjectRenderEngine::new_headless()
                    .map_err(|err| ExportError::Render(err.to_string()))
                    .and_then(|mut export_engine| {
                        export_engine.set_plugin_geometry_provider(Some(
                            Arc::clone(&plugin_geometry_provider)
                                as Arc<dyn zc_render::PluginGeometryProvider>,
                        ));
                        export_engine.set_transparent_background(core_settings.transparent_alpha);
                        let w = core_settings.width;
                        let h = core_settings.height;
                        let (render_w, render_h) = zc_export::compute_aspect_fit_render_size(
                            export_session.document().resolution,
                            w,
                            h,
                            aspect_mode,
                        );
                        let frame_format = core_settings.preferred_frame_format();
                        let frame_provider = zc_export::ReadbackFrameProvider::new(
                            export_engine,
                            (render_w, render_h),
                            (w, h),
                            frame_format,
                            core_settings.transparent_alpha,
                            move |engine: &mut ProjectRenderEngine, output_step: u32, readback: &mut zc_render::FrameReadback| {
                                let seq_frame = f64::from(start_seq_frame)
                                    + f64::from(output_step) * frame_advance;
                                engine
                                    .render_frame_to_readback(
                                        &export_session.project,
                                        &export_session.plugins,
                                        seq_frame,
                                        readback,
                                    )
                                    .map_err(|err| ExportError::Render(err.to_string()))
                            },
                        )
                        .map_err(|err| ExportError::Render(err.to_string()))?;
                        let frame_provider =
                            PreviewFrameProvider::new(frame_provider, tx.clone(), w, h);
                        let encode_options = zc_export::ExportEncodeOptions::default()
                            .with_hardware_acceleration(hw_accel)
                            .with_speed_preset(speed_preset)
                            .with_datamosh_cuts(datamosh_mode, cut_times_ms.clone());
                        zc_export::export_video_with_options(
                            &core_settings,
                            &encode_options,
                            audio_mix.as_deref(),
                            &cancel_worker,
                            frame_provider,
                            |progress| {
                                let _ = tx.send(ExportWorkerEvent::Progress(progress));
                            },
                        )
                    })
                    .and_then(|report| {
                        if datamosh_mode != zc_export::DatamoshMode::Off
                            && matches!(
                                core_settings.container,
                                CoreExportContainer::Webm | CoreExportContainer::Mkv
                            )
                        {
                            let _ = zc_export::post_process_webm_datamosh_file(
                                &report.output_path,
                                datamosh_mode,
                                &cut_times_ms,
                            )?;
                        }
                        let output_bytes = if is_video_export {
                            fs::metadata(&report.output_path).ok().map(|m| m.len())
                        } else {
                            None
                        };
                        Ok(ExportFinishedReport {
                            report,
                            output_bytes,
                        })
                    })
                    .map_err(|err| err.to_string());

                let _ = tx.send(ExportWorkerEvent::Finished(result));
            });

        #[cfg(not(target_arch = "wasm32"))]
        let join_handle = handle.map_err(|err| format!("Failed to spawn export worker: {err}"))?;
        self.workspace.panels.export_preview_rgba = None;
        self.workspace.panels.export_status.exporting = true;
        self.workspace.panels.export_status.progress = 0.0;
        self.workspace.panels.export_status.live_fps = None;
        self.workspace.panels.export_status.eta_secs = None;
        self.workspace.panels.export_status.last_bitrate_report = None;
        self.workspace.panels.export_status.status_message = "Starting export worker...".into();
        self.active_export = Some(ActiveExportJob {
            cancel,
            rx,
            #[cfg(not(target_arch = "wasm32"))]
            handle: Some(join_handle),
            started_at: Instant::now(),
            queue_job_id,
            label,
            bitrate_context,
        });
        Ok(())
    }

    pub(crate) fn cancel_active_export(&mut self) {
        self.workspace.panels.export_queue_running = false;
        if let Some(job) = &self.active_export {
            job.request_cancel();
            self.workspace.panels.export_status.status_message = "Cancelling export...".to_owned();
        }
    }

    /// Cancels any running export and moves it to `retired_exports` so a newly created/opened
    /// project immediately gets a clean, unblocked `export_status` and cannot be overwritten by
    /// late events from the previous project's worker.
    pub(crate) fn detach_active_export(&mut self) {
        self.workspace.panels.export_queue_running = false;
        if let Some(job) = self.active_export.take() {
            if let Some(qid) = job.queue_job_id
                && let Some(qjob) = self
                    .workspace
                    .panels
                    .export_queue
                    .iter_mut()
                    .find(|j| j.id == qid)
            {
                qjob.status = ExportJobStatus::Cancelled;
            }
            job.request_cancel();
            self.retired_exports.push(job);
        }
        self.workspace.panels.export_preview_rgba = None;
        self.workspace.panels.export_status.exporting = false;
        self.workspace.panels.export_status.progress = 0.0;
        self.workspace.panels.export_status.live_fps = None;
        self.workspace.panels.export_status.eta_secs = None;
        self.workspace.panels.export_status.last_bitrate_report = None;
        self.workspace.panels.export_status.status_message = "Ready".to_owned();
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn handle_open_output_folder(&mut self, path: &Path) {
        if let Err(err) = open_output_folder_in_os(path) {
            self.show_toast(format!("Failed to open output folder: {err}"));
        }
    }
}
