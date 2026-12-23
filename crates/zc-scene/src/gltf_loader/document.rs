use super::*;

pub(crate) struct GltfDocument<'a> {
    pub(crate) root: JsonValue,
    pub(crate) buffers: Vec<Cow<'a, [u8]>>,
    pub(crate) external_buffers: &'a [&'a [u8]],
    pub(crate) buffer_views: Vec<BufferViewInfo>,
    pub(crate) accessors: Vec<AccessorInfo>,
}

impl<'a> GltfDocument<'a> {
    pub(crate) fn buffer_bytes(&self, index: usize) -> Result<&[u8], GltfLoadError> {
        if let Some(buf) = self.buffers.get(index)
            && !buf.is_empty()
        {
            return Ok(buf.as_ref());
        }
        if let Some(ext) = self.external_buffers.get(index) {
            return Ok(ext);
        }
        Err(GltfLoadError::InvalidBuffer(format!(
            "missing buffer {index}"
        )))
    }

    pub(crate) fn accessor_slice_params(
        &self,
        accessor_idx: usize,
        expected_type: &str,
        max_count: usize,
    ) -> Result<AccessorSlice<'_>, GltfLoadError> {
        let acc = self.accessors.get(accessor_idx).ok_or_else(|| {
            GltfLoadError::InvalidBuffer(format!("accessor {accessor_idx} out of bounds"))
        })?;
        if acc.count > max_count {
            return Err(GltfLoadError::InvalidJson(format!(
                "accessor {accessor_idx} count {} exceeds maximum budget of {max_count}",
                acc.count
            )));
        }
        if acc.accessor_type != expected_type {
            return Err(GltfLoadError::InvalidBuffer(format!(
                "accessor {accessor_idx}: expected {expected_type}, got {}",
                acc.accessor_type
            )));
        }
        let bv = self.buffer_views.get(acc.buffer_view).ok_or_else(|| {
            GltfLoadError::InvalidBuffer(format!("bufferView {} out of bounds", acc.buffer_view))
        })?;
        let raw = self.buffer_bytes(bv.buffer)?;
        let elem_size = component_size(acc.component_type)? * type_components(&acc.accessor_type)?;
        let stride = bv.byte_stride.unwrap_or(elem_size);
        if stride < elem_size {
            return Err(GltfLoadError::InvalidBuffer(format!(
                "bufferView {} byteStride {stride} < element size {elem_size}",
                acc.buffer_view
            )));
        }
        let bv_end = bv
            .byte_offset
            .checked_add(bv.byte_length)
            .ok_or_else(|| GltfLoadError::InvalidBuffer(String::from("bufferView overflow")))?;
        if bv_end > raw.len() {
            return Err(GltfLoadError::InvalidBuffer(format!(
                "bufferView {} exceeds buffer length",
                acc.buffer_view
            )));
        }
        let view_slice = &raw[bv.byte_offset..bv_end];
        if acc.count > 0 {
            let last_end = acc
                .byte_offset
                .checked_add(
                    (acc.count - 1)
                        .checked_mul(stride)
                        .and_then(|v| v.checked_add(elem_size))
                        .ok_or_else(|| {
                            GltfLoadError::InvalidBuffer(String::from("accessor span overflow"))
                        })?,
                )
                .ok_or_else(|| GltfLoadError::InvalidBuffer(String::from("accessor overflow")))?;
            if last_end > view_slice.len() {
                return Err(GltfLoadError::InvalidBuffer(format!(
                    "accessor {accessor_idx} exceeds bufferView bounds"
                )));
            }
        }
        Ok(AccessorSlice {
            bytes: view_slice,
            base: acc.byte_offset,
            stride,
            count: acc.count,
            component_type: acc.component_type,
            normalized: acc.normalized,
        })
    }

    pub(crate) fn read_vec3_f32(
        &self,
        accessor_idx: usize,
    ) -> Result<Vec<[f32; 3]>, GltfLoadError> {
        let s = self.accessor_slice_params(accessor_idx, "VEC3", MAX_TOTAL_VERTICES)?;
        if s.component_type != COMP_FLOAT {
            return Err(GltfLoadError::UnsupportedFeature(format!(
                "VEC3 accessor {accessor_idx} requires f32 (5126), got {}",
                s.component_type
            )));
        }
        let mut out = Vec::with_capacity(s.count);
        if s.stride == 12 {
            let slice = &s.bytes[s.base..s.base + s.count * 12];
            for (i, chunk) in slice.as_chunks::<12>().0.iter().enumerate() {
                let x = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                let y = f32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
                let z = f32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]);
                if !x.is_finite() || !y.is_finite() || !z.is_finite() {
                    return Err(GltfLoadError::InvalidBuffer(format!(
                        "non-finite f32 at offset {}",
                        s.base + i * 12
                    )));
                }
                out.push([x, y, z]);
            }
        } else {
            for i in 0..s.count {
                let off = s.base + i * s.stride;
                out.push([
                    read_f32_le(s.bytes, off)?,
                    read_f32_le(s.bytes, off + 4)?,
                    read_f32_le(s.bytes, off + 8)?,
                ]);
            }
        }
        Ok(out)
    }

    pub(crate) fn read_vec2_f32(
        &self,
        accessor_idx: usize,
    ) -> Result<Vec<[f32; 2]>, GltfLoadError> {
        let s = self.accessor_slice_params(accessor_idx, "VEC2", MAX_TOTAL_VERTICES)?;
        let mut out = Vec::with_capacity(s.count);
        match s.component_type {
            COMP_FLOAT if s.stride == 8 => {
                let slice = &s.bytes[s.base..s.base + s.count * 8];
                for (i, chunk) in slice.as_chunks::<8>().0.iter().enumerate() {
                    let u = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                    let v = f32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
                    if !u.is_finite() || !v.is_finite() {
                        return Err(GltfLoadError::InvalidBuffer(format!(
                            "non-finite f32 at offset {}",
                            s.base + i * 8
                        )));
                    }
                    out.push([u, v]);
                }
            }
            COMP_FLOAT => {
                for i in 0..s.count {
                    let off = s.base + i * s.stride;
                    out.push([read_f32_le(s.bytes, off)?, read_f32_le(s.bytes, off + 4)?]);
                }
            }
            COMP_UNSIGNED_BYTE if s.normalized => {
                const INV_255: f32 = 1.0 / 255.0;
                for i in 0..s.count {
                    let off = s.base + i * s.stride;
                    out.push([
                        f32::from(s.bytes[off]) * INV_255,
                        f32::from(s.bytes[off + 1]) * INV_255,
                    ]);
                }
            }
            COMP_UNSIGNED_SHORT if s.normalized => {
                const INV_65535: f32 = 1.0 / 65535.0;
                for i in 0..s.count {
                    let off = s.base + i * s.stride;
                    out.push([
                        f32::from(read_u16_le(s.bytes, off)?) * INV_65535,
                        f32::from(read_u16_le(s.bytes, off + 2)?) * INV_65535,
                    ]);
                }
            }
            other => {
                return Err(GltfLoadError::UnsupportedFeature(format!(
                    "unsupported TEXCOORD_0 componentType {other} (normalized={})",
                    s.normalized
                )));
            }
        }
        Ok(out)
    }

    pub(crate) fn read_color0(&self, accessor_idx: usize) -> Result<Vec<[f32; 4]>, GltfLoadError> {
        let acc = self.accessors.get(accessor_idx).ok_or_else(|| {
            GltfLoadError::InvalidBuffer(format!("accessor {accessor_idx} out of bounds"))
        })?;
        let is_vec4 = match acc.accessor_type.as_str() {
            "VEC3" => false,
            "VEC4" => true,
            other => {
                return Err(GltfLoadError::UnsupportedFeature(format!(
                    "unsupported COLOR_0 accessor type '{other}' (expected VEC3 or VEC4)"
                )));
            }
        };
        let expected_type = if is_vec4 { "VEC4" } else { "VEC3" };
        let s = self.accessor_slice_params(accessor_idx, expected_type, MAX_TOTAL_VERTICES)?;
        let mut out = Vec::with_capacity(s.count);
        match s.component_type {
            COMP_FLOAT => {
                for i in 0..s.count {
                    let off = s.base + i * s.stride;
                    out.push([
                        read_f32_le(s.bytes, off)?,
                        read_f32_le(s.bytes, off + 4)?,
                        read_f32_le(s.bytes, off + 8)?,
                        if is_vec4 {
                            read_f32_le(s.bytes, off + 12)?
                        } else {
                            1.0
                        },
                    ]);
                }
            }
            COMP_UNSIGNED_BYTE => {
                const INV_255: f32 = 1.0 / 255.0;
                for i in 0..s.count {
                    let off = s.base + i * s.stride;
                    out.push([
                        f32::from(s.bytes[off]) * INV_255,
                        f32::from(s.bytes[off + 1]) * INV_255,
                        f32::from(s.bytes[off + 2]) * INV_255,
                        if is_vec4 {
                            f32::from(s.bytes[off + 3]) * INV_255
                        } else {
                            1.0
                        },
                    ]);
                }
            }
            COMP_UNSIGNED_SHORT => {
                const INV_65535: f32 = 1.0 / 65535.0;
                for i in 0..s.count {
                    let off = s.base + i * s.stride;
                    out.push([
                        f32::from(read_u16_le(s.bytes, off)?) * INV_65535,
                        f32::from(read_u16_le(s.bytes, off + 2)?) * INV_65535,
                        f32::from(read_u16_le(s.bytes, off + 4)?) * INV_65535,
                        if is_vec4 {
                            f32::from(read_u16_le(s.bytes, off + 6)?) * INV_65535
                        } else {
                            1.0
                        },
                    ]);
                }
            }
            other => {
                return Err(GltfLoadError::UnsupportedFeature(format!(
                    "unsupported COLOR_0 componentType {other}"
                )));
            }
        }
        Ok(out)
    }

    pub(crate) fn material_base_color_factor(&self, material_idx: usize) -> Option<[f32; 4]> {
        let mat = self
            .root
            .get("materials")
            .and_then(JsonValue::as_array)?
            .get(material_idx)?;
        let factor_arr = mat
            .get("pbrMetallicRoughness")
            .and_then(|pbr| pbr.get("baseColorFactor"))
            .or_else(|| {
                mat.get("extensions")
                    .and_then(|ext| ext.get("KHR_materials_pbrSpecularGlossiness"))
                    .and_then(|sg| sg.get("diffuseFactor"))
            })
            .and_then(JsonValue::as_array)?;
        if factor_arr.len() < 3 {
            return None;
        }
        let r = factor_arr[0].as_f64()? as f32;
        let g = factor_arr[1].as_f64()? as f32;
        let b = factor_arr[2].as_f64()? as f32;
        let a = factor_arr
            .get(3)
            .and_then(JsonValue::as_f64)
            .map_or(1.0_f32, |v| v as f32);
        Some([r, g, b, a])
    }

    pub(crate) fn read_indices(&self, accessor_idx: usize) -> Result<Vec<u32>, GltfLoadError> {
        let s = self.accessor_slice_params(accessor_idx, "SCALAR", MAX_TOTAL_INDICES)?;
        let mut out = Vec::with_capacity(s.count);
        match s.component_type {
            COMP_UNSIGNED_BYTE if s.stride == 1 => {
                out.extend(
                    s.bytes[s.base..s.base + s.count]
                        .iter()
                        .map(|&b| u32::from(b)),
                );
            }
            COMP_UNSIGNED_BYTE => {
                for i in 0..s.count {
                    out.push(u32::from(s.bytes[s.base + i * s.stride]));
                }
            }
            COMP_UNSIGNED_SHORT if s.stride == 2 => {
                let slice = &s.bytes[s.base..s.base + s.count * 2];
                out.extend(
                    slice
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|&c| u32::from(u16::from_le_bytes(c))),
                );
            }
            COMP_UNSIGNED_SHORT => {
                for i in 0..s.count {
                    out.push(u32::from(read_u16_le(s.bytes, s.base + i * s.stride)?));
                }
            }
            COMP_UNSIGNED_INT if s.stride == 4 => {
                let slice = &s.bytes[s.base..s.base + s.count * 4];
                out.extend(
                    slice
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .map(|&c| u32::from_le_bytes(c)),
                );
            }
            COMP_UNSIGNED_INT => {
                for i in 0..s.count {
                    out.push(read_u32_le(s.bytes, s.base + i * s.stride)?);
                }
            }
            other => {
                return Err(GltfLoadError::InvalidBuffer(format!(
                    "invalid index componentType {other}"
                )));
            }
        }
        Ok(out)
    }

    pub(crate) fn build_mesh(
        &self,
        mesh_idx: usize,
        existing_vertices: usize,
        existing_indices: usize,
    ) -> Result<MeshData, GltfLoadError> {
        let meshes = self
            .root
            .get("meshes")
            .and_then(JsonValue::as_array)
            .ok_or(GltfLoadError::EmptyMesh)?;
        let mesh_obj = meshes.get(mesh_idx).ok_or_else(|| {
            GltfLoadError::InvalidJson(format!("mesh index {mesh_idx} out of bounds"))
        })?;
        let primitives = mesh_obj
            .get("primitives")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| {
                GltfLoadError::InvalidJson(format!("mesh {mesh_idx} missing primitives"))
            })?;

        let mut combined = MeshData::empty();

        for prim in primitives {
            let mode = prim
                .get("mode")
                .and_then(JsonValue::as_u32)
                .unwrap_or(MODE_TRIANGLES);
            if !matches!(
                mode,
                MODE_TRIANGLES | MODE_TRIANGLE_STRIP | MODE_TRIANGLE_FAN
            ) {
                continue;
            }
            let attrs = prim.get("attributes").ok_or_else(|| {
                GltfLoadError::InvalidJson(String::from("primitive missing attributes"))
            })?;
            let Some(pos_acc) = attrs.get("POSITION").and_then(JsonValue::as_usize) else {
                continue;
            };
            let pos_count = self
                .accessors
                .get(pos_acc)
                .ok_or_else(|| {
                    GltfLoadError::InvalidBuffer(format!("accessor {pos_acc} out of bounds"))
                })?
                .count;
            let projected_verts = existing_vertices
                .checked_add(combined.vertices.len())
                .and_then(|v| v.checked_add(pos_count))
                .ok_or_else(|| {
                    GltfLoadError::InvalidJson(format!(
                        "glTF scene exceeds maximum vertex budget of {MAX_TOTAL_VERTICES}"
                    ))
                })?;
            if projected_verts > MAX_TOTAL_VERTICES {
                return Err(GltfLoadError::InvalidJson(format!(
                    "glTF scene exceeds maximum vertex budget of {MAX_TOTAL_VERTICES}"
                )));
            }

            let raw_index_count =
                if let Some(i_acc) = prim.get("indices").and_then(JsonValue::as_usize) {
                    let count = self
                        .accessors
                        .get(i_acc)
                        .ok_or_else(|| {
                            GltfLoadError::InvalidBuffer(format!("accessor {i_acc} out of bounds"))
                        })?
                        .count;
                    if count > MAX_TOTAL_INDICES {
                        return Err(GltfLoadError::InvalidJson(format!(
                            "glTF scene exceeds maximum index budget of {MAX_TOTAL_INDICES}"
                        )));
                    }
                    count
                } else {
                    pos_count
                };
            let est_tri_indices = match mode {
                MODE_TRIANGLES => (raw_index_count / 3).saturating_mul(3),
                MODE_TRIANGLE_STRIP | MODE_TRIANGLE_FAN => {
                    raw_index_count.saturating_sub(2).saturating_mul(3)
                }
                _ => 0,
            };
            let projected_indices = existing_indices
                .checked_add(combined.indices.len())
                .and_then(|v| v.checked_add(est_tri_indices))
                .ok_or_else(|| {
                    GltfLoadError::InvalidJson(format!(
                        "glTF scene exceeds maximum index budget of {MAX_TOTAL_INDICES}"
                    ))
                })?;
            if projected_indices > MAX_TOTAL_INDICES {
                return Err(GltfLoadError::InvalidJson(format!(
                    "glTF scene exceeds maximum index budget of {MAX_TOTAL_INDICES}"
                )));
            }

            let positions = self.read_vec3_f32(pos_acc)?;
            if positions.is_empty() {
                continue;
            }

            let normals = if let Some(n_acc) = attrs.get("NORMAL").and_then(JsonValue::as_usize) {
                let n_count = self
                    .accessors
                    .get(n_acc)
                    .ok_or_else(|| {
                        GltfLoadError::InvalidBuffer(format!("accessor {n_acc} out of bounds"))
                    })?
                    .count;
                if n_count > MAX_TOTAL_VERTICES {
                    return Err(GltfLoadError::InvalidJson(format!(
                        "NORMAL accessor {n_acc} count {n_count} exceeds maximum vertex budget of {MAX_TOTAL_VERTICES}"
                    )));
                }
                if n_count != positions.len() {
                    return Err(GltfLoadError::InvalidBuffer(String::from(
                        "NORMAL count does not match POSITION count",
                    )));
                }
                Some(self.read_vec3_f32(n_acc)?)
            } else {
                None
            };

            let uvs = if let Some(uv_acc) = attrs.get("TEXCOORD_0").and_then(JsonValue::as_usize) {
                let uv_count = self
                    .accessors
                    .get(uv_acc)
                    .ok_or_else(|| {
                        GltfLoadError::InvalidBuffer(format!("accessor {uv_acc} out of bounds"))
                    })?
                    .count;
                if uv_count > MAX_TOTAL_VERTICES {
                    return Err(GltfLoadError::InvalidJson(format!(
                        "TEXCOORD_0 accessor {uv_acc} count {uv_count} exceeds maximum vertex budget of {MAX_TOTAL_VERTICES}"
                    )));
                }
                if uv_count != positions.len() {
                    return Err(GltfLoadError::InvalidBuffer(String::from(
                        "TEXCOORD_0 count does not match POSITION count",
                    )));
                }
                Some(self.read_vec2_f32(uv_acc)?)
            } else {
                None
            };

            let color0 = if let Some(c_acc) = attrs.get("COLOR_0").and_then(JsonValue::as_usize) {
                let c_count = self
                    .accessors
                    .get(c_acc)
                    .ok_or_else(|| {
                        GltfLoadError::InvalidBuffer(format!("accessor {c_acc} out of bounds"))
                    })?
                    .count;
                if c_count > MAX_TOTAL_VERTICES {
                    return Err(GltfLoadError::InvalidJson(format!(
                        "COLOR_0 accessor {c_acc} count {c_count} exceeds maximum vertex budget of {MAX_TOTAL_VERTICES}"
                    )));
                }
                if c_count != positions.len() {
                    return Err(GltfLoadError::InvalidBuffer(String::from(
                        "COLOR_0 count does not match POSITION count",
                    )));
                }
                Some(self.read_color0(c_acc)?)
            } else {
                None
            };

            let mut raw_indices: Vec<u32> =
                if let Some(i_acc) = prim.get("indices").and_then(JsonValue::as_usize) {
                    self.read_indices(i_acc)?
                } else {
                    (0..positions.len() as u32).collect()
                };

            let vcount = positions.len() as u32;
            for &idx in &raw_indices {
                if idx >= vcount {
                    return Err(GltfLoadError::InvalidBuffer(format!(
                        "index {idx} exceeds vertex count {vcount}"
                    )));
                }
            }

            let tri_indices = match mode {
                MODE_TRIANGLES => {
                    let usable = (raw_indices.len() / 3) * 3;
                    raw_indices.truncate(usable);
                    raw_indices
                }
                MODE_TRIANGLE_STRIP => {
                    let tri_cap = raw_indices.len().saturating_sub(2).saturating_mul(3);
                    let mut out_idx = Vec::with_capacity(tri_cap);
                    for k in 0..raw_indices.len().saturating_sub(2) {
                        if k % 2 == 0 {
                            out_idx.extend_from_slice(&[
                                raw_indices[k],
                                raw_indices[k + 1],
                                raw_indices[k + 2],
                            ]);
                        } else {
                            out_idx.extend_from_slice(&[
                                raw_indices[k],
                                raw_indices[k + 2],
                                raw_indices[k + 1],
                            ]);
                        }
                    }
                    out_idx
                }
                MODE_TRIANGLE_FAN if raw_indices.len() >= 3 => {
                    let tri_cap = raw_indices.len().saturating_sub(2).saturating_mul(3);
                    let mut out_idx = Vec::with_capacity(tri_cap);
                    let root_i = raw_indices[0];
                    for k in 1..(raw_indices.len() - 1) {
                        out_idx.extend_from_slice(&[root_i, raw_indices[k], raw_indices[k + 1]]);
                    }
                    out_idx
                }
                _ => Vec::new(),
            };

            if tri_indices.len() < 3 {
                continue;
            }

            let material_idx = prim.get("material").and_then(JsonValue::as_usize);
            let material_slot = material_idx.map_or(0, |idx| idx as u32);
            let base_color_factor =
                material_idx.and_then(|idx| self.material_base_color_factor(idx));

            let mut vertices = Vec::with_capacity(positions.len());
            for (vi, &pos) in positions.iter().enumerate() {
                let n = if let Some(ref ns) = normals {
                    let nv = Vec3::from_array(ns[vi]);
                    let len_sq = nv.length_squared();
                    if (len_sq - 1.0).abs() <= 1e-6 {
                        ns[vi]
                    } else if len_sq > 1e-12 {
                        (nv / len_sq.sqrt()).to_array()
                    } else {
                        [0.0, 0.0, 1.0]
                    }
                } else {
                    [0.0, 0.0, 1.0]
                };
                let uv = uvs.as_ref().map_or([0.0, 0.0], |ts| ts[vi]);
                vertices.push(Vertex3D::new(pos, n, uv, material_slot));
            }

            let mut prim_mesh = match (color0, base_color_factor) {
                (Some(mut cols), Some(factor)) => {
                    for c in &mut cols {
                        c[0] *= factor[0];
                        c[1] *= factor[1];
                        c[2] *= factor[2];
                        c[3] *= factor[3];
                    }
                    MeshData::with_colors(vertices, tri_indices, cols)
                }
                (Some(cols), None) => MeshData::with_colors(vertices, tri_indices, cols),
                (None, Some(factor)) => {
                    let cols = vec![factor; vertices.len()];
                    MeshData::with_colors(vertices, tri_indices, cols)
                }
                (None, None) => MeshData::new(vertices, tri_indices),
            };
            if normals.is_none() {
                prim_mesh.compute_smooth_normals();
            }
            if combined.vertices.is_empty() {
                combined = prim_mesh;
            } else {
                combined.merge(&prim_mesh);
            }
        }

        Ok(combined)
    }

    pub(crate) fn node_local_matrix(node: &JsonValue) -> Result<Mat4, GltfLoadError> {
        if let Some(mat_arr) = node.get("matrix").and_then(JsonValue::as_array) {
            if mat_arr.len() != 16 {
                return Err(GltfLoadError::InvalidJson(String::from(
                    "node matrix must have 16 elements",
                )));
            }
            let mut cols = [0.0_f32; 16];
            for (i, item) in mat_arr.iter().enumerate() {
                cols[i] = item.as_f64().ok_or_else(|| {
                    GltfLoadError::InvalidJson(String::from("non-numeric matrix element"))
                })? as f32;
            }
            return Ok(Mat4::from_cols_array(&cols));
        }

        let translation = if let Some(arr) = node.get("translation").and_then(JsonValue::as_array) {
            if arr.len() != 3 {
                return Err(GltfLoadError::InvalidJson(String::from(
                    "node translation must have 3 elements",
                )));
            }
            Vec3::new(
                arr[0].as_f64().unwrap_or(0.0) as f32,
                arr[1].as_f64().unwrap_or(0.0) as f32,
                arr[2].as_f64().unwrap_or(0.0) as f32,
            )
        } else {
            Vec3::ZERO
        };

        let rotation = if let Some(arr) = node.get("rotation").and_then(JsonValue::as_array) {
            if arr.len() != 4 {
                return Err(GltfLoadError::InvalidJson(String::from(
                    "node rotation must have 4 elements",
                )));
            }
            let q = Quat::from_xyzw(
                arr[0].as_f64().unwrap_or(0.0) as f32,
                arr[1].as_f64().unwrap_or(0.0) as f32,
                arr[2].as_f64().unwrap_or(0.0) as f32,
                arr[3].as_f64().unwrap_or(1.0) as f32,
            );
            if q.length_squared() > 1e-12 {
                q.normalize()
            } else {
                Quat::IDENTITY
            }
        } else {
            Quat::IDENTITY
        };

        let scale = if let Some(arr) = node.get("scale").and_then(JsonValue::as_array) {
            if arr.len() != 3 {
                return Err(GltfLoadError::InvalidJson(String::from(
                    "node scale must have 3 elements",
                )));
            }
            Vec3::new(
                arr[0].as_f64().unwrap_or(1.0) as f32,
                arr[1].as_f64().unwrap_or(1.0) as f32,
                arr[2].as_f64().unwrap_or(1.0) as f32,
            )
        } else {
            Vec3::ONE
        };

        Ok(Mat4::from_scale_rotation_translation(
            scale,
            rotation,
            translation,
        ))
    }

    pub(crate) fn assemble_scene(&self) -> Result<MeshData, GltfLoadError> {
        enum TraversalStep {
            Enter {
                node_idx: usize,
                parent_world: Mat4,
                depth: usize,
            },
            Exit {
                node_idx: usize,
            },
        }

        let mut out = MeshData::empty();
        let mut total_vertices = 0usize;
        let mut total_indices = 0usize;

        if let Some(nodes) = self.root.get("nodes").and_then(JsonValue::as_array)
            && !nodes.is_empty()
        {
            let root_indices: Vec<usize> = if let Some(scenes) =
                self.root.get("scenes").and_then(JsonValue::as_array)
                && !scenes.is_empty()
            {
                let scene_idx = self
                    .root
                    .get("scene")
                    .and_then(JsonValue::as_usize)
                    .unwrap_or(0)
                    .min(scenes.len() - 1);
                if let Some(arr) = scenes[scene_idx].get("nodes").and_then(JsonValue::as_array) {
                    if arr.len() > MAX_SCENE_NODE_VISITS {
                        return Err(GltfLoadError::InvalidJson(format!(
                            "glTF scene traversal exceeds maximum node visit budget of {MAX_SCENE_NODE_VISITS}"
                        )));
                    }
                    arr.iter().filter_map(JsonValue::as_usize).collect()
                } else {
                    Vec::new()
                }
            } else {
                let mut child_set = HashSet::new();
                for node in nodes {
                    if let Some(children) = node.get("children").and_then(JsonValue::as_array) {
                        for c in children {
                            if let Some(ci) = c.as_usize() {
                                child_set.insert(ci);
                            }
                        }
                    }
                }
                let mut roots = Vec::new();
                for i in 0..nodes.len() {
                    if !child_set.contains(&i) {
                        if roots.len() >= MAX_SCENE_NODE_VISITS {
                            return Err(GltfLoadError::InvalidJson(format!(
                                "glTF scene traversal exceeds maximum node visit budget of {MAX_SCENE_NODE_VISITS}"
                            )));
                        }
                        roots.push(i);
                    }
                }
                if roots.is_empty() {
                    return Err(GltfLoadError::InvalidJson(String::from(
                        "cyclic glTF node graph has no root nodes",
                    )));
                }
                roots
            };

            let mut scheduled_visits = root_indices.len();
            if scheduled_visits > MAX_SCENE_NODE_VISITS {
                return Err(GltfLoadError::InvalidJson(format!(
                    "glTF scene traversal exceeds maximum node visit budget of {MAX_SCENE_NODE_VISITS}"
                )));
            }

            let mut mesh_ref_counts: FxHashMap<usize, usize> =
                FxHashMap::with_hasher(FxBuildHasher);
            for node in nodes {
                if let Some(mesh_idx) = node.get("mesh").and_then(JsonValue::as_usize) {
                    *mesh_ref_counts.entry(mesh_idx).or_insert(0) += 1;
                }
            }
            let mut mesh_cache: FxHashMap<usize, MeshData> = FxHashMap::with_hasher(FxBuildHasher);

            let mut active_ancestors = HashSet::new();
            let mut visits = 0usize;
            let mut stack = Vec::with_capacity(root_indices.len());
            for &root_idx in root_indices.iter().rev() {
                stack.push(TraversalStep::Enter {
                    node_idx: root_idx,
                    parent_world: Mat4::IDENTITY,
                    depth: 0,
                });
            }

            while let Some(step) = stack.pop() {
                match step {
                    TraversalStep::Exit { node_idx } => {
                        active_ancestors.remove(&node_idx);
                    }
                    TraversalStep::Enter {
                        node_idx,
                        parent_world,
                        depth,
                    } => {
                        if depth >= MAX_NODE_DEPTH {
                            return Err(GltfLoadError::InvalidJson(format!(
                                "glTF node hierarchy exceeds maximum depth of {MAX_NODE_DEPTH}"
                            )));
                        }
                        if visits >= MAX_SCENE_NODE_VISITS {
                            return Err(GltfLoadError::InvalidJson(format!(
                                "glTF scene traversal exceeds maximum node visit budget of {MAX_SCENE_NODE_VISITS}"
                            )));
                        }
                        if !active_ancestors.insert(node_idx) {
                            return Err(GltfLoadError::InvalidJson(format!(
                                "cyclic glTF node reference detected at node {node_idx}"
                            )));
                        }
                        visits += 1;

                        let node = nodes.get(node_idx).ok_or_else(|| {
                            GltfLoadError::InvalidJson(format!(
                                "node index {node_idx} out of bounds"
                            ))
                        })?;
                        let local = Self::node_local_matrix(node)?;
                        let world = parent_world * local;

                        if let Some(mesh_idx) = node.get("mesh").and_then(JsonValue::as_usize) {
                            let reused = mesh_ref_counts.get(&mesh_idx).copied().unwrap_or(0) > 1;
                            if reused {
                                if let std::collections::hash_map::Entry::Vacant(e) =
                                    mesh_cache.entry(mesh_idx)
                                {
                                    let built =
                                        self.build_mesh(mesh_idx, total_vertices, total_indices)?;
                                    e.insert(built);
                                }
                                if let Some(cached) = mesh_cache.get(&mesh_idx)
                                    && !cached.vertices.is_empty()
                                {
                                    let next_verts = total_vertices
                                        .checked_add(cached.vertices.len())
                                        .filter(|&v| v <= MAX_TOTAL_VERTICES)
                                        .ok_or_else(|| {
                                            GltfLoadError::InvalidJson(format!(
                                                "glTF scene exceeds maximum vertex budget of {MAX_TOTAL_VERTICES}"
                                            ))
                                        })?;
                                    let next_idxs = total_indices
                                        .checked_add(cached.indices.len())
                                        .filter(|&i| i <= MAX_TOTAL_INDICES)
                                        .ok_or_else(|| {
                                            GltfLoadError::InvalidJson(format!(
                                                "glTF scene exceeds maximum index budget of {MAX_TOTAL_INDICES}"
                                            ))
                                        })?;
                                    total_vertices = next_verts;
                                    total_indices = next_idxs;
                                    if world == Mat4::IDENTITY {
                                        out.merge(cached);
                                    } else {
                                        out.merge_transformed(cached, world);
                                    }
                                }
                            } else {
                                let mut m =
                                    self.build_mesh(mesh_idx, total_vertices, total_indices)?;
                                if !m.vertices.is_empty() {
                                    let next_verts = total_vertices
                                        .checked_add(m.vertices.len())
                                        .filter(|&v| v <= MAX_TOTAL_VERTICES)
                                        .ok_or_else(|| {
                                            GltfLoadError::InvalidJson(format!(
                                                "glTF scene exceeds maximum vertex budget of {MAX_TOTAL_VERTICES}"
                                            ))
                                        })?;
                                    let next_idxs = total_indices
                                        .checked_add(m.indices.len())
                                        .filter(|&i| i <= MAX_TOTAL_INDICES)
                                        .ok_or_else(|| {
                                            GltfLoadError::InvalidJson(format!(
                                                "glTF scene exceeds maximum index budget of {MAX_TOTAL_INDICES}"
                                            ))
                                        })?;
                                    total_vertices = next_verts;
                                    total_indices = next_idxs;
                                    if world != Mat4::IDENTITY {
                                        m.apply_matrix(world);
                                    }
                                    if out.vertices.is_empty() {
                                        out = m;
                                    } else {
                                        out.merge(&m);
                                    }
                                }
                            }
                        }

                        stack.push(TraversalStep::Exit { node_idx });

                        if let Some(children) = node.get("children").and_then(JsonValue::as_array) {
                            scheduled_visits = scheduled_visits
                                .checked_add(children.len())
                                .filter(|&total| total <= MAX_SCENE_NODE_VISITS)
                                .ok_or_else(|| {
                                    GltfLoadError::InvalidJson(format!(
                                        "glTF scene traversal exceeds maximum node visit budget of {MAX_SCENE_NODE_VISITS}"
                                    ))
                                })?;
                            for child in children.iter().rev() {
                                if let Some(child_idx) = child.as_usize() {
                                    stack.push(TraversalStep::Enter {
                                        node_idx: child_idx,
                                        parent_world: world,
                                        depth: depth + 1,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        } else if let Some(meshes) = self.root.get("meshes").and_then(JsonValue::as_array) {
            for mesh_idx in 0..meshes.len() {
                let m = self.build_mesh(mesh_idx, total_vertices, total_indices)?;
                let next_verts = total_vertices
                    .checked_add(m.vertices.len())
                    .filter(|&v| v <= MAX_TOTAL_VERTICES)
                    .ok_or_else(|| {
                        GltfLoadError::InvalidJson(format!(
                            "glTF scene exceeds maximum vertex budget of {MAX_TOTAL_VERTICES}"
                        ))
                    })?;
                let next_idxs = total_indices
                    .checked_add(m.indices.len())
                    .filter(|&i| i <= MAX_TOTAL_INDICES)
                    .ok_or_else(|| {
                        GltfLoadError::InvalidJson(format!(
                            "glTF scene exceeds maximum index budget of {MAX_TOTAL_INDICES}"
                        ))
                    })?;
                total_vertices = next_verts;
                total_indices = next_idxs;
                if out.vertices.is_empty() {
                    out = m;
                } else {
                    out.merge(&m);
                }
            }
        }

        if out.vertices.is_empty() || out.indices.is_empty() {
            return Err(GltfLoadError::EmptyMesh);
        }
        Ok(out)
    }
}
