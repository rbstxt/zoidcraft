use serde_json::{Map, Value, json};

use crate::block::{encode_block, plugin_error};
use crate::{HostError, Output, validation};

/// Maximum vertices accepted from one geometry call (API hard cap).
pub const MAX_GEOMETRY_VERTICES: usize = 4_000_000;
const MAX_AUDIO_CHANNELS: u32 = 64;

/// Borrowed input for one audio plugin call.
#[derive(Debug, Clone, Copy)]
pub struct AudioInput<'a> {
    pub properties: &'a Value,
    pub sample_rate: u32,
    pub channels: u32,
    /// Timeline position in seconds supplied to the plugin.
    pub position: f64,
    /// Interleaved `frames * channels` PCM samples.
    pub samples: &'a [f32],
}

/// Validated command contribution output.
#[derive(Debug, Clone, PartialEq)]
pub struct CommandOutput {
    pub commands: Vec<Value>,
}

/// Validated geometry mesh payload. Arrays are tightly typed versions of the binary layout.
#[derive(Debug, Clone, PartialEq)]
pub struct GeometryMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Option<Vec<[f32; 3]>>,
    pub uvs: Option<Vec<[f32; 2]>>,
    pub colors: Option<Vec<[f32; 4]>>,
    pub indices: Vec<u32>,
}

/// One asset byte range returned by an importer contribution. `name` and `kind` are optional
/// hints the application uses when registering the bytes as a project asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImporterAsset {
    pub bytes: Vec<u8>,
    pub name: Option<String>,
    pub kind: Option<String>,
}

/// Validated importer output. `assets[i]` corresponds to the byte range described by
/// `header.assets[i]` in the plugin output.
#[derive(Debug, Clone, PartialEq)]
pub struct ImporterOutput {
    pub commands: Vec<Value>,
    pub assets: Vec<ImporterAsset>,
}

fn validate_frame_fps(frame: f64, fps: f64) -> Result<(), HostError> {
    if !frame.is_finite() || frame < 0.0 {
        return Err(HostError::InvalidInput(format!(
            "frame must be a finite non-negative number, got {frame}"
        )));
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Err(HostError::InvalidInput(format!(
            "fps must be a finite positive number, got {fps}"
        )));
    }
    Ok(())
}

fn require_object(value: &Value, what: &str) -> Result<(), HostError> {
    if value.is_object() {
        Ok(())
    } else {
        Err(HostError::InvalidInput(format!(
            "{what} must be a JSON object"
        )))
    }
}

/// Encodes a command contribution input block.
pub fn encode_command_input(
    properties: &Value,
    frame: f64,
    fps: f64,
    selection: &Value,
    project: &Value,
) -> Result<Vec<u8>, HostError> {
    validate_frame_fps(frame, fps)?;
    require_object(properties, "properties")?;
    if !selection.is_array() {
        return Err(HostError::InvalidInput(
            "selection must be a JSON array".to_owned(),
        ));
    }
    require_object(project, "project")?;
    encode_block(
        &json!({
            "properties": properties,
            "frame": frame,
            "fps": fps,
            "selection": selection,
            "project": project,
        }),
        &[],
    )
}

/// Encodes a geometry contribution input block.
pub fn encode_geometry_input(
    properties: &Value,
    frame: f64,
    fps: f64,
) -> Result<Vec<u8>, HostError> {
    validate_frame_fps(frame, fps)?;
    require_object(properties, "properties")?;
    encode_block(
        &json!({
            "properties": properties,
            "frame": frame,
            "fps": fps,
        }),
        &[],
    )
}

/// Encodes an importer contribution input block containing the source file bytes.
pub fn encode_importer_input(name: &str, file_bytes: &[u8]) -> Result<Vec<u8>, HostError> {
    if name.is_empty() || name.len() > 1024 {
        return Err(HostError::InvalidInput(
            "importer file name must be 1..=1024 bytes".to_owned(),
        ));
    }
    encode_block(&json!({ "name": name }), file_bytes)
}

fn f32_bytes(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 4);
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

fn validate_audio_layout(sample_rate: u32, channels: u32, frames: usize) -> Result<(), HostError> {
    if sample_rate == 0 {
        return Err(HostError::InvalidInput(
            "sample_rate must be positive".to_owned(),
        ));
    }
    if channels == 0 || channels > MAX_AUDIO_CHANNELS {
        return Err(HostError::InvalidInput(format!(
            "channels must be 1..={MAX_AUDIO_CHANNELS}, got {channels}"
        )));
    }
    let samples = frames
        .checked_mul(channels as usize)
        .ok_or_else(|| HostError::InvalidInput("audio sample count overflows usize".to_owned()))?;
    let bytes = samples
        .checked_mul(4)
        .ok_or_else(|| HostError::InvalidInput("audio byte count overflows usize".to_owned()))?;
    if bytes > i32::MAX as usize {
        return Err(HostError::InvalidInput(
            "audio block exceeds the i32 ABI limit".to_owned(),
        ));
    }
    Ok(())
}

/// Encodes an audio contribution input block from interleaved finite `f32` samples.
pub fn encode_audio_input(input: AudioInput<'_>) -> Result<Vec<u8>, HostError> {
    require_object(input.properties, "properties")?;
    if input.channels == 0 || input.channels > MAX_AUDIO_CHANNELS {
        return Err(HostError::InvalidInput(format!(
            "channels must be 1..={MAX_AUDIO_CHANNELS}, got {}",
            input.channels
        )));
    }
    if !input.samples.len().is_multiple_of(input.channels as usize) {
        return Err(HostError::InvalidInput(format!(
            "sample count {} is not divisible by channel count {}",
            input.samples.len(),
            input.channels
        )));
    }
    if !input.position.is_finite() || input.position < 0.0 {
        return Err(HostError::InvalidInput(format!(
            "position must be finite and non-negative, got {}",
            input.position
        )));
    }
    if input.samples.iter().any(|sample| !sample.is_finite()) {
        return Err(HostError::InvalidInput(
            "audio input samples must all be finite".to_owned(),
        ));
    }
    let frames = input.samples.len() / input.channels as usize;
    validate_audio_layout(input.sample_rate, input.channels, frames)?;
    encode_block(
        &json!({
            "properties": input.properties,
            "sampleRate": input.sample_rate,
            "channels": input.channels,
            "frames": frames,
            "position": input.position,
        }),
        &f32_bytes(input.samples),
    )
}

fn output_header<'a>(output: &'a Output, kind: &str) -> Result<&'a Map<String, Value>, HostError> {
    if let Some(error) = plugin_error(&output.header) {
        return Err(validation(format!(
            "{kind} plugin reported an error: {error}"
        )));
    }
    output
        .header
        .as_object()
        .ok_or_else(|| validation(format!("{kind} output header must be a JSON object")))
}

fn required_array<'a>(
    object: &'a Map<String, Value>,
    key: &str,
    kind: &str,
) -> Result<&'a [Value], HostError> {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| validation(format!("{kind} output header `{key}` must be an array")))
}

fn required_count(object: &Map<String, Value>, key: &str, kind: &str) -> Result<usize, HostError> {
    let value = object.get(key).and_then(Value::as_u64).ok_or_else(|| {
        validation(format!(
            "{kind} output header `{key}` must be a non-negative integer"
        ))
    })?;
    usize::try_from(value)
        .map_err(|_| validation(format!("{kind} output header `{key}` does not fit usize")))
}

/// Validates and decodes a command output block. Binary data is not allowed.
pub fn decode_command_output(output: &Output) -> Result<CommandOutput, HostError> {
    let object = output_header(output, "command")?;
    if !output.data.is_empty() {
        return Err(validation(format!(
            "command output must not contain binary data ({} bytes)",
            output.data.len()
        )));
    }
    Ok(CommandOutput {
        commands: required_array(object, "commands", "command")?.to_vec(),
    })
}

fn read_f32(data: &[u8], offset: usize, what: &str) -> Result<f32, HostError> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| validation(format!("{what} offset overflows usize")))?;
    let bytes: [u8; 4] = data
        .get(offset..end)
        .ok_or_else(|| validation(format!("{what} is truncated")))?
        .try_into()
        .map_err(|_| validation(format!("{what} is truncated")))?;
    Ok(f32::from_le_bytes(bytes))
}

fn read_u32(data: &[u8], offset: usize, what: &str) -> Result<u32, HostError> {
    let end = offset
        .checked_add(4)
        .ok_or_else(|| validation(format!("{what} offset overflows usize")))?;
    let bytes: [u8; 4] = data
        .get(offset..end)
        .ok_or_else(|| validation(format!("{what} is truncated")))?
        .try_into()
        .map_err(|_| validation(format!("{what} is truncated")))?;
    Ok(u32::from_le_bytes(bytes))
}

fn validate_finite(value: f32, what: &str) -> Result<(), HostError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(validation(format!("{what} must be finite, got {value}")))
    }
}

fn checked_data_len(
    vertices: usize,
    indices: usize,
    normals: usize,
    uvs: usize,
    colors: usize,
) -> Result<usize, HostError> {
    let f32_len = |count: usize, components: usize, what: &str| {
        count
            .checked_mul(components)
            .and_then(|n| n.checked_mul(4))
            .ok_or_else(|| validation(format!("{what} byte count overflows usize")))
    };
    let mut total = f32_len(vertices, 3, "positions")?;
    for part in [
        f32_len(normals, 3, "normals")?,
        f32_len(uvs, 2, "uvs")?,
        f32_len(colors, 4, "colors")?,
    ] {
        total = total
            .checked_add(part)
            .ok_or_else(|| validation("geometry float byte count overflows usize"))?;
    }
    let index_bytes = indices
        .checked_mul(4)
        .ok_or_else(|| validation("geometry index byte count overflows usize"))?;
    total
        .checked_add(index_bytes)
        .ok_or_else(|| validation("geometry byte count overflows usize"))
}

/// Validates and decodes a geometry output block.
///
/// Header counts are authoritative: `vertices` is the vertex count; `indices` the index
/// count; `normals`, `uvs`, and `colors` are either zero or exactly the vertex count.
pub fn decode_geometry_output(output: &Output) -> Result<GeometryMesh, HostError> {
    let object = output_header(output, "geometry")?;
    let vertices = required_count(object, "vertices", "geometry")?;
    let indices_len = required_count(object, "indices", "geometry")?;
    let normals_len = required_count(object, "normals", "geometry")?;
    let uvs_len = required_count(object, "uvs", "geometry")?;
    let colors_len = required_count(object, "colors", "geometry")?;

    if vertices > MAX_GEOMETRY_VERTICES {
        return Err(validation(format!(
            "geometry has {vertices} vertices, above the {MAX_GEOMETRY_VERTICES} vertex limit"
        )));
    }
    if indices_len % 3 != 0 {
        return Err(validation(format!(
            "geometry index count {indices_len} is not a multiple of 3"
        )));
    }
    for (key, count) in [
        ("normals", normals_len),
        ("uvs", uvs_len),
        ("colors", colors_len),
    ] {
        if count != 0 && count != vertices {
            return Err(validation(format!(
                "geometry `{key}` count {count} must be 0 or the vertex count {vertices}"
            )));
        }
    }
    let expected_len = checked_data_len(vertices, indices_len, normals_len, uvs_len, colors_len)?;
    if output.data.len() != expected_len {
        return Err(validation(format!(
            "geometry data length {} does not match counts (expected {expected_len} bytes)",
            output.data.len()
        )));
    }

    let mut positions = Vec::with_capacity(vertices);
    let mut offset = 0usize;
    for _ in 0..vertices {
        let mut position = [0.0; 3];
        for component in &mut position {
            *component = read_f32(&output.data, offset, "positions")?;
            validate_finite(*component, "position component")?;
            offset += 4;
        }
        positions.push(position);
    }

    let normals = if normals_len == 0 {
        None
    } else {
        let mut normals = Vec::with_capacity(normals_len);
        for _ in 0..normals_len {
            let mut normal = [0.0; 3];
            for component in &mut normal {
                *component = read_f32(&output.data, offset, "normals")?;
                validate_finite(*component, "normal component")?;
                offset += 4;
            }
            normals.push(normal);
        }
        Some(normals)
    };

    let uvs = if uvs_len == 0 {
        None
    } else {
        let mut uvs = Vec::with_capacity(uvs_len);
        for _ in 0..uvs_len {
            let mut uv = [0.0; 2];
            for component in &mut uv {
                *component = read_f32(&output.data, offset, "uvs")?;
                validate_finite(*component, "uv component")?;
                offset += 4;
            }
            uvs.push(uv);
        }
        Some(uvs)
    };

    let colors = if colors_len == 0 {
        None
    } else {
        let mut colors = Vec::with_capacity(colors_len);
        for _ in 0..colors_len {
            let mut color = [0.0; 4];
            for component in &mut color {
                *component = read_f32(&output.data, offset, "colors")?;
                validate_finite(*component, "color component")?;
                if !(0.0..=1.0).contains(component) {
                    return Err(validation(format!(
                        "color component {} is outside the linear 0..=1 range",
                        *component
                    )));
                }
                offset += 4;
            }
            colors.push(color);
        }
        Some(colors)
    };

    let mut indices = Vec::with_capacity(indices_len);
    for _ in 0..indices_len {
        let index = read_u32(&output.data, offset, "indices")?;
        if index as usize >= vertices {
            return Err(validation(format!(
                "geometry index {index} is outside the vertex range 0..{vertices}"
            )));
        }
        indices.push(index);
        offset += 4;
    }
    if offset != output.data.len() {
        return Err(validation(
            "geometry decoder did not consume all data".to_owned(),
        ));
    }

    Ok(GeometryMesh {
        positions,
        normals,
        uvs,
        colors,
        indices,
    })
}

/// Validates one importer asset table entry. Entries are either a plain byte length or an
/// object `{ "length": N, "name": "file.png", "kind": "image" }` with optional metadata.
fn importer_asset_entry(
    value: &Value,
) -> Result<(usize, Option<String>, Option<String>), HostError> {
    if let Some(len_u64) = value.as_u64() {
        let len = usize::try_from(len_u64)
            .map_err(|_| validation("importer asset length does not fit usize".to_owned()))?;
        return Ok((len, None, None));
    }
    let object = value.as_object().ok_or_else(|| {
        validation("importer asset entries must be lengths or objects".to_owned())
    })?;
    let len_u64 = object
        .get("length")
        .and_then(Value::as_u64)
        .ok_or_else(|| {
            validation("importer asset entry `length` must be a non-negative integer".to_owned())
        })?;
    let len = usize::try_from(len_u64)
        .map_err(|_| validation("importer asset length does not fit usize".to_owned()))?;
    let name = match object.get("name") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.len() <= 1024 => Some(s.clone()),
        Some(_) => {
            return Err(validation(
                "importer asset entry `name` must be a string of at most 1024 bytes".to_owned(),
            ));
        }
    };
    let kind = match object.get("kind") {
        None | Some(Value::Null) => None,
        Some(Value::String(s))
            if matches!(
                s.as_str(),
                "image" | "font" | "geometry" | "av" | "shader" | "misc"
            ) =>
        {
            Some(s.clone())
        }
        Some(_) => {
            return Err(validation(
                "importer asset entry `kind` must be image, font, geometry, av, shader or misc"
                    .to_owned(),
            ));
        }
    };
    Ok((len, name, kind))
}

/// Validates and decodes an importer output block.
pub fn decode_importer_output(output: &Output) -> Result<ImporterOutput, HostError> {
    let object = output_header(output, "importer")?;
    let commands = required_array(object, "commands", "importer")?.to_vec();
    let asset_entries = required_array(object, "assets", "importer")?;
    if asset_entries.len() > 1024 {
        return Err(validation(format!(
            "importer returned {} assets, above the 1024 asset limit",
            asset_entries.len()
        )));
    }
    let mut entries = Vec::with_capacity(asset_entries.len());
    let mut total = 0usize;
    for value in asset_entries {
        let entry = importer_asset_entry(value)?;
        total = total
            .checked_add(entry.0)
            .ok_or_else(|| validation("importer asset byte count overflows usize"))?;
        entries.push(entry);
    }
    if total != output.data.len() {
        return Err(validation(format!(
            "importer asset lengths sum to {total} bytes but data has {} bytes",
            output.data.len()
        )));
    }
    let mut assets = Vec::with_capacity(entries.len());
    let mut offset = 0usize;
    for (len, name, kind) in entries {
        let end = offset + len;
        assets.push(ImporterAsset {
            bytes: output.data[offset..end].to_vec(),
            name,
            kind,
        });
        offset = end;
    }
    Ok(ImporterOutput { commands, assets })
}

fn header_number_exact(
    object: &Map<String, Value>,
    key: &str,
    expected: u64,
) -> Result<(), HostError> {
    let actual = object.get(key).and_then(Value::as_u64).ok_or_else(|| {
        validation(format!(
            "audio output header `{key}` must be a non-negative integer"
        ))
    })?;
    if actual != expected {
        return Err(validation(format!(
            "audio output `{key}` is {actual}, expected {expected}"
        )));
    }
    Ok(())
}

/// Validates and decodes an audio output block into interleaved `f32` samples.
///
/// `sample_rate`, `channels`, and `frames` are the input layout and must be preserved.
pub fn decode_audio_output(
    output: &Output,
    sample_rate: u32,
    channels: u32,
    frames: usize,
) -> Result<Vec<f32>, HostError> {
    validate_audio_layout(sample_rate, channels, frames)
        .map_err(|err| validation(err.to_string()))?;
    let object = output_header(output, "audio")?;
    if !object.get("properties").is_some_and(Value::is_object) {
        return Err(validation(
            "audio output header `properties` must be an object".to_owned(),
        ));
    }
    header_number_exact(object, "sampleRate", u64::from(sample_rate))?;
    header_number_exact(object, "channels", u64::from(channels))?;
    let frames_u64 = u64::try_from(frames)
        .map_err(|_| validation("audio frame count does not fit u64".to_owned()))?;
    header_number_exact(object, "frames", frames_u64)?;
    if !object
        .get("position")
        .and_then(Value::as_f64)
        .is_some_and(f64::is_finite)
    {
        return Err(validation(
            "audio output header `position` must be finite".to_owned(),
        ));
    }
    let sample_count = frames
        .checked_mul(channels as usize)
        .ok_or_else(|| validation("audio sample count overflows usize".to_owned()))?;
    let expected_bytes = sample_count
        .checked_mul(4)
        .ok_or_else(|| validation("audio byte count overflows usize".to_owned()))?;
    if output.data.len() != expected_bytes {
        return Err(validation(format!(
            "audio data length {} does not match layout (expected {expected_bytes} bytes)",
            output.data.len()
        )));
    }
    let mut samples = Vec::with_capacity(sample_count);
    for index in 0..sample_count {
        let sample = read_f32(&output.data, index * 4, "audio samples")?;
        validate_finite(sample, "audio sample")?;
        samples.push(sample);
    }
    Ok(samples)
}
