use super::*;

pub(crate) struct BufferViewInfo {
    pub(crate) buffer: usize,
    pub(crate) byte_offset: usize,
    pub(crate) byte_length: usize,
    pub(crate) byte_stride: Option<usize>,
}

pub(crate) struct AccessorInfo {
    pub(crate) buffer_view: usize,
    pub(crate) byte_offset: usize,
    pub(crate) component_type: u32,
    pub(crate) count: usize,
    pub(crate) accessor_type: String,
    pub(crate) normalized: bool,
}

pub(crate) fn component_size(comp_type: u32) -> Result<usize, GltfLoadError> {
    match comp_type {
        5120 | COMP_UNSIGNED_BYTE => Ok(1),
        5122 | COMP_UNSIGNED_SHORT => Ok(2),
        COMP_UNSIGNED_INT | COMP_FLOAT => Ok(4),
        other => Err(GltfLoadError::InvalidBuffer(format!(
            "unknown componentType {other}"
        ))),
    }
}

pub(crate) fn type_components(accessor_type: &str) -> Result<usize, GltfLoadError> {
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

pub(crate) struct AccessorSlice<'a> {
    pub(crate) bytes: &'a [u8],
    pub(crate) base: usize,
    pub(crate) stride: usize,
    pub(crate) count: usize,
    pub(crate) component_type: u32,
    pub(crate) normalized: bool,
}
