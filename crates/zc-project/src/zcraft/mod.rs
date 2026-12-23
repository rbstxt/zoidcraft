//! Native `.zcraft` gzip-compressed TAR archive reader and writer.
//!
//! Layout (Spec 03 §7.3):
//! - `manifest.json` (format metadata, timestamps, `{id, features}` plugin requirements, missing asset list, SHA-256 integrity table)
//! - `project.json` (serialized [`Project`] document)
//! - `assets/<64-hex-sha256>` (raw binary asset blobs)
//!
//! Also accepts legacy `meta.json` on read for backward compatibility.

mod archive_safety;
mod finite_float_validation;
mod load;
mod load_preprocessing;
mod save;
mod tests;
pub use archive_safety::{
    IntegrityEntry, MAX_ARCHIVE_ENTRIES, MAX_JSON_ENTRY_BYTES, MAX_JSON_NESTING_DEPTH,
    MAX_RETAINED_ASSET_BYTES, MAX_UNCOMPRESSED_ARCHIVE_BYTES, ManifestPluginRequirement,
    ZcraftMeta,
};
pub(crate) use archive_safety::{
    LimitedReader, check_json_depth, choose_archive_gzip_compression, read_bounded_json_entry,
    validate_archive_path,
};
use archive_safety::{append_tar_file, current_utc_iso8601, is_valid_sha256_hex};
use finite_float_validation::validate_project_finite_floats;
pub use load::{load_zcraft, load_zcraft_from_bytes};
#[cfg(test)]
use load::{load_zcraft_from_reader_with_limits, load_zcraft_with_limits};
use load_preprocessing::{map_limit_err, prepare_project_document_for_load, sanitize_sequence};
#[cfg(test)]
use save::save_zcraft_to_bytes_with_limits;
pub use save::{save_zcraft, save_zcraft_cancellable, save_zcraft_to_bytes, save_zcraft_to_writer};

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::time::{SystemTime, UNIX_EPOCH};
#[cfg(target_arch = "wasm32")]
use web_time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Deserializer, Serialize, ser};

use crate::ProjectError;
use crate::atomic::{write_atomic_with, write_atomic_with_pre_rename};
use crate::model::{
    AudioClip, AudioClipData, AudioTrack, EffectInstance, EffectKind, Layer, LayerKind,
    MaterialSpec, Object3D, Object3DKind, PROJECT_SCHEMA_VERSION, Project, PropertyTrack, Sequence,
    VideoClip, VideoTrack,
};
use crate::sanitize::sanitize_loaded_project;
use crate::sha256::sha256_hex;
