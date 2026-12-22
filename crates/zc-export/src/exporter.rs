//! Deadlock-free, zero-leak FFmpeg video exporter and direct PNG sequence exporter.

#[cfg(not(target_arch = "wasm32"))]
use std::fs::{self, File};
#[cfg(not(target_arch = "wasm32"))]
use std::io::{BufWriter, ErrorKind, Write};
#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::Ordering;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::mpsc::{self, RecvTimeoutError, TrySendError};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use image::codecs::png::PngEncoder;
#[cfg(not(target_arch = "wasm32"))]
use image::{ExtendedColorType, ImageEncoder};
#[cfg(not(target_arch = "wasm32"))]
use zc_render::FrameFormat;

use crate::ExportError;
#[cfg(not(target_arch = "wasm32"))]
use crate::ffmpeg::{
    AvailableHwEncoders, FfmpegProgressUpdate, build_ffmpeg_os_args,
    drain_ffmpeg_progress_interruptible, ffmpeg_progress_completed_frames, resolve_ffmpeg_binary,
    resolve_video_encoder, select_video_encoder,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::padding::pad_rgba_frame_into;
#[cfg(not(target_arch = "wasm32"))]
use crate::process::FfmpegProcess;
#[cfg(not(target_arch = "wasm32"))]
use crate::settings::{AudioCodec, ExportContainer, HardwareAcceleration};
use crate::settings::{
    ExportEncodeOptions, ExportProgress, ExportReport, ExportSettings, FrameProvider,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::temp_audio::{TempFileGuard, unique_sibling_temp_path, write_temp_stereo_wav_f32};

/// Exports video (via FFmpeg) or a PNG image sequence (directly via `image`),
/// streaming rendered RGBA8 frames from `frame_provider` with a single reusable frame buffer.
pub fn export_video<F>(
    settings: &ExportSettings,
    audio_stereo: Option<&[[f32; 2]]>,
    cancel: &Arc<AtomicBool>,
    frame_provider: F,
) -> Result<ExportReport, ExportError>
where
    F: FrameProvider,
{
    export_video_with_progress(settings, audio_stereo, cancel, frame_provider, |_| {})
}

/// Same as [`export_video`], invoking `on_progress` as frames and encode progress advance.
pub fn export_video_with_progress<F, P>(
    settings: &ExportSettings,
    audio_stereo: Option<&[[f32; 2]]>,
    cancel: &Arc<AtomicBool>,
    frame_provider: F,
    on_progress: P,
) -> Result<ExportReport, ExportError>
where
    F: FrameProvider,
    P: FnMut(ExportProgress),
{
    export_video_with_options(
        settings,
        &ExportEncodeOptions::default(),
        audio_stereo,
        cancel,
        frame_provider,
        on_progress,
    )
}

/// Same as [`export_video_with_progress`], with explicit [`ExportEncodeOptions`] for hardware
/// encoder acceleration, speed presets, and True Datamosh forced cut keyframes.
#[cfg(not(target_arch = "wasm32"))]
pub fn export_video_with_options<F, P>(
    settings: &ExportSettings,
    options: &ExportEncodeOptions,
    audio_stereo: Option<&[[f32; 2]]>,
    cancel: &Arc<AtomicBool>,
    frame_provider: F,
    on_progress: P,
) -> Result<ExportReport, ExportError>
where
    F: FrameProvider,
    P: FnMut(ExportProgress),
{
    settings.validate()?;
    if cancel.load(Ordering::Acquire) {
        return Err(ExportError::Cancelled);
    }

    match settings.container {
        ExportContainer::PngSequence => {
            export_png_sequence(settings, cancel, frame_provider, on_progress)
        }
        ExportContainer::Wav => export_wav_audio_only(settings, audio_stereo, cancel, on_progress),
        ExportContainer::M4a => export_m4a_audio_only(settings, audio_stereo, cancel, on_progress),
        ExportContainer::Mp4
        | ExportContainer::Webm
        | ExportContainer::Mkv
        | ExportContainer::Gif => export_ffmpeg(
            settings,
            options,
            audio_stereo,
            cancel,
            frame_provider,
            on_progress,
        ),
    }
}

/// Reports that file-based export is unavailable in the browser.
#[cfg(target_arch = "wasm32")]
pub fn export_video_with_options<F, P>(
    _settings: &ExportSettings,
    _options: &ExportEncodeOptions,
    _audio_stereo: Option<&[[f32; 2]]>,
    _cancel: &Arc<AtomicBool>,
    _frame_provider: F,
    _on_progress: P,
) -> Result<ExportReport, ExportError>
where
    F: FrameProvider,
    P: FnMut(ExportProgress),
{
    Err(crate::browser_ffmpeg_unavailable())
}

#[cfg(not(target_arch = "wasm32"))]
#[allow(clippy::too_many_arguments)]
fn drain_export_progress<P>(
    progress_rx: &mpsc::Receiver<FfmpegProgressUpdate>,
    encoded_frames: &mut u32,
    last_reported: &mut u32,
    min_floor: u32,
    cap: u32,
    total_frames: u32,
    start_frame: u32,
    fps: f64,
    on_progress: &mut P,
) where
    P: FnMut(ExportProgress),
{
    while let Ok(update) = progress_rx.try_recv() {
        let encoded = ffmpeg_progress_completed_frames(&update, total_frames, fps);
        if encoded > *encoded_frames {
            *encoded_frames = encoded;
        }
    }
    let candidate = (*encoded_frames).max(min_floor).min(cap);
    if candidate > *last_reported {
        *last_reported = candidate;
        on_progress(ExportProgress {
            completed_frames: candidate,
            total_frames,
            frame_index: start_frame.saturating_add(candidate.saturating_sub(1)),
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn software_encoder(settings: &ExportSettings) -> crate::ffmpeg::ResolvedVideoEncoder {
    resolve_video_encoder(
        settings.video_codec,
        settings.transparent_alpha,
        HardwareAcceleration::Off,
        &AvailableHwEncoders::default(),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn export_wav_audio_only<P>(
    settings: &ExportSettings,
    audio_stereo: Option<&[[f32; 2]]>,
    cancel: &Arc<AtomicBool>,
    mut on_progress: P,
) -> Result<ExportReport, ExportError>
where
    P: FnMut(ExportProgress),
{
    if let Ok(meta) = fs::symlink_metadata(&settings.output_path)
        && meta.is_dir()
    {
        return Err(ExportError::Io(std::io::Error::new(
            ErrorKind::IsADirectory,
            format!(
                "audio output path {} is an existing directory",
                settings.output_path.display()
            ),
        )));
    }
    if cancel.load(Ordering::Acquire) {
        return Err(ExportError::Cancelled);
    }

    let total_frames = settings.total_frames();
    let expected_samples = zc_audio::mixer::offline_total_samples(
        f64::from(total_frames),
        settings.fps,
        settings.sample_rate,
    );
    let silence: Vec<[f32; 2]>;
    let samples: &[[f32; 2]] = match audio_stereo {
        Some(s) => s,
        None => {
            silence = vec![[0.0_f32; 2]; expected_samples];
            &silence
        }
    };

    let wav_bytes = zc_audio::try_encode_wav_pcm16_stereo(samples, settings.sample_rate)
        .map_err(|e| ExportError::InvalidSettings(e.to_string()))?;

    if total_frames > 1 {
        let mid = (total_frames / 2).max(1).min(total_frames - 1);
        on_progress(ExportProgress {
            completed_frames: mid,
            total_frames,
            frame_index: settings.start_frame.saturating_add(mid.saturating_sub(1)),
        });
    }

    if let Some(parent) = settings.output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let temp_output_path = unique_sibling_temp_path(&settings.output_path);
    let mut temp_output_guard = TempFileGuard::new(temp_output_path);
    fs::write(temp_output_guard.path(), &wav_bytes)?;
    if cancel.load(Ordering::Acquire) {
        return Err(ExportError::Cancelled);
    }
    publish_temp_output(temp_output_guard.path(), &settings.output_path)?;
    temp_output_guard.disarm();

    on_progress(ExportProgress {
        completed_frames: total_frames,
        total_frames,
        frame_index: settings.end_frame.saturating_sub(1),
    });

    Ok(ExportReport {
        frames_exported: 0,
        output_width: 0,
        output_height: 0,
        audio_samples_written: samples.len(),
        output_path: settings.output_path.clone(),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn export_m4a_audio_only<P>(
    settings: &ExportSettings,
    audio_stereo: Option<&[[f32; 2]]>,
    cancel: &Arc<AtomicBool>,
    mut on_progress: P,
) -> Result<ExportReport, ExportError>
where
    P: FnMut(ExportProgress),
{
    if let Ok(meta) = fs::symlink_metadata(&settings.output_path)
        && meta.is_dir()
    {
        return Err(ExportError::Io(std::io::Error::new(
            ErrorKind::IsADirectory,
            format!(
                "audio output path {} is an existing directory",
                settings.output_path.display()
            ),
        )));
    }
    if cancel.load(Ordering::Acquire) {
        return Err(ExportError::Cancelled);
    }

    let total_frames = settings.total_frames();
    let expected_samples = zc_audio::mixer::offline_total_samples(
        f64::from(total_frames),
        settings.fps,
        settings.sample_rate,
    );
    let silence: Vec<[f32; 2]>;
    let samples: &[[f32; 2]] = match audio_stereo {
        Some(s) => s,
        None => {
            silence = vec![[0.0_f32; 2]; expected_samples];
            &silence
        }
    };

    let temp_audio_guard = write_temp_stereo_wav_f32(samples, settings.sample_rate)?;
    if cancel.load(Ordering::Acquire) {
        return Err(ExportError::Cancelled);
    }
    if let Some(parent) = settings.output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let temp_output_path = unique_sibling_temp_path(&settings.output_path);
    let mut temp_output_guard = TempFileGuard::new(temp_output_path);
    let args = build_ffmpeg_os_args(
        settings,
        Some(temp_audio_guard.path()),
        temp_output_guard.path(),
        &ExportEncodeOptions::default(),
        software_encoder(settings),
        FrameFormat::Rgba8,
    )?;

    let (progress_tx, progress_rx) = mpsc::channel::<FfmpegProgressUpdate>();
    let bin = resolve_ffmpeg_binary(settings.ffmpeg_binary.as_deref());
    let mut process = FfmpegProcess::spawn(&bin, &args, false, move |stdout, abort| {
        drain_ffmpeg_progress_interruptible(stdout, abort, |update| {
            let _ = progress_tx.send(update);
        });
    })?;

    let mut encoded_frames = 0_u32;
    let mut last_reported = 0_u32;
    let cap_before_done = total_frames.saturating_sub(1);
    let (_, stderr_text) = process.finish(|| {
        drain_export_progress(
            &progress_rx,
            &mut encoded_frames,
            &mut last_reported,
            0,
            cap_before_done,
            total_frames,
            settings.start_frame,
            settings.fps,
            &mut on_progress,
        );
        if cancel.load(Ordering::Acquire) {
            Err(ExportError::Cancelled)
        } else {
            Ok(())
        }
    })?;
    drain_export_progress(
        &progress_rx,
        &mut encoded_frames,
        &mut last_reported,
        0,
        cap_before_done,
        total_frames,
        settings.start_frame,
        settings.fps,
        &mut on_progress,
    );

    drop(temp_audio_guard);
    if !temp_output_guard.path().is_file() {
        let detail = if stderr_text.trim().is_empty() {
            "ffmpeg exited successfully without creating its output file".to_string()
        } else {
            format!("ffmpeg exited successfully without creating its output file: {stderr_text}")
        };
        return Err(ExportError::FfmpegFailed {
            exit_code: Some(0),
            stderr: detail,
        });
    }
    publish_temp_output(temp_output_guard.path(), &settings.output_path)?;
    temp_output_guard.disarm();

    if last_reported < total_frames {
        on_progress(ExportProgress {
            completed_frames: total_frames,
            total_frames,
            frame_index: settings.end_frame.saturating_sub(1),
        });
    }

    Ok(ExportReport {
        frames_exported: 0,
        output_width: 0,
        output_height: 0,
        audio_samples_written: samples.len(),
        output_path: settings.output_path.clone(),
    })
}

#[cfg(not(target_arch = "wasm32"))]
struct TempDirGuard {
    path: std::path::PathBuf,
    armed: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl TempDirGuard {
    fn new(path: std::path::PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// Preserves the directory on drop (used when rollback fails so original backed-up files remain recoverable).
    fn disarm(&mut self) {
        self.armed = false;
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn export_png_sequence<F, P>(
    settings: &ExportSettings,
    cancel: &Arc<AtomicBool>,
    mut frame_provider: F,
    mut on_progress: P,
) -> Result<ExportReport, ExportError>
where
    F: FrameProvider,
    P: FnMut(ExportProgress),
{
    if let Ok(meta) = fs::symlink_metadata(&settings.output_path)
        && !meta.is_dir()
        && !(meta.is_symlink() && fs::metadata(&settings.output_path).is_ok_and(|m| m.is_dir()))
    {
        return Err(ExportError::Io(std::io::Error::new(
            ErrorKind::NotADirectory,
            format!(
                "PNG sequence output path {} already exists and is not a directory",
                settings.output_path.display()
            ),
        )));
    }

    if let Some(parent) = settings.output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    // Stage all encoded PNG frames into a unique sibling temporary directory so a failed
    // or cancelled export never overwrites or leaves truncated files in `settings.output_path`.
    let staging_dir = TempDirGuard::new(unique_sibling_temp_path(&settings.output_path));
    fs::create_dir_all(staging_dir.path())?;

    if frame_provider.frame_format() != FrameFormat::Rgba8 {
        return Err(ExportError::InvalidSettings(
            "PNG sequence export requires RGBA8 frames".into(),
        ));
    }
    let expected_bytes = checked_rgba_len(settings.width, settings.height)?;
    let total_frames = settings.total_frames();
    frame_provider.prepare_frame(settings.start_frame)?;
    let worker_count = std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(2)
        .clamp(2, 4)
        .min(total_frames.max(1) as usize);
    let buffer_count = worker_count + 1;

    struct PngEncodeJob {
        frame_index: u32,
        offset: usize,
        buf: Vec<u8>,
    }

    struct PngPoolShutdown {
        abort: Arc<AtomicBool>,
        job_tx: Option<mpsc::SyncSender<PngEncodeJob>>,
    }

    impl PngPoolShutdown {
        fn close_jobs(&mut self) {
            drop(self.job_tx.take());
        }

        fn abort_and_close(&mut self) {
            self.abort.store(true, Ordering::Release);
            drop(self.job_tx.take());
        }
    }

    impl Drop for PngPoolShutdown {
        fn drop(&mut self) {
            if self.job_tx.is_some() {
                self.abort.store(true, Ordering::Release);
                drop(self.job_tx.take());
            }
        }
    }

    let (job_tx, job_rx) = mpsc::sync_channel::<PngEncodeJob>(worker_count);
    let job_rx = Arc::new(Mutex::new(job_rx));
    let (recycle_tx, recycle_rx) = mpsc::sync_channel::<Vec<u8>>(buffer_count);
    for _ in 0..buffer_count {
        let _ = recycle_tx.send(vec![0_u8; expected_bytes]);
    }
    let (done_tx, done_rx) = mpsc::channel::<Result<u32, ExportError>>();
    let abort = Arc::new(AtomicBool::new(false));

    let width = settings.width;
    let height = settings.height;
    let transparent_alpha = settings.transparent_alpha;
    let staging_path = staging_dir.path();

    let encode_result: Result<(), ExportError> = std::thread::scope(|scope| {
        for _ in 0..worker_count {
            let job_rx_w = Arc::clone(&job_rx);
            let recycle_tx_w = recycle_tx.clone();
            let done_tx_w = done_tx.clone();
            let abort_w = Arc::clone(&abort);
            let cancel_w = Arc::clone(cancel);
            scope.spawn(move || {
                loop {
                    let job = {
                        let rx = job_rx_w.lock().unwrap_or_else(|poison| poison.into_inner());
                        rx.recv()
                    };
                    let Ok(mut job) = job else {
                        break;
                    };
                    if abort_w.load(Ordering::Acquire) || cancel_w.load(Ordering::Acquire) {
                        let _ = recycle_tx_w.try_send(job.buf);
                        break;
                    }
                    if !transparent_alpha {
                        flatten_rgba_over_black_in_place(&mut job.buf);
                    }
                    let file_name = format!("frame_{:06}.png", job.offset + 1);
                    let staged_path = staging_path.join(&file_name);
                    let write_res: Result<(), ExportError> = (|| {
                        let file = File::create(&staged_path)?;
                        let mut writer = BufWriter::with_capacity(64 * 1024, file);
                        {
                            let encoder = PngEncoder::new(&mut writer);
                            encoder
                                .write_image(&job.buf, width, height, ExtendedColorType::Rgba8)
                                .map_err(|err| ExportError::ImageEncode(err.to_string()))?;
                        }
                        writer.flush()?;
                        Ok(())
                    })();
                    let _ = recycle_tx_w.try_send(job.buf);
                    match write_res {
                        Ok(()) => {
                            let _ = done_tx_w.send(Ok(job.frame_index));
                        }
                        Err(err) => {
                            abort_w.store(true, Ordering::Release);
                            let _ = done_tx_w.send(Err(err));
                            break;
                        }
                    }
                }
            });
        }

        // Drop main-thread sender clones so `recycle_rx` and `done_rx` disconnect once workers exit.
        drop(recycle_tx);
        drop(done_tx);

        let mut shutdown = PngPoolShutdown {
            abort: Arc::clone(&abort),
            job_tx: Some(job_tx),
        };
        let mut completed_frames = 0_u32;
        let mut first_error: Option<ExportError> = None;

        let drain_completed = |done_rx: &mpsc::Receiver<Result<u32, ExportError>>,
                               completed_frames: &mut u32,
                               first_error: &mut Option<ExportError>,
                               abort: &AtomicBool,
                               on_progress: &mut P| {
            while let Ok(res) = done_rx.try_recv() {
                match res {
                    Ok(done_frame) => {
                        *completed_frames = completed_frames.saturating_add(1);
                        on_progress(ExportProgress {
                            completed_frames: *completed_frames,
                            total_frames,
                            frame_index: done_frame,
                        });
                    }
                    Err(err) => {
                        abort.store(true, Ordering::Release);
                        if first_error.is_none() {
                            *first_error = Some(err);
                        }
                    }
                }
            }
        };

        for (offset, frame_index) in (settings.start_frame..settings.end_frame).enumerate() {
            if cancel.load(Ordering::Acquire) {
                shutdown.abort_and_close();
                return Err(ExportError::Cancelled);
            }
            if frame_index + 1 < settings.end_frame
                && let Err(err) = frame_provider.prepare_frame(frame_index + 1)
            {
                shutdown.abort_and_close();
                return Err(err);
            }

            let mut frame_buf = loop {
                if cancel.load(Ordering::Acquire) {
                    shutdown.abort_and_close();
                    return Err(ExportError::Cancelled);
                }
                drain_completed(
                    &done_rx,
                    &mut completed_frames,
                    &mut first_error,
                    &abort,
                    &mut on_progress,
                );
                if let Some(err) = first_error.take() {
                    shutdown.abort_and_close();
                    return Err(err);
                }
                match recycle_rx.recv_timeout(Duration::from_millis(10)) {
                    Ok(buf) => break buf,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => {
                        drain_completed(
                            &done_rx,
                            &mut completed_frames,
                            &mut first_error,
                            &abort,
                            &mut on_progress,
                        );
                        shutdown.abort_and_close();
                        if cancel.load(Ordering::Acquire) {
                            return Err(ExportError::Cancelled);
                        }
                        if let Some(err) = first_error.take() {
                            return Err(err);
                        }
                        return Err(ExportError::ImageEncode(
                            "PNG encoder worker pool exited unexpectedly".to_string(),
                        ));
                    }
                }
            };

            if let Err(err) = frame_provider.render_frame(frame_index, &mut frame_buf) {
                shutdown.abort_and_close();
                return Err(first_error.take().unwrap_or(err));
            }
            if frame_buf.len() != expected_bytes {
                shutdown.abort_and_close();
                return Err(ExportError::InvalidFrameSize {
                    frame_index,
                    expected: expected_bytes,
                    actual: frame_buf.len(),
                });
            }

            if cancel.load(Ordering::Acquire) {
                shutdown.abort_and_close();
                return Err(ExportError::Cancelled);
            }

            let mut pending = PngEncodeJob {
                frame_index,
                offset,
                buf: frame_buf,
            };
            loop {
                if cancel.load(Ordering::Acquire) {
                    shutdown.abort_and_close();
                    return Err(ExportError::Cancelled);
                }
                drain_completed(
                    &done_rx,
                    &mut completed_frames,
                    &mut first_error,
                    &abort,
                    &mut on_progress,
                );
                if let Some(err) = first_error.take() {
                    shutdown.abort_and_close();
                    return Err(err);
                }
                let Some(tx) = shutdown.job_tx.as_ref() else {
                    break;
                };
                match tx.try_send(pending) {
                    Ok(()) => break,
                    Err(TrySendError::Full(returned)) => {
                        pending = returned;
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(TrySendError::Disconnected(_)) => {
                        drain_completed(
                            &done_rx,
                            &mut completed_frames,
                            &mut first_error,
                            &abort,
                            &mut on_progress,
                        );
                        shutdown.abort_and_close();
                        if cancel.load(Ordering::Acquire) {
                            return Err(ExportError::Cancelled);
                        }
                        return Err(first_error.take().unwrap_or_else(|| {
                            ExportError::ImageEncode(
                                "PNG encoder worker pool disconnected".to_string(),
                            )
                        }));
                    }
                }
            }
        }

        // All frames queued; close the job channel and wait for workers to drain.
        shutdown.close_jobs();
        loop {
            if cancel.load(Ordering::Acquire) {
                shutdown.abort_and_close();
                return Err(ExportError::Cancelled);
            }
            match done_rx.recv_timeout(Duration::from_millis(10)) {
                Ok(Ok(done_frame)) => {
                    completed_frames = completed_frames.saturating_add(1);
                    on_progress(ExportProgress {
                        completed_frames,
                        total_frames,
                        frame_index: done_frame,
                    });
                }
                Ok(Err(err)) => {
                    abort.store(true, Ordering::Release);
                    if first_error.is_none() {
                        first_error = Some(err);
                    }
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }

        if let Some(err) = first_error {
            return Err(err);
        }
        if cancel.load(Ordering::Acquire) {
            return Err(ExportError::Cancelled);
        }
        Ok(())
    });

    encode_result?;

    if cancel.load(Ordering::Acquire) {
        return Err(ExportError::Cancelled);
    }

    let staged_names: Vec<String> = (0..total_frames as usize)
        .map(|offset| format!("frame_{:06}.png", offset + 1))
        .collect();
    fs::create_dir_all(&settings.output_path)?;
    publish_staged_png_directory(staging_dir.path(), &settings.output_path, &staged_names)?;

    Ok(ExportReport {
        frames_exported: total_frames,
        output_width: settings.width,
        output_height: settings.height,
        audio_samples_written: 0,
        output_path: settings.output_path.clone(),
    })
}

/// Publishes every staged PNG frame into `dst_dir` with full rollback if any move fails,
/// preserving pre-existing frames in `dst_dir` intact on failure.
#[cfg(not(target_arch = "wasm32"))]
fn publish_staged_png_directory(
    staging_dir: &Path,
    dst_dir: &Path,
    staged_names: &[String],
) -> Result<(), ExportError> {
    let mut backup_dir = TempDirGuard::new(unique_sibling_temp_path(dst_dir));
    fs::create_dir_all(backup_dir.path())?;

    let mut backups: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
    let mut published: Vec<std::path::PathBuf> = Vec::new();

    for file_name in staged_names {
        let src = staging_dir.join(file_name);
        let dst = dst_dir.join(file_name);

        let step_result: Result<(), std::io::Error> = (|| {
            if fs::symlink_metadata(&dst).is_ok() {
                if fs::symlink_metadata(&dst)?.is_dir() {
                    return Err(std::io::Error::new(
                        ErrorKind::IsADirectory,
                        format!("destination frame path {} is a directory", dst.display()),
                    ));
                }
                let backup = backup_dir.path().join(file_name);
                fs::rename(&dst, &backup)?;
                backups.push((dst.clone(), backup));
            }
            fs::rename(&src, &dst)?;
            published.push(dst.clone());
            Ok(())
        })();

        if let Err(err) = step_result {
            let mut rollback_errors = Vec::new();
            for placed in published.iter().rev() {
                if let Err(rm_err) = fs::remove_file(placed) {
                    rollback_errors.push(format!("remove {}: {rm_err}", placed.display()));
                }
            }
            for (orig_dst, backup_path) in backups.iter().rev() {
                if let Err(rb_err) = fs::rename(backup_path, orig_dst) {
                    rollback_errors.push(format!(
                        "restore {} from {}: {rb_err}",
                        orig_dst.display(),
                        backup_path.display()
                    ));
                }
            }
            if rollback_errors.is_empty() {
                return Err(ExportError::Io(err));
            }
            // Preserve the backup directory so any unrestored original frames stay on disk for recovery.
            backup_dir.disarm();
            return Err(ExportError::Io(std::io::Error::new(
                err.kind(),
                format!(
                    "failed to publish PNG sequence frame ({err}); rollback incomplete — original backup directory preserved at {} (errors: {})",
                    backup_dir.path().display(),
                    rollback_errors.join("; ")
                ),
            )));
        }
    }

    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn export_ffmpeg<F, P>(
    settings: &ExportSettings,
    options: &ExportEncodeOptions,
    audio_stereo: Option<&[[f32; 2]]>,
    cancel: &Arc<AtomicBool>,
    mut frame_provider: F,
    mut on_progress: P,
) -> Result<ExportReport, ExportError>
where
    F: FrameProvider,
    P: FnMut(ExportProgress),
{
    if let Ok(meta) = fs::symlink_metadata(&settings.output_path)
        && meta.is_dir()
    {
        return Err(ExportError::Io(std::io::Error::new(
            ErrorKind::IsADirectory,
            format!(
                "video output path {} is an existing directory",
                settings.output_path.display()
            ),
        )));
    }

    let input_format = frame_provider.frame_format();
    if input_format == FrameFormat::Yuv420
        && (settings.transparent_alpha || matches!(settings.container, ExportContainer::Gif))
    {
        return Err(ExportError::InvalidSettings(format!(
            "{input_format:?} cannot carry transparent alpha or GIF palette input"
        )));
    }
    let raw_bytes = input_format
        .byte_len(settings.width, settings.height)
        .ok_or_else(|| ExportError::InvalidSettings("frame byte size overflow".into()))?;
    let (enc_w, enc_h) = settings.padded_dimensions();
    let rgba_input = input_format == FrameFormat::Rgba8;
    let needs_padding = rgba_input && (enc_w != settings.width || enc_h != settings.height);
    let padded_bytes = if needs_padding {
        checked_rgba_len(enc_w, enc_h)?
    } else {
        raw_bytes
    };

    // Stage pre-mixed audio in a file so the video pipe and audio input cannot deadlock.
    let (temp_audio_guard, audio_samples_written) = match audio_stereo {
        Some(samples) if !samples.is_empty() && settings.audio_codec != AudioCodec::None => {
            let guard = write_temp_stereo_wav_f32(samples, settings.sample_rate)?;
            (Some(guard), samples.len())
        }
        _ => (None, 0),
    };

    if cancel.load(Ordering::Acquire) {
        return Err(ExportError::Cancelled);
    }
    if let Some(parent) = settings.output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    // Encode beside the destination and publish only after success, preserving any existing file.
    let temp_output_path = unique_sibling_temp_path(&settings.output_path);
    let mut temp_output_guard = TempFileGuard::new(temp_output_path);
    let encoder = if matches!(settings.container, ExportContainer::Gif) {
        software_encoder(settings)
    } else {
        select_video_encoder(settings, options)
    };
    let args = build_ffmpeg_os_args(
        settings,
        temp_audio_guard.as_ref().map(|g| g.path()),
        temp_output_guard.path(),
        options,
        encoder,
        input_format,
    )?;

    let total_frames = settings.total_frames();
    let (progress_tx, progress_rx) = mpsc::channel::<FfmpegProgressUpdate>();
    let bin = resolve_ffmpeg_binary(settings.ffmpeg_binary.as_deref());
    let mut process = FfmpegProcess::spawn(&bin, &args, true, move |stdout, abort| {
        drain_ffmpeg_progress_interruptible(stdout, abort, |update| {
            let _ = progress_tx.send(update);
        });
    })?;

    enum WriterOutcome {
        Ok(u32),
        BrokenPipe(u32),
        Aborted(u32),
        Io(std::io::Error),
        Error(ExportError),
    }

    let (frame_tx, frame_rx) = mpsc::sync_channel::<Vec<u8>>(2);
    let (recycle_tx, recycle_rx) = mpsc::sync_channel::<Vec<u8>>(3);
    for _ in 0..3 {
        let _ = recycle_tx.send(vec![0_u8; raw_bytes]);
    }

    let transparent_alpha = settings.transparent_alpha;
    let src_size = (settings.width, settings.height);
    let dst_size = (enc_w, enc_h);
    let cancel_writer = Arc::clone(cancel);
    let mut writer = process
        .spawn_writer(move |mut stdin, writer_abort| {
            let mut padded_buf = if needs_padding {
                vec![0_u8; padded_bytes]
            } else {
                Vec::new()
            };
            let mut broken_pipe = false;
            let mut aborted = false;
            let mut frames_written = 0_u32;

            loop {
                if writer_abort.load(Ordering::Acquire) || cancel_writer.load(Ordering::Acquire) {
                    aborted = true;
                    break;
                }
                let mut buf = match frame_rx.recv_timeout(Duration::from_millis(10)) {
                    Ok(buf) => buf,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                let payload_result: Result<(), ExportError> = (|| {
                    if rgba_input {
                        if !transparent_alpha {
                            flatten_rgba_over_black_in_place(&mut buf);
                        }
                        if needs_padding {
                            pad_rgba_frame_into(
                                &buf,
                                src_size,
                                dst_size,
                                transparent_alpha,
                                &mut padded_buf,
                            )?;
                        }
                    }
                    Ok(())
                })();
                if let Err(err) = payload_result {
                    drop(stdin);
                    return WriterOutcome::Error(err);
                }

                let payload: &[u8] = if needs_padding { &padded_buf } else { &buf };
                let mut written = 0_usize;
                while written < payload.len() {
                    if writer_abort.load(Ordering::Acquire) || cancel_writer.load(Ordering::Acquire)
                    {
                        aborted = true;
                        break;
                    }
                    match stdin.write(&payload[written..]) {
                        Ok(0) => {
                            broken_pipe = true;
                            break;
                        }
                        Ok(n) => written += n,
                        Err(err)
                            if matches!(
                                err.kind(),
                                ErrorKind::Interrupted
                                    | ErrorKind::WouldBlock
                                    | ErrorKind::TimedOut
                            ) => {}
                        Err(err) if err.kind() == ErrorKind::BrokenPipe => {
                            broken_pipe = true;
                            break;
                        }
                        Err(err) => {
                            if writer_abort.load(Ordering::Acquire)
                                || cancel_writer.load(Ordering::Acquire)
                            {
                                aborted = true;
                                break;
                            }
                            drop(stdin);
                            return WriterOutcome::Io(err);
                        }
                    }
                }
                if aborted || broken_pipe {
                    break;
                }
                frames_written = frames_written.saturating_add(1);
                let _ = recycle_tx.try_send(buf);
            }

            if !aborted && !broken_pipe {
                match stdin.flush() {
                    Ok(()) => {}
                    Err(err) if err.kind() == ErrorKind::BrokenPipe => broken_pipe = true,
                    Err(err)
                        if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                    Err(err) => {
                        drop(stdin);
                        return WriterOutcome::Io(err);
                    }
                }
            }
            drop(stdin);
            if aborted {
                WriterOutcome::Aborted(frames_written)
            } else if broken_pipe {
                WriterOutcome::BrokenPipe(frames_written)
            } else {
                WriterOutcome::Ok(frames_written)
            }
        })
        .ok_or_else(|| ExportError::Io(std::io::Error::other("ffmpeg stdin is unavailable")))?;

    let mut encoded_frames = 0_u32;
    let mut last_reported_frames = 0_u32;
    let cap_before_done = total_frames.saturating_sub(1);
    let mut writer_outcome: Option<WriterOutcome> = None;
    const CHILD_EXIT_WRITER_GRACE: Duration = Duration::from_millis(250);

    let mut drain_progress = |min_floor: u32, on_progress: &mut P| {
        drain_export_progress(
            &progress_rx,
            &mut encoded_frames,
            &mut last_reported_frames,
            min_floor,
            cap_before_done,
            total_frames,
            settings.start_frame,
            settings.fps,
            on_progress,
        );
    };

    frame_provider.prepare_frame(settings.start_frame)?;
    for (offset, frame_index) in (settings.start_frame..settings.end_frame).enumerate() {
        if cancel.load(Ordering::Acquire) {
            return Err(ExportError::Cancelled);
        }
        if frame_index + 1 < settings.end_frame {
            frame_provider.prepare_frame(frame_index + 1)?;
        }

        // Reuse a frame allocation while the encoder thread writes earlier frames.
        let Some(mut payload_buf) = (loop {
            if cancel.load(Ordering::Acquire) {
                return Err(ExportError::Cancelled);
            }
            drain_progress(0, &mut on_progress);
            match recycle_rx.recv_timeout(Duration::from_millis(10)) {
                Ok(buf) => break Some(buf),
                Err(RecvTimeoutError::Timeout) => {
                    if let Ok(outcome) = writer.poll(Duration::ZERO) {
                        writer_outcome = Some(outcome);
                        break None;
                    }
                    if process.exited_for(CHILD_EXIT_WRITER_GRACE)? {
                        break None;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break None,
            }
        }) else {
            break;
        };

        frame_provider.render_frame(frame_index, &mut payload_buf)?;
        if payload_buf.len() != raw_bytes {
            return Err(ExportError::InvalidFrameSize {
                frame_index,
                expected: raw_bytes,
                actual: payload_buf.len(),
            });
        }
        if cancel.load(Ordering::Acquire) {
            return Err(ExportError::Cancelled);
        }

        let mut pending = payload_buf;
        let delivered = loop {
            if cancel.load(Ordering::Acquire) {
                return Err(ExportError::Cancelled);
            }
            match frame_tx.try_send(pending) {
                Ok(()) => break true,
                Err(TrySendError::Full(returned)) => {
                    pending = returned;
                    drain_progress(0, &mut on_progress);
                    if let Ok(outcome) = writer.poll(Duration::ZERO) {
                        writer_outcome = Some(outcome);
                        break false;
                    }
                    if process.exited_for(CHILD_EXIT_WRITER_GRACE)? {
                        break false;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(TrySendError::Disconnected(_)) => break false,
            }
        };
        if !delivered {
            break;
        }

        let render_floor = (offset as u32).div_ceil(2).max(1);
        drain_progress(render_floor, &mut on_progress);
    }

    // Closing stdin is what lets FFmpeg finish encoding and muxing.
    drop(frame_tx);

    if writer_outcome.is_none() {
        loop {
            drain_progress(0, &mut on_progress);
            if cancel.load(Ordering::Acquire) {
                return Err(ExportError::Cancelled);
            }
            match writer.poll(Duration::from_millis(10)) {
                Ok(outcome) => {
                    writer_outcome = Some(outcome);
                    break;
                }
                Err(true) => break,
                Err(false) => {
                    if process.exited_for(CHILD_EXIT_WRITER_GRACE)? {
                        break;
                    }
                }
            }
        }
    }
    if writer_outcome.is_none() {
        writer_outcome = writer.interrupt();
    } else {
        // The result has already been consumed from the worker channel; this joins its thread.
        let _ = writer.interrupt();
    }

    let (frames_written, writer_aborted) = match writer_outcome {
        Some(WriterOutcome::Ok(n) | WriterOutcome::BrokenPipe(n)) => (n, false),
        Some(WriterOutcome::Aborted(n)) => (n, true),
        Some(WriterOutcome::Io(err)) => return Err(ExportError::Io(err)),
        Some(WriterOutcome::Error(err)) => return Err(err),
        None => (0, true),
    };

    let (_, stderr_text) = process.finish(|| {
        drain_progress(0, &mut on_progress);
        if cancel.load(Ordering::Acquire) {
            Err(ExportError::Cancelled)
        } else {
            Ok(())
        }
    })?;
    drain_progress(0, &mut on_progress);

    if cancel.load(Ordering::Acquire) {
        return Err(ExportError::Cancelled);
    }
    if writer_aborted || frames_written != total_frames {
        let detail = if stderr_text.trim().is_empty() {
            format!("ffmpeg exited after writing only {frames_written} of {total_frames} frames")
        } else {
            format!(
                "ffmpeg exited after writing only {frames_written} of {total_frames} frames: {stderr_text}"
            )
        };
        return Err(ExportError::FfmpegFailed {
            exit_code: None,
            stderr: detail,
        });
    }

    drop(temp_audio_guard);
    if !temp_output_guard.path().is_file() {
        let detail = if stderr_text.trim().is_empty() {
            "ffmpeg exited successfully without creating its output file".to_string()
        } else {
            format!("ffmpeg exited successfully without creating its output file: {stderr_text}")
        };
        return Err(ExportError::FfmpegFailed {
            exit_code: Some(0),
            stderr: detail,
        });
    }
    publish_temp_output(temp_output_guard.path(), &settings.output_path)?;
    temp_output_guard.disarm();

    if last_reported_frames < total_frames {
        on_progress(ExportProgress {
            completed_frames: total_frames,
            total_frames,
            frame_index: settings.end_frame.saturating_sub(1),
        });
    }

    Ok(ExportReport {
        frames_exported: total_frames,
        output_width: enc_w,
        output_height: enc_h,
        audio_samples_written,
        output_path: settings.output_path.clone(),
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn publish_temp_output(src: &Path, dst: &Path) -> Result<(), ExportError> {
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(err)
            if cfg!(windows)
                && matches!(
                    err.kind(),
                    ErrorKind::AlreadyExists | ErrorKind::PermissionDenied
                ) =>
        {
            if !dst.exists() {
                return Err(ExportError::Io(err));
            }
            // Move existing destination aside to a sibling backup first so a failed
            // final rename can restore the original file untouched.
            let backup = unique_sibling_temp_path(dst);
            fs::rename(dst, &backup)?;
            match fs::rename(src, dst) {
                Ok(()) => {
                    let _ = fs::remove_file(&backup);
                    Ok(())
                }
                Err(replace_err) => match fs::rename(&backup, dst) {
                    Ok(()) => Err(ExportError::Io(replace_err)),
                    Err(rollback_err) => Err(ExportError::Io(std::io::Error::new(
                        replace_err.kind(),
                        format!(
                            "failed to publish export to {} ({replace_err}); rollback of original file from backup {} also failed ({rollback_err})",
                            dst.display(),
                            backup.display()
                        ),
                    ))),
                },
            }
        }
        Err(err) => Err(ExportError::Io(err)),
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[inline]
fn mul_div_255_round(c: u8, a: u16) -> u8 {
    let t = u16::from(c) * a + 128;
    ((t + (t >> 8)) >> 8) as u8
}

#[cfg(not(target_arch = "wasm32"))]
fn flatten_rgba_over_black_in_place(buf: &mut [u8]) {
    for px in buf.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a == 255 {
            continue;
        }
        if a == 0 {
            *px = [0, 0, 0, 255];
        } else {
            let a16 = u16::from(a);
            px[0] = mul_div_255_round(px[0], a16);
            px[1] = mul_div_255_round(px[1], a16);
            px[2] = mul_div_255_round(px[2], a16);
            px[3] = 255;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn checked_rgba_len(width: u32, height: u32) -> Result<usize, ExportError> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| ExportError::InvalidSettings("frame dimensions overflow RGBA size".into()))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::f64::consts::TAU;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::atomic::AtomicU64;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::ffmpeg::probe_ffmpeg;
    use crate::settings::{QualityMode, VideoCodec};
    use crate::temp_audio::TempFileGuard;

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    fn unique_test_path(name: &str) -> PathBuf {
        let pid = std::process::id();
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("zc_export_test_{pid}_{seq}_{nanos}_{name}"))
    }

    fn fill_synthetic_rgba(frame_idx: u32, width: u32, height: u32, buf: &mut [u8]) {
        let shift = (frame_idx * 17) as u8;
        for y in 0..height {
            for x in 0..width {
                let off = ((y * width + x) * 4) as usize;
                buf[off] = ((x * 255 / width.max(1)) as u8).wrapping_add(shift);
                buf[off + 1] = (y * 255 / height.max(1)) as u8;
                buf[off + 2] = shift;
                buf[off + 3] = 255;
            }
        }
    }

    #[test]
    fn png_sequence_exports_directly_without_ffmpeg() {
        let out_dir = unique_test_path("png_seq");
        let settings = ExportSettings {
            width: 32,
            height: 24,
            fps: 30.0,
            start_frame: 0,
            end_frame: 3,
            container: ExportContainer::PngSequence,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::None,
            quality: QualityMode::Crf(18),
            audio_bitrate_kbps: 0,
            sample_rate: 48_000,
            transparent_alpha: true,
            output_path: out_dir.clone(),
            ffmpeg_binary: Some(PathBuf::from("/nonexistent/ffmpeg")),
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let report = export_video(&settings, None, &cancel, |frame_idx, buf: &mut Vec<u8>| {
            fill_synthetic_rgba(frame_idx, 32, 24, buf);
            Ok(())
        })
        .expect("PNG sequence export succeeds without FFmpeg");

        assert_eq!(report.frames_exported, 3);
        assert_eq!(report.output_width, 32);
        assert_eq!(report.output_height, 24);

        for i in 1..=3 {
            let p = out_dir.join(format!("frame_{i:06}.png"));
            let img = image::open(&p).expect("decode exported PNG").to_rgba8();
            assert_eq!(img.dimensions(), (32, 24));
        }

        let _ = fs::remove_dir_all(&out_dir);
    }

    #[test]
    fn cancellation_stops_export_and_cleans_up_partial_files() {
        let out_file = unique_test_path("cancelled.mp4");
        let _cleanup = TempFileGuard::new(out_file.clone());

        let settings = ExportSettings {
            width: 64,
            height: 64,
            fps: 30.0,
            start_frame: 0,
            end_frame: 30,
            container: ExportContainer::Mp4,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityMode::Crf(23),
            audio_bitrate_kbps: 128,
            sample_rate: 48_000,
            transparent_alpha: false,
            output_path: out_file.clone(),
            ffmpeg_binary: None,
        };

        // Pre-set cancellation works even when FFmpeg is not installed.
        let cancel = Arc::new(AtomicBool::new(true));
        let err = export_video(&settings, None, &cancel, |_idx: u32, _buf: &mut Vec<u8>| {
            Ok(())
        })
        .expect_err("cancelled export must return Cancelled");
        assert!(matches!(err, ExportError::Cancelled));
        assert!(!out_file.exists());

        // Mid-stream cancellation test when FFmpeg is present.
        if probe_ffmpeg(None).is_ok() {
            let cancel_mid = Arc::new(AtomicBool::new(false));
            let cancel_trigger = Arc::clone(&cancel_mid);
            let audio = vec![[0.1_f32, -0.1_f32]; 48_000];
            let cancel_started = Instant::now();
            let err = export_video(
                &settings,
                Some(&audio),
                &cancel_mid,
                move |frame_idx, buf: &mut Vec<u8>| {
                    fill_synthetic_rgba(frame_idx, 64, 64, buf);
                    if frame_idx == 2 {
                        cancel_trigger.store(true, Ordering::Release);
                    }
                    Ok(())
                },
            )
            .expect_err("mid-stream cancel must fail with Cancelled");

            let cancel_elapsed = cancel_started.elapsed();
            assert!(matches!(err, ExportError::Cancelled));
            assert!(
                cancel_elapsed < Duration::from_secs(3),
                "mid-export cancellation took too long: {cancel_elapsed:?}"
            );
            assert!(
                !out_file.exists(),
                "partial MP4 output must be deleted on cancel"
            );
        }
    }

    #[test]
    fn end_to_end_ffmpeg_mp4_export_with_440hz_sine_audio() {
        if probe_ffmpeg(None).is_err() {
            // Skip cleanly on environments without FFmpeg installed.
            return;
        }

        let out_mp4 = unique_test_path("e2e_160x90.mp4");
        let _guard = TempFileGuard::new(out_mp4.clone());

        let width = 160;
        let height = 90;
        let fps = 30.0;
        let frames = 30_u32;
        let sample_rate = 48_000_u32;

        // 1 second of 440 Hz stereo sine wave
        let total_samples = ((f64::from(frames) / fps) * f64::from(sample_rate)).floor() as usize;
        let audio: Vec<[f32; 2]> = (0..total_samples)
            .map(|i| {
                let t = i as f64 / f64::from(sample_rate);
                let s = (TAU * 440.0 * t).sin() as f32 * 0.4;
                [s, s]
            })
            .collect();

        let settings = ExportSettings {
            width,
            height,
            fps,
            start_frame: 0,
            end_frame: frames,
            container: ExportContainer::Mp4,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityMode::Crf(23),
            audio_bitrate_kbps: 128,
            sample_rate,
            transparent_alpha: false,
            output_path: out_mp4.clone(),
            ffmpeg_binary: None,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let mut seen_progress = 0_u32;
        let report = export_video_with_progress(
            &settings,
            Some(&audio),
            &cancel,
            |frame_idx, buf: &mut Vec<u8>| {
                fill_synthetic_rgba(frame_idx, width, height, buf);
                Ok(())
            },
            |p| {
                seen_progress = p.completed_frames;
            },
        )
        .expect("end-to-end FFmpeg MP4 export succeeds");

        assert_eq!(report.frames_exported, frames);
        assert_eq!(seen_progress, frames);
        assert_eq!(report.output_width, width);
        assert_eq!(report.output_height, height);
        assert_eq!(report.audio_samples_written, total_samples);

        let meta = fs::metadata(&out_mp4).expect("output MP4 exists");
        assert!(meta.len() > 1_000, "MP4 output should be non-empty");

        // Verify stream metadata via ffprobe if available
        if let Ok(probe_out) = Command::new(zc_render::video::resolve_ffprobe_binary_path())
            .args([
                "-v",
                "error",
                "-count_packets",
                "-show_entries",
                "stream=codec_type,codec_name,width,height,nb_read_packets",
                "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(&out_mp4)
            .output()
            && probe_out.status.success()
        {
            let text = String::from_utf8_lossy(&probe_out.stdout);
            assert!(
                text.contains("codec_type=video"),
                "missing video stream: {text}"
            );
            assert!(
                text.contains("codec_type=audio"),
                "missing audio stream: {text}"
            );
            assert!(text.contains("width=160"), "unexpected width: {text}");
            assert!(text.contains("height=90"), "unexpected height: {text}");
            assert!(
                text.contains("nb_read_packets=30"),
                "H.264 export must contain exactly 30 video packets: {text}"
            );
        }
    }

    #[test]
    fn end_to_end_ffmpeg_odd_dimension_h264_pads_to_even() {
        if probe_ffmpeg(None).is_err() {
            return;
        }

        let out_mp4 = unique_test_path("e2e_odd_161x91.mp4");
        let _guard = TempFileGuard::new(out_mp4.clone());

        let settings = ExportSettings {
            width: 161,
            height: 91,
            fps: 30.0,
            start_frame: 0,
            end_frame: 5,
            container: ExportContainer::Mp4,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::None,
            quality: QualityMode::Crf(23),
            audio_bitrate_kbps: 0,
            sample_rate: 48_000,
            transparent_alpha: false,
            output_path: out_mp4.clone(),
            ffmpeg_binary: None,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let report = export_video(&settings, None, &cancel, |frame_idx, buf: &mut Vec<u8>| {
            fill_synthetic_rgba(frame_idx, 161, 91, buf);
            Ok(())
        })
        .expect("odd-dimension H.264 export succeeds with 1px padding");

        assert_eq!(report.output_width, 162);
        assert_eq!(report.output_height, 92);
        assert!(fs::metadata(&out_mp4).expect("output exists").len() > 256);

        if let Ok(probe_out) = Command::new(zc_render::video::resolve_ffprobe_binary_path())
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height",
                "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(&out_mp4)
            .output()
            && probe_out.status.success()
        {
            let text = String::from_utf8_lossy(&probe_out.stdout);
            assert!(
                text.contains("width=162"),
                "expected padded width=162: {text}"
            );
            assert!(
                text.contains("height=92"),
                "expected padded height=92: {text}"
            );
        }
    }

    #[test]
    fn failed_or_cancelled_export_preserves_existing_destination_and_explicit_muxer_works() {
        let existing_dest = unique_test_path("existing_dest_no_ext");
        let _guard = TempFileGuard::new(existing_dest.clone());
        let sentinel = b"PRESERVE-EXISTING-DESTINATION";
        fs::write(&existing_dest, sentinel).expect("write sentinel");

        let settings = ExportSettings {
            width: 64,
            height: 64,
            fps: 30.0,
            start_frame: 0,
            end_frame: 5,
            container: ExportContainer::Mp4,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::None,
            quality: QualityMode::Crf(23),
            audio_bitrate_kbps: 0,
            sample_rate: 48_000,
            transparent_alpha: false,
            output_path: existing_dest.clone(),
            ffmpeg_binary: None,
        };

        let cancel = Arc::new(AtomicBool::new(false));
        let err = export_video(&settings, None, &cancel, |_idx: u32, _buf: &mut Vec<u8>| {
            Err(ExportError::Render("simulated frame failure".to_string()))
        })
        .expect_err("simulated render failure must fail export");
        if probe_ffmpeg(None).is_ok() {
            assert!(
                matches!(err, ExportError::Render(_)),
                "expected Render error, got {err:?}"
            );
        } else {
            assert!(
                matches!(err, ExportError::FfmpegNotFound(_)),
                "expected FfmpegNotFound error when ffmpeg is absent, got {err:?}"
            );
        }
        assert_eq!(
            fs::read(&existing_dest).expect("existing destination must remain intact"),
            sentinel
        );

        // Bounds validation rejects huge dimensions and tiny fps before any allocation.
        let mut huge = settings.clone();
        huge.width = 20_000;
        assert!(matches!(
            huge.validate(),
            Err(ExportError::InvalidSettings(_))
        ));
        let mut tiny_fps = settings.clone();
        tiny_fps.fps = 1e-9;
        assert!(matches!(
            tiny_fps.validate(),
            Err(ExportError::InvalidSettings(_))
        ));

        // Extensionless destination succeeds because explicit `-f mp4` muxer is passed.
        if probe_ffmpeg(None).is_ok() {
            let report = export_video(&settings, None, &cancel, |idx: u32, buf: &mut Vec<u8>| {
                fill_synthetic_rgba(idx, 64, 64, buf);
                Ok(())
            })
            .expect("extensionless MP4 export must succeed with explicit muxer");
            assert_eq!(report.frames_exported, 5);
            assert_ne!(fs::read(&existing_dest).expect("read new mp4"), sentinel);
        }
    }

    #[test]
    fn temp_dir_guard_disarm_preserves_backup_directory_for_recovery() {
        let dir = unique_test_path("disarmed_backup");
        fs::create_dir_all(&dir).expect("create backup dir");
        let file = dir.join("frame_000001.png");
        fs::write(&file, b"ORIGINAL-BACKUP").expect("write backup file");

        {
            let mut guard = TempDirGuard::new(dir.clone());
            guard.disarm();
        }

        assert!(
            file.exists(),
            "disarmed backup directory must remain on disk when rollback fails"
        );
        assert_eq!(fs::read(&file).expect("read backup"), b"ORIGINAL-BACKUP");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn flatten_rgba_over_black_and_early_destination_checks_work() {
        let mut px = [200_u8, 100, 50, 128, 255, 255, 255, 0, 10, 20, 30, 255];
        flatten_rgba_over_black_in_place(&mut px);
        assert_eq!(px, [100, 50, 25, 255, 0, 0, 0, 255, 10, 20, 30, 255]);

        // Opaque PNG sequence flattens semi-transparent pixels onto black with alpha=255.
        let out_dir = unique_test_path("opaque_png_seq");
        let settings = ExportSettings {
            width: 2,
            height: 1,
            fps: 30.0,
            start_frame: 0,
            end_frame: 1,
            container: ExportContainer::PngSequence,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::None,
            quality: QualityMode::Crf(18),
            audio_bitrate_kbps: 0,
            sample_rate: 48_000,
            transparent_alpha: false,
            output_path: out_dir.clone(),
            ffmpeg_binary: None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        export_video(&settings, None, &cancel, |_idx, buf: &mut Vec<u8>| {
            buf.copy_from_slice(&[200, 100, 50, 128, 255, 255, 255, 0]);
            Ok(())
        })
        .expect("opaque PNG sequence export succeeds");
        let decoded = image::open(out_dir.join("frame_000001.png"))
            .expect("decode opaque PNG")
            .to_rgba8();
        assert_eq!(
            decoded.as_raw().as_slice(),
            &[100, 50, 25, 255, 0, 0, 0, 255]
        );
        let _ = fs::remove_dir_all(&out_dir);

        // PNG sequence rejects existing regular file before rendering any frames.
        let existing_file = unique_test_path("file_not_dir");
        let _file_guard = TempFileGuard::new(existing_file.clone());
        fs::write(&existing_file, b"regular file").expect("write file");
        let mut bad_png = settings.clone();
        bad_png.output_path = existing_file.clone();
        let mut rendered = false;
        let err = export_video(&bad_png, None, &cancel, |_idx, _buf: &mut Vec<u8>| {
            rendered = true;
            Ok(())
        })
        .expect_err("PNG sequence targeting regular file must fail early");
        assert!(matches!(err, ExportError::Io(_)));
        assert!(
            !rendered,
            "frame provider must not be called on incompatible destination"
        );

        // FFmpeg export rejects existing directory before rendering or spawning FFmpeg.
        let existing_dir = unique_test_path("dir_not_file");
        fs::create_dir_all(&existing_dir).expect("create dir");
        let bad_video = ExportSettings {
            container: ExportContainer::Mp4,
            output_path: existing_dir.clone(),
            ..settings
        };
        let err = export_video(&bad_video, None, &cancel, |_idx, _buf: &mut Vec<u8>| {
            rendered = true;
            Ok(())
        })
        .expect_err("video export targeting directory must fail early");
        assert!(matches!(err, ExportError::Io(_)));
        assert!(
            !rendered,
            "frame provider must not be called when destination is a directory"
        );
        let _ = fs::remove_dir_all(&existing_dir);
    }

    #[test]
    fn end_to_end_bt709_color_parity_and_ntsc_rational_fps() {
        if probe_ffmpeg(None).is_err() {
            return;
        }
        let out_mp4 = unique_test_path("e2e_bt709_ntsc.mp4");
        let _guard = TempFileGuard::new(out_mp4.clone());

        let settings = ExportSettings {
            width: 32,
            height: 32,
            fps: 29.97,
            start_frame: 0,
            end_frame: 4,
            container: ExportContainer::Mp4,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::None,
            quality: QualityMode::Crf(10),
            audio_bitrate_kbps: 0,
            sample_rate: 48_000,
            transparent_alpha: false,
            output_path: out_mp4.clone(),
            ffmpeg_binary: None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        export_video(&settings, None, &cancel, |_idx, buf: &mut Vec<u8>| {
            for px in buf.as_chunks_mut::<4>().0 {
                *px = [255, 0, 0, 255];
            }
            Ok(())
        })
        .expect("BT.709 NTSC MP4 export succeeds");

        if let Ok(probe_out) = Command::new(zc_render::video::resolve_ffprobe_binary_path())
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=color_space,color_primaries,color_transfer,color_range,r_frame_rate",
                "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(&out_mp4)
            .output()
            && probe_out.status.success()
        {
            let text = String::from_utf8_lossy(&probe_out.stdout);
            assert!(text.contains("color_space=bt709"), "probe: {text}");
            assert!(text.contains("color_primaries=bt709"), "probe: {text}");
            assert!(text.contains("color_transfer=bt709"), "probe: {text}");
            assert!(text.contains("color_range=tv"), "probe: {text}");
            assert!(text.contains("r_frame_rate=30000/1001"), "probe: {text}");
        }

        // Decode frame 0 back to raw YUV420p and verify exact BT.709 limited-range luma for pure red
        // (BT.709 red Y = 63, whereas buggy BT.601 conversion yields Y = 81).
        if let Ok(dec) = Command::new(zc_render::video::resolve_ffmpeg_binary_path())
            .args(["-hide_banner", "-loglevel", "error", "-i"])
            .arg(&out_mp4)
            .args([
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "yuv420p",
                "pipe:1",
            ])
            .output()
            && dec.status.success()
            && !dec.stdout.is_empty()
        {
            let y = dec.stdout[0];
            assert!(
                (58..=68).contains(&y),
                "expected BT.709 limited-range red luma ~63 (not BT.601 ~81), got Y={y}"
            );
        }
    }

    #[test]
    fn end_to_end_vp9_transparent_alpha_and_wav_audio_only_export() {
        let wav_path = unique_test_path("audio_only.wav");
        let _wav_guard = TempFileGuard::new(wav_path.clone());
        let audio = vec![[-1.0_f32, 1.0_f32]; 4_800];
        let wav_settings = ExportSettings {
            width: 0,
            height: 0,
            fps: 30.0,
            start_frame: 0,
            end_frame: 3,
            container: ExportContainer::Wav,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Pcm,
            quality: QualityMode::Crf(18),
            audio_bitrate_kbps: 0,
            sample_rate: 48_000,
            transparent_alpha: false,
            output_path: wav_path.clone(),
            ffmpeg_binary: Some(PathBuf::from("/nonexistent/ffmpeg")),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let wav_report = export_video(
            &wav_settings,
            Some(&audio),
            &cancel,
            |_idx, _buf: &mut Vec<u8>| unreachable!("audio-only export must not render frames"),
        )
        .expect("WAV audio-only export succeeds without FFmpeg");
        assert_eq!(wav_report.audio_samples_written, 4_800);
        let raw_wav = fs::read(&wav_path).expect("read exported WAV");
        assert_eq!(&raw_wav[0..4], b"RIFF");
        assert_eq!(i16::from_le_bytes([raw_wav[44], raw_wav[45]]), -32_768);
        assert_eq!(i16::from_le_bytes([raw_wav[46], raw_wav[47]]), 32_767);

        if probe_ffmpeg(None).is_err() {
            return;
        }
        let webm_path = unique_test_path("e2e_vp9_alpha.webm");
        let _webm_guard = TempFileGuard::new(webm_path.clone());
        let vp9_settings = ExportSettings {
            width: 32,
            height: 32,
            fps: 23.976,
            start_frame: 0,
            end_frame: 3,
            container: ExportContainer::Webm,
            video_codec: VideoCodec::Vp9,
            audio_codec: AudioCodec::None,
            quality: QualityMode::Crf(12),
            audio_bitrate_kbps: 0,
            sample_rate: 48_000,
            transparent_alpha: true,
            output_path: webm_path.clone(),
            ffmpeg_binary: None,
        };
        export_video(&vp9_settings, None, &cancel, |_idx, buf: &mut Vec<u8>| {
            for px in buf.as_chunks_mut::<4>().0 {
                *px = [0, 220, 40, 128];
            }
            Ok(())
        })
        .expect("VP9 transparent alpha export succeeds");

        if let Ok(dec) = Command::new(zc_render::video::resolve_ffmpeg_binary_path())
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-c:v",
                "libvpx-vp9",
                "-i",
            ])
            .arg(&webm_path)
            .args([
                "-frames:v",
                "1",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "pipe:1",
            ])
            .output()
            && dec.status.success()
            && dec.stdout.len() >= 4
        {
            let a = dec.stdout[3];
            assert!(
                (118..=138).contains(&a),
                "expected preserved VP9 semi-transparent alpha ~128, got A={a}"
            );
        }
    }

    #[test]
    fn m4a_cancellation_returns_bounded_and_cleans_up() {
        let out_m4a = unique_test_path("cancelled_audio.m4a");
        let _out_guard = TempFileGuard::new(out_m4a.clone());
        let audio = vec![[0.1_f32, -0.1_f32]; 4_800];

        // 1. Pre-set cancellation returns immediately without spawning FFmpeg.
        let preset_settings = ExportSettings {
            width: 0,
            height: 0,
            fps: 30.0,
            start_frame: 0,
            end_frame: 3,
            container: ExportContainer::M4a,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityMode::Crf(18),
            audio_bitrate_kbps: 128,
            sample_rate: 48_000,
            transparent_alpha: false,
            output_path: out_m4a.clone(),
            ffmpeg_binary: Some(PathBuf::from("/nonexistent/ffmpeg")),
        };
        let preset_cancel = Arc::new(AtomicBool::new(true));
        let err = export_video(
            &preset_settings,
            Some(&audio),
            &preset_cancel,
            |_idx, _buf: &mut Vec<u8>| unreachable!("M4A export must not render frames"),
        )
        .expect_err("pre-cancelled M4A export must fail with Cancelled");
        assert!(matches!(err, ExportError::Cancelled));
        assert!(!out_m4a.exists());

        // 2. Mid-run cancellation and inherited-stderr exit return promptly within bounded time.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let fake_ffmpeg = unique_test_path("fake_m4a_ffmpeg.sh");
            let _script_guard = TempFileGuard::new(fake_ffmpeg.clone());
            fs::write(
                &fake_ffmpeg,
                "#!/bin/sh\necho 'encoding m4a...' >&2\nsleep 30\n",
            )
            .expect("write fake ffmpeg script");
            let mut perms = fs::metadata(&fake_ffmpeg)
                .expect("stat script")
                .permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&fake_ffmpeg, perms).expect("chmod script");

            let mid_settings = ExportSettings {
                ffmpeg_binary: Some(fake_ffmpeg.clone()),
                ..preset_settings.clone()
            };
            let cancel_mid = Arc::new(AtomicBool::new(false));
            let cancel_trigger = Arc::clone(&cancel_mid);
            let trigger_thread = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(80));
                cancel_trigger.store(true, Ordering::Release);
            });

            let start = std::time::Instant::now();
            let err = export_video(
                &mid_settings,
                Some(&audio),
                &cancel_mid,
                |_idx, _buf: &mut Vec<u8>| unreachable!("M4A export must not render frames"),
            )
            .expect_err("mid-run M4A cancel must fail with Cancelled");
            let elapsed = start.elapsed();
            let _ = trigger_thread.join();

            assert!(
                matches!(err, ExportError::Cancelled),
                "expected Cancelled, got {err:?}"
            );
            assert!(
                elapsed < Duration::from_secs(3),
                "M4A cancellation should complete within bounded time, took {elapsed:?}"
            );
            assert!(
                !out_m4a.exists(),
                "cancelled M4A export must not publish output file"
            );

            // Inherited stderr pipe held open by a short-lived background process after child exits
            // must also return promptly rather than blocking indefinitely on stderr join.
            let leaky_ffmpeg = unique_test_path("fake_m4a_leaky_stderr.sh");
            let _leaky_guard = TempFileGuard::new(leaky_ffmpeg.clone());
            fs::write(
                &leaky_ffmpeg,
                "#!/bin/sh\n(sleep 5) &\necho 'simulated failure' >&2\nexit 1\n",
            )
            .expect("write leaky stderr script");
            let mut perms = fs::metadata(&leaky_ffmpeg)
                .expect("stat leaky script")
                .permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&leaky_ffmpeg, perms).expect("chmod leaky script");

            let leaky_settings = ExportSettings {
                ffmpeg_binary: Some(leaky_ffmpeg),
                ..preset_settings
            };
            let no_cancel = Arc::new(AtomicBool::new(false));
            let start = std::time::Instant::now();
            let err = export_video(
                &leaky_settings,
                Some(&audio),
                &no_cancel,
                |_idx, _buf: &mut Vec<u8>| unreachable!("M4A export must not render frames"),
            )
            .expect_err("failing M4A script must return FfmpegFailed");
            let elapsed = start.elapsed();

            assert!(
                matches!(
                    err,
                    ExportError::FfmpegFailed {
                        exit_code: Some(1),
                        ..
                    }
                ),
                "expected FfmpegFailed(exit_code=1), got {err:?}"
            );
            assert!(
                elapsed < Duration::from_secs(3),
                "M4A export with inherited stderr pipe must not block until background sleep finishes, took {elapsed:?}"
            );
        }
    }

    #[test]
    fn flatten_rgba_division_free_matches_exact_rounding_for_all_byte_pairs() {
        for a in 0_u8..=255 {
            for c in 0_u8..=255 {
                let mut px = [c, c.wrapping_add(17), c.wrapping_mul(3), a];
                flatten_rgba_over_black_in_place(&mut px);
                let ref_ch = |v: u8| -> u8 {
                    if a == 255 {
                        v
                    } else {
                        ((u16::from(v) * u16::from(a) + 127) / 255) as u8
                    }
                };
                assert_eq!(
                    px,
                    [
                        ref_ch(c),
                        ref_ch(c.wrapping_add(17)),
                        ref_ch(c.wrapping_mul(3)),
                        255,
                    ],
                    "mismatch for c={c}, a={a}"
                );
            }
        }
    }

    #[test]
    fn parallel_png_sequence_export_writes_exact_frames_and_propagates_errors() {
        let width = 48_u32;
        let height = 32_u32;
        let frame_count = 16_u32;

        // 1. Multi-frame opaque parallel PNG sequence export verifies exact pixels + monotonic progress.
        let out_dir = unique_test_path("parallel_png_seq");
        let settings = ExportSettings {
            width,
            height,
            fps: 30.0,
            start_frame: 10,
            end_frame: 10 + frame_count,
            container: ExportContainer::PngSequence,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::None,
            quality: QualityMode::Crf(18),
            audio_bitrate_kbps: 0,
            sample_rate: 48_000,
            transparent_alpha: false,
            output_path: out_dir.clone(),
            ffmpeg_binary: None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let mut progress_steps = Vec::new();
        let report = export_video_with_progress(
            &settings,
            None,
            &cancel,
            |frame_idx, buf: &mut Vec<u8>| {
                for y in 0..height {
                    for x in 0..width {
                        let off = ((y * width + x) * 4) as usize;
                        buf[off] = ((x * 5 + frame_idx * 11) & 0xFF) as u8;
                        buf[off + 1] = ((y * 7 + frame_idx * 3) & 0xFF) as u8;
                        buf[off + 2] = ((frame_idx * 19) & 0xFF) as u8;
                        buf[off + 3] = if (x + y) % 3 == 0 {
                            0
                        } else if (x + y) % 3 == 1 {
                            128
                        } else {
                            255
                        };
                    }
                }
                Ok(())
            },
            |p| {
                assert_eq!(p.total_frames, frame_count);
                progress_steps.push(p.completed_frames);
            },
        )
        .expect("parallel PNG sequence export succeeds");

        assert_eq!(report.frames_exported, frame_count);
        assert_eq!(progress_steps, (1..=frame_count).collect::<Vec<_>>());

        let mut expected_buf = vec![0_u8; (width * height * 4) as usize];
        for offset in 0..frame_count {
            let frame_idx = 10 + offset;
            for y in 0..height {
                for x in 0..width {
                    let off = ((y * width + x) * 4) as usize;
                    expected_buf[off] = ((x * 5 + frame_idx * 11) & 0xFF) as u8;
                    expected_buf[off + 1] = ((y * 7 + frame_idx * 3) & 0xFF) as u8;
                    expected_buf[off + 2] = ((frame_idx * 19) & 0xFF) as u8;
                    expected_buf[off + 3] = if (x + y) % 3 == 0 {
                        0
                    } else if (x + y) % 3 == 1 {
                        128
                    } else {
                        255
                    };
                }
            }
            flatten_rgba_over_black_in_place(&mut expected_buf);
            let p = out_dir.join(format!("frame_{:06}.png", offset + 1));
            let decoded = image::open(&p).expect("open exported PNG").to_rgba8();
            assert_eq!(decoded.dimensions(), (width, height));
            assert_eq!(
                decoded.as_raw().as_slice(),
                expected_buf.as_slice(),
                "pixel mismatch on parallel PNG frame {}",
                offset + 1
            );
        }
        let _ = fs::remove_dir_all(&out_dir);

        // 2. Render error mid-sequence aborts workers cleanly without publishing output.
        let fail_dir = unique_test_path("parallel_png_fail");
        let fail_settings = ExportSettings {
            output_path: fail_dir.clone(),
            ..settings
        };
        let err = export_video(
            &fail_settings,
            None,
            &cancel,
            |frame_idx, buf: &mut Vec<u8>| {
                if frame_idx == 15 {
                    return Err(ExportError::Render("frame 15 failed".to_string()));
                }
                fill_synthetic_rgba(frame_idx, width, height, buf);
                Ok(())
            },
        )
        .expect_err("mid-sequence render error must fail export");
        assert!(
            matches!(err, ExportError::Render(ref msg) if msg == "frame 15 failed"),
            "unexpected error: {err:?}"
        );
        assert!(
            !fail_dir.exists(),
            "failed parallel PNG export must not publish output directory"
        );
    }

    #[test]
    fn audio_only_wav_and_m4a_emit_monotonic_progress_to_completion() {
        let wav_path = unique_test_path("wav_progress.wav");
        let _wav_guard = TempFileGuard::new(wav_path.clone());
        let audio = vec![[0.25_f32, -0.25_f32]; 4_800];
        let wav_settings = ExportSettings {
            width: 0,
            height: 0,
            fps: 30.0,
            start_frame: 0,
            end_frame: 30,
            container: ExportContainer::Wav,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Pcm,
            quality: QualityMode::Crf(18),
            audio_bitrate_kbps: 0,
            sample_rate: 48_000,
            transparent_alpha: false,
            output_path: wav_path.clone(),
            ffmpeg_binary: None,
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let mut wav_steps = Vec::new();
        let report = export_video_with_progress(
            &wav_settings,
            Some(&audio),
            &cancel,
            |_idx, _buf: &mut Vec<u8>| unreachable!("WAV export must not render video frames"),
            |p| {
                assert_eq!(p.total_frames, 30);
                wav_steps.push(p.completed_frames);
            },
        )
        .expect("WAV export with progress succeeds");
        assert_eq!(report.audio_samples_written, 4_800);
        assert!(!wav_steps.is_empty());
        assert_eq!(wav_steps.last().copied(), Some(30));
        assert!(wav_steps.windows(2).all(|w| w[0] < w[1]));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let fake_m4a = unique_test_path("fake_m4a_progress.sh");
            let _script_guard = TempFileGuard::new(fake_m4a.clone());
            fs::write(
                &fake_m4a,
                "#!/bin/sh\nfor last; do :; done\nprintf 'out_time_us=500000\\nprogress=continue\\n'\nprintf 'out_time_us=1000000\\nprogress=end\\n'\nprintf 'FAKE_M4A' > \"$last\"\nexit 0\n",
            )
            .expect("write fake m4a progress script");
            let mut perms = fs::metadata(&fake_m4a).expect("meta").permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&fake_m4a, perms).expect("chmod");

            let out_m4a = unique_test_path("m4a_progress.m4a");
            let _m4a_guard = TempFileGuard::new(out_m4a.clone());
            let m4a_settings = ExportSettings {
                container: ExportContainer::M4a,
                audio_codec: AudioCodec::Aac,
                audio_bitrate_kbps: 128,
                output_path: out_m4a.clone(),
                ffmpeg_binary: Some(fake_m4a),
                ..wav_settings
            };
            let mut m4a_steps = Vec::new();
            export_video_with_progress(
                &m4a_settings,
                Some(&audio),
                &cancel,
                |_idx, _buf: &mut Vec<u8>| unreachable!("M4A export must not render video frames"),
                |p| {
                    assert_eq!(p.total_frames, 30);
                    m4a_steps.push(p.completed_frames);
                },
            )
            .expect("M4A progress export succeeds");
            assert!(
                m4a_steps.len() >= 2,
                "expected intermediate + final M4A progress callbacks, got {m4a_steps:?}"
            );
            assert_eq!(m4a_steps.last().copied(), Some(30));
            assert!(m4a_steps.windows(2).all(|w| w[0] < w[1]));
            assert_eq!(fs::read(&out_m4a).expect("read m4a"), b"FAKE_M4A");
        }
    }
}
