//! Self-contained, pure safe Rust GLB / glTF 2.0 mesh loader (zero external JSON/base64 crates).
//!
//! Supports:
//! - Binary `.glb` 2.0 containers (JSON + BIN chunks) and text `.gltf` 2.0 JSON + `data:` base64
//!   buffer URIs (plus optional external buffer slices).
//! - `POSITION` (`VEC3` `f32`), `NORMAL` (`VEC3` `f32`, auto-generated if absent),
//!   `TEXCOORD_0` (`VEC2` `f32` / normalized `u8` / `u16`), `INDICES` (`u8` / `u16` / `u32`).
//! - Primitive topologies: `TRIANGLES` (`4`), `TRIANGLE_STRIP` (`5`), `TRIANGLE_FAN` (`6`).
//! - Node hierarchy traversal (`matrix` and `translation` / `rotation` / `scale` TRS composition).
//! - Multi-primitive `material_slot` preservation.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use thiserror::Error;
use zc_geom::{Mat4, Quat, Vec3};

use crate::fxhash::{FxBuildHasher, FxHashMap};
use crate::mesh::{MeshData, Vertex3D};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const GLB_VERSION_2: u32 = 2;
const CHUNK_TYPE_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_TYPE_BIN: u32 = 0x004E_4942; // "BIN\0"

const COMP_UNSIGNED_BYTE: u32 = 5121;
const COMP_UNSIGNED_SHORT: u32 = 5123;
const COMP_UNSIGNED_INT: u32 = 5125;
const COMP_FLOAT: u32 = 5126;

const MODE_TRIANGLES: u32 = 4;
const MODE_TRIANGLE_STRIP: u32 = 5;
const MODE_TRIANGLE_FAN: u32 = 6;

const MAX_JSON_DEPTH: usize = 128;
const MAX_NODE_DEPTH: usize = 128;
const MAX_SCENE_NODE_VISITS: usize = 4_096;
const MAX_TOTAL_VERTICES: usize = 2_000_000;
const MAX_TOTAL_INDICES: usize = 6_000_000;

/// Errors returned while parsing a `.glb` or `.gltf` 2.0 mesh.
#[derive(Debug, Error)]
pub enum GltfLoadError {
    #[error("invalid GLB header: {0}")]
    InvalidHeader(String),
    #[error("invalid glTF JSON: {0}")]
    InvalidJson(String),
    #[error("invalid glTF data URI: {0}")]
    InvalidDataUri(String),
    #[error("invalid glTF buffer or accessor: {0}")]
    InvalidBuffer(String),
    #[error("unsupported glTF feature: {0}")]
    UnsupportedFeature(String),
    #[error("glTF contains no valid geometry")]
    EmptyMesh,
}

mod accessors;
mod container;
mod document;
mod encoding;
mod json;

pub use container::*;

pub(crate) use accessors::*;
pub(crate) use document::*;
pub(crate) use encoding::*;
pub(crate) use json::*;

#[cfg(test)]
mod tests;
