use super::*;

fn parse_document(
    json_str: &str,
    glb_bin_chunk: Option<&[u8]>,
    external_buffers: &[&[u8]],
) -> Result<MeshData, GltfLoadError> {
    parse_document_with_resolver::<fn(&str) -> Option<Vec<u8>>>(
        json_str,
        glb_bin_chunk,
        external_buffers,
        None,
    )
}

fn parse_document_with_resolver<F>(
    json_str: &str,
    glb_bin_chunk: Option<&[u8]>,
    external_buffers: &[&[u8]],
    mut resolver: Option<F>,
) -> Result<MeshData, GltfLoadError>
where
    F: FnMut(&str) -> Option<Vec<u8>>,
{
    let root = JsonParser::new(json_str).parse_root()?;

    let mut buffers: Vec<Cow<'_, [u8]>> = Vec::new();
    if let Some(buf_arr) = root.get("buffers").and_then(JsonValue::as_array) {
        buffers.reserve(buf_arr.len());
        for (i, buf_val) in buf_arr.iter().enumerate() {
            if let Some(uri) = buf_val.get("uri").and_then(JsonValue::as_str) {
                if uri.starts_with("data:") {
                    buffers.push(Cow::Owned(decode_data_uri(uri)?));
                } else if let Some(resolved) = resolver.as_mut().and_then(|f| f(uri)) {
                    buffers.push(Cow::Owned(resolved));
                } else {
                    buffers.push(Cow::Borrowed(&[])); // Resolved via external_buffers[i]
                }
            } else if i == 0
                && let Some(bin) = glb_bin_chunk
            {
                buffers.push(Cow::Borrowed(bin));
            } else {
                buffers.push(Cow::Borrowed(&[]));
            }
        }
    }

    let mut buffer_views = Vec::new();
    if let Some(bv_arr) = root.get("bufferViews").and_then(JsonValue::as_array) {
        buffer_views.reserve(bv_arr.len());
        for bv in bv_arr {
            let buffer = bv
                .get("buffer")
                .and_then(JsonValue::as_usize)
                .ok_or_else(|| {
                    GltfLoadError::InvalidJson(String::from("bufferView missing buffer"))
                })?;
            let byte_length = bv
                .get("byteLength")
                .and_then(JsonValue::as_usize)
                .ok_or_else(|| {
                    GltfLoadError::InvalidJson(String::from("bufferView missing byteLength"))
                })?;
            let byte_offset = bv
                .get("byteOffset")
                .and_then(JsonValue::as_usize)
                .unwrap_or(0);
            let byte_stride = bv.get("byteStride").and_then(JsonValue::as_usize);
            buffer_views.push(BufferViewInfo {
                buffer,
                byte_offset,
                byte_length,
                byte_stride,
            });
        }
    }

    let mut accessors = Vec::new();
    if let Some(acc_arr) = root.get("accessors").and_then(JsonValue::as_array) {
        accessors.reserve(acc_arr.len());
        for acc in acc_arr {
            let buffer_view = acc
                .get("bufferView")
                .and_then(JsonValue::as_usize)
                .ok_or_else(|| {
                    GltfLoadError::UnsupportedFeature(String::from(
                        "sparse/zero-initialized accessor without bufferView",
                    ))
                })?;
            let byte_offset = acc
                .get("byteOffset")
                .and_then(JsonValue::as_usize)
                .unwrap_or(0);
            let component_type = acc
                .get("componentType")
                .and_then(JsonValue::as_u32)
                .ok_or_else(|| {
                    GltfLoadError::InvalidJson(String::from("accessor missing componentType"))
                })?;
            let count = acc
                .get("count")
                .and_then(JsonValue::as_usize)
                .ok_or_else(|| {
                    GltfLoadError::InvalidJson(String::from("accessor missing count"))
                })?;
            let accessor_type = acc
                .get("type")
                .and_then(JsonValue::as_str)
                .ok_or_else(|| GltfLoadError::InvalidJson(String::from("accessor missing type")))?
                .to_owned();
            let normalized = acc
                .get("normalized")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false);
            accessors.push(AccessorInfo {
                buffer_view,
                byte_offset,
                component_type,
                count,
                accessor_type,
                normalized,
            });
        }
    }

    let doc = GltfDocument {
        root,
        buffers,
        external_buffers,
        buffer_views,
        accessors,
    };
    doc.assemble_scene()
}

fn extract_glb_chunks(bytes: &[u8]) -> Result<(&str, Option<&[u8]>), GltfLoadError> {
    if bytes.len() < 12 {
        return Err(GltfLoadError::InvalidHeader(String::from(
            "buffer shorter than 12-byte GLB header",
        )));
    }
    let magic = read_u32_le(bytes, 0)?;
    if magic != GLB_MAGIC {
        return Err(GltfLoadError::InvalidHeader(format!(
            "bad magic 0x{magic:08X} (expected 0x{GLB_MAGIC:08X})"
        )));
    }
    let version = read_u32_le(bytes, 4)?;
    if version != GLB_VERSION_2 {
        return Err(GltfLoadError::InvalidHeader(format!(
            "unsupported GLB version {version} (expected 2)"
        )));
    }
    let declared_len = read_u32_le(bytes, 8)? as usize;
    if declared_len < 12 || declared_len > bytes.len() {
        return Err(GltfLoadError::InvalidHeader(format!(
            "declared length {declared_len} invalid for {} input bytes",
            bytes.len()
        )));
    }

    let mut offset = 12_usize;
    let mut json_chunk: Option<&[u8]> = None;
    let mut bin_chunk: Option<&[u8]> = None;

    while offset + 8 <= declared_len {
        let chunk_len = read_u32_le(bytes, offset)? as usize;
        let chunk_type = read_u32_le(bytes, offset + 4)?;
        let data_start = offset + 8;
        let data_end = data_start.checked_add(chunk_len).ok_or_else(|| {
            GltfLoadError::InvalidHeader(String::from("GLB chunk length overflow"))
        })?;
        if data_end > declared_len {
            return Err(GltfLoadError::InvalidHeader(format!(
                "GLB chunk at {offset} exceeds declared length {declared_len}"
            )));
        }
        let payload = &bytes[data_start..data_end];
        match chunk_type {
            CHUNK_TYPE_JSON if json_chunk.is_none() => json_chunk = Some(payload),
            CHUNK_TYPE_BIN if bin_chunk.is_none() => bin_chunk = Some(payload),
            _ => {}
        }
        offset = data_end;
    }

    let json_bytes = json_chunk
        .ok_or_else(|| GltfLoadError::InvalidHeader(String::from("GLB missing JSON chunk")))?;
    let json_str = std::str::from_utf8(json_bytes)
        .map_err(|_| GltfLoadError::InvalidJson(String::from("JSON chunk is not valid UTF-8")))?;
    Ok((json_str, bin_chunk))
}

/// Parses a binary glTF 2.0 (`.glb`) container into a [`MeshData`].
pub fn parse_glb(bytes: &[u8]) -> Result<MeshData, GltfLoadError> {
    let (json_str, bin_chunk) = extract_glb_chunks(bytes)?;
    parse_document(json_str, bin_chunk, &[])
}

/// Parses a text glTF 2.0 (`.gltf`) JSON document with optional external buffer slices.
pub fn parse_gltf(json_str: &str, external_buffers: &[&[u8]]) -> Result<MeshData, GltfLoadError> {
    parse_document(json_str, None, external_buffers)
}

/// Auto-detects binary `.glb` (`b"glTF"` magic) or UTF-8 `.gltf` JSON and parses it into a
/// [`MeshData`].
pub fn parse_gltf_or_glb(bytes: &[u8]) -> Result<MeshData, GltfLoadError> {
    if bytes.len() >= 4 && &bytes[..4] == b"glTF" {
        parse_glb(bytes)
    } else {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| GltfLoadError::InvalidJson(String::from("input is not valid UTF-8")))?;
        parse_gltf(text, &[])
    }
}

/// Loads a `.glb` or `.gltf` byte slice into a [`MeshData`].
pub fn load_gltf(bytes: &[u8]) -> Result<MeshData, GltfLoadError> {
    parse_gltf_or_glb(bytes)
}

/// Loads a `.glb` or `.gltf` byte slice, resolving external non-`data:` buffer URIs (such as
/// `"mesh.bin"`) via `resolver`.
pub fn load_gltf_with_resolver<F>(bytes: &[u8], resolver: F) -> Result<MeshData, GltfLoadError>
where
    F: FnMut(&str) -> Option<Vec<u8>>,
{
    if bytes.len() >= 4 && &bytes[..4] == b"glTF" {
        let (json_str, bin_chunk) = extract_glb_chunks(bytes)?;
        parse_document_with_resolver(json_str, bin_chunk, &[], Some(resolver))
    } else {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| GltfLoadError::InvalidJson(String::from("input is not valid UTF-8")))?;
        parse_document_with_resolver(text, None, &[], Some(resolver))
    }
}
