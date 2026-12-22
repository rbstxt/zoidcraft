//! FFmpeg binary probing, CLI argument builder (Spec 04 §4.3), and bounded stderr ring buffer.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, mpsc};
#[cfg(not(target_arch = "wasm32"))]
use std::process::{Child, Command, Stdio};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use zc_render::FrameFormat;

use crate::ExportError;
use crate::datamosh::DatamoshMode;
#[cfg(not(target_arch = "wasm32"))]
use crate::process::run_captured;
use crate::settings::{
    AudioCodec, EncoderSpeedPreset, ExportContainer, ExportEncodeOptions, ExportSettings,
    HardwareAcceleration, QualityMode, VideoCodec,
};

/// Maximum bytes retained from FFmpeg `stderr` (64 KiB ring buffer, zero unbounded growth).
pub const MAX_STDERR_BYTES: usize = 64 * 1024;

/// Largest raw GIF animation (about 1 GiB) that FFmpeg may buffer to compute one shared palette.
const GIF_GLOBAL_PALETTE_MAX_BYTES: u64 = 1 << 30;

/// Maximum time allowed for `ffmpeg -version` probing before terminating and reaping the child.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// Resolves the FFmpeg executable path (`binary` if supplied, otherwise auto-detected via
/// `ZOIDCRAFT_FFMPEG`, bundled app directories, `PATH`, and standard OS install paths).
#[must_use]
pub fn resolve_ffmpeg_binary(binary: Option<&Path>) -> std::borrow::Cow<'_, Path> {
    match binary {
        Some(p) => std::borrow::Cow::Borrowed(p),
        None => std::borrow::Cow::Owned(zc_render::video::resolve_ffmpeg_binary_path()),
    }
}

/// Concrete FFmpeg video encoder selected after hardware acceleration resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedVideoEncoder {
    Libx264,
    Libx265,
    LibvpxVp9,
    Libvpx,
    Libsvtav1,
    H264VideoToolbox,
    HevcVideoToolbox,
    H264Nvenc,
    HevcNvenc,
    H264Qsv,
    HevcQsv,
    H264Amf,
    HevcAmf,
    H264Vaapi,
    HevcVaapi,
}

/// Hardware encoders per backend (H.264, then HEVC), in the order [`HardwareAcceleration::Auto`]
/// tries them. VA-API is last because it also reaches GPUs that have a dedicated backend.
const HARDWARE_ENCODERS: [(HardwareAcceleration, [ResolvedVideoEncoder; 2]); 5] = {
    use HardwareAcceleration as Hw;
    use ResolvedVideoEncoder as E;
    [
        (Hw::VideoToolbox, [E::H264VideoToolbox, E::HevcVideoToolbox]),
        (Hw::Nvenc, [E::H264Nvenc, E::HevcNvenc]),
        (Hw::Qsv, [E::H264Qsv, E::HevcQsv]),
        (Hw::Amf, [E::H264Amf, E::HevcAmf]),
        (Hw::Vaapi, [E::H264Vaapi, E::HevcVaapi]),
    ]
};

const VAAPI_DEVICE: &str = "/dev/dri/renderD128";

impl ResolvedVideoEncoder {
    /// Returns the FFmpeg `-c:v` encoder name.
    #[must_use]
    pub const fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::Libx264 => "libx264",
            Self::Libx265 => "libx265",
            Self::LibvpxVp9 => "libvpx-vp9",
            Self::Libvpx => "libvpx",
            Self::Libsvtav1 => "libsvtav1",
            Self::H264VideoToolbox => "h264_videotoolbox",
            Self::HevcVideoToolbox => "hevc_videotoolbox",
            Self::H264Nvenc => "h264_nvenc",
            Self::HevcNvenc => "hevc_nvenc",
            Self::H264Qsv => "h264_qsv",
            Self::HevcQsv => "hevc_qsv",
            Self::H264Amf => "h264_amf",
            Self::HevcAmf => "hevc_amf",
            Self::H264Vaapi => "h264_vaapi",
            Self::HevcVaapi => "hevc_vaapi",
        }
    }

    /// Returns `true` when this encoder uses a hardware acceleration backend.
    #[must_use]
    pub fn is_hardware(self) -> bool {
        HARDWARE_ENCODERS
            .iter()
            .any(|(_, encoders)| encoders.contains(&self))
    }

    const fn is_vaapi(self) -> bool {
        matches!(self, Self::H264Vaapi | Self::HevcVaapi)
    }

    const fn is_hevc(self) -> bool {
        matches!(
            self,
            Self::Libx265
                | Self::HevcVideoToolbox
                | Self::HevcNvenc
                | Self::HevcQsv
                | Self::HevcAmf
                | Self::HevcVaapi
        )
    }

    /// Software encoder for `codec`.
    const fn software(codec: VideoCodec) -> Self {
        match codec {
            VideoCodec::H264 => Self::Libx264,
            VideoCodec::H265 => Self::Libx265,
            VideoCodec::Vp9 => Self::LibvpxVp9,
            VideoCodec::Vp8 => Self::Libvpx,
            VideoCodec::Av1 => Self::Libsvtav1,
        }
    }
}

/// Set of usable hardware video encoders.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AvailableHwEncoders(u32);

impl AvailableHwEncoders {
    fn insert(&mut self, encoder: ResolvedVideoEncoder) {
        self.0 |= 1 << encoder as u32;
    }

    /// Whether `encoder` can be used.
    #[must_use]
    pub const fn contains(self, encoder: ResolvedVideoEncoder) -> bool {
        self.0 & (1 << encoder as u32) != 0
    }

    /// Opaque bitset representation, for caching the probe result across module boundaries.
    #[must_use]
    pub const fn to_bits(self) -> u32 {
        self.0
    }

    /// Restores an encoder set previously returned by [`AvailableHwEncoders::to_bits`].
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    /// Whether `backend` offers at least one usable encoder.
    #[must_use]
    pub fn supports(self, backend: HardwareAcceleration) -> bool {
        HARDWARE_ENCODERS
            .iter()
            .filter(|(hw, _)| *hw == backend)
            .any(|(_, encoders)| encoders.iter().any(|&e| self.contains(e)))
    }
}

/// Parses the stdout of `ffmpeg -hide_banner -encoders` to list compiled-in hardware encoders.
#[must_use]
pub fn parse_ffmpeg_encoders_output(stdout: &str) -> AvailableHwEncoders {
    let mut avail = AvailableHwEncoders::default();
    for line in stdout.lines() {
        let mut parts = line.split_whitespace();
        if let (Some(flags), Some(name)) = (parts.next(), parts.next())
            && flags.starts_with('V')
            && let Some(&encoder) = HARDWARE_ENCODERS
                .iter()
                .flat_map(|(_, encoders)| encoders)
                .find(|encoder| encoder.ffmpeg_name() == name)
        {
            avail.insert(encoder);
        }
    }
    avail
}

/// Resolves the concrete FFmpeg video encoder for `(codec, transparent_alpha, hw_accel, available)`,
/// gracefully falling back to software encoders (`libx264` / `libx265` / etc.) when hardware
/// encoding is disabled, unavailable, or incompatible (such as transparent alpha exports).
#[must_use]
pub fn resolve_video_encoder(
    codec: VideoCodec,
    transparent_alpha: bool,
    hw_accel: HardwareAcceleration,
    available: &AvailableHwEncoders,
) -> ResolvedVideoEncoder {
    let index = match codec {
        VideoCodec::H264 => 0,
        VideoCodec::H265 => 1,
        VideoCodec::Vp9 | VideoCodec::Vp8 | VideoCodec::Av1 => {
            return ResolvedVideoEncoder::software(codec);
        }
    };
    HARDWARE_ENCODERS
        .iter()
        .filter(|(hw, _)| {
            !transparent_alpha && (hw_accel == HardwareAcceleration::Auto || *hw == hw_accel)
        })
        .map(|(_, encoders)| encoders[index])
        .find(|&encoder| available.contains(encoder))
        .unwrap_or(ResolvedVideoEncoder::software(codec))
}

/// Encodes one black frame with the exact encoder options of an export. FFmpeg builds list
/// encoders whose GPU or driver is missing, so only a real encode proves that one works.
#[cfg(not(target_arch = "wasm32"))]
fn hardware_encoder_works(
    encoder: ResolvedVideoEncoder,
    settings: &ExportSettings,
    options: &ExportEncodeOptions,
) -> bool {
    let (width, height) = settings.padded_dimensions();
    let mut args: Vec<OsString> = ["-hide_banner", "-loglevel", "error"].map(Into::into).into();
    if encoder.is_vaapi() {
        args.extend(["-vaapi_device".into(), VAAPI_DEVICE.into()]);
    }
    args.extend([
        "-f".into(),
        "lavfi".into(),
        "-i".into(),
        format!("color=c=black:s={width}x{height}:r={}", format_fps(settings.fps)).into(),
        "-frames:v".into(),
        "1".into(),
        "-vf".into(),
        color_filter(encoder, FrameFormat::Yuv420, false).into(),
    ]);
    push_encoder_args(&mut args, encoder, settings, options);
    args.extend(["-f".into(), "null".into(), "-".into()]);
    let binary = resolve_ffmpeg_binary(settings.ffmpeg_binary.as_deref());
    match run_captured(&binary, &args, PROBE_TIMEOUT) {
        Ok(_) => true,
        Err(err) => {
            tracing::info!("{} is not usable: {err}", encoder.ffmpeg_name());
            false
        }
    }
}

/// Picks the encoder for an export, falling back to software when the hardware encoder rejects
/// this size, frame rate or quality.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn select_video_encoder(
    settings: &ExportSettings,
    options: &ExportEncodeOptions,
) -> ResolvedVideoEncoder {
    let software = ResolvedVideoEncoder::software(settings.video_codec);
    if options.hardware_acceleration == HardwareAcceleration::Off
        || settings.transparent_alpha
        || !matches!(settings.video_codec, VideoCodec::H264 | VideoCodec::H265)
    {
        return software;
    }
    let encoder = resolve_video_encoder(
        settings.video_codec,
        false,
        options.hardware_acceleration,
        &probe_hardware_encoders(settings.ffmpeg_binary.as_deref()),
    );
    if encoder == software || hardware_encoder_works(encoder, settings, options) {
        encoder
    } else {
        software
    }
}

/// Detects the hardware encoders that work on this computer by encoding a small test frame with
/// each one. The result is kept for the lifetime of the process, per FFmpeg executable.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn probe_hardware_encoders(binary: Option<&Path>) -> AvailableHwEncoders {
    use std::sync::Mutex;

    static DETECTED: Mutex<Vec<(PathBuf, AvailableHwEncoders)>> = Mutex::new(Vec::new());

    let binary = resolve_ffmpeg_binary(binary).into_owned();
    // Held while probing, so a second caller waits for the result instead of probing again.
    let mut detected = DETECTED.lock().unwrap_or_else(|poison| poison.into_inner());
    if let Some((_, found)) = detected.iter().find(|(path, _)| *path == binary) {
        return *found;
    }
    let Ok(listing) = run_captured(&binary, &["-hide_banner", "-encoders"], PROBE_TIMEOUT) else {
        return AvailableHwEncoders::default();
    };
    let listed = parse_ffmpeg_encoders_output(&listing);
    let settings = ExportSettings {
        width: 640,
        height: 360,
        fps: 30.0,
        start_frame: 0,
        end_frame: 1,
        container: ExportContainer::Mp4,
        video_codec: VideoCodec::H264,
        audio_codec: AudioCodec::None,
        quality: QualityMode::BitrateKbps(2_000),
        audio_bitrate_kbps: 0,
        sample_rate: 48_000,
        transparent_alpha: false,
        output_path: PathBuf::new(),
        ffmpeg_binary: Some(binary.clone()),
    };
    let options = ExportEncodeOptions::default();
    let mut found = AvailableHwEncoders::default();
    std::thread::scope(|scope| {
        let tests: Vec<_> = HARDWARE_ENCODERS
            .iter()
            .flat_map(|(_, encoders)| encoders)
            .filter(|&&encoder| listed.contains(encoder))
            .map(|&encoder| {
                let (settings, options) = (&settings, &options);
                let test = scope.spawn(move || hardware_encoder_works(encoder, settings, options));
                (encoder, test)
            })
            .collect();
        for (encoder, test) in tests {
            if test.join().unwrap_or(false) {
                found.insert(encoder);
            }
        }
    });
    detected.push((binary, found));
    found
}

/// Reports no CLI hardware encoders on `wasm32`.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn probe_hardware_encoders(_binary: Option<&Path>) -> AvailableHwEncoders {
    AvailableHwEncoders::default()
}

/// Formats sorted, deduplicated positive cut timestamps (ms) for FFmpeg's `-force_key_frames`.
#[must_use]
pub fn format_forced_keyframes_arg(cut_times_ms: &[u64]) -> Option<String> {
    let mut cuts: Vec<u64> = cut_times_ms.iter().copied().filter(|&ms| ms > 0).collect();
    if cuts.is_empty() {
        return None;
    }
    cuts.sort_unstable();
    cuts.dedup();
    let formatted: Vec<String> = cuts
        .into_iter()
        .map(|ms| format!("{}.{:03}", ms / 1_000, ms % 1_000))
        .collect();
    Some(formatted.join(","))
}

/// Parsed snapshot emitted by FFmpeg's `-progress pipe:1 -nostats` stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FfmpegProgressUpdate {
    /// Encoded video frames reported by `frame=N`, when present.
    pub frame: Option<u32>,
    /// Encoded media timestamp in microseconds reported by `out_time_us=` / `out_time=`.
    pub out_time_us: Option<u64>,
    /// `true` when FFmpeg emitted `progress=end`.
    pub ended: bool,
}

fn parse_ffmpeg_clock_us(value: &str) -> Option<u64> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.eq_ignore_ascii_case("N/A") {
        return None;
    }
    let mut parts = trimmed.split(':');
    let hours: u64 = parts.next()?.parse().ok()?;
    let mins: u64 = parts.next()?.parse().ok()?;
    let secs_str = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let (whole_s, frac_us) = match secs_str.split_once('.') {
        Some((w, f)) => {
            let whole: u64 = w.parse().ok()?;
            let mut scaled = 0_u64;
            let mut digits = 0_u32;
            for ch in f.chars().take(6) {
                let d = ch.to_digit(10)?;
                scaled = scaled * 10 + u64::from(d);
                digits += 1;
            }
            for _ in digits..6 {
                scaled *= 10;
            }
            (whole, scaled)
        }
        None => (secs_str.parse().ok()?, 0),
    };
    let total_secs = hours
        .checked_mul(3_600)?
        .checked_add(mins.checked_mul(60)?)?
        .checked_add(whole_s)?;
    total_secs.checked_mul(1_000_000)?.checked_add(frac_us)
}

/// Feeds one line from FFmpeg's `-progress pipe:1` stream into `state`.
/// Returns `true` when a `progress=continue` or `progress=end` block terminator was parsed.
pub fn parse_ffmpeg_progress_line(line: &str, state: &mut FfmpegProgressUpdate) -> bool {
    let trimmed = line.trim();
    let Some((raw_key, raw_val)) = trimmed.split_once('=') else {
        return false;
    };
    let key = raw_key.trim();
    let val = raw_val.trim();
    match key {
        "frame" => {
            if let Ok(frame) = val.parse::<u32>() {
                state.frame = Some(frame);
            }
            false
        }
        "out_time_us" => {
            if let Ok(us) = val.parse::<i64>()
                && us >= 0
            {
                state.out_time_us = Some(us as u64);
            }
            false
        }
        "out_time_ms" => {
            // FFmpeg historically wrote microseconds into `out_time_ms`; use only as fallback.
            if state.out_time_us.is_none()
                && let Ok(us) = val.parse::<i64>()
                && us >= 0
            {
                state.out_time_us = Some(us as u64);
            }
            false
        }
        "out_time" => {
            if state.out_time_us.is_none()
                && let Some(us) = parse_ffmpeg_clock_us(val)
            {
                state.out_time_us = Some(us);
            }
            false
        }
        "progress" => {
            state.ended = val == "end";
            true
        }
        _ => false,
    }
}

/// Converts an [`FfmpegProgressUpdate`] into a bounded completed frame count (`0..=total_frames`).
#[must_use]
pub fn ffmpeg_progress_completed_frames(
    update: &FfmpegProgressUpdate,
    total_frames: u32,
    fps: f64,
) -> u32 {
    if update.ended {
        return total_frames;
    }
    let from_frame = update.frame.unwrap_or(0);
    let from_time = update.out_time_us.map_or(0, |us| {
        let safe_fps = if fps.is_finite() && fps > 0.0 {
            fps
        } else {
            1.0
        };
        let est = ((us as f64 / 1_000_000.0) * safe_fps).floor();
        if est.is_finite() && est >= 0.0 {
            est.min(f64::from(total_frames)) as u32
        } else {
            0
        }
    });
    from_frame.max(from_time).min(total_frames)
}

/// Drains FFmpeg's `-progress pipe:1` stdout stream with bounded per-line buffering and
/// cooperative abort handling, invoking `on_update` on each flushed progress block.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn drain_ffmpeg_progress_interruptible<R, F>(
    mut reader: R,
    abort: &AtomicBool,
    mut on_update: F,
) where
    R: Read,
    F: FnMut(FfmpegProgressUpdate),
{
    const MAX_PROGRESS_LINE_BYTES: usize = 512;
    let mut chunk = [0_u8; 4_096];
    let mut line_buf: Vec<u8> = Vec::with_capacity(128);
    let mut line_overflow = false;
    let mut state = FfmpegProgressUpdate::default();

    let flush_line = |line_buf: &mut Vec<u8>,
                      line_overflow: &mut bool,
                      state: &mut FfmpegProgressUpdate,
                      on_update: &mut F| {
        if !*line_overflow && !line_buf.is_empty() {
            let line = String::from_utf8_lossy(line_buf);
            if parse_ffmpeg_progress_line(&line, state) {
                on_update(*state);
                *state = FfmpegProgressUpdate::default();
            }
        }
        line_buf.clear();
        *line_overflow = false;
    };

    loop {
        if abort.load(Ordering::Acquire) {
            break;
        }
        match reader.read(&mut chunk) {
            Ok(0) => {
                flush_line(
                    &mut line_buf,
                    &mut line_overflow,
                    &mut state,
                    &mut on_update,
                );
                break;
            }
            Ok(n) => {
                for &b in &chunk[..n] {
                    if b == b'\n' {
                        flush_line(
                            &mut line_buf,
                            &mut line_overflow,
                            &mut state,
                            &mut on_update,
                        );
                    } else if !line_overflow {
                        if line_buf.len() < MAX_PROGRESS_LINE_BYTES {
                            line_buf.push(b);
                        } else {
                            line_overflow = true;
                        }
                    }
                }
            }
            Err(err)
                if matches!(
                    err.kind(),
                    ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut
                ) =>
            {
                if abort.load(Ordering::Acquire) {
                    break;
                }
            }
            Err(_) => break,
        }
    }
}

/// Probes whether `ffmpeg` is available and returns its version banner line, enforcing
/// bounded stdout/stderr buffering and a hard timeout so a stalled executable can never hang.
#[cfg(not(target_arch = "wasm32"))]
pub fn probe_ffmpeg(binary: Option<&Path>) -> Result<String, ExportError> {
    probe_ffmpeg_with_timeout(binary, PROBE_TIMEOUT)
}

/// Reports that the FFmpeg executable cannot run in the browser.
#[cfg(target_arch = "wasm32")]
pub fn probe_ffmpeg(_binary: Option<&Path>) -> Result<String, ExportError> {
    Err(crate::browser_ffmpeg_unavailable())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn probe_ffmpeg_with_timeout(
    binary: Option<&Path>,
    timeout: Duration,
) -> Result<String, ExportError> {
    let stdout = run_captured(&resolve_ffmpeg_binary(binary), &["-version"], timeout)?;
    let first_line = stdout
        .lines()
        .next()
        .unwrap_or("ffmpeg (unknown version)")
        .trim()
        .to_string();
    Ok(first_line)
}

/// Standard NTSC rational frame rates (`N * 1000 / 1001`).
const NTSC_RATIONAL_FPS: &[(f64, &str)] = &[
    (24_000.0 / 1001.0, "24000/1001"),
    (30_000.0 / 1001.0, "30000/1001"),
    (60_000.0 / 1001.0, "60000/1001"),
    (120_000.0 / 1001.0, "120000/1001"),
];

/// Formats an FPS value cleanly for FFmpeg's `-r` flag, preserving exact NTSC rational
/// rates (`23.976` -> `24000/1001`, `29.97` -> `30000/1001`, `59.94` -> `60000/1001`,
/// `119.88` -> `120000/1001`) so CFR exports never accumulate A/V drift.
#[must_use]
pub fn format_fps(fps: f64) -> String {
    for &(target, rational) in NTSC_RATIONAL_FPS {
        if (fps - target).abs() < 5e-4 {
            return rational.to_owned();
        }
    }
    let rounded = fps.round();
    if (fps - rounded).abs() < 1e-6 {
        format!("{}", rounded as u64)
    } else {
        let s = format!("{fps:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Builds FFmpeg arguments for audio-only AAC `.m4a` export from a pre-staged stereo WAV file.
pub(crate) fn build_ffmpeg_m4a_args(
    settings: &ExportSettings,
    temp_audio_wav: &Path,
    output_path: &Path,
) -> Result<Vec<OsString>, ExportError> {
    settings.validate()?;
    let aac_rate = match settings.sample_rate {
        7_350 | 8_000 | 11_025 | 12_000 | 16_000 | 22_050 | 24_000 | 32_000 | 44_100 | 48_000
        | 64_000 | 88_200 | 96_000 => settings.sample_rate,
        _ => 48_000,
    };
    Ok(vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostats".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-i".into(),
        temp_audio_wav.as_os_str().to_os_string(),
        "-vn".into(),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        format!("{}k", settings.audio_bitrate_kbps).into(),
        "-ar".into(),
        aac_rate.to_string().into(),
        "-ac".into(),
        "2".into(),
        "-movflags".into(),
        "+faststart".into(),
        "-f".into(),
        "mp4".into(),
        output_path.as_os_str().to_os_string(),
    ])
}

/// Builds deterministic FFmpeg CLI arguments for `settings` and an optional pre-staged WAV input
/// using default [`ExportEncodeOptions`].
///
/// Uses padded even dimensions for 4:2:0 codecs matching [`ExportSettings::padded_dimensions`].
pub fn build_ffmpeg_args(
    settings: &ExportSettings,
    temp_audio_wav: Option<&Path>,
) -> Result<Vec<String>, ExportError> {
    build_ffmpeg_args_with_hw(
        settings,
        temp_audio_wav,
        &ExportEncodeOptions::default(),
        &AvailableHwEncoders::default(),
    )
}

/// Builds deterministic FFmpeg CLI arguments for `settings` and `options`, falling back to
/// software encoders when no hardware capability table is provided.
pub fn build_ffmpeg_args_with_options(
    settings: &ExportSettings,
    temp_audio_wav: Option<&Path>,
    options: &ExportEncodeOptions,
) -> Result<Vec<String>, ExportError> {
    build_ffmpeg_args_with_hw(
        settings,
        temp_audio_wav,
        options,
        &AvailableHwEncoders::default(),
    )
}

/// Builds deterministic FFmpeg CLI arguments for `settings`, `options`, and a probed
/// [`AvailableHwEncoders`] table.
pub fn build_ffmpeg_args_with_hw(
    settings: &ExportSettings,
    temp_audio_wav: Option<&Path>,
    options: &ExportEncodeOptions,
    available_hw: &AvailableHwEncoders,
) -> Result<Vec<String>, ExportError> {
    let encoder = resolve_video_encoder(
        settings.video_codec,
        settings.transparent_alpha,
        options.hardware_acceleration,
        available_hw,
    );
    build_ffmpeg_os_args(
        settings,
        temp_audio_wav,
        &settings.output_path,
        options,
        encoder,
        FrameFormat::Rgba8,
    )
    .map(|args| {
        args.into_iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    })
}

/// Builds deterministic FFmpeg CLI arguments as raw [`OsString`] values targeting an explicit
/// `output_path` (preserving non-UTF-8 Unix paths losslessly), for raw `input` frames on stdin.
pub(crate) fn build_ffmpeg_os_args(
    settings: &ExportSettings,
    temp_audio_wav: Option<&Path>,
    output_path: &Path,
    options: &ExportEncodeOptions,
    encoder: ResolvedVideoEncoder,
    input: FrameFormat,
) -> Result<Vec<OsString>, ExportError> {
    settings.validate()?;
    if matches!(
        settings.container,
        ExportContainer::PngSequence | ExportContainer::Wav
    ) {
        return Err(ExportError::InvalidSettings(format!(
            "{:?} export does not use FFmpeg",
            settings.container
        )));
    }
    if matches!(settings.container, ExportContainer::M4a) {
        let audio_path = temp_audio_wav.ok_or_else(|| {
            ExportError::InvalidSettings("M4A export requires a staged WAV audio input".to_string())
        })?;
        return build_ffmpeg_m4a_args(settings, audio_path, output_path);
    }

    let (enc_w, enc_h) = settings.padded_dimensions();
    let fps_str = format_fps(settings.fps);
    let is_gif = matches!(settings.container, ExportContainer::Gif);
    let has_audio = !is_gif && temp_audio_wav.is_some() && settings.audio_codec != AudioCodec::None;
    let mut args: Vec<OsString> = vec![
        "-y".into(),
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostats".into(),
        "-progress".into(),
        "pipe:1".into(),
    ];

    if !is_gif && encoder.is_vaapi() {
        args.extend(["-vaapi_device".into(), VAAPI_DEVICE.into()]);
    }

    args.extend([
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        match input {
            FrameFormat::Rgba8 => "rgba".into(),
            FrameFormat::Yuv420 => "yuv420p".into(),
        },
        "-s".into(),
        format!("{enc_w}x{enc_h}").into(),
        "-r".into(),
        fps_str.into(),
        "-i".into(),
        "pipe:0".into(),
    ]);

    if let Some(audio_path) = temp_audio_wav
        && has_audio
    {
        args.push("-i".into());
        args.push(audio_path.as_os_str().to_os_string());
    }

    if is_gif {
        let reserve = if settings.transparent_alpha {
            "on"
        } else {
            "off"
        };
        // One palette for the whole animation makes the smallest file, but FFmpeg has to hold every
        // frame in memory to compute it. Long or large animations get a palette per frame.
        let raw_bytes = u64::from(enc_w) * u64::from(enc_h) * 4 * u64::from(settings.total_frames());
        let (stats, reuse) = if raw_bytes <= GIF_GLOBAL_PALETTE_MAX_BYTES {
            ("", "")
        } else {
            (":stats_mode=single", "=new=1")
        };
        let vf = format!(
            "split[s0][s1];[s0]palettegen=reserve_transparent={reserve}{stats}[p];[s1][p]paletteuse{reuse}"
        );
        args.extend([
            "-vf".into(),
            vf.into(),
            "-fps_mode".into(),
            "cfr".into(),
            "-an".into(),
            "-loop".into(),
            "0".into(),
            "-f".into(),
            "gif".into(),
            output_path.as_os_str().to_os_string(),
        ]);
        return Ok(args);
    }

    let target_pix_fmt = output_pix_fmt(encoder, settings.transparent_alpha);
    args.extend([
        "-vf".into(),
        color_filter(encoder, input, settings.transparent_alpha).into(),
        "-fps_mode".into(),
        "cfr".into(),
    ]);
    push_encoder_args(&mut args, encoder, settings, options);

    if options.datamosh_mode == DatamoshMode::AtClipCuts
        && let Some(kf_times) = format_forced_keyframes_arg(&options.cut_times_ms)
    {
        args.extend(["-force_key_frames".into(), kf_times.into()]);
    }

    if !encoder.is_vaapi() {
        args.extend(["-pix_fmt".into(), target_pix_fmt.into()]);
    }
    args.extend([
        "-color_range".into(),
        "tv".into(),
        "-colorspace".into(),
        "bt709".into(),
        "-color_primaries".into(),
        "bt709".into(),
        "-color_trc".into(),
        "iec61966-2-1".into(),
    ]);

    if has_audio {
        match settings.audio_codec {
            AudioCodec::Aac => {
                let aac_rate = match settings.sample_rate {
                    7_350 | 8_000 | 11_025 | 12_000 | 16_000 | 22_050 | 24_000 | 32_000
                    | 44_100 | 48_000 | 64_000 | 88_200 | 96_000 => settings.sample_rate,
                    _ => 48_000,
                };
                args.extend([
                    "-c:a".into(),
                    "aac".into(),
                    "-b:a".into(),
                    format!("{}k", settings.audio_bitrate_kbps).into(),
                    "-ar".into(),
                    aac_rate.to_string().into(),
                    "-ac".into(),
                    "2".into(),
                ]);
            }
            AudioCodec::Opus => {
                let opus_rate = match settings.sample_rate {
                    8_000 | 12_000 | 16_000 | 24_000 | 48_000 => settings.sample_rate,
                    _ => 48_000,
                };
                let opus_bitrate = settings.audio_bitrate_kbps.clamp(6, 510);
                args.extend([
                    "-c:a".into(),
                    "libopus".into(),
                    "-b:a".into(),
                    format!("{opus_bitrate}k").into(),
                    "-ar".into(),
                    opus_rate.to_string().into(),
                    "-ac".into(),
                    "2".into(),
                ]);
            }
            AudioCodec::Pcm => {
                args.extend([
                    "-c:a".into(),
                    "pcm_s16le".into(),
                    "-ar".into(),
                    settings.sample_rate.to_string().into(),
                    "-ac".into(),
                    "2".into(),
                ]);
            }
            AudioCodec::None => {
                args.push("-an".into());
            }
        }
    } else {
        args.push("-an".into());
    }

    match settings.container {
        ExportContainer::Mp4 => {
            args.extend([
                "-movflags".into(),
                "+faststart".into(),
                "-f".into(),
                "mp4".into(),
            ]);
        }
        ExportContainer::Webm => {
            args.extend(["-f".into(), "webm".into()]);
        }
        ExportContainer::Mkv => {
            args.extend(["-f".into(), "matroska".into()]);
        }
        ExportContainer::PngSequence
        | ExportContainer::Gif
        | ExportContainer::Wav
        | ExportContainer::M4a => {}
    }

    args.push(output_path.as_os_str().to_os_string());
    Ok(args)
}

const fn output_pix_fmt(encoder: ResolvedVideoEncoder, transparent: bool) -> &'static str {
    match encoder {
        ResolvedVideoEncoder::LibvpxVp9 | ResolvedVideoEncoder::Libvpx if transparent => "yuva420p",
        ResolvedVideoEncoder::H264Vaapi
        | ResolvedVideoEncoder::HevcVaapi
        | ResolvedVideoEncoder::H264Qsv
        | ResolvedVideoEncoder::HevcQsv => "nv12",
        _ => "yuv420p",
    }
}

/// Filter chain that delivers BT.709 limited-range frames with sRGB transfer to the encoder.
/// RGBA input is converted here; YUV input was already converted on the GPU and only needs tags.
fn color_filter(encoder: ResolvedVideoEncoder, input: FrameFormat, transparent: bool) -> String {
    const TAGS: &str =
        "setparams=color_primaries=bt709:color_trc=iec61966-2-1:colorspace=bt709:range=tv";
    let pix_fmt = output_pix_fmt(encoder, transparent);
    let upload = if encoder.is_vaapi() { ",hwupload" } else { "" };
    match input {
        FrameFormat::Rgba8 => format!(
            "scale=in_range=full:out_color_matrix=bt709:out_range=tv,format={pix_fmt},{TAGS}{upload}"
        ),
        FrameFormat::Yuv420 => format!("{TAGS},format={pix_fmt}{upload}"),
    }
}

/// Appends `-c:v` with the rate control, speed and keyframe options of `encoder`.
fn push_encoder_args(
    args: &mut Vec<OsString>,
    encoder: ResolvedVideoEncoder,
    settings: &ExportSettings,
    options: &ExportEncodeOptions,
) {
    use ResolvedVideoEncoder as E;

    let mut push = |pairs: &[(&str, &str)]| {
        for (flag, value) in pairs {
            args.extend([flag.into(), value.into()]);
        }
    };
    let speed = |fast, balanced, slow| match options.speed_preset {
        EncoderSpeedPreset::Fast => fast,
        EncoderSpeedPreset::Balanced => balanced,
        EncoderSpeedPreset::Slow => slow,
    };
    // `None` selects the constant-quality branch of each encoder.
    let (crf, bitrate) = match settings.quality {
        QualityMode::Crf(crf) => (crf, None),
        QualityMode::BitrateKbps(kbps) => (0, Some(format!("{kbps}k"))),
    };
    let bitrate = bitrate.as_deref();
    let quality = crf.min(51).to_string();

    push(&[("-c:v", encoder.ffmpeg_name())]);
    match encoder {
        E::Libx264 => push(&[("-preset", speed("veryfast", "medium", "slow"))]),
        E::Libx265 => push(&[
            ("-preset", speed("fast", "medium", "slow")),
            ("-x265-params", "log-level=error"),
        ]),
        E::LibvpxVp9 => push(&[
            ("-deadline", "good"),
            ("-cpu-used", speed("4", "2", "1")),
            ("-row-mt", "1"),
        ]),
        E::Libvpx => push(&[("-deadline", "good"), ("-cpu-used", speed("4", "2", "1"))]),
        E::Libsvtav1 => push(&[("-preset", speed("8", "6", "4"))]),
        E::H264Nvenc | E::HevcNvenc => push(&[("-preset", speed("p2", "p4", "p6"))]),
        E::H264Qsv | E::HevcQsv => push(&[("-preset", speed("veryfast", "medium", "slower"))]),
        E::H264Amf | E::HevcAmf => push(&[("-quality", speed("speed", "balanced", "quality"))]),
        E::H264VideoToolbox | E::HevcVideoToolbox | E::H264Vaapi | E::HevcVaapi => {}
    }
    match (encoder, bitrate) {
        (_, Some(bitrate)) => push(&[("-b:v", bitrate)]),
        (E::Libx264 | E::Libx265, None) => push(&[("-crf", &quality)]),
        (E::Libsvtav1, None) => push(&[("-crf", &crf.min(63).to_string())]),
        (E::LibvpxVp9, None) => push(&[("-crf", &crf.min(63).to_string()), ("-b:v", "0")]),
        (E::Libvpx, None) => {
            push(&[("-crf", &crf.clamp(4, 63).to_string()), ("-b:v", "10000k")]);
        }
        (E::H264VideoToolbox | E::HevcVideoToolbox, None) => {
            let q = (f64::from(51 - crf.min(51)) / 51.0 * 99.0 + 1.0).round();
            push(&[("-q:v", &q.to_string())]);
        }
        (E::H264Nvenc | E::HevcNvenc, None) => {
            push(&[("-rc", "vbr"), ("-cq", &quality), ("-b:v", "0")]);
        }
        (E::H264Qsv | E::HevcQsv, None) => {
            push(&[("-global_quality", &crf.clamp(1, 51).to_string())]);
        }
        (E::H264Amf | E::HevcAmf, None) => {
            push(&[("-rc", "cqp"), ("-qp_i", &quality), ("-qp_p", &quality)]);
        }
        (E::H264Vaapi | E::HevcVaapi, None) => push(&[("-rc_mode", "CQP"), ("-qp", &quality)]),
    }
    if encoder.is_hevc() {
        // Without this tag, QuickTime and Safari refuse HEVC in MP4.
        push(&[("-tag:v", "hvc1")]);
    }
    let gop = (settings.fps * 2.0).round().max(1.0);
    push(&[("-g", &gop.to_string())]);
}

/// Bounded FIFO ring buffer storing the tail of FFmpeg `stderr` without unbounded memory growth.
#[derive(Debug, Clone)]
pub struct BoundedStderrBuffer {
    max_bytes: usize,
    buf: VecDeque<u8>,
    truncated: bool,
}

impl BoundedStderrBuffer {
    /// Creates an empty ring buffer capped at `max_bytes`.
    #[must_use]
    pub fn new(max_bytes: usize) -> Self {
        Self {
            max_bytes,
            buf: VecDeque::with_capacity(max_bytes.min(4_096)),
            truncated: false,
        }
    }

    /// Appends bytes, evicting the oldest bytes if the cap would be exceeded.
    pub fn push_bytes(&mut self, data: &[u8]) {
        if self.max_bytes == 0 {
            if !data.is_empty() {
                self.truncated = true;
            }
            return;
        }
        if data.len() >= self.max_bytes {
            self.buf.clear();
            self.buf.extend(&data[data.len() - self.max_bytes..]);
            self.truncated = true;
            return;
        }
        let excess = (self.buf.len() + data.len()).saturating_sub(self.max_bytes);
        if excess > 0 {
            self.buf.drain(..excess);
            self.truncated = true;
        }
        self.buf.extend(data);
    }

    /// Drains an entire [`Read`] stream into this bounded buffer.
    pub fn drain_reader<R: Read>(&mut self, mut reader: R) {
        let mut chunk = [0_u8; 4_096];
        loop {
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => self.push_bytes(&chunk[..n]),
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }

    /// Drains a [`Read`] stream into this bounded buffer, stopping cleanly when `abort` is set
    /// and a bounded read timeout (`WouldBlock`/`TimedOut`) or OS I/O cancellation occurs.
    pub fn drain_reader_interruptible<R: Read>(&mut self, mut reader: R, abort: &AtomicBool) {
        let mut chunk = [0_u8; 4_096];
        loop {
            if abort.load(Ordering::Acquire) {
                break;
            }
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => self.push_bytes(&chunk[..n]),
                Err(err)
                    if matches!(
                        err.kind(),
                        ErrorKind::Interrupted | ErrorKind::WouldBlock | ErrorKind::TimedOut
                    ) =>
                {
                    if abort.load(Ordering::Acquire) {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
    }

    /// Converts captured bytes to a lossy UTF-8 string (prefixing a truncation marker if needed).
    #[must_use]
    pub fn into_string_lossy(self) -> String {
        let bytes: Vec<u8> = self.buf.into_iter().collect();
        let text = String::from_utf8_lossy(&bytes).trim().to_string();
        if self.truncated {
            format!("...[truncated stderr]...\n{text}")
        } else {
            text
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn base_settings() -> ExportSettings {
        ExportSettings {
            width: 1920,
            height: 1080,
            fps: 30.0,
            start_frame: 0,
            end_frame: 60,
            container: ExportContainer::Mp4,
            video_codec: VideoCodec::H264,
            audio_codec: AudioCodec::Aac,
            quality: QualityMode::Crf(18),
            audio_bitrate_kbps: 192,
            sample_rate: 48_000,
            transparent_alpha: false,
            output_path: PathBuf::from("/tmp/out.mp4"),
            ffmpeg_binary: None,
        }
    }

    fn has_pair(args: &[String], flag: &str, value: &str) -> bool {
        args.windows(2).any(|w| w[0] == flag && w[1] == value)
    }

    #[test]
    fn cli_args_mp4_h264_with_aac_and_faststart() {
        let settings = base_settings();
        let audio = PathBuf::from("/tmp/audio.wav");
        let args = build_ffmpeg_args(&settings, Some(&audio)).expect("valid MP4 args");

        assert!(has_pair(&args, "-f", "rawvideo"));
        assert!(has_pair(&args, "-pix_fmt", "rgba"));
        assert!(has_pair(&args, "-s", "1920x1080"));
        assert!(has_pair(&args, "-r", "30"));
        assert!(has_pair(&args, "-i", "pipe:0"));
        assert!(has_pair(&args, "-i", "/tmp/audio.wav"));
        assert!(has_pair(&args, "-c:v", "libx264"));
        assert!(has_pair(&args, "-crf", "18"));
        assert!(has_pair(&args, "-g", "60"));
        assert!(has_pair(&args, "-pix_fmt", "yuv420p"));
        assert!(has_pair(&args, "-colorspace", "bt709"));
        assert!(has_pair(&args, "-c:a", "aac"));
        assert!(has_pair(&args, "-b:a", "192k"));
        assert!(has_pair(&args, "-movflags", "+faststart"));
        assert!(has_pair(&args, "-fps_mode", "cfr"));
        assert!(has_pair(&args, "-color_range", "tv"));
        assert!(has_pair(&args, "-color_primaries", "bt709"));
        assert!(has_pair(&args, "-color_trc", "iec61966-2-1"));
        assert!(args.windows(2).any(|w| {
            w[0] == "-vf"
                && w[1].contains("scale=in_range=full:out_color_matrix=bt709:out_range=tv")
                && w[1].contains("format=yuv420p")
                && w[1].contains("color_trc=iec61966-2-1")
        }));
        assert_eq!(args.last().map(String::as_str), Some("/tmp/out.mp4"));
    }

    #[test]
    fn format_fps_preserves_ntsc_rationals_and_exact_integers() {
        assert_eq!(format_fps(23.976), "24000/1001");
        assert_eq!(format_fps(24_000.0 / 1001.0), "24000/1001");
        assert_eq!(format_fps(29.97), "30000/1001");
        assert_eq!(format_fps(30_000.0 / 1001.0), "30000/1001");
        assert_eq!(format_fps(59.94), "60000/1001");
        assert_eq!(format_fps(60_000.0 / 1001.0), "60000/1001");
        assert_eq!(format_fps(119.88), "120000/1001");
        assert_eq!(format_fps(30.0), "30");
        assert_eq!(format_fps(60.0), "60");
        assert_eq!(format_fps(12.5), "12.5");
    }

    #[test]
    fn all_video_codecs_emit_bt709_conversion_srgb_transfer_and_cfr() {
        let codecs = [
            (ExportContainer::Mp4, VideoCodec::H264, false, "yuv420p"),
            (ExportContainer::Mp4, VideoCodec::H265, false, "yuv420p"),
            (ExportContainer::Webm, VideoCodec::Vp9, false, "yuv420p"),
            (ExportContainer::Webm, VideoCodec::Vp9, true, "yuva420p"),
            (ExportContainer::Webm, VideoCodec::Vp8, false, "yuv420p"),
            (ExportContainer::Mkv, VideoCodec::Av1, false, "yuv420p"),
        ];
        for (container, codec, transparent, expected_pix_fmt) in codecs {
            let mut s = base_settings();
            s.fps = 29.97;
            s.container = container;
            s.video_codec = codec;
            s.audio_codec = AudioCodec::None;
            s.transparent_alpha = transparent;
            let args = build_ffmpeg_args(&s, None).expect("valid args");
            assert!(has_pair(&args, "-r", "30000/1001"), "codec={codec:?}");
            assert!(has_pair(&args, "-fps_mode", "cfr"), "codec={codec:?}");
            assert!(
                has_pair(&args, "-pix_fmt", expected_pix_fmt),
                "codec={codec:?}"
            );
            assert!(has_pair(&args, "-color_range", "tv"), "codec={codec:?}");
            assert!(has_pair(&args, "-colorspace", "bt709"), "codec={codec:?}");
            assert!(
                has_pair(&args, "-color_primaries", "bt709"),
                "codec={codec:?}"
            );
            assert!(
                has_pair(&args, "-color_trc", "iec61966-2-1"),
                "codec={codec:?}"
            );
            assert!(
                args.windows(2).any(|w| {
                    w[0] == "-vf"
                        && w[1].contains("scale=in_range=full:out_color_matrix=bt709:out_range=tv")
                        && w[1].contains(&format!("format={expected_pix_fmt}"))
                }),
                "missing BT.709 scale filter for {codec:?}: {args:?}"
            );
        }
    }

    #[test]
    fn gif_and_m4a_args_are_valid() {
        let mut gif = base_settings();
        gif.container = ExportContainer::Gif;
        gif.transparent_alpha = true;
        gif.output_path = PathBuf::from("/tmp/out.gif");
        let gif_args = build_ffmpeg_args(&gif, None).expect("valid GIF args");
        assert!(has_pair(&gif_args, "-f", "gif"));
        assert!(has_pair(&gif_args, "-fps_mode", "cfr"));
        assert!(
            gif_args
                .iter()
                .any(|a| a.contains("palettegen=reserve_transparent=on"))
        );

        let mut m4a = base_settings();
        m4a.container = ExportContainer::M4a;
        m4a.output_path = PathBuf::from("/tmp/out.m4a");
        let audio = PathBuf::from("/tmp/audio.wav");
        let m4a_args = build_ffmpeg_args(&m4a, Some(&audio)).expect("valid M4A args");
        assert!(has_pair(&m4a_args, "-c:a", "aac"));
        assert!(m4a_args.iter().any(|a| a == "-vn"));
    }

    #[test]
    fn cli_args_webm_vp9_with_transparent_alpha_and_opus() {
        let mut settings = base_settings();
        settings.container = ExportContainer::Webm;
        settings.video_codec = VideoCodec::Vp9;
        settings.audio_codec = AudioCodec::Opus;
        settings.quality = QualityMode::Crf(24);
        settings.transparent_alpha = true;
        settings.output_path = PathBuf::from("/tmp/out.webm");

        let audio = PathBuf::from("/tmp/audio.wav");
        let args = build_ffmpeg_args(&settings, Some(&audio)).expect("valid WebM args");

        assert!(has_pair(&args, "-c:v", "libvpx-vp9"));
        assert!(has_pair(&args, "-crf", "24"));
        assert!(has_pair(&args, "-b:v", "0"));
        assert!(has_pair(&args, "-row-mt", "1"));
        assert!(has_pair(&args, "-pix_fmt", "yuva420p"));
        assert!(has_pair(&args, "-c:a", "libopus"));
        assert!(!args.iter().any(|a| a == "-movflags"));
    }

    #[test]
    fn cli_args_mkv_av1_with_pcm_and_odd_h264_padding() {
        let mut settings = base_settings();
        settings.container = ExportContainer::Mkv;
        settings.video_codec = VideoCodec::Av1;
        settings.audio_codec = AudioCodec::Pcm;
        settings.quality = QualityMode::Crf(26);
        settings.output_path = PathBuf::from("/tmp/out.mkv");

        let audio = PathBuf::from("/tmp/audio.wav");
        let args = build_ffmpeg_args(&settings, Some(&audio)).expect("valid MKV AV1 args");
        assert!(has_pair(&args, "-c:v", "libsvtav1"));
        assert!(has_pair(&args, "-preset", "6"));
        assert!(has_pair(&args, "-crf", "26"));
        assert!(has_pair(&args, "-c:a", "pcm_s16le"));

        // Odd-dimension H.264 uses padded even dimensions without scaling
        let mut odd = base_settings();
        odd.width = 853;
        odd.height = 481;
        let odd_args = build_ffmpeg_args(&odd, None).expect("valid odd H264 args");
        assert!(has_pair(&odd_args, "-s", "854x482"));
        assert!(odd_args.iter().any(|a| a == "-an"));
    }

    #[test]
    fn bounded_stderr_ring_buffer_caps_memory() {
        let mut ring = BoundedStderrBuffer::new(16);
        ring.push_bytes(b"0123456789");
        ring.push_bytes(b"abcdefghij");
        let out = ring.into_string_lossy();
        assert!(out.contains("truncated"));
        assert!(out.ends_with("456789abcdefghij"));
    }

    #[test]
    fn encoder_args_clamp_vp8_crf_aac_rate_and_opus_bitrate() {
        let audio = PathBuf::from("/tmp/audio.wav");

        let mut vp8 = base_settings();
        vp8.container = ExportContainer::Webm;
        vp8.video_codec = VideoCodec::Vp8;
        vp8.audio_codec = AudioCodec::Opus;
        vp8.quality = QualityMode::Crf(0);
        vp8.audio_bitrate_kbps = 1000;
        let vp8_args = build_ffmpeg_args(&vp8, Some(&audio)).expect("valid VP8/Opus args");
        assert!(has_pair(&vp8_args, "-crf", "4"));
        assert!(has_pair(&vp8_args, "-b:a", "510k"));

        vp8.audio_bitrate_kbps = 2;
        let vp8_low = build_ffmpeg_args(&vp8, Some(&audio)).expect("valid low Opus bitrate args");
        assert!(has_pair(&vp8_low, "-b:a", "6k"));

        let mut aac = base_settings();
        aac.sample_rate = 192_000;
        let aac_args = build_ffmpeg_args(&aac, Some(&audio)).expect("valid AAC fallback rate args");
        assert!(has_pair(&aac_args, "-ar", "48000"));
    }

    #[test]
    fn hw_encoder_probe_parser_and_args_with_software_fallback() {
        let sample_encoders = "\
Encoders:
 V..... = Video
 ------
 V..... libx264              libx264 H.264 / AVC
 V..... h264_videotoolbox    VideoToolbox H.264 Encoder (codec h264)
 V..... hevc_videotoolbox    VideoToolbox H.265 Encoder (codec hevc)
 V....D h264_nvenc           NVIDIA NVENC H.264 encoder (codec h264)
 V....D hevc_nvenc           NVIDIA NVENC H.265 encoder (codec hevc)
 V..... h264_vaapi           H.264/AVC (VAAPI) (codec h264)
 V....D h264_amf             AMD AMF H.264 Encoder (codec h264)
 V..... hevc_qsv             HEVC (Intel Quick Sync Video acceleration) (codec hevc)
 A..... aac                  AAC (Advanced Audio Coding)
";
        let all_hw = parse_ffmpeg_encoders_output(sample_encoders);
        assert!(all_hw.contains(ResolvedVideoEncoder::H264VideoToolbox));
        assert!(all_hw.contains(ResolvedVideoEncoder::HevcVideoToolbox));
        assert!(all_hw.contains(ResolvedVideoEncoder::H264Nvenc));
        assert!(all_hw.contains(ResolvedVideoEncoder::HevcNvenc));
        assert!(all_hw.contains(ResolvedVideoEncoder::H264Vaapi));

        let none_hw = AvailableHwEncoders::default();
        let h264 = base_settings();
        let mut h265 = base_settings();
        h265.video_codec = VideoCodec::H265;

        // Auto prefers VideoToolbox when present, NVENC next, VAAPI next, and falls back to software.
        let opts_auto =
            ExportEncodeOptions::default().with_hardware_acceleration(HardwareAcceleration::Auto);
        let vt_h264 =
            build_ffmpeg_args_with_hw(&h264, None, &opts_auto, &all_hw).expect("vt h264 args");
        assert!(has_pair(&vt_h264, "-c:v", "h264_videotoolbox"));
        assert!(vt_h264.windows(2).any(|w| w[0] == "-q:v"));

        let vt_h265 =
            build_ffmpeg_args_with_hw(&h265, None, &opts_auto, &all_hw).expect("vt h265 args");
        assert!(has_pair(&vt_h265, "-c:v", "hevc_videotoolbox"));
        assert!(has_pair(&vt_h265, "-tag:v", "hvc1"));

        let opts_nvenc = ExportEncodeOptions::default()
            .with_hardware_acceleration(HardwareAcceleration::Nvenc)
            .with_speed_preset(EncoderSpeedPreset::Fast);
        let nv_h264 =
            build_ffmpeg_args_with_hw(&h264, None, &opts_nvenc, &all_hw).expect("nvenc h264 args");
        assert!(has_pair(&nv_h264, "-c:v", "h264_nvenc"));
        assert!(has_pair(&nv_h264, "-preset", "p2"));
        assert!(has_pair(&nv_h264, "-rc", "vbr"));
        assert!(has_pair(&nv_h264, "-cq", "18"));

        let nv_h265 =
            build_ffmpeg_args_with_hw(&h265, None, &opts_nvenc, &all_hw).expect("nvenc h265 args");
        assert!(has_pair(&nv_h265, "-c:v", "hevc_nvenc"));
        assert!(has_pair(&nv_h265, "-tag:v", "hvc1"));

        let opts_vaapi =
            ExportEncodeOptions::default().with_hardware_acceleration(HardwareAcceleration::Vaapi);
        let vaapi_h264 =
            build_ffmpeg_args_with_hw(&h264, None, &opts_vaapi, &all_hw).expect("vaapi h264 args");
        assert!(has_pair(
            &vaapi_h264,
            "-vaapi_device",
            "/dev/dri/renderD128"
        ));
        assert!(has_pair(&vaapi_h264, "-c:v", "h264_vaapi"));
        assert!(has_pair(&vaapi_h264, "-rc_mode", "CQP"));
        assert!(has_pair(&vaapi_h264, "-qp", "18"));
        assert!(
            vaapi_h264.windows(2).any(|w| w[0] == "-vf"
                && w[1].contains("format=nv12")
                && w[1].ends_with(",hwupload"))
        );
        assert!(!has_pair(&vaapi_h264, "-pix_fmt", "yuv420p"));

        let amf = ExportEncodeOptions::default()
            .with_hardware_acceleration(HardwareAcceleration::Amf);
        let amf_h264 = build_ffmpeg_args_with_hw(&h264, None, &amf, &all_hw).expect("amf args");
        assert!(has_pair(&amf_h264, "-c:v", "h264_amf"));
        assert!(has_pair(&amf_h264, "-qp_i", "18"));
        let qsv = ExportEncodeOptions::default()
            .with_hardware_acceleration(HardwareAcceleration::Qsv);
        let qsv_h265 = build_ffmpeg_args_with_hw(&h265, None, &qsv, &all_hw).expect("qsv args");
        assert!(has_pair(&qsv_h265, "-c:v", "hevc_qsv"));
        assert!(has_pair(&qsv_h265, "-pix_fmt", "nv12"));
        // The backend exists, but not for this codec.
        assert!(all_hw.supports(HardwareAcceleration::Qsv));
        let qsv_h264 = build_ffmpeg_args_with_hw(&h264, None, &qsv, &all_hw).expect("qsv args");
        assert!(has_pair(&qsv_h264, "-c:v", "libx264"));

        // Graceful software fallback when hardware encoders are unavailable.
        let fallback_h264 =
            build_ffmpeg_args_with_hw(&h264, None, &opts_auto, &none_hw).expect("sw h264 fallback");
        assert!(has_pair(&fallback_h264, "-c:v", "libx264"));
        let fallback_h265 =
            build_ffmpeg_args_with_hw(&h265, None, &opts_auto, &none_hw).expect("sw h265 fallback");
        assert!(has_pair(&fallback_h265, "-c:v", "libx265"));
    }

    #[test]
    fn encoder_speed_presets_emit_vp9_cpu_used_and_h264_h265_presets() {
        let mut vp9 = base_settings();
        vp9.container = ExportContainer::Webm;
        vp9.video_codec = VideoCodec::Vp9;
        vp9.audio_codec = AudioCodec::None;

        // Default Balanced preset uses `-deadline good -cpu-used 2` (avoiding slowest `-cpu-used 0`).
        let vp9_default = build_ffmpeg_args(&vp9, None).expect("default vp9");
        assert!(has_pair(&vp9_default, "-deadline", "good"));
        assert!(has_pair(&vp9_default, "-cpu-used", "2"));

        let vp9_fast = build_ffmpeg_args_with_options(
            &vp9,
            None,
            &ExportEncodeOptions::default().with_speed_preset(EncoderSpeedPreset::Fast),
        )
        .expect("fast vp9");
        assert!(has_pair(&vp9_fast, "-cpu-used", "4"));

        let h264_slow = build_ffmpeg_args_with_options(
            &base_settings(),
            None,
            &ExportEncodeOptions::default().with_speed_preset(EncoderSpeedPreset::Slow),
        )
        .expect("slow h264");
        assert!(has_pair(&h264_slow, "-preset", "slow"));

        let mut h265 = base_settings();
        h265.video_codec = VideoCodec::H265;
        let h265_fast = build_ffmpeg_args_with_options(
            &h265,
            None,
            &ExportEncodeOptions::default().with_speed_preset(EncoderSpeedPreset::Fast),
        )
        .expect("fast h265");
        assert!(has_pair(&h265_fast, "-preset", "fast"));
    }

    #[test]
    fn datamosh_at_clip_cuts_emits_force_key_frames() {
        let mut webm = base_settings();
        webm.container = ExportContainer::Webm;
        webm.video_codec = VideoCodec::Vp9;
        webm.audio_codec = AudioCodec::None;

        let cuts_opts = ExportEncodeOptions::default()
            .with_datamosh_cuts(DatamoshMode::AtClipCuts, vec![2500, 1000, 1000, 0]);
        let args = build_ffmpeg_args_with_options(&webm, None, &cuts_opts).expect("cut kf args");
        assert!(has_pair(&args, "-force_key_frames", "1.000,2.500"));

        let empty_cuts =
            ExportEncodeOptions::default().with_datamosh_cuts(DatamoshMode::AtClipCuts, Vec::new());
        let no_kf_args =
            build_ffmpeg_args_with_options(&webm, None, &empty_cuts).expect("empty cut args");
        assert!(!no_kf_args.iter().any(|a| a == "-force_key_frames"));

        let full_video =
            ExportEncodeOptions::default().with_datamosh_cuts(DatamoshMode::FullVideo, vec![1000]);
        let full_args =
            build_ffmpeg_args_with_options(&webm, None, &full_video).expect("full video args");
        assert!(!full_args.iter().any(|a| a == "-force_key_frames"));
    }

    #[test]
    fn ffmpeg_progress_flags_and_parser_handle_frames_time_and_end() {
        let video_args = build_ffmpeg_args(&base_settings(), None).expect("video args");
        assert!(video_args.iter().any(|a| a == "-nostats"));
        assert!(has_pair(&video_args, "-progress", "pipe:1"));

        let mut m4a = base_settings();
        m4a.container = ExportContainer::M4a;
        let audio = PathBuf::from("/tmp/audio.wav");
        let m4a_args = build_ffmpeg_args(&m4a, Some(&audio)).expect("m4a args");
        assert!(m4a_args.iter().any(|a| a == "-nostats"));
        assert!(has_pair(&m4a_args, "-progress", "pipe:1"));

        let mut state = FfmpegProgressUpdate::default();
        assert!(!parse_ffmpeg_progress_line("frame=12", &mut state));
        assert!(!parse_ffmpeg_progress_line(
            "out_time_us=400000",
            &mut state
        ));
        assert!(parse_ffmpeg_progress_line("progress=continue", &mut state));
        assert_eq!(state.frame, Some(12));
        assert_eq!(state.out_time_us, Some(400_000));
        assert!(!state.ended);
        assert_eq!(ffmpeg_progress_completed_frames(&state, 60, 30.0), 12);

        // Audio-only progress (no `frame=` line, only `out_time_us=`) + N/A resilience.
        let mut audio_state = FfmpegProgressUpdate::default();
        assert!(!parse_ffmpeg_progress_line(
            "out_time_us=N/A",
            &mut audio_state
        ));
        assert!(!parse_ffmpeg_progress_line(
            "out_time=00:00:01.500000",
            &mut audio_state
        ));
        assert!(parse_ffmpeg_progress_line(
            "progress=continue",
            &mut audio_state
        ));
        assert_eq!(audio_state.out_time_us, Some(1_500_000));
        assert_eq!(ffmpeg_progress_completed_frames(&audio_state, 60, 30.0), 45);

        let mut end_state = FfmpegProgressUpdate::default();
        assert!(parse_ffmpeg_progress_line("progress=end", &mut end_state));
        assert!(end_state.ended);
        assert_eq!(ffmpeg_progress_completed_frames(&end_state, 60, 30.0), 60);
    }
}

// ---------------------------------------------------------------------------
// Legacy process plumbing kept for `exporter.rs` until it migrates to `crate::process`.
// ---------------------------------------------------------------------------

/// Configures `cmd` so its spawned child leads its own process group on Unix, allowing
/// safe, complete process-tree termination on cancel or timeout.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn configure_process_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = cmd;
    }
}

/// Terminates every process in the Unix process group (or Windows process tree) rooted at `pid`.
///
/// SAFETY INVARIANT: This MUST ONLY be called while the parent still holds an open, unreaped
/// `Child` handle to `pid` (never after reaping), preventing PID/PGID-reuse kills on any OS.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn kill_process_tree_by_pid(pid: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}

/// Terminates the entire process tree rooted at `child` (wrapper + descendants) and reaps `child`.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn kill_process_tree_and_reap(child: &mut Child) {
    kill_process_tree_by_pid(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

/// Safe, handle-reuse-free I/O cancellation token for a worker thread's OS pipe/socket.
///
/// On Windows, Rust's `ChildStdin`/`ChildStdout`/`ChildStderr` use overlapped `WriteFileEx` /
/// `ReadFileEx`, which require `CancelIoEx(pipe_handle, NULL)` on the pipe handle rather than
/// `CancelSynchronousIo`. `live` is locked around both `CancelIoEx` and `GuardedPipe`'s drop
/// transition before closing the OS handle, making handle-reuse races impossible.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub(crate) struct PipeCancelToken {
    #[cfg(windows)]
    raw_handle: usize,
    #[cfg(windows)]
    live: Arc<std::sync::Mutex<bool>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl PipeCancelToken {
    #[cfg(not(windows))]
    pub(crate) fn noop() -> Self {
        Self {}
    }

    #[cfg(windows)]
    #[allow(unsafe_code)]
    pub(crate) fn cancel_io(&self) {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CancelIoEx(
                h_file: *mut core::ffi::c_void,
                lp_overlapped: *mut core::ffi::c_void,
            ) -> i32;
        }
        let guard = self
            .live
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if *guard {
            // SAFETY: While `*guard == true`, `GuardedPipe`'s `_live_guard` has not dropped yet,
            // so the underlying OS pipe handle is guaranteed open and cannot be closed or recycled
            // until `guard` is released. Passing `null_mut()` cancels all pending overlapped and
            // synchronous I/O on `h_file`.
            let _ = unsafe {
                CancelIoEx(
                    self.raw_handle as *mut core::ffi::c_void,
                    core::ptr::null_mut(),
                )
            };
        }
    }

    #[cfg(not(windows))]
    pub(crate) fn cancel_io(&self) {}
}

#[cfg(windows)]
struct PipeLiveGuard {
    live: Arc<std::sync::Mutex<bool>>,
}

#[cfg(windows)]
impl Drop for PipeLiveGuard {
    fn drop(&mut self) {
        let mut guard = self
            .live
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        *guard = false;
    }
}

/// Pipe wrapper that guarantees `_live_guard` clears the shared liveness flag BEFORE `inner`
/// drops and closes the underlying Windows OS handle (Rust drops struct fields in declaration order).
#[cfg(windows)]
pub(crate) struct GuardedPipe<P> {
    _live_guard: PipeLiveGuard,
    inner: P,
}

#[cfg(windows)]
impl<P: std::os::windows::io::AsRawHandle> GuardedPipe<P> {
    pub(crate) fn new(inner: P) -> (Self, PipeCancelToken) {
        let raw_handle = inner.as_raw_handle() as usize;
        let live = Arc::new(std::sync::Mutex::new(true));
        let token = PipeCancelToken {
            raw_handle,
            live: Arc::clone(&live),
        };
        (
            Self {
                _live_guard: PipeLiveGuard { live },
                inner,
            },
            token,
        )
    }
}

#[cfg(windows)]
impl<P: Read> Read for GuardedPipe<P> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buf)
    }
}

#[cfg(windows)]
impl<P: std::io::Write> std::io::Write for GuardedPipe<P> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Cooperatively aborts a worker thread and waits up to `timeout` for its completion channel,
/// retrying Windows `CancelIoEx` on the worker's pipe handle every 10 ms so the worker always
/// releases its descriptor/buffers and joins cleanly without signaling any reaped child PID.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn abort_and_join_worker<T, R>(
    abort: &AtomicBool,
    cancel_token: &PipeCancelToken,
    rx: &mpsc::Receiver<R>,
    handle: std::thread::JoinHandle<T>,
    timeout: Duration,
) -> Option<R> {
    abort.store(true, Ordering::Release);
    cancel_token.cancel_io();
    let deadline = Instant::now() + timeout;
    let mut received: Option<R> = None;
    let mut finished = false;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        match rx.recv_timeout(remaining.min(Duration::from_millis(10))) {
            Ok(val) => {
                received = Some(val);
                finished = true;
                break;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                finished = true;
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                cancel_token.cancel_io();
            }
        }
    }
    if finished {
        let _ = handle.join();
    }
    received
}

/// Compatibility wrapper for `exporter.rs`: resolves the encoder from `available_hw` and
/// builds raw FFmpeg arguments for RGBA8 frames on stdin, as before the pipeline rework.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn build_ffmpeg_os_args_with_output_and_options(
    settings: &ExportSettings,
    temp_audio_wav: Option<&Path>,
    output_path: &Path,
    options: &ExportEncodeOptions,
    available_hw: &AvailableHwEncoders,
) -> Result<Vec<OsString>, ExportError> {
    let encoder = resolve_video_encoder(
        settings.video_codec,
        settings.transparent_alpha,
        options.hardware_acceleration,
        available_hw,
    );
    build_ffmpeg_os_args(
        settings,
        temp_audio_wav,
        output_path,
        options,
        encoder,
        FrameFormat::Rgba8,
    )
}
