//! Animated PNG timing, bounded on-demand decoding, and numbered-sequence encoding.
//!
//! Sequence import writes one APNG asset. Rendering indexes the compact PNG chunk metadata and
//! decodes only the requested frame instead of materializing the whole animation in memory.

use image::AnimationDecoder;

/// Maximum frames accepted in one imported or rendered APNG.
pub const MAX_APNG_FRAMES: usize = 10_000;
/// Maximum decoded RGBA bytes for one frame. This bound applies before decoder allocation.
pub const MAX_APNG_FRAME_BYTES: usize = 256 * 1024 * 1024;
/// Maximum compressed bytes read for one numbered source PNG.
#[cfg(not(target_arch = "wasm32"))]
pub const MAX_SEQUENCE_SOURCE_BYTES: u64 = 256 * 1024 * 1024;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// Timing metadata for an animated PNG, gathered without decoding pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct ApngTiming {
    pub width: u32,
    pub height: u32,
    /// End time of each animation frame, in seconds from the start of one play.
    pub frame_end_times: Vec<f64>,
    pub total_duration_sec: f64,
    /// Number of plays from `acTL`; `None` means loop forever.
    pub loop_plays: Option<u32>,
}

fn be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes([
        *bytes.get(offset)?,
        *bytes.get(offset + 1)?,
        *bytes.get(offset + 2)?,
        *bytes.get(offset + 3)?,
    ]))
}

fn be_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes([
        *bytes.get(offset)?,
        *bytes.get(offset + 1)?,
    ]))
}

/// Parses APNG chunk timing without decoding or allocating per-frame pixel data.
/// Returns `None` for a static PNG or malformed/truncated chunk stream.
#[must_use]
pub fn parse_apng_timing(bytes: &[u8], max_frames: usize) -> Option<ApngTiming> {
    if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
        return None;
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut saw_animation_control = false;
    let mut declared_frames = 0u32;
    let mut loop_plays = None;
    let mut frame_end_times = Vec::new();
    let mut elapsed = 0.0f64;

    while pos.checked_add(12)? <= bytes.len() {
        let len = be_u32(bytes, pos)? as usize;
        let kind = bytes.get(pos + 4..pos + 8)?;
        let data_start = pos.checked_add(8)?;
        let data_end = data_start.checked_add(len)?;
        let end = data_end.checked_add(4)?;
        if end > bytes.len() {
            return None;
        }
        match kind {
            b"IHDR" if len >= 8 => {
                width = be_u32(bytes, data_start)?;
                height = be_u32(bytes, data_start + 4)?;
            }
            b"acTL" if len == 8 => {
                saw_animation_control = true;
                declared_frames = be_u32(bytes, data_start)?;
                let plays = be_u32(bytes, data_start + 4)?;
                loop_plays = (plays > 0).then_some(plays);
                if declared_frames as usize > max_frames {
                    return None;
                }
            }
            b"fcTL" if len == 26 => {
                if frame_end_times.len() >= max_frames {
                    return None;
                }
                let delay_num = f64::from(be_u16(bytes, data_start + 20)?);
                let delay_den = f64::from(be_u16(bytes, data_start + 22)?);
                // APNG defines denominator zero as 100. Browsers impose a small minimum for
                // zero-delay frames; match Zoidium's 100 ms fallback.
                let seconds = delay_num / if delay_den == 0.0 { 100.0 } else { delay_den };
                elapsed += if seconds > 0.0 { seconds } else { 0.1 };
                frame_end_times.push(elapsed);
            }
            b"IEND" => break,
            _ => {}
        }
        pos = end;
    }

    if !saw_animation_control || width == 0 || height == 0 || frame_end_times.len() < 2 {
        return None;
    }
    if declared_frames != 0 && frame_end_times.len() > declared_frames as usize {
        return None;
    }
    Some(ApngTiming {
        width,
        height,
        frame_end_times,
        total_duration_sec: elapsed.max(1e-4),
        loop_plays,
    })
}

/// Returns the duration of one play for animated PNGs, or `None` for static/non-APNG data.
#[must_use]
pub fn probe_apng_duration_secs(bytes: &[u8]) -> Option<f64> {
    parse_apng_timing(bytes, MAX_APNG_FRAMES).map(|timing| timing.total_duration_sec)
}

/// Selects the frame visible at `time_secs`, honoring finite APNG play counts.
#[must_use]
pub fn apng_frame_index_at(timing: &ApngTiming, time_secs: f64) -> usize {
    let last = timing.frame_end_times.len().saturating_sub(1);
    if last == 0 {
        return 0;
    }
    let t = time_secs.max(0.0);
    if let Some(plays) = timing.loop_plays.filter(|&plays| plays > 0)
        && t >= timing.total_duration_sec * f64::from(plays)
    {
        return last;
    }
    let local = t % timing.total_duration_sec;
    timing
        .frame_end_times
        .iter()
        .position(|end| local < *end)
        .unwrap_or(last)
}

/// One decoded straight-alpha RGBA8 APNG frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedApngFrame {
    pub width: u32,
    pub height: u32,
    pub rgba_straight: Vec<u8>,
}

/// Decodes one APNG frame by streaming from the start of the file to that frame.
///
/// The decoder owns only its small compositing state and the selected frame; intermediate frames
/// are never stored in a growing all-frame vector. Dimensions and allocation are capped before
/// decoding so malformed files cannot trigger unbounded allocation.
pub fn decode_apng_frame(
    bytes: &[u8],
    frame_idx: usize,
    max_dim: u32,
) -> Result<DecodedApngFrame, String> {
    let timing = parse_apng_timing(bytes, MAX_APNG_FRAMES)
        .ok_or_else(|| "not a valid animated PNG".to_owned())?;
    if frame_idx >= timing.frame_end_times.len() {
        return Err(format!(
            "animated PNG frame {frame_idx} is out of range ({} frames)",
            timing.frame_end_times.len()
        ));
    }
    if timing.width > max_dim || timing.height > max_dim {
        return Err(format!(
            "animated PNG dimensions {}x{} exceed the {} px texture limit",
            timing.width, timing.height, max_dim
        ));
    }
    let frame_bytes = u64::from(timing.width)
        .saturating_mul(u64::from(timing.height))
        .saturating_mul(4);
    if frame_bytes > MAX_APNG_FRAME_BYTES as u64 {
        return Err(format!(
            "animated PNG frame {}x{} exceeds the {} MiB decode limit",
            timing.width,
            timing.height,
            MAX_APNG_FRAME_BYTES / (1024 * 1024)
        ));
    }

    // APNG compositing needs current + previous canvases, and `into_frames` clones the final
    // composited frame. Reserve four frame buffers as a hard upper bound for decoder internals.
    let alloc_limit = frame_bytes.saturating_mul(4).max(1024);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_dim);
    limits.max_image_height = Some(max_dim);
    limits.max_alloc = Some(alloc_limit);
    let decoder = image::codecs::png::PngDecoder::with_limits(std::io::Cursor::new(bytes), limits)
        .map_err(|err| format!("failed to open animated PNG: {err}"))?;
    if !decoder.is_apng().map_err(|err| err.to_string())? {
        return Err("PNG does not contain animation".to_owned());
    }
    let frames = decoder
        .apng()
        .map_err(|err| format!("failed to initialize animated PNG decoder: {err}"))?
        .into_frames();
    for (idx, frame) in frames.enumerate() {
        let frame = frame.map_err(|err| format!("failed to decode animated PNG: {err}"))?;
        if idx == frame_idx {
            let buffer = frame.into_buffer();
            let (width, height) = buffer.dimensions();
            let rgba_straight = buffer.into_raw();
            return Ok(DecodedApngFrame {
                width,
                height,
                rgba_straight,
            });
        }
    }
    Err(format!(
        "animated PNG ended before frame {frame_idx} ({} frames indexed)",
        timing.frame_end_times.len()
    ))
}

#[cfg(not(target_arch = "wasm32"))]
mod sequence_encode {
    use std::fs;
    use std::io::{self, Write};
    use std::path::{Path, PathBuf};

    use super::{MAX_SEQUENCE_SOURCE_BYTES, be_u32};

    /// Numbered input frame. Paths must already be sorted by `number`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SequenceEncodeInput {
        pub path: PathBuf,
        pub number: u32,
    }

    struct LimitedVecWriter<'a> {
        out: &'a mut Vec<u8>,
        limit: usize,
    }

    impl Write for LimitedVecWriter<'_> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.out.len().saturating_add(buf.len()) > self.limit {
                return Err(io::Error::new(
                    io::ErrorKind::FileTooLarge,
                    "animated PNG exceeds the project asset size limit",
                ));
            }
            self.out.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
        if bytes.len() < 24 || bytes[..8] != super::PNG_SIGNATURE {
            return None;
        }
        if bytes.get(12..16)? != b"IHDR" {
            return None;
        }
        Some((be_u32(bytes, 16)?, be_u32(bytes, 20)?))
    }

    fn decode_source_png(path: &Path, max_dim: u32) -> Result<(u32, u32, Vec<u8>), String> {
        let name = path.display().to_string();
        let meta = fs::metadata(path)
            .map_err(|err| format!("Failed to inspect sequence image '{name}': {err}"))?;
        if !meta.is_file() {
            return Err(format!("Sequence image '{name}' is not a file"));
        }
        if meta.len() == 0 {
            return Err(format!("Sequence image '{name}' is empty"));
        }
        if meta.len() > MAX_SEQUENCE_SOURCE_BYTES {
            return Err(format!(
                "Sequence image '{name}' exceeds the {} MiB source limit",
                MAX_SEQUENCE_SOURCE_BYTES / (1024 * 1024)
            ));
        }
        let bytes = fs::read(path)
            .map_err(|err| format!("Failed to read sequence image '{name}': {err}"))?;
        let Some((width, height)) = png_dimensions(&bytes) else {
            return Err(format!("Sequence image '{name}' is not a complete PNG"));
        };
        if width == 0 || height == 0 || width > max_dim || height > max_dim {
            return Err(format!(
                "Sequence image '{name}' dimensions {width}x{height} exceed the {max_dim} px limit"
            ));
        }
        let frame_bytes = u64::from(width)
            .saturating_mul(u64::from(height))
            .saturating_mul(4);
        if frame_bytes > super::MAX_APNG_FRAME_BYTES as u64 {
            return Err(format!(
                "Sequence image '{name}' exceeds the {} MiB decoded frame limit",
                super::MAX_APNG_FRAME_BYTES / (1024 * 1024)
            ));
        }

        let mut limits = image::Limits::default();
        limits.max_image_width = Some(max_dim);
        limits.max_image_height = Some(max_dim);
        limits.max_alloc = Some(frame_bytes.saturating_mul(2).max(1024));
        let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(|err| format!("Failed to inspect sequence image '{name}': {err}"))?;
        if reader.format() != Some(image::ImageFormat::Png) {
            return Err(format!("Sequence image '{name}' is not a PNG"));
        }
        reader.limits(limits);
        let rgba = reader
            .decode()
            .map_err(|err| format!("Failed to decode sequence image '{name}': {err}"))?
            .into_rgba8();
        Ok((width, height, rgba.into_raw()))
    }

    fn gcd(mut a: u64, mut b: u64) -> u64 {
        while b != 0 {
            let r = a % b;
            a = b;
            b = r;
        }
        a.max(1)
    }

    /// Expresses `hold / rate` seconds as a bounded APNG delay fraction.
    fn delay_fraction(rate: f64, hold: u32) -> (u16, u16) {
        let mut numerator = u64::from(hold.max(1)).saturating_mul(1000);
        let mut denominator = (rate.clamp(1.0, 240.0) * 1000.0).round().max(1.0) as u64;
        loop {
            let divisor = gcd(numerator, denominator);
            numerator /= divisor;
            denominator /= divisor;
            if numerator <= u64::from(u16::MAX) && denominator <= u64::from(u16::MAX) {
                return (numerator.max(1) as u16, denominator.max(1) as u16);
            }
            numerator = numerator.div_ceil(10);
            denominator = denominator.div_ceil(10);
        }
    }

    /// Encodes sorted numbered PNG files as one full-frame, source-over APNG.
    ///
    /// Files are decoded and written one at a time. Missing sequence numbers lengthen the delay
    /// of the preceding frame, matching Zoidium's "image before a gap stays visible" behavior.
    pub fn encode_numbered_png_sequence(
        inputs: &[SequenceEncodeInput],
        frame_rate: f64,
        output_limit: usize,
    ) -> Result<Vec<u8>, String> {
        if inputs.len() < 2 {
            return Err("An image sequence needs at least two numbered PNG files".to_owned());
        }
        if inputs.len() > super::MAX_APNG_FRAMES {
            return Err(format!(
                "An image sequence is limited to {} frames",
                super::MAX_APNG_FRAMES
            ));
        }
        if !frame_rate.is_finite() || frame_rate < 1.0 || frame_rate > 240.0 {
            return Err("Sequence frame rate must be between 1 and 240 fps".to_owned());
        }
        if output_limit < 1024 {
            return Err("Not enough project asset space remains for an image sequence".to_owned());
        }
        for pair in inputs.windows(2) {
            if pair[0].number == pair[1].number {
                return Err("Image sequence contains duplicate frame numbers".to_owned());
            }
            if pair[0].number > pair[1].number {
                return Err("Image sequence frames must be sorted by number".to_owned());
            }
        }

        let max_dim = 16_384u32;
        let mut out = Vec::new();
        {
            let limited = LimitedVecWriter {
                out: &mut out,
                limit: output_limit,
            };
            // Probe the first image before creating the APNG header so all inputs must agree.
            let (width, height, first_rgba) = decode_source_png(&inputs[0].path, max_dim)?;
            let mut first_rgba = Some(first_rgba);
            let mut encoder = png::Encoder::new(limited, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            encoder
                .set_animated(inputs.len() as u32, 1)
                .map_err(|err| format!("Failed to initialize animated PNG: {err}"))?;
            encoder
                .set_sep_def_img(false)
                .map_err(|err| format!("Failed to initialize animated PNG: {err}"))?;
            encoder
                .set_blend_op(png::BlendOp::Source)
                .map_err(|err| format!("Failed to configure animated PNG: {err}"))?;
            encoder
                .set_dispose_op(png::DisposeOp::None)
                .map_err(|err| format!("Failed to configure animated PNG: {err}"))?;
            encoder.validate_sequence(true);
            let mut writer = encoder
                .write_header()
                .map_err(|err| format!("Failed to write animated PNG header: {err}"))?;

            for (idx, input) in inputs.iter().enumerate() {
                let (w, h, rgba) = if idx == 0 {
                    (
                        width,
                        height,
                        first_rgba.take().expect("first frame present"),
                    )
                } else {
                    decode_source_png(&input.path, max_dim)?
                };
                if w != width || h != height {
                    return Err(format!(
                        "All images of a sequence need the same size. '{}' is {}x{} and '{}' is {}x{}.",
                        inputs[0].path.display(),
                        width,
                        height,
                        input.path.display(),
                        w,
                        h
                    ));
                }
                let hold = inputs
                    .get(idx + 1)
                    .map_or(1, |next| next.number.saturating_sub(input.number).max(1));
                let (num, den) = delay_fraction(frame_rate, hold);
                writer
                    .set_frame_delay(num, den)
                    .map_err(|err| format!("Failed to set animated PNG frame rate: {err}"))?;
                writer.write_image_data(&rgba).map_err(|err| {
                    format!("Failed to write animated PNG frame {}: {err}", idx + 1)
                })?;
            }
            writer
                .finish()
                .map_err(|err| format!("Failed to finish animated PNG: {err}"))?;
        }
        if out.len() > output_limit {
            return Err("Animated PNG exceeds the project asset size limit".to_owned());
        }
        Ok(out)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use sequence_encode::{SequenceEncodeInput, encode_numbered_png_sequence};

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(target_arch = "wasm32"))]
    use std::path::PathBuf;

    #[cfg(not(target_arch = "wasm32"))]
    fn write_test_png(path: &std::path::Path, rgba: &[u8]) {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, 2, 2);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("header");
            writer.write_image_data(rgba).expect("write");
            writer.finish().expect("finish");
        }
        std::fs::write(path, out).expect("write png");
    }

    #[test]
    fn timing_parser_rejects_static_and_malformed_png() {
        assert_eq!(parse_apng_timing(&[], MAX_APNG_FRAMES), None);
        assert_eq!(parse_apng_timing(b"not a png", MAX_APNG_FRAMES), None);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn numbered_sequence_apng_preserves_alpha_gaps_and_decodes_on_demand() {
        struct TempDir(PathBuf);
        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = TempDir(std::env::temp_dir().join(format!(
            "zc-apng-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        )));
        std::fs::create_dir_all(&dir.0).expect("mkdir");
        let red = [
            255, 0, 0, 128, 255, 0, 0, 128, 255, 0, 0, 128, 255, 0, 0, 128,
        ];
        let blue = [0, 0, 255, 64, 0, 0, 255, 64, 0, 0, 255, 64, 0, 0, 255, 64];
        let p1 = dir.0.join("frame_0001.png");
        let p3 = dir.0.join("frame_0003.png");
        write_test_png(&p1, &red);
        write_test_png(&p3, &blue);
        let inputs = vec![
            SequenceEncodeInput {
                path: p1,
                number: 1,
            },
            SequenceEncodeInput {
                path: p3,
                number: 3,
            },
        ];
        let apng = encode_numbered_png_sequence(&inputs, 30.0, 1024 * 1024).expect("encode");
        let timing = parse_apng_timing(&apng, MAX_APNG_FRAMES).expect("timing");
        assert_eq!(timing.frame_end_times.len(), 2);
        assert!((timing.total_duration_sec - 0.1).abs() < 0.002);
        assert_eq!(timing.loop_plays, Some(1));
        assert_eq!(apng_frame_index_at(&timing, 0.0), 0);
        assert_eq!(apng_frame_index_at(&timing, 0.05), 0);
        assert_eq!(apng_frame_index_at(&timing, 0.07), 1);
        assert_eq!(apng_frame_index_at(&timing, 10.0), 1);
        let first = decode_apng_frame(&apng, 0, 16_384).expect("decode first");
        let second = decode_apng_frame(&apng, 1, 16_384).expect("decode second");
        assert_eq!(first.rgba_straight.as_slice(), red.as_slice());
        assert_eq!(second.rgba_straight.as_slice(), blue.as_slice());
    }
}
