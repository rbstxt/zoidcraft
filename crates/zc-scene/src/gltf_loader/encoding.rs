use super::*;

const B64_WS: u8 = 0xFD;
const B64_PAD: u8 = 0xFE;
const B64_INVALID: u8 = 0xFF;

const B64_LUT: [u8; 256] = {
    let mut t = [B64_INVALID; 256];
    let mut i = 0;
    while i < 26 {
        t[(b'A' as usize) + i] = i as u8;
        t[(b'a' as usize) + i] = (i + 26) as u8;
        i += 1;
    }
    let mut d = 0;
    while d < 10 {
        t[(b'0' as usize) + d] = (d + 52) as u8;
        d += 1;
    }
    t[b'+' as usize] = 62;
    t[b'-' as usize] = 62;
    t[b'/' as usize] = 63;
    t[b'_' as usize] = 63;
    t[b'=' as usize] = B64_PAD;
    t[b' ' as usize] = B64_WS;
    t[b'\t' as usize] = B64_WS;
    t[b'\r' as usize] = B64_WS;
    t[b'\n' as usize] = B64_WS;
    t
};

pub(super) fn decode_base64(input: &str) -> Result<Vec<u8>, GltfLoadError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    let mut buf = [0_u8; 4];
    let mut count = 0_usize;
    let mut pad = 0_usize;
    let mut i = 0_usize;

    while i < bytes.len() {
        if count == 0 && pad == 0 {
            while i + 4 <= bytes.len() {
                let v0 = B64_LUT[usize::from(bytes[i])];
                let v1 = B64_LUT[usize::from(bytes[i + 1])];
                let v2 = B64_LUT[usize::from(bytes[i + 2])];
                let v3 = B64_LUT[usize::from(bytes[i + 3])];
                if (v0 | v1 | v2 | v3) >= 64 {
                    break;
                }
                let n = (u32::from(v0) << 18)
                    | (u32::from(v1) << 12)
                    | (u32::from(v2) << 6)
                    | u32::from(v3);
                out.extend_from_slice(&[
                    ((n >> 16) & 0xFF) as u8,
                    ((n >> 8) & 0xFF) as u8,
                    (n & 0xFF) as u8,
                ]);
                i += 4;
            }
            if i >= bytes.len() {
                break;
            }
        }

        let b = bytes[i];
        i += 1;
        let val = B64_LUT[usize::from(b)];
        if val == B64_WS {
            continue;
        }
        if val == B64_PAD {
            buf[count] = 0;
            count += 1;
            pad += 1;
        } else if val < 64 {
            if pad > 0 {
                return Err(GltfLoadError::InvalidDataUri(String::from(
                    "unexpected byte after base64 padding",
                )));
            }
            buf[count] = val;
            count += 1;
        } else {
            return Err(GltfLoadError::InvalidDataUri(format!(
                "invalid base64 byte 0x{b:02X}"
            )));
        }
        if count == 4 {
            let n = (u32::from(buf[0]) << 18)
                | (u32::from(buf[1]) << 12)
                | (u32::from(buf[2]) << 6)
                | u32::from(buf[3]);
            out.push(((n >> 16) & 0xFF) as u8);
            if pad < 2 {
                out.push(((n >> 8) & 0xFF) as u8);
            }
            if pad == 0 {
                out.push((n & 0xFF) as u8);
            }
            count = 0;
            pad = 0;
        }
    }
    if count != 0 {
        return Err(GltfLoadError::InvalidDataUri(String::from(
            "unaligned base64 length",
        )));
    }
    Ok(out)
}

pub(super) fn decode_data_uri(uri: &str) -> Result<Vec<u8>, GltfLoadError> {
    let rest = uri.strip_prefix("data:").ok_or_else(|| {
        GltfLoadError::InvalidDataUri(String::from("URI does not start with data:"))
    })?;
    let (meta, payload) = rest.split_once(',').ok_or_else(|| {
        GltfLoadError::InvalidDataUri(String::from("missing comma separator in data URI"))
    })?;
    if !meta.to_ascii_lowercase().contains(";base64") {
        return Err(GltfLoadError::UnsupportedFeature(String::from(
            "only base64 data URIs are supported",
        )));
    }
    decode_base64(payload)
}

/* ----------------------------------------------------- Buffer / Accessors */

pub(super) fn read_u32_le(bytes: &[u8], offset: usize) -> Result<u32, GltfLoadError> {
    let slice = bytes.get(offset..offset + 4).ok_or_else(|| {
        GltfLoadError::InvalidBuffer(format!("read u32 out of bounds at {offset}"))
    })?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

pub(super) fn read_u16_le(bytes: &[u8], offset: usize) -> Result<u16, GltfLoadError> {
    let slice = bytes.get(offset..offset + 2).ok_or_else(|| {
        GltfLoadError::InvalidBuffer(format!("read u16 out of bounds at {offset}"))
    })?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

pub(super) fn read_f32_le(bytes: &[u8], offset: usize) -> Result<f32, GltfLoadError> {
    let slice = bytes.get(offset..offset + 4).ok_or_else(|| {
        GltfLoadError::InvalidBuffer(format!("read f32 out of bounds at {offset}"))
    })?;
    let v = f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]);
    if !v.is_finite() {
        return Err(GltfLoadError::InvalidBuffer(format!(
            "non-finite f32 at offset {offset}"
        )));
    }
    Ok(v)
}
