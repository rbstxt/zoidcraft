use super::*;

pub(super) struct BufferViewInfo {
    pub(super) buffer: usize,
    pub(super) byte_offset: usize,
    pub(super) byte_length: usize,
    pub(super) byte_stride: Option<usize>,
}

pub(super) struct AccessorInfo {
    pub(super) buffer_view: usize,
    pub(super) byte_offset: usize,
    pub(super) component_type: u32,
    pub(super) count: usize,
    pub(super) accessor_type: String,
    pub(super) normalized: bool,
}

pub(super) fn component_size(comp_type: u32) -> Result<usize, GltfLoadError> {
    match comp_type {
        5120 | COMP_UNSIGNED_BYTE => Ok(1),
        5122 | COMP_UNSIGNED_SHORT => Ok(2),
        COMP_UNSIGNED_INT | COMP_FLOAT => Ok(4),
        other => Err(GltfLoadError::InvalidBuffer(format!(
            "unknown componentType {other}"
        ))),
    }
}

pub(super) fn type_components(accessor_type: &str) -> Result<usize, GltfLoadError> {
    match accessor_type {
        "SCALAR" => Ok(1),
        "VEC2" => Ok(2),
        "VEC3" => Ok(3),
        "VEC4" => Ok(4),
        "MAT2" => Ok(4),
        "MAT3" => Ok(9),
        "MAT4" => Ok(16),
        other => Err(GltfLoadError::InvalidBuffer(format!(
            "unknown accessor type '{other}'"
        ))),
    }
}

pub(super) struct AccessorSlice<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) base: usize,
    pub(super) stride: usize,
    pub(super) count: usize,
    pub(super) component_type: u32,
    pub(super) normalized: bool,
}
