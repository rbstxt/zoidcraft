use serde_json::Value;

use crate::HostError;

/// Largest JSON header accepted in a block. Headers are metadata; bulk bytes belong in data.
pub const MAX_HEADER_BYTES: usize = 1024 * 1024;

/// Encodes the common plugin block format:
/// `u32le JSON length | JSON | zero padding to 4 bytes | binary data`.
pub fn encode_block(header: &Value, data: &[u8]) -> Result<Vec<u8>, HostError> {
    let header_bytes = serde_json::to_vec(header).map_err(|err| {
        HostError::InvalidInput(format!("header is not serializable JSON: {err}"))
    })?;
    if header_bytes.len() > MAX_HEADER_BYTES {
        return Err(HostError::InvalidInput(format!(
            "JSON header is {} bytes, above the {} byte limit",
            header_bytes.len(),
            MAX_HEADER_BYTES
        )));
    }
    let header_len = u32::try_from(header_bytes.len())
        .map_err(|_| HostError::InvalidInput("JSON header does not fit u32".to_owned()))?;
    let padding = (4 - (header_bytes.len() % 4)) % 4;
    let total = 4usize
        .checked_add(header_bytes.len())
        .and_then(|n| n.checked_add(padding))
        .and_then(|n| n.checked_add(data.len()))
        .ok_or_else(|| HostError::InvalidInput("block length overflows usize".to_owned()))?;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&header_len.to_le_bytes());
    out.extend_from_slice(&header_bytes);
    out.resize(4 + header_bytes.len() + padding, 0);
    out.extend_from_slice(data);
    Ok(out)
}

/// Decodes and validates a plugin block, returning its JSON header and binary payload.
///
/// `max_block_bytes` is inclusive and applies to the complete encoded block.
pub fn decode_block(bytes: &[u8], max_block_bytes: usize) -> Result<(Value, Vec<u8>), HostError> {
    if bytes.len() > max_block_bytes {
        return Err(HostError::InvalidOutput(format!(
            "block is {} bytes, above the {} byte limit",
            bytes.len(),
            max_block_bytes
        )));
    }
    if bytes.len() < 4 {
        return Err(HostError::InvalidOutput(format!(
            "truncated block: {} byte(s), need at least 4",
            bytes.len()
        )));
    }
    let header_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if header_len > MAX_HEADER_BYTES {
        return Err(HostError::InvalidOutput(format!(
            "JSON header length {header_len} exceeds the {MAX_HEADER_BYTES} byte limit"
        )));
    }
    let header_end = 4usize.checked_add(header_len).ok_or_else(|| {
        HostError::InvalidOutput("block header length overflows usize".to_owned())
    })?;
    if header_end > bytes.len() {
        return Err(HostError::InvalidOutput(format!(
            "truncated block header: declares {header_len} bytes in a {} byte block",
            bytes.len()
        )));
    }
    let padding = (4 - (header_len % 4)) % 4;
    let data_start = header_end.checked_add(padding).ok_or_else(|| {
        HostError::InvalidOutput("block padding length overflows usize".to_owned())
    })?;
    if data_start > bytes.len() {
        return Err(HostError::InvalidOutput(format!(
            "truncated block padding: need {} bytes, block has {}",
            data_start,
            bytes.len()
        )));
    }
    if bytes[header_end..data_start].iter().any(|b| *b != 0) {
        return Err(HostError::InvalidOutput(
            "block padding bytes must be zero".to_owned(),
        ));
    }
    let header: Value = serde_json::from_slice(&bytes[4..header_end]).map_err(|err| {
        HostError::InvalidOutput(format!("block header is not valid JSON: {err}"))
    })?;
    if !header.is_object() {
        return Err(HostError::InvalidOutput(
            "block header must be a JSON object".to_owned(),
        ));
    }
    Ok((header, bytes[data_start..].to_vec()))
}

/// Returns the user-facing error contained in a plugin output header, if any.
#[must_use]
pub fn plugin_error(header: &Value) -> Option<&str> {
    header.get("error").and_then(Value::as_str)
}
