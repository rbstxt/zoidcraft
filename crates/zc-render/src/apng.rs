//! Animated PNG timing, keyframe-aware on-demand decoding, and numbered-sequence encoding.
//!
//! Sequence import writes one APNG asset. Rendering indexes compact PNG chunk metadata and
//! decodes only the frames needed to reach the requested frame instead of materializing the
//! whole animation in memory.

use std::ops::Range;

/// Maximum frames accepted in one imported or rendered APNG.
pub const MAX_APNG_FRAMES: usize = 10_000;
/// Maximum decoded RGBA bytes for one frame. This bound applies before decoder allocation.
pub const MAX_APNG_FRAME_BYTES: usize = 256 * 1024 * 1024;
/// Maximum compressed bytes read for one numbered source image.
#[cfg(not(target_arch = "wasm32"))]
pub const MAX_SEQUENCE_SOURCE_BYTES: u64 = 256 * 1024 * 1024;

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// Chunk metadata for one animation frame. Ranges refer to compressed data bytes in the
/// original file; no pixel data is retained here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApngFrameMeta {
    pub width: u32,
    pub height: u32,
    pub x_offset: u32,
    pub y_offset: u32,
    pub dispose_op: png::DisposeOp,
    pub blend_op: png::BlendOp,
    /// Compressed image-data payloads in decode order. `fdAT` sequence numbers are excluded.
    pub data_ranges: Vec<Range<usize>>,
    /// Full-canvas source frames do not depend on earlier pixels and can be decoded alone.
    pub keyframe: bool,
}

/// Timing and chunk metadata for an animated PNG, gathered without decoding pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct ApngTiming {
    pub width: u32,
    pub height: u32,
    /// End time of each animation frame, in seconds from the start of one play.
    pub frame_end_times: Vec<f64>,
    pub total_duration_sec: f64,
    /// Number of plays from `acTL`; `None` means loop forever.
    pub loop_plays: Option<u32>,
    pub frames: Vec<ApngFrameMeta>,
    pub(crate) ihdr: [u8; 13],
    /// Complete `PLTE`/`tRNS` chunks, including length and CRC, in original order.
    pub(crate) palette_chunk_ranges: Vec<Range<usize>>,
}

/// Post-dispose canvas state after one composed frame. Keeping this state makes forward
/// playback cost one newly decoded frame per step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApngCompositionState {
    pub frame_index: usize,
    pub width: u32,
    pub height: u32,
    pub canvas: Vec<u8>,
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

fn parse_dispose_op(value: u8) -> Option<png::DisposeOp> {
    match value {
        0 => Some(png::DisposeOp::None),
        1 => Some(png::DisposeOp::Background),
        2 => Some(png::DisposeOp::Previous),
        _ => None,
    }
}

fn parse_blend_op(value: u8) -> Option<png::BlendOp> {
    match value {
        0 => Some(png::BlendOp::Source),
        1 => Some(png::BlendOp::Over),
        _ => None,
    }
}

/// Parses APNG chunk timing and compressed-data ranges without decoding or allocating
/// per-frame pixel data. Returns `None` for a static PNG or malformed/truncated chunk stream.
#[must_use]
pub fn parse_apng_timing(bytes: &[u8], max_frames: usize) -> Option<ApngTiming> {
    if bytes.len() < 8 || bytes[..8] != PNG_SIGNATURE {
        return None;
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut ihdr = [0u8; 13];
    let mut saw_ihdr = false;
    let mut saw_animation_control = false;
    let mut declared_frames = 0u32;
    let mut loop_plays = None;
    let mut frame_end_times = Vec::new();
    let mut frames: Vec<ApngFrameMeta> = Vec::new();
    let mut palette_chunk_ranges = Vec::new();
    let mut elapsed = 0.0f64;
    let mut seen_idat = false;
    let mut first_frame_uses_idat = false;
    let mut current_frame: Option<usize> = None;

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
            b"IHDR" if len == 13 && !saw_ihdr => {
                width = be_u32(bytes, data_start)?;
                height = be_u32(bytes, data_start + 4)?;
                ihdr.copy_from_slice(bytes.get(data_start..data_end)?);
                saw_ihdr = true;
            }
            b"PLTE" | b"tRNS" if !seen_idat => {
                palette_chunk_ranges.push(pos..end);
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
                if frames.len() >= max_frames || !saw_ihdr {
                    return None;
                }
                let frame_width = be_u32(bytes, data_start + 4)?;
                let frame_height = be_u32(bytes, data_start + 8)?;
                let x_offset = be_u32(bytes, data_start + 12)?;
                let y_offset = be_u32(bytes, data_start + 16)?;
                if frame_width == 0
                    || frame_height == 0
                    || frame_width > width.checked_sub(x_offset)?
                    || frame_height > height.checked_sub(y_offset)?
                {
                    return None;
                }
                let delay_num = f64::from(be_u16(bytes, data_start + 20)?);
                let delay_den = f64::from(be_u16(bytes, data_start + 22)?);
                // APNG defines denominator zero as 100. Browsers impose a small minimum for
                // zero-delay frames; match Zoidium's 100 ms fallback.
                let seconds = delay_num / if delay_den == 0.0 { 100.0 } else { delay_den };
                elapsed += if seconds > 0.0 { seconds } else { 0.1 };
                frame_end_times.push(elapsed);
                let dispose_op = parse_dispose_op(*bytes.get(data_start + 24)?)?;
                let blend_op = parse_blend_op(*bytes.get(data_start + 25)?)?;
                let keyframe = frame_width == width
                    && frame_height == height
                    && x_offset == 0
                    && y_offset == 0
                    && blend_op == png::BlendOp::Source;
                if frames.is_empty() && !seen_idat {
                    first_frame_uses_idat = true;
                }
                frames.push(ApngFrameMeta {
                    width: frame_width,
                    height: frame_height,
                    x_offset,
                    y_offset,
                    dispose_op,
                    blend_op,
                    data_ranges: Vec::new(),
                    keyframe,
                });
                current_frame = Some(frames.len() - 1);
            }
            b"IDAT" => {
                if first_frame_uses_idat && current_frame == Some(0) {
                    frames[0].data_ranges.push(data_start..data_end);
                }
                seen_idat = true;
            }
            b"fdAT" => {
                if len < 4 {
                    return None;
                }
                let frame_index = current_frame?;
                frames[frame_index]
                    .data_ranges
                    .push(data_start.checked_add(4)?..data_end);
            }
            b"IEND" => break,
            _ => {}
        }
        pos = end;
    }

    if !saw_animation_control || width == 0 || height == 0 || frames.len() < 2 {
        return None;
    }
    if declared_frames != 0 && frames.len() > declared_frames as usize {
        return None;
    }
    if frames.iter().any(|frame| frame.data_ranges.is_empty()) {
        return None;
    }
    Some(ApngTiming {
        width,
        height,
        frame_end_times,
        total_duration_sec: elapsed.max(1e-4),
        loop_plays,
        frames,
        ihdr,
        palette_chunk_ranges,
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

const fn crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut n = 0usize;
    while n < 256 {
        let mut c = n as u32;
        let mut bit = 0;
        while bit < 8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            bit += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
}

const CRC32_TABLE: [u32; 256] = crc32_table();

fn crc32_parts(parts: &[&[u8]]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for part in parts {
        for &byte in *part {
            crc = CRC32_TABLE[((crc ^ u32::from(byte)) & 0xff) as usize] ^ (crc >> 8);
        }
    }
    !crc
}

fn write_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32_parts(&[kind, data]).to_be_bytes());
}

fn build_independent_frame_png(
    bytes: &[u8],
    timing: &ApngTiming,
    frame: &ApngFrameMeta,
) -> Result<Vec<u8>, String> {
    let compressed_len = frame
        .data_ranges
        .iter()
        .try_fold(0usize, |acc, range| {
            acc.checked_add(range.end.checked_sub(range.start)?)
        })
        .ok_or_else(|| "animated PNG frame data is too large".to_owned())?;
    let mut out = Vec::with_capacity(compressed_len.saturating_add(256));
    out.extend_from_slice(&PNG_SIGNATURE);
    let mut ihdr = timing.ihdr;
    ihdr[0..4].copy_from_slice(&frame.width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&frame.height.to_be_bytes());
    write_png_chunk(&mut out, b"IHDR", &ihdr);
    for range in &timing.palette_chunk_ranges {
        let chunk = bytes
            .get(range.clone())
            .ok_or_else(|| "animated PNG palette chunk is truncated".to_owned())?;
        out.extend_from_slice(chunk);
    }
    for range in &frame.data_ranges {
        let data = bytes
            .get(range.clone())
            .ok_or_else(|| "animated PNG frame data is truncated".to_owned())?;
        write_png_chunk(&mut out, b"IDAT", data);
    }
    write_png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

#[cfg(test)]
thread_local! {
    static FRAME_PNG_DECODE_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn note_frame_png_decode() {
    FRAME_PNG_DECODE_COUNT.with(|count| count.set(count.get() + 1));
}

#[cfg(not(test))]
fn note_frame_png_decode() {}

fn decode_independent_frame_pixels(
    bytes: &[u8],
    timing: &ApngTiming,
    frame: &ApngFrameMeta,
    max_dim: u32,
) -> Result<Vec<u8>, String> {
    if frame.width == 0 || frame.height == 0 || frame.width > max_dim || frame.height > max_dim {
        return Err(format!(
            "animated PNG frame dimensions {}x{} exceed the {max_dim} px limit",
            frame.width, frame.height
        ));
    }
    let frame_bytes = u64::from(frame.width)
        .saturating_mul(u64::from(frame.height))
        .saturating_mul(4);
    if frame_bytes > MAX_APNG_FRAME_BYTES as u64 {
        return Err(format!(
            "animated PNG frame exceeds the {} MiB decoded frame limit",
            MAX_APNG_FRAME_BYTES / (1024 * 1024)
        ));
    }
    let png = build_independent_frame_png(bytes, timing, frame)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(max_dim);
    limits.max_image_height = Some(max_dim);
    limits.max_alloc = Some(frame_bytes.saturating_mul(3).max(1024));
    note_frame_png_decode();
    let mut reader =
        image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    reader.limits(limits);
    let rgba = reader
        .decode()
        .map_err(|err| format!("failed to decode animated PNG frame: {err}"))?
        .into_rgba8();
    if rgba.width() != frame.width || rgba.height() != frame.height {
        return Err("animated PNG frame decoded to unexpected dimensions".to_owned());
    }
    Ok(rgba.into_raw())
}

fn canvas_index(width: u32, x: u32, y: u32) -> usize {
    (y as usize)
        .saturating_mul(width as usize)
        .saturating_add(x as usize)
        .saturating_mul(4)
}

fn clear_rect(canvas: &mut [u8], canvas_width: u32, frame: &ApngFrameMeta) {
    for row in 0..frame.height {
        let start = canvas_index(canvas_width, frame.x_offset, frame.y_offset + row);
        let end = start.saturating_add(frame.width as usize * 4);
        canvas[start..end].fill(0);
    }
}

fn blend_over_pixel(dst: &mut [u8], src: &[u8]) {
    let fg_a_u8 = src[3];
    if fg_a_u8 == 0 {
        return;
    }
    if fg_a_u8 == 255 {
        dst.copy_from_slice(src);
        return;
    }
    let max = 255.0f32;
    let bg_a = f32::from(dst[3]) / max;
    let fg_a = f32::from(fg_a_u8) / max;
    let alpha_final = bg_a + fg_a - bg_a * fg_a;
    if alpha_final == 0.0 {
        return;
    }
    for channel in 0..3 {
        let bg = f32::from(dst[channel]) / max;
        let fg = f32::from(src[channel]) / max;
        let out_a = fg * fg_a + bg * bg_a * (1.0 - fg_a);
        dst[channel] = (max * (out_a / alpha_final)) as u8;
    }
    dst[3] = (max * alpha_final) as u8;
}

fn composite_frame(
    canvas: &mut [u8],
    canvas_width: u32,
    frame: &ApngFrameMeta,
    pixels: &[u8],
) -> Result<Vec<u8>, String> {
    let previous = (frame.dispose_op == png::DisposeOp::Previous).then(|| canvas.to_vec());
    for row in 0..frame.height {
        for col in 0..frame.width {
            let dst_at = canvas_index(canvas_width, frame.x_offset + col, frame.y_offset + row);
            let src_at = (row as usize)
                .saturating_mul(frame.width as usize)
                .saturating_add(col as usize)
                .saturating_mul(4);
            let Some(src) = pixels.get(src_at..src_at + 4) else {
                return Err("animated PNG frame pixel data is truncated".to_owned());
            };
            let dst = &mut canvas[dst_at..dst_at + 4];
            match frame.blend_op {
                png::BlendOp::Source => dst.copy_from_slice(src),
                png::BlendOp::Over => blend_over_pixel(dst, src),
            }
        }
    }
    let output = canvas.to_vec();
    match frame.dispose_op {
        png::DisposeOp::None => {}
        png::DisposeOp::Background => clear_rect(canvas, canvas_width, frame),
        png::DisposeOp::Previous => {
            if let Some(previous) = previous {
                canvas.copy_from_slice(&previous);
            } else {
                clear_rect(canvas, canvas_width, frame);
            }
        }
    }
    Ok(output)
}

fn nearest_keyframe_before(timing: &ApngTiming, frame_idx: usize) -> Option<usize> {
    timing.frames[..=frame_idx]
        .iter()
        .rposition(|frame| frame.keyframe)
}

/// Decodes one APNG frame using compact chunk metadata and optional post-dispose composition
/// state. Full-canvas source keyframes decode independently; other frames start at the cached
/// forward state when possible or at the nearest preceding keyframe.
pub fn decode_apng_frame_with_state(
    bytes: &[u8],
    timing: &ApngTiming,
    frame_idx: usize,
    max_dim: u32,
    prior_state: Option<ApngCompositionState>,
) -> Result<(DecodedApngFrame, Option<ApngCompositionState>), String> {
    if timing.width == 0 || timing.height == 0 || timing.width > max_dim || timing.height > max_dim
    {
        return Err(format!(
            "animated PNG dimensions {}x{} exceed the {max_dim} px limit",
            timing.width, timing.height
        ));
    }
    let canvas_bytes = u64::from(timing.width)
        .saturating_mul(u64::from(timing.height))
        .saturating_mul(4);
    if canvas_bytes > MAX_APNG_FRAME_BYTES as u64 {
        return Err(format!(
            "animated PNG exceeds the {} MiB decoded frame limit",
            MAX_APNG_FRAME_BYTES / (1024 * 1024)
        ));
    }
    let Some(target) = timing.frames.get(frame_idx) else {
        return Err(format!(
            "animated PNG ended before frame {frame_idx} ({} frames indexed)",
            timing.frames.len()
        ));
    };
    let canvas_len = canvas_bytes as usize;
    let mut reusable_state = prior_state.filter(|state| {
        state.width == timing.width
            && state.height == timing.height
            && state.canvas.len() == canvas_len
            && state.frame_index < frame_idx
    });

    let key_idx = nearest_keyframe_before(timing, frame_idx);
    let target_is_independent_key = target.keyframe;
    let (mut start_idx, mut canvas, key_start) = if target_is_independent_key {
        (frame_idx, vec![0u8; canvas_len], true)
    } else {
        let mut start_idx = key_idx.unwrap_or(0);
        let mut canvas = vec![0u8; canvas_len];
        let mut key_start = key_idx.is_some();
        if let Some(state) = reusable_state.take() {
            let state_start = state.frame_index.saturating_add(1);
            // A cached forward state is always correct. Prefer it when it is closer than the
            // nearest independently decodable keyframe.
            if state_start > start_idx {
                start_idx = state_start;
                canvas = state.canvas;
                key_start = false;
            }
        }
        (start_idx, canvas, key_start)
    };

    // A keyframe with dispose=previous is still independently correct as the requested output,
    // but its post-dispose state depends on history and must not be reused as a forward cache.
    let dispose_previous_key_without_history = key_start
        && timing.frames[start_idx].keyframe
        && timing.frames[start_idx].dispose_op == png::DisposeOp::Previous;
    if dispose_previous_key_without_history && start_idx != frame_idx {
        start_idx = 0;
        canvas.fill(0);
    }

    let mut output = None;
    let mut valid_forward_state = true;
    for idx in start_idx..=frame_idx {
        let frame = &timing.frames[idx];
        let pixels = decode_independent_frame_pixels(bytes, timing, frame, max_dim)?;
        let expected = frame.width as usize * frame.height as usize * 4;
        if pixels.len() != expected {
            return Err("animated PNG frame decoded to a truncated pixel buffer".to_owned());
        }
        if idx == 0 && frame.dispose_op == png::DisposeOp::Previous {
            valid_forward_state = false;
        }
        output = Some(composite_frame(&mut canvas, timing.width, frame, &pixels)?);
    }

    let next_state = if valid_forward_state && !dispose_previous_key_without_history {
        Some(ApngCompositionState {
            frame_index: frame_idx,
            width: timing.width,
            height: timing.height,
            canvas,
        })
    } else {
        None
    };
    let rgba_straight = output.ok_or_else(|| "animated PNG frame was not decoded".to_owned())?;
    Ok((
        DecodedApngFrame {
            width: timing.width,
            height: timing.height,
            rgba_straight,
        },
        next_state,
    ))
}

/// Decodes one APNG frame without caller-provided composition state.
pub fn decode_apng_frame(
    bytes: &[u8],
    frame_idx: usize,
    max_dim: u32,
) -> Result<DecodedApngFrame, String> {
    let timing = parse_apng_timing(bytes, MAX_APNG_FRAMES)
        .ok_or_else(|| "not a valid animated PNG".to_owned())?;
    decode_apng_frame_with_state(bytes, &timing, frame_idx, max_dim, None).map(|(frame, _)| frame)
}

#[cfg(not(target_arch = "wasm32"))]
mod sequence_encode {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    use super::{MAX_SEQUENCE_SOURCE_BYTES, be_u32};

    /// Numbered input frame. Paths must already be sorted by `number`.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct SequenceEncodeInput {
        pub path: PathBuf,
        pub number: u32,
    }

    fn decode_source_image(path: &Path, max_dim: u32) -> Result<(u32, u32, Vec<u8>), String> {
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
        let probe = image::ImageReader::new(io::Cursor::new(bytes.as_slice()))
            .with_guessed_format()
            .map_err(|err| format!("Failed to inspect sequence image '{name}': {err}"))?;
        let format = probe
            .format()
            .ok_or_else(|| format!("Sequence image '{name}' is not a PNG, JPEG, or WebP"))?;
        if !matches!(
            format,
            image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP
        ) {
            return Err(format!(
                "Sequence image '{name}' is not a PNG, JPEG, or WebP"
            ));
        }
        let (width, height) = probe
            .into_dimensions()
            .map_err(|err| format!("Failed to inspect sequence image '{name}': {err}"))?;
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
        limits.max_alloc = Some(frame_bytes.saturating_mul(3).max(1024));
        let mut reader = image::ImageReader::with_format(io::Cursor::new(bytes.as_slice()), format);
        reader.limits(limits);
        let rgba = reader
            .decode()
            .map_err(|err| format!("Failed to decode sequence image '{name}': {err}"))?
            .into_rgba8();
        if rgba.width() != width || rgba.height() != height {
            return Err(format!(
                "Sequence image '{name}' decoded to unexpected dimensions"
            ));
        }
        Ok((width, height, rgba.into_raw()))
    }

    fn extract_idat_payload(png_bytes: &[u8]) -> Result<Vec<u8>, String> {
        if png_bytes.len() < 8 || png_bytes[..8] != super::PNG_SIGNATURE {
            return Err("internal PNG frame encoding produced no signature".to_owned());
        }
        let mut pos = 8usize;
        let mut payload = Vec::new();
        while pos
            .checked_add(12)
            .is_some_and(|end| end <= png_bytes.len())
        {
            let len = be_u32(png_bytes, pos)
                .ok_or_else(|| "internal PNG frame encoding is truncated".to_owned())?
                as usize;
            let data_start = pos + 8;
            let data_end = data_start
                .checked_add(len)
                .ok_or_else(|| "internal PNG frame chunk is too large".to_owned())?;
            let end = data_end
                .checked_add(4)
                .ok_or_else(|| "internal PNG frame chunk is too large".to_owned())?;
            if end > png_bytes.len() {
                return Err("internal PNG frame encoding is truncated".to_owned());
            }
            if png_bytes
                .get(pos + 4..pos + 8)
                .is_some_and(|kind| kind == b"IDAT")
            {
                payload.extend_from_slice(&png_bytes[data_start..data_end]);
            }
            if png_bytes
                .get(pos + 4..pos + 8)
                .is_some_and(|kind| kind == b"IEND")
            {
                break;
            }
            pos = end;
        }
        if payload.is_empty() {
            return Err("internal PNG frame encoding produced no image data".to_owned());
        }
        Ok(payload)
    }

    /// Compresses one RGBA frame with the exact one-shot PNG encoder settings used by the
    /// serial implementation, then extracts the compressed IDAT stream for APNG assembly.
    fn compress_frame_payload(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
        let mut encoded = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut encoded, width, height);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            let mut writer = encoder
                .write_header()
                .map_err(|err| format!("Failed to encode sequence frame: {err}"))?;
            writer
                .write_image_data(rgba)
                .map_err(|err| format!("Failed to encode sequence frame: {err}"))?;
            writer
                .finish()
                .map_err(|err| format!("Failed to finish sequence frame: {err}"))?;
        }
        extract_idat_payload(&encoded)
    }

    #[derive(Debug)]
    struct CompressedSequenceFrame {
        width: u32,
        height: u32,
        compressed: Vec<u8>,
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

    fn write_u32_at(out: &mut [u8], offset: usize, value: u32) {
        out[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
    }

    fn append_fctl(
        out: &mut Vec<u8>,
        sequence_number: u32,
        width: u32,
        height: u32,
        delay_num: u16,
        delay_den: u16,
    ) {
        let mut data = [0u8; 26];
        write_u32_at(&mut data, 0, sequence_number);
        write_u32_at(&mut data, 4, width);
        write_u32_at(&mut data, 8, height);
        // x/y offsets stay zero: imported sequences are full-frame images.
        data[20..22].copy_from_slice(&delay_num.to_be_bytes());
        data[22..24].copy_from_slice(&delay_den.to_be_bytes());
        // dispose = none, blend = source.
        super::write_png_chunk(out, b"fcTL", &data);
    }

    fn validate_inputs(
        inputs: &[SequenceEncodeInput],
        frame_rate: f64,
        output_limit: usize,
    ) -> Result<(), String> {
        if inputs.len() < 2 {
            return Err("An image sequence needs at least two numbered image files".to_owned());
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
        Ok(())
    }

    /// Encodes sorted numbered PNG/JPEG/WebP files as one full-frame, source-over APNG.
    ///
    /// Input decode and per-frame deflate run on a small worker pool. Completed frames are
    /// written strictly in input order, so output ordering is identical to serial assembly.
    /// Missing sequence numbers lengthen the delay of the preceding frame, matching Zoidium's
    /// "image before a gap stays visible" behavior.
    pub fn encode_numbered_image_sequence_with_progress<P, C>(
        inputs: &[SequenceEncodeInput],
        frame_rate: f64,
        output_limit: usize,
        progress: P,
        should_cancel: C,
    ) -> Result<Vec<u8>, String>
    where
        P: Fn(usize, usize),
        C: Fn() -> bool + Sync,
    {
        validate_inputs(inputs, frame_rate, output_limit)?;
        let total = inputs.len();
        progress(0, total);
        if should_cancel() {
            return Err("Image sequence import cancelled".to_owned());
        }

        let max_dim = 16_384u32;
        let worker_count = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(8)
            .min(total);
        let (result_tx, result_rx) = std::sync::mpsc::sync_channel::<(
            usize,
            Result<CompressedSequenceFrame, String>,
        )>(worker_count.saturating_mul(2).max(1));
        let next_job = std::sync::atomic::AtomicUsize::new(0);
        let written_count = std::sync::atomic::AtomicUsize::new(0);
        let cancel_requested = std::sync::atomic::AtomicBool::new(false);
        // Keep work no more than a small bounded window ahead of the ordered writer. Compressed
        // frames may complete out of order, but memory use stays proportional to the worker pool
        // rather than to a 10,000-frame sequence.
        let memory_window = worker_count.saturating_mul(4).max(1);

        let out = std::thread::scope(|scope| -> Result<Vec<u8>, String> {
            for _ in 0..worker_count {
                let result_tx = result_tx.clone();
                let next_job = &next_job;
                let written_count = &written_count;
                let cancel_requested = &cancel_requested;
                let should_cancel = &should_cancel;
                scope.spawn(move || {
                    loop {
                        if should_cancel()
                            || cancel_requested.load(std::sync::atomic::Ordering::Relaxed)
                        {
                            return;
                        }
                        let written = written_count.load(std::sync::atomic::Ordering::Relaxed);
                        if next_job.load(std::sync::atomic::Ordering::Relaxed)
                            >= written.saturating_add(memory_window)
                        {
                            std::thread::sleep(std::time::Duration::from_millis(1));
                            continue;
                        }
                        let idx = next_job.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if idx >= inputs.len() {
                            return;
                        }
                        let result = decode_source_image(&inputs[idx].path, max_dim).and_then(
                            |(width, height, rgba)| {
                                compress_frame_payload(width, height, &rgba).map(|compressed| {
                                    CompressedSequenceFrame {
                                        width,
                                        height,
                                        compressed,
                                    }
                                })
                            },
                        );
                        if result_tx.send((idx, result)).is_err() {
                            return;
                        }
                    }
                });
            }
            drop(result_tx);

            let mut pending: std::collections::HashMap<usize, CompressedSequenceFrame> =
                std::collections::HashMap::new();
            let mut completed = 0usize;
            let mut out = Vec::new();
            let mut sequence_number = 0u32;
            let mut width = 0u32;
            let mut height = 0u32;
            for write_idx in 0..total {
                while !pending.contains_key(&write_idx) {
                    if should_cancel() {
                        cancel_requested.store(true, std::sync::atomic::Ordering::Relaxed);
                        return Err("Image sequence import cancelled".to_owned());
                    }
                    let (idx, result) = match result_rx.recv() {
                        Ok(result) => result,
                        Err(_) if should_cancel() => {
                            cancel_requested.store(true, std::sync::atomic::Ordering::Relaxed);
                            return Err("Image sequence import cancelled".to_owned());
                        }
                        Err(_) => {
                            return Err(
                                "Image sequence encoder stopped before all frames were compressed"
                                    .to_owned(),
                            );
                        }
                    };
                    completed = completed.saturating_add(1);
                    progress(completed, total);
                    match result {
                        Ok(frame) => {
                            pending.insert(idx, frame);
                        }
                        Err(err) => {
                            cancel_requested.store(true, std::sync::atomic::Ordering::Relaxed);
                            return Err(err);
                        }
                    }
                }
                if should_cancel() {
                    cancel_requested.store(true, std::sync::atomic::Ordering::Relaxed);
                    return Err("Image sequence import cancelled".to_owned());
                }
                let frame = pending
                    .remove(&write_idx)
                    .expect("ordered sequence frame is present");
                written_count.store(
                    write_idx.saturating_add(1),
                    std::sync::atomic::Ordering::Relaxed,
                );
                if write_idx == 0 {
                    width = frame.width;
                    height = frame.height;
                    out.extend_from_slice(&super::PNG_SIGNATURE);
                    let mut ihdr = [0u8; 13];
                    write_u32_at(&mut ihdr, 0, width);
                    write_u32_at(&mut ihdr, 4, height);
                    ihdr[8] = 8; // bit depth
                    ihdr[9] = 6; // RGBA
                    super::write_png_chunk(&mut out, b"IHDR", &ihdr);
                    let mut actl = [0u8; 8];
                    write_u32_at(&mut actl, 0, total as u32);
                    write_u32_at(&mut actl, 4, 1);
                    super::write_png_chunk(&mut out, b"acTL", &actl);
                } else if frame.width != width || frame.height != height {
                    cancel_requested.store(true, std::sync::atomic::Ordering::Relaxed);
                    return Err(format!(
                        "All images of a sequence need the same size. '{}' is {}x{} and '{}' is {}x{}.",
                        inputs[0].path.display(),
                        width,
                        height,
                        inputs[write_idx].path.display(),
                        frame.width,
                        frame.height
                    ));
                }

                let input = &inputs[write_idx];
                let hold = inputs
                    .get(write_idx + 1)
                    .map_or(1, |next| next.number.saturating_sub(input.number).max(1));
                let (delay_num, delay_den) = delay_fraction(frame_rate, hold);
                // fcTL plus IDAT/fdAT chunks and the final IEND. Checking before writing keeps
                // the asset cap exact even though frames are appended incrementally.
                let frame_bytes = 12usize
                    .checked_add(26)
                    .and_then(|n| {
                        n.checked_add(if write_idx == 0 {
                            12usize.saturating_add(frame.compressed.len())
                        } else {
                            16usize.saturating_add(frame.compressed.len())
                        })
                    })
                    .and_then(|n| n.checked_add(12))
                    .ok_or_else(|| {
                        "Animated PNG exceeds the project asset size limit".to_owned()
                    })?;
                if out.len().saturating_add(frame_bytes) > output_limit {
                    cancel_requested.store(true, std::sync::atomic::Ordering::Relaxed);
                    return Err("Animated PNG exceeds the project asset size limit".to_owned());
                }
                append_fctl(
                    &mut out,
                    sequence_number,
                    width,
                    height,
                    delay_num,
                    delay_den,
                );
                sequence_number = sequence_number.wrapping_add(1);
                if write_idx == 0 {
                    super::write_png_chunk(&mut out, b"IDAT", &frame.compressed);
                } else {
                    let mut data = Vec::with_capacity(frame.compressed.len().saturating_add(4));
                    data.extend_from_slice(&sequence_number.to_be_bytes());
                    data.extend_from_slice(&frame.compressed);
                    super::write_png_chunk(&mut out, b"fdAT", &data);
                    sequence_number = sequence_number.wrapping_add(1);
                }
            }
            super::write_png_chunk(&mut out, b"IEND", &[]);
            if out.len() > output_limit {
                return Err("Animated PNG exceeds the project asset size limit".to_owned());
            }
            Ok(out)
        });

        if out.is_err() {
            cancel_requested.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        out
    }

    /// Compatibility wrapper used by callers that do not expose progress or cancellation.
    pub fn encode_numbered_png_sequence(
        inputs: &[SequenceEncodeInput],
        frame_rate: f64,
        output_limit: usize,
    ) -> Result<Vec<u8>, String> {
        encode_numbered_image_sequence_with_progress(
            inputs,
            frame_rate,
            output_limit,
            |_, _| {},
            || false,
        )
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use sequence_encode::{
    SequenceEncodeInput, encode_numbered_image_sequence_with_progress, encode_numbered_png_sequence,
};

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

    #[cfg(not(target_arch = "wasm32"))]
    fn write_test_jpeg(path: &std::path::Path, rgba: &[u8]) {
        let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
        for pixel in rgba.as_chunks::<4>().0 {
            rgb.extend_from_slice(&pixel[..3]);
        }
        image::RgbImage::from_raw(2, 2, rgb)
            .expect("rgb buffer")
            .save_with_format(path, image::ImageFormat::Jpeg)
            .expect("write jpeg");
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn write_test_webp(path: &std::path::Path, rgba: &[u8]) {
        image::RgbaImage::from_raw(2, 2, rgba.to_vec())
            .expect("rgba buffer")
            .save_with_format(path, image::ImageFormat::WebP)
            .expect("write webp");
    }

    fn write_test_apng_frame(
        writer: &mut png::Writer<&mut Vec<u8>>,
        position: [u32; 2],
        size: [u32; 2],
        blend: png::BlendOp,
        dispose: png::DisposeOp,
        rgba: &[u8],
    ) {
        writer.reset_frame_position().expect("reset position");
        writer.reset_frame_dimension().expect("reset dimension");
        writer
            .set_frame_dimension(size[0], size[1])
            .expect("dimension");
        writer
            .set_frame_position(position[0], position[1])
            .expect("position");
        writer.set_blend_op(blend).expect("blend");
        writer.set_dispose_op(dispose).expect("dispose");
        writer.set_frame_delay(1, 30).expect("delay");
        writer.write_image_data(rgba).expect("frame");
    }

    fn composite_test_apng() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, 4, 3);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_animated(4, 0).expect("animated");
            encoder.set_sep_def_img(false).expect("default image");
            encoder.validate_sequence(true);
            let mut writer = encoder.write_header().expect("header");

            let red = [255, 0, 0, 255].repeat(12);
            write_test_apng_frame(
                &mut writer,
                [0, 0],
                [4, 3],
                png::BlendOp::Source,
                png::DisposeOp::None,
                &red,
            );
            let green = [0, 255, 0, 128].repeat(4);
            write_test_apng_frame(
                &mut writer,
                [1, 0],
                [2, 2],
                png::BlendOp::Over,
                png::DisposeOp::Background,
                &green,
            );
            let blue = [0, 0, 255, 96].repeat(2);
            write_test_apng_frame(
                &mut writer,
                [0, 1],
                [1, 2],
                png::BlendOp::Over,
                png::DisposeOp::Previous,
                &blue,
            );
            let yellow = [255, 255, 0, 255];
            write_test_apng_frame(
                &mut writer,
                [3, 2],
                [1, 1],
                png::BlendOp::Source,
                png::DisposeOp::None,
                &yellow,
            );
            writer.finish().expect("finish");
        }
        out
    }

    fn reference_apng_frames(bytes: &[u8]) -> Vec<Vec<u8>> {
        use image::AnimationDecoder;
        let decoder =
            image::codecs::png::PngDecoder::new(std::io::Cursor::new(bytes)).expect("png decoder");
        decoder
            .apng()
            .expect("apng decoder")
            .into_frames()
            .map(|frame| frame.expect("reference frame").into_buffer().into_raw())
            .collect()
    }

    #[test]
    fn timing_parser_rejects_static_and_malformed_png() {
        assert_eq!(parse_apng_timing(&[], MAX_APNG_FRAMES), None);
        assert_eq!(parse_apng_timing(b"not a png", MAX_APNG_FRAMES), None);
    }

    #[test]
    fn keyframe_access_matches_sequential_apng_compositing() {
        let apng = composite_test_apng();
        let reference = reference_apng_frames(&apng);
        assert_eq!(reference.len(), 4);
        let timing = parse_apng_timing(&apng, MAX_APNG_FRAMES).expect("timing");
        assert!(timing.frames[0].keyframe);
        assert!(!timing.frames[1].keyframe);

        for (idx, expected) in reference.iter().enumerate() {
            let decoded = decode_apng_frame(&apng, idx, 16_384).expect("random access decode");
            assert_eq!(
                &decoded.rgba_straight, expected,
                "random-access frame {idx} differs"
            );
        }

        let mut state = None;
        for (idx, expected) in reference.iter().enumerate() {
            let (decoded, next_state) =
                decode_apng_frame_with_state(&apng, &timing, idx, 16_384, state)
                    .expect("forward decode");
            assert_eq!(
                &decoded.rgba_straight, expected,
                "forward frame {idx} differs"
            );
            state = next_state;
        }
    }

    #[test]
    fn full_frame_sequence_random_access_decodes_only_the_requested_frame() {
        let mut out = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut out, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_animated(201, 1).expect("animated");
            encoder.set_sep_def_img(false).expect("default image");
            encoder.set_blend_op(png::BlendOp::Source).expect("blend");
            encoder
                .set_dispose_op(png::DisposeOp::None)
                .expect("dispose");
            encoder.validate_sequence(true);
            let mut writer = encoder.write_header().expect("header");
            for idx in 0..201u8 {
                writer.write_image_data(&[idx, 20, 30, 255]).expect("frame");
            }
            writer.finish().expect("finish");
        }
        let timing = parse_apng_timing(&out, MAX_APNG_FRAMES).expect("timing");
        assert!(timing.frames.iter().all(|frame| frame.keyframe));
        FRAME_PNG_DECODE_COUNT.with(|count| count.set(0));
        let decoded = decode_apng_frame(&out, 200, 16_384).expect("decode frame 200");
        assert_eq!(decoded.rgba_straight, vec![200, 20, 30, 255]);
        FRAME_PNG_DECODE_COUNT.with(|count| assert_eq!(count.get(), 1));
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
        let green = [0, 255, 0, 255].repeat(4);
        let blue = [0, 0, 255, 64].repeat(4);
        let yellow = [255, 255, 0, 128].repeat(4);
        let p1 = dir.0.join("frame_0001.png");
        let p2 = dir.0.join("frame_0002.jpg");
        let p3 = dir.0.join("frame_0003.webp");
        let p5 = dir.0.join("frame_0005.png");
        write_test_png(&p1, &red);
        write_test_jpeg(&p2, &green);
        write_test_webp(&p3, &blue);
        write_test_png(&p5, &yellow);
        let inputs = vec![
            SequenceEncodeInput {
                path: p1,
                number: 1,
            },
            SequenceEncodeInput {
                path: p2,
                number: 2,
            },
            SequenceEncodeInput {
                path: p3,
                number: 3,
            },
            SequenceEncodeInput {
                path: p5,
                number: 5,
            },
        ];
        let apng = encode_numbered_png_sequence(&inputs, 30.0, 1024 * 1024).expect("encode");
        let timing = parse_apng_timing(&apng, MAX_APNG_FRAMES).expect("timing");
        assert_eq!(timing.frame_end_times.len(), 4);
        assert!((timing.total_duration_sec - (5.0 / 30.0)).abs() < 0.002);
        assert_eq!(timing.loop_plays, Some(1));
        assert_eq!(apng_frame_index_at(&timing, 0.0), 0);
        assert_eq!(apng_frame_index_at(&timing, 0.04), 1);
        assert_eq!(apng_frame_index_at(&timing, 0.08), 2);
        assert_eq!(apng_frame_index_at(&timing, 0.12), 2);
        assert_eq!(apng_frame_index_at(&timing, 0.14), 3);
        assert_eq!(apng_frame_index_at(&timing, 10.0), 3);
        let first = decode_apng_frame(&apng, 0, 16_384).expect("decode first");
        let jpeg_frame = decode_apng_frame(&apng, 1, 16_384).expect("decode jpeg");
        let webp_frame = decode_apng_frame(&apng, 2, 16_384).expect("decode webp");
        let last = decode_apng_frame(&apng, 3, 16_384).expect("decode last");
        assert_eq!(first.rgba_straight.as_slice(), red.as_slice());
        assert_eq!(last.rgba_straight.as_slice(), yellow.as_slice());
        assert_eq!((jpeg_frame.width, jpeg_frame.height), (2, 2));
        assert_eq!((webp_frame.width, webp_frame.height), (2, 2));
        assert!(
            jpeg_frame
                .rgba_straight
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[3] == 255)
        );
    }
}
