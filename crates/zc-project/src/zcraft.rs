//! Native `.zcraft` gzip-compressed TAR archive reader and writer.
//!
//! Layout (Spec 03 §7.3):
//! - `manifest.json` (format metadata, timestamps, `{id, features}` plugin requirements, missing asset list, SHA-256 integrity table)
//! - `project.json` (serialized [`Project`] document)
//! - `assets/<64-hex-sha256>` (raw binary asset blobs)
//!
//! Also accepts legacy `meta.json` on read for backward compatibility.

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

/// Maximum uncompressed TAR stream size (2 GiB).
pub const MAX_UNCOMPRESSED_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// Maximum retained binary asset bytes loaded into RAM from a single archive (512 MiB).
pub const MAX_RETAINED_ASSET_BYTES: u64 = 512 * 1024 * 1024;

/// Maximum uncompressed size of any single JSON archive entry (32 MiB).
pub const MAX_JSON_ENTRY_BYTES: u64 = 32 * 1024 * 1024;

/// Maximum number of TAR entries allowed in an archive.
pub const MAX_ARCHIVE_ENTRIES: usize = 10_000;

/// Maximum allowed JSON object/array nesting depth.
pub const MAX_JSON_NESTING_DEPTH: usize = 128;

/// Integrity record for an entry inside a `.zcraft` archive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrityEntry {
    pub size: u64,
    pub sha256: String,
}

/// Plugin dependency entry in `manifest.json` (Spec 03 §7.3).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ManifestPluginRequirement {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default)]
    pub features: Vec<String>,
}

fn deserialize_required_plugins<'de, D>(
    deserializer: D,
) -> Result<Vec<ManifestPluginRequirement>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Entry {
        Obj(ManifestPluginRequirement),
        Str(String),
    }

    let entries = Vec::<Entry>::deserialize(deserializer)?;
    Ok(entries
        .into_iter()
        .map(|e| match e {
            Entry::Obj(req) => req,
            Entry::Str(id) => ManifestPluginRequirement {
                id,
                version: None,
                features: Vec::new(),
            },
        })
        .collect())
}

/// Formats `SystemTime::now()` as an RFC-3339 / ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`)
/// without external date/time dependencies.
fn current_utc_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;

    // Howard Hinnant's civil_from_days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let d = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let m = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = y + i64::from(m <= 2);
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

/// Archive manifest written to `manifest.json` inside `.zcraft` files (Spec 03 §7.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZcraftMeta {
    pub format: String,
    pub schema_version: u32,
    pub app_version: String,
    pub project_name: String,
    #[serde(default)]
    pub created_utc: String,
    #[serde(default)]
    pub modified_utc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from_pz_version: Option<u32>,
    #[serde(default, deserialize_with = "deserialize_required_plugins")]
    pub required_plugins: Vec<ManifestPluginRequirement>,
    #[serde(default)]
    pub missing_assets: Vec<String>,
    #[serde(default)]
    pub integrity: BTreeMap<String, IntegrityEntry>,
}

impl ZcraftMeta {
    /// Returns the set of required plugin IDs declared in this manifest.
    #[must_use]
    pub fn required_plugin_ids(&self) -> BTreeSet<String> {
        self.required_plugins.iter().map(|p| p.id.clone()).collect()
    }
}

/// Reader wrapper that enforces a hard byte limit across an uncompressed archive stream.
pub(crate) struct LimitedReader<R> {
    inner: R,
    remaining: u64,
    exceeded: Arc<AtomicBool>,
}

impl<R> LimitedReader<R> {
    pub(crate) fn new(inner: R, limit: u64) -> (Self, Arc<AtomicBool>) {
        let exceeded = Arc::new(AtomicBool::new(false));
        (
            Self {
                inner,
                remaining: limit,
                exceeded: Arc::clone(&exceeded),
            },
            exceeded,
        )
    }
}

impl<R: Read> Read for LimitedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let allowed = (buf.len() as u64).min(self.remaining.saturating_add(1)) as usize;
        let n = self.inner.read(&mut buf[..allowed])?;
        if (n as u64) > self.remaining {
            self.exceeded.store(true, Ordering::SeqCst);
            return Err(io::Error::other("archive uncompressed size limit exceeded"));
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}

/// Validates and normalizes a TAR entry path, rejecting traversal, absolute paths,
/// NUL bytes, backslashes, and drive letters.
pub(crate) fn validate_archive_path(
    raw: &str,
    allow_trailing_slash: bool,
) -> Result<String, ProjectError> {
    if raw.is_empty() || raw.contains('\0') || raw.starts_with('/') || raw.contains('\\') {
        return Err(ProjectError::InvalidArchivePath(raw.to_owned()));
    }

    let trimmed = if allow_trailing_slash {
        raw.trim_end_matches('/')
    } else {
        raw
    };
    if trimmed.is_empty() {
        return Err(ProjectError::InvalidArchivePath(raw.to_owned()));
    }

    let mut segments = Vec::new();
    for segment in trimmed.split('/') {
        if segment.is_empty() {
            return Err(ProjectError::InvalidArchivePath(raw.to_owned()));
        }
        if segment == "." {
            if segments.is_empty() {
                continue;
            }
            return Err(ProjectError::InvalidArchivePath(raw.to_owned()));
        }
        if segment == ".." || segment.contains(':') {
            return Err(ProjectError::InvalidArchivePath(raw.to_owned()));
        }
        segments.push(segment);
    }

    if segments.is_empty() {
        if allow_trailing_slash && (trimmed == "." || trimmed == "./") {
            return Ok(String::new());
        }
        return Err(ProjectError::InvalidArchivePath(raw.to_owned()));
    }

    Ok(segments.join("/"))
}

/// Scans raw UTF-8 JSON bytes and rejects object/array nesting exceeding `max_depth`.
pub(crate) fn check_json_depth(bytes: &[u8], max_depth: usize) -> Result<(), ProjectError> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;

    for &b in bytes {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }

        match b {
            b'"' => in_string = true,
            b'{' | b'[' => {
                depth += 1;
                if depth > max_depth {
                    return Err(ProjectError::JsonNestingTooDeep { max_depth });
                }
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }

    Ok(())
}

pub(crate) fn read_bounded_json_entry<R: Read>(
    entry: &mut tar::Entry<'_, R>,
    entry_name: &str,
    max_json_bytes: u64,
) -> Result<Vec<u8>, ProjectError> {
    let declared_size = entry.header().size()?;
    if declared_size > max_json_bytes {
        return Err(ProjectError::JsonEntryTooLarge {
            entry: entry_name.to_owned(),
            limit_bytes: max_json_bytes,
        });
    }

    let mut buf = Vec::with_capacity(declared_size.min(64 * 1024) as usize);
    entry.take(max_json_bytes + 1).read_to_end(&mut buf)?;
    if (buf.len() as u64) > max_json_bytes {
        return Err(ProjectError::JsonEntryTooLarge {
            entry: entry_name.to_owned(),
            limit_bytes: max_json_bytes,
        });
    }
    check_json_depth(&buf, MAX_JSON_NESTING_DEPTH)?;
    Ok(buf)
}

fn append_tar_file<W: Write>(
    builder: &mut tar::Builder<W>,
    path: &str,
    data: &[u8],
) -> Result<(), ProjectError> {
    let mut header = tar::Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_mtime(0);
    header.set_cksum();
    builder.append_data(&mut header, path, data)?;
    Ok(())
}

const ADAPTIVE_NO_COMPRESS_MIN_BYTES: u64 = 1024 * 1024;

fn has_already_compressed_extension(name: &str) -> Option<bool> {
    let file_name = name.rsplit('/').next().unwrap_or(name);
    let (_, ext) = file_name.rsplit_once('.')?;
    if ext.is_empty() {
        return None;
    }
    Some(matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp4"
            | "mov"
            | "mkv"
            | "webm"
            | "m4v"
            | "avi"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "mp3"
            | "aac"
            | "m4a"
            | "ogg"
            | "flac"
            | "woff2"
            | "glb"
    ))
}

fn has_already_compressed_magic(data: &[u8]) -> bool {
    if data.len() >= 8 && &data[..8] == b"\x89PNG\r\n\x1a\n" {
        return true;
    }
    if data.len() >= 3 && data[..3] == [0xFF, 0xD8, 0xFF] {
        return true;
    }
    if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return true;
    }
    if data.len() >= 4 && (&data[..4] == b"GIF8" || &data[..4] == b"OggS" || &data[..4] == b"fLaC")
    {
        return true;
    }
    if data.len() >= 4 && (&data[..4] == b"wOF2" || &data[..4] == b"glTF") {
        return true;
    }
    if data.len() >= 8 && &data[4..8] == b"ftyp" {
        return true;
    }
    if data.len() >= 4 && data[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return true;
    }
    if data.len() >= 3 && &data[..3] == b"ID3" {
        return true;
    }
    false
}

/// Chooses an adaptive single-member RFC 1952 gzip compression level for archive writes.
///
/// When more than 50% of total embedded asset bytes (and at least 1 MiB) belong to
/// already-compressed media formats, returns [`Compression::none()`] (stored DEFLATE blocks)
/// for 25–80× faster writes while remaining 100% standard single-member `.tar.gz`.
/// Otherwise returns [`Compression::fast()`] (level 1) for fast JSON/asset compression.
#[must_use]
pub(crate) fn choose_archive_gzip_compression(embedded_assets: &[(String, &[u8])]) -> Compression {
    let mut total_bytes = 0_u64;
    let mut compressed_bytes = 0_u64;
    for (name, data) in embedded_assets {
        let len = data.len() as u64;
        total_bytes = total_bytes.saturating_add(len);
        let is_compressed = has_already_compressed_extension(name)
            .unwrap_or_else(|| has_already_compressed_magic(data));
        if is_compressed {
            compressed_bytes = compressed_bytes.saturating_add(len);
        }
    }
    if compressed_bytes >= ADAPTIVE_NO_COMPRESS_MIN_BYTES
        && u128::from(compressed_bytes) * 2 > u128::from(total_bytes)
    {
        Compression::none()
    } else {
        Compression::fast()
    }
}

fn is_valid_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug)]
struct NonFiniteFloatError(String);

impl std::fmt::Display for NonFiniteFloatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for NonFiniteFloatError {}

impl ser::Error for NonFiniteFloatError {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        Self(msg.to_string())
    }
}

/// Zero-allocation `serde::Serializer` that walks every serialized field of `Project`
/// and rejects non-finite (`NaN` / `±inf`) floating-point values before writing JSON.
#[derive(Clone, Copy)]
struct FiniteFloatValidator;

impl ser::Serializer for FiniteFloatValidator {
    type Ok = ();
    type Error = NonFiniteFloatError;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = Self;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    fn serialize_bool(self, _v: bool) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_i8(self, _v: i8) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_i16(self, _v: i16) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_i32(self, _v: i32) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_i64(self, _v: i64) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_i128(self, _v: i128) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_u8(self, _v: u8) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_u16(self, _v: u16) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_u32(self, _v: u32) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_u64(self, _v: u64) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_u128(self, _v: u128) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_f32(self, v: f32) -> Result<(), Self::Error> {
        if v.is_finite() {
            Ok(())
        } else {
            Err(NonFiniteFloatError(format!(
                "non-finite f32 value ({v}) cannot be saved to .zcraft"
            )))
        }
    }
    fn serialize_f64(self, v: f64) -> Result<(), Self::Error> {
        if v.is_finite() {
            Ok(())
        } else {
            Err(NonFiniteFloatError(format!(
                "non-finite f64 value ({v}) cannot be saved to .zcraft"
            )))
        }
    }
    fn serialize_char(self, _v: char) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_str(self, _v: &str) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_bytes(self, _v: &[u8]) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_none(self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_some<T: ?Sized + Serialize>(self, value: &T) -> Result<(), Self::Error> {
        value.serialize(self)
    }
    fn serialize_unit(self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_unit_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
    fn serialize_newtype_struct<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        value.serialize(self)
    }
    fn serialize_newtype_variant<T: ?Sized + Serialize>(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        value.serialize(self)
    }
    fn serialize_seq(self, _len: Option<usize>) -> Result<Self::SerializeSeq, Self::Error> {
        Ok(self)
    }
    fn serialize_tuple(self, _len: usize) -> Result<Self::SerializeTuple, Self::Error> {
        Ok(self)
    }
    fn serialize_tuple_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleStruct, Self::Error> {
        Ok(self)
    }
    fn serialize_tuple_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeTupleVariant, Self::Error> {
        Ok(self)
    }
    fn serialize_map(self, _len: Option<usize>) -> Result<Self::SerializeMap, Self::Error> {
        Ok(self)
    }
    fn serialize_struct(
        self,
        _name: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStruct, Self::Error> {
        Ok(self)
    }
    fn serialize_struct_variant(
        self,
        _name: &'static str,
        _variant_index: u32,
        _variant: &'static str,
        _len: usize,
    ) -> Result<Self::SerializeStructVariant, Self::Error> {
        Ok(self)
    }
}

impl ser::SerializeSeq for FiniteFloatValidator {
    type Ok = ();
    type Error = NonFiniteFloatError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl ser::SerializeTuple for FiniteFloatValidator {
    type Ok = ();
    type Error = NonFiniteFloatError;
    fn serialize_element<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl ser::SerializeTupleStruct for FiniteFloatValidator {
    type Ok = ();
    type Error = NonFiniteFloatError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl ser::SerializeTupleVariant for FiniteFloatValidator {
    type Ok = ();
    type Error = NonFiniteFloatError;
    fn serialize_field<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl ser::SerializeMap for FiniteFloatValidator {
    type Ok = ();
    type Error = NonFiniteFloatError;
    fn serialize_key<T: ?Sized + Serialize>(&mut self, key: &T) -> Result<(), Self::Error> {
        key.serialize(*self)
    }
    fn serialize_value<T: ?Sized + Serialize>(&mut self, value: &T) -> Result<(), Self::Error> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl ser::SerializeStruct for FiniteFloatValidator {
    type Ok = ();
    type Error = NonFiniteFloatError;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

impl ser::SerializeStructVariant for FiniteFloatValidator {
    type Ok = ();
    type Error = NonFiniteFloatError;
    fn serialize_field<T: ?Sized + Serialize>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<(), Self::Error> {
        value.serialize(*self)
    }
    fn end(self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// Rejects non-finite floating-point values before JSON would encode them as null.
///
/// # Errors
/// Returns an error if the value serializes a non-finite number.
pub fn validate_finite_floats(value: &impl Serialize) -> Result<(), ProjectError> {
    value
        .serialize(FiniteFloatValidator)
        .map_err(|err| ProjectError::UnsupportedFormat(err.0))
}

/// Serializes `project` into an in-memory `.zcraft` (gzip + TAR) archive byte vector.
///
/// Validates all reader security bounds (JSON entry size, JSON nesting depth, entry count,
/// archive paths, and uncompressed stream size) before producing archive bytes so a save
/// can never overwrite a readable file with an unreadable archive.
pub fn save_zcraft_to_bytes(project: &Project) -> Result<Vec<u8>, ProjectError> {
    save_zcraft_to_bytes_with_limits(
        project,
        MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        MAX_JSON_ENTRY_BYTES,
        MAX_ARCHIVE_ENTRIES,
        MAX_JSON_NESTING_DEPTH,
    )
}

/// Streams `project` as a `.zcraft` (single-member gzip + TAR) archive directly into `writer`.
pub fn save_zcraft_to_writer<W: Write>(project: &Project, writer: W) -> Result<(), ProjectError> {
    save_zcraft_to_writer_with_limits(
        project,
        writer,
        MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        MAX_JSON_ENTRY_BYTES,
        MAX_ARCHIVE_ENTRIES,
        MAX_JSON_NESTING_DEPTH,
    )
}

fn save_zcraft_to_bytes_with_limits(
    project: &Project,
    max_uncompressed: u64,
    max_json_bytes: u64,
    max_entries: usize,
    max_json_depth: usize,
) -> Result<Vec<u8>, ProjectError> {
    let mut out = Vec::new();
    save_zcraft_to_writer_with_limits(
        project,
        &mut out,
        max_uncompressed,
        max_json_bytes,
        max_entries,
        max_json_depth,
    )?;
    Ok(out)
}

fn save_zcraft_to_writer_with_limits<W: Write>(
    project: &Project,
    writer: W,
    max_uncompressed: u64,
    max_json_bytes: u64,
    max_entries: usize,
    max_json_depth: usize,
) -> Result<(), ProjectError> {
    // Reject non-finite floats (which `serde_json` would silently write as `null`)
    // via a zero-allocation pass before writing JSON or touching disk.
    validate_finite_floats(project)?;

    // Manifest metadata travels with the in-memory project but belongs only in
    // manifest.json. Older archives may also have written it to project.json.
    let project_json = if project.preserved.contains_key("created_utc")
        || project.preserved.contains_key("_zcraft_save")
    {
        let mut document = project.clone();
        document.preserved.remove("created_utc");
        document.preserved.remove("_zcraft_save");
        serde_json::to_vec_pretty(&document)?
    } else {
        serde_json::to_vec_pretty(project)?
    };
    if (project_json.len() as u64) > max_json_bytes {
        return Err(ProjectError::JsonEntryTooLarge {
            entry: "project.json".to_owned(),
            limit_bytes: max_json_bytes,
        });
    }
    check_json_depth(&project_json, max_json_depth)?;

    let project_digest = sha256_hex(&project_json);
    let mut integrity = BTreeMap::new();
    integrity.insert(
        "project.json".to_owned(),
        IntegrityEntry {
            size: project_json.len() as u64,
            sha256: project_digest.clone(),
        },
    );

    let max_retained_assets = max_uncompressed.min(MAX_RETAINED_ASSET_BYTES);
    let mut missing_assets = Vec::new();
    let mut embedded_assets: Vec<(String, &[u8])> = Vec::new();
    let mut compression_probe: Vec<(String, &[u8])> = Vec::new();
    let mut total_embedded_asset_bytes = 0_u64;
    for (asset_key, record) in &project.assets {
        if let Some(bytes) = record.bytes.as_deref() {
            let entry_path = format!("assets/{asset_key}");
            validate_archive_path(&entry_path, false)?;
            total_embedded_asset_bytes =
                total_embedded_asset_bytes.saturating_add(bytes.len() as u64);
            if total_embedded_asset_bytes > max_retained_assets {
                return Err(ProjectError::ArchiveTooLarge {
                    limit_bytes: max_retained_assets,
                });
            }
            let sha256 = if is_valid_sha256_hex(&record.sha256) && record.size == bytes.len() as u64
            {
                record.sha256.to_ascii_lowercase()
            } else {
                sha256_hex(bytes)
            };
            integrity.insert(
                entry_path.clone(),
                IntegrityEntry {
                    size: bytes.len() as u64,
                    sha256,
                },
            );
            compression_probe.push((record.filename.clone(), bytes));
            embedded_assets.push((entry_path, bytes));
        } else if record.missing {
            missing_assets.push(asset_key.clone());
        } else if !record.external {
            return Err(ProjectError::UnsupportedFormat(format!(
                "asset {:?} cannot be saved because its bytes could not be read; relink or reimport it before saving",
                record.filename
            )));
        }
    }

    let total_entries = 2usize.saturating_add(embedded_assets.len());
    if total_entries > max_entries {
        return Err(ProjectError::TooManyEntries { limit: max_entries });
    }

    let now_utc = current_utc_iso8601();
    let created_utc = project
        .preserved
        .get("created_utc")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map_or_else(|| now_utc.clone(), ToOwned::to_owned);

    let modified_utc = project
        .preserved
        .get("_zcraft_save")
        .filter(|metadata| metadata["project_digest"].as_str() == Some(project_digest.as_str()))
        .and_then(|metadata| metadata["modified_utc"].as_str())
        .filter(|timestamp| !timestamp.is_empty())
        .map_or(now_utc, ToOwned::to_owned);

    let saved_features: BTreeMap<String, Vec<String>> = project
        .preserved
        .get("manifest_plugin_features")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    let required_plugins: Vec<ManifestPluginRequirement> = project
        .plugin_requirements
        .iter()
        .map(|id| ManifestPluginRequirement {
            id: id.clone(),
            version: project.plugin_versions.get(id).cloned(),
            features: saved_features.get(id).cloned().unwrap_or_default(),
        })
        .collect();

    let manifest = ZcraftMeta {
        format: "zoidcraft".to_owned(),
        schema_version: PROJECT_SCHEMA_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        project_name: project.name.clone(),
        created_utc,
        modified_utc,
        imported_from_pz_version: project.imported_from_pz_version,
        required_plugins,
        missing_assets,
        integrity,
    };
    let manifest_json = serde_json::to_vec_pretty(&manifest)?;
    if (manifest_json.len() as u64) > max_json_bytes {
        return Err(ProjectError::JsonEntryTooLarge {
            entry: "manifest.json".to_owned(),
            limit_bytes: max_json_bytes,
        });
    }
    check_json_depth(&manifest_json, max_json_depth)?;

    // Measure exact uncompressed TAR bytes written (including GNU long-name records,
    // padding, and EOF trailer) so the limit matches `LimitedReader` byte-for-byte.
    struct LimitedWriter<W> {
        inner: W,
        written: u64,
        limit: u64,
        exceeded: bool,
    }

    impl<W: Write> Write for LimitedWriter<W> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let next = self.written.saturating_add(buf.len() as u64);
            if next > self.limit {
                self.exceeded = true;
                return Err(io::Error::other("archive uncompressed size limit exceeded"));
            }
            let n = self.inner.write(buf)?;
            self.written = self.written.saturating_add(n as u64);
            Ok(n)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush()
        }
    }

    let compression = choose_archive_gzip_compression(&compression_probe);
    let encoder = GzEncoder::new(writer, compression);
    let limited_writer = LimitedWriter {
        inner: encoder,
        written: 0,
        limit: max_uncompressed,
        exceeded: false,
    };
    let mut builder = tar::Builder::new(limited_writer);

    let write_res: Result<(), ProjectError> = (|| {
        append_tar_file(&mut builder, "manifest.json", &manifest_json)?;
        append_tar_file(&mut builder, "project.json", &project_json)?;
        for (entry_path, bytes) in embedded_assets {
            append_tar_file(&mut builder, &entry_path, bytes)?;
        }
        builder.finish()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        if builder.get_ref().exceeded {
            return Err(ProjectError::ArchiveTooLarge {
                limit_bytes: max_uncompressed,
            });
        }
        return Err(err);
    }

    let limited = builder.into_inner()?;
    if limited.exceeded || limited.written > max_uncompressed {
        return Err(ProjectError::ArchiveTooLarge {
            limit_bytes: max_uncompressed,
        });
    }
    let _writer = limited.inner.finish()?;
    Ok(())
}

/// Atomically writes `project` as a `.zcraft` archive to `path`, streaming directly
/// through a crash-safe temporary file without buffering the full compressed archive in RAM.
pub fn save_zcraft(project: &Project, path: &Path) -> Result<(), ProjectError> {
    write_atomic_with(path, |writer| save_zcraft_to_writer(project, writer))
}

/// Atomically writes a `.zcraft` archive while polling `should_cancel` during streaming.
/// Cancellation discards the temporary file before rename, so any previous project file
/// remains byte-for-byte untouched.
pub fn save_zcraft_cancellable<F>(
    project: &Project,
    path: &Path,
    should_cancel: F,
) -> Result<(), ProjectError>
where
    F: Fn() -> bool,
{
    struct CancelWriter<'a, W, F> {
        inner: &'a mut W,
        should_cancel: &'a F,
    }

    impl<W: Write, F: Fn() -> bool> Write for CancelWriter<'_, W, F> {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if (self.should_cancel)() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "save cancelled"));
            }
            self.inner.write(buf)
        }

        fn flush(&mut self) -> io::Result<()> {
            if (self.should_cancel)() {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "save cancelled"));
            }
            self.inner.flush()
        }
    }

    write_atomic_with_pre_rename(
        path,
        |writer| {
            if should_cancel() {
                return Err(ProjectError::Cancelled);
            }
            let mut cancelling_writer = CancelWriter {
                inner: writer,
                should_cancel: &should_cancel,
            };
            match save_zcraft_to_writer(project, &mut cancelling_writer) {
                Ok(()) if should_cancel() => Err(ProjectError::Cancelled),
                Ok(()) => Ok(()),
                Err(_) if should_cancel() => Err(ProjectError::Cancelled),
                Err(err) => Err(err),
            }
        },
        || {
            if should_cancel() {
                Err(ProjectError::Cancelled)
            } else {
                Ok(())
            }
        },
    )
}

/// Loads a `.zcraft` archive from raw bytes using default security bounds.
pub fn load_zcraft_from_bytes(bytes: &[u8]) -> Result<Project, ProjectError> {
    load_zcraft_from_reader_with_limits(
        bytes,
        MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        MAX_JSON_ENTRY_BYTES,
        MAX_ARCHIVE_ENTRIES,
        MAX_RETAINED_ASSET_BYTES,
    )
}

/// Loads a `.zcraft` archive from disk by streaming directly through bounded decoders
/// (never allocating the entire compressed file into memory upfront).
pub fn load_zcraft(path: &Path) -> Result<Project, ProjectError> {
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if meta.len() > MAX_UNCOMPRESSED_ARCHIVE_BYTES {
        return Err(ProjectError::ArchiveTooLarge {
            limit_bytes: MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        });
    }
    let reader = BufReader::new(file);
    load_zcraft_from_reader_with_limits(
        reader,
        MAX_UNCOMPRESSED_ARCHIVE_BYTES,
        MAX_JSON_ENTRY_BYTES,
        MAX_ARCHIVE_ENTRIES,
        MAX_RETAINED_ASSET_BYTES,
    )
}

#[cfg(test)]
fn load_zcraft_with_limits(
    bytes: &[u8],
    max_uncompressed: u64,
    max_json_bytes: u64,
    max_entries: usize,
) -> Result<Project, ProjectError> {
    load_zcraft_from_reader_with_limits(
        bytes,
        max_uncompressed,
        max_json_bytes,
        max_entries,
        max_uncompressed.min(MAX_RETAINED_ASSET_BYTES),
    )
}

fn load_zcraft_from_reader_with_limits<R: Read>(
    reader: R,
    max_uncompressed: u64,
    max_json_bytes: u64,
    max_entries: usize,
    max_retained_assets: u64,
) -> Result<Project, ProjectError> {
    let (limited_raw, raw_exceeded) = LimitedReader::new(reader, max_uncompressed);
    let decoder = GzDecoder::new(limited_raw);
    let (limited, exceeded) = LimitedReader::new(decoder, max_uncompressed);
    let mut archive = tar::Archive::new(limited);

    let mut meta: Option<ZcraftMeta> = None;
    let mut project_bytes: Option<Vec<u8>> = None;
    let mut asset_blobs: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let mut retained_asset_bytes = 0_u64;
    let mut entry_count = 0usize;

    let entries = archive.entries().map_err(|err| {
        if exceeded.load(Ordering::SeqCst) || raw_exceeded.load(Ordering::SeqCst) {
            ProjectError::ArchiveTooLarge {
                limit_bytes: max_uncompressed,
            }
        } else {
            ProjectError::Io(err)
        }
    })?;

    for entry_result in entries {
        entry_count += 1;
        if entry_count > max_entries {
            return Err(ProjectError::TooManyEntries { limit: max_entries });
        }

        let mut entry = entry_result.map_err(|err| {
            if exceeded.load(Ordering::SeqCst) || raw_exceeded.load(Ordering::SeqCst) {
                ProjectError::ArchiveTooLarge {
                    limit_bytes: max_uncompressed,
                }
            } else {
                ProjectError::Io(err)
            }
        })?;

        let raw_path_bytes = entry.path_bytes();
        let raw_path = std::str::from_utf8(&raw_path_bytes).map_err(|_| {
            ProjectError::InvalidArchivePath(String::from_utf8_lossy(&raw_path_bytes).into_owned())
        })?;
        let entry_type = entry.header().entry_type();

        if entry_type.is_dir() {
            validate_archive_path(raw_path, true)?;
            continue;
        }
        if !entry_type.is_file() {
            return Err(ProjectError::DisallowedEntryType {
                path: raw_path.to_owned(),
                kind: format!("{entry_type:?}"),
            });
        }

        let normalized = validate_archive_path(raw_path, false)?;
        match normalized.as_str() {
            "meta.json" | "manifest.json" => {
                if meta.is_some() {
                    return Err(ProjectError::UnsupportedFormat(format!(
                        "duplicate archive manifest entry {normalized:?}"
                    )));
                }
                let raw = read_bounded_json_entry(&mut entry, &normalized, max_json_bytes)
                    .map_err(|err| {
                        map_limit_err(err, &exceeded, &raw_exceeded, max_uncompressed)
                    })?;
                let parsed: ZcraftMeta = serde_json::from_slice(&raw)?;
                if parsed.format != "zoidcraft" {
                    return Err(ProjectError::UnsupportedFormat(format!(
                        "unexpected format {:?}",
                        parsed.format
                    )));
                }
                if parsed.schema_version > PROJECT_SCHEMA_VERSION {
                    return Err(ProjectError::UnsupportedFormat(format!(
                        "unsupported manifest schema_version {} (max supported: {PROJECT_SCHEMA_VERSION})",
                        parsed.schema_version
                    )));
                }
                meta = Some(parsed);
            }
            "project.json" => {
                if project_bytes.is_some() {
                    return Err(ProjectError::UnsupportedFormat(
                        "duplicate archive entry \"project.json\"".to_owned(),
                    ));
                }
                let raw = read_bounded_json_entry(&mut entry, &normalized, max_json_bytes)
                    .map_err(|err| {
                        map_limit_err(err, &exceeded, &raw_exceeded, max_uncompressed)
                    })?;
                project_bytes = Some(raw);
            }
            path if path.starts_with("assets/") => {
                let asset_id = &path["assets/".len()..];
                if asset_id.is_empty() {
                    return Err(ProjectError::InvalidArchivePath(normalized));
                }
                let declared_size = entry.header().size().unwrap_or(0);
                let remaining_budget = max_retained_assets.saturating_sub(retained_asset_bytes);
                if declared_size > remaining_budget {
                    return Err(ProjectError::ArchiveTooLarge {
                        limit_bytes: max_retained_assets,
                    });
                }
                let reserve = declared_size.min(remaining_budget).min(32 * 1024 * 1024) as usize;
                let mut data = Vec::with_capacity(reserve);
                let mut bounded = (&mut entry).take(remaining_budget.saturating_add(1));
                bounded.read_to_end(&mut data).map_err(|err| {
                    map_limit_err(
                        ProjectError::Io(err),
                        &exceeded,
                        &raw_exceeded,
                        max_uncompressed,
                    )
                })?;
                if (data.len() as u64) > remaining_budget {
                    return Err(ProjectError::ArchiveTooLarge {
                        limit_bytes: max_retained_assets,
                    });
                }
                retained_asset_bytes = retained_asset_bytes.saturating_add(data.len() as u64);
                asset_blobs.insert(asset_id.to_owned(), data);
            }
            _ => {
                // Drain unknown non-asset files through the limited reader to enforce size caps.
                let mut sink = io::sink();
                io::copy(&mut entry, &mut sink).map_err(|err| {
                    map_limit_err(
                        ProjectError::Io(err),
                        &exceeded,
                        &raw_exceeded,
                        max_uncompressed,
                    )
                })?;
            }
        }
    }

    // Drain the remaining compressed stream through `GzDecoder` to EOF so `flate2` verifies
    // the gzip CRC32 & ISIZE trailer and rejects truncated or corrupted `.zcraft` archives.
    let mut remainder = archive.into_inner();
    let mut sink = io::sink();
    io::copy(&mut remainder, &mut sink).map_err(|err| {
        map_limit_err(
            ProjectError::Io(err),
            &exceeded,
            &raw_exceeded,
            max_uncompressed,
        )
    })?;

    let project_bytes = project_bytes.ok_or(ProjectError::MissingEntry("project.json"))?;
    let project_document = prepare_project_document_for_load(&project_bytes)?;

    if let Some(ref meta_doc) = meta
        && let Some(expected) = meta_doc.integrity.get("project.json")
    {
        let actual_size = project_bytes.len() as u64;
        if actual_size != expected.size {
            return Err(ProjectError::IntegrityMismatch {
                entry: "project.json".to_owned(),
                expected: format!("{} bytes", expected.size),
                actual: format!("{actual_size} bytes"),
            });
        }
        let actual = sha256_hex(&project_bytes);
        if actual != expected.sha256 {
            return Err(ProjectError::IntegrityMismatch {
                entry: "project.json".to_owned(),
                expected: expected.sha256.clone(),
                actual,
            });
        }
    }

    let mut project: Project = serde_json::from_value(project_document)?;
    if project.version > PROJECT_SCHEMA_VERSION {
        return Err(ProjectError::UnsupportedFormat(format!(
            "Project from a newer version: project version {} is newer than supported version {PROJECT_SCHEMA_VERSION}; some settings may be unavailable",
            project.version
        )));
    }

    let mut verified_asset_hashes: BTreeMap<String, String> = BTreeMap::new();
    if let Some(ref meta_doc) = meta {
        if !meta_doc.created_utc.is_empty() {
            project.preserved.insert(
                "created_utc".to_owned(),
                serde_json::Value::String(meta_doc.created_utc.clone()),
            );
        }
        if let Some(entry) = meta_doc.integrity.get("project.json") {
            project.preserved.insert(
                "_zcraft_save".to_owned(),
                serde_json::json!({
                    "project_digest": entry.sha256,
                    "modified_utc": meta_doc.modified_utc,
                }),
            );
        }
        let mut features_map: BTreeMap<String, Vec<String>> = project
            .preserved
            .get("manifest_plugin_features")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        for req in &meta_doc.required_plugins {
            if !req.id.is_empty() {
                project.plugin_requirements.insert(req.id.clone());
                if let Some(ver) = req
                    .version
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    project
                        .plugin_versions
                        .entry(req.id.clone())
                        .or_insert_with(|| ver.to_owned());
                }
                if req.features.is_empty() {
                    features_map.remove(&req.id);
                } else {
                    features_map.insert(req.id.clone(), req.features.clone());
                }
            }
        }
        if features_map.is_empty() {
            project.preserved.remove("manifest_plugin_features");
        } else if let Ok(val) = serde_json::to_value(&features_map) {
            project
                .preserved
                .insert("manifest_plugin_features".to_owned(), val);
        }

        for (asset_id, data) in &asset_blobs {
            let entry_key = format!("assets/{asset_id}");
            if let Some(expected) = meta_doc.integrity.get(&entry_key) {
                let actual_size = data.len() as u64;
                if actual_size != expected.size {
                    return Err(ProjectError::IntegrityMismatch {
                        entry: entry_key,
                        expected: format!("{} bytes", expected.size),
                        actual: format!("{actual_size} bytes"),
                    });
                }
                let actual = sha256_hex(data);
                if actual != expected.sha256 {
                    return Err(ProjectError::IntegrityMismatch {
                        entry: entry_key,
                        expected: expected.sha256.clone(),
                        actual,
                    });
                }
                verified_asset_hashes.insert(asset_id.clone(), actual);
            }
        }
    }

    for (asset_id, record) in &mut project.assets {
        if let Some(data) = asset_blobs.remove(asset_id) {
            let actual_sha = verified_asset_hashes
                .remove(asset_id)
                .unwrap_or_else(|| sha256_hex(&data));
            if !record.sha256.is_empty() && !record.sha256.eq_ignore_ascii_case(&actual_sha) {
                return Err(ProjectError::IntegrityMismatch {
                    entry: format!("assets/{asset_id}"),
                    expected: record.sha256.clone(),
                    actual: actual_sha,
                });
            }
            record.size = data.len() as u64;
            if record.sha256.is_empty() {
                record.sha256 = actual_sha;
            }
            record.bytes = Some(data.into());
            record.missing = false;
        } else if !record.external {
            record.bytes = None;
            record.missing = true;
        }
    }

    sanitize_sequence(&mut project.sequence);
    for comp in project.compositions.values_mut() {
        sanitize_sequence(comp);
    }
    sanitize_loaded_project(&mut project);

    Ok(project)
}

fn preserved_map_mut(
    obj: &mut serde_json::Map<String, serde_json::Value>,
) -> &mut serde_json::Map<String, serde_json::Value> {
    let needs_replacement = obj.get("preserved").is_some_and(|value| !value.is_object());
    if needs_replacement {
        let damaged = obj.remove("preserved").unwrap_or(serde_json::Value::Null);
        let mut replacement = serde_json::Map::new();
        replacement.insert("damaged_preserved".to_owned(), damaged);
        obj.insert(
            "preserved".to_owned(),
            serde_json::Value::Object(replacement),
        );
    }
    if !obj.contains_key("preserved") {
        obj.insert(
            "preserved".to_owned(),
            serde_json::Value::Object(serde_json::Map::new()),
        );
    }
    obj.get_mut("preserved")
        .and_then(serde_json::Value::as_object_mut)
        .expect("preserved object was just inserted")
}

fn preserve_unknown_keys(
    obj: &mut serde_json::Map<String, serde_json::Value>,
    known_keys: &[&str],
) {
    let unknown: Vec<(String, serde_json::Value)> = obj
        .iter()
        .filter(|(key, _)| !known_keys.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if unknown.is_empty() {
        return;
    }
    for (key, _) in &unknown {
        obj.remove(key);
    }
    let preserved = preserved_map_mut(obj);
    for (key, value) in unknown {
        if !preserved.contains_key(&key) {
            preserved.insert(key, value);
        } else {
            preserved.insert(format!("unknown.{key}"), value);
        }
    }
}

fn parse_uuid_value(value: Option<&serde_json::Value>) -> Option<uuid::Uuid> {
    value.and_then(|v| serde_json::from_value::<uuid::Uuid>(v.clone()).ok())
}

fn unavailable_item_name(original: &serde_json::Value, fallback: &str) -> String {
    let base = original
        .get("name")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback);
    if base.starts_with("Unavailable:") {
        base.to_owned()
    } else {
        format!("Unavailable: {base}")
    }
}

fn preserved_original_map(original: &serde_json::Value) -> BTreeMap<String, serde_json::Value> {
    let mut preserved = BTreeMap::new();
    preserved.insert("damaged_payload".to_owned(), original.clone());
    preserved
}

fn serialized<T: Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).unwrap_or(serde_json::Value::Null)
}

fn damaged_layer_value(original: &serde_json::Value) -> serde_json::Value {
    let plugin_type = original
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .filter(|kind| !kind.is_empty())
        .unwrap_or("damaged")
        .to_owned();
    let mut layer = Layer::new(
        unavailable_item_name(original, "layer"),
        LayerKind::Plugin {
            plugin_type,
            payload: original.clone(),
        },
        [1920, 1080],
    );
    if let Some(id) = parse_uuid_value(original.get("id")) {
        layer.id = id;
    }
    layer.preserved = preserved_original_map(original);
    serialized(&layer)
}

fn damaged_effect_value(original: &serde_json::Value) -> serde_json::Value {
    let effect_id = original
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .filter(|kind| !kind.is_empty())
        .unwrap_or("damaged")
        .to_owned();
    let effect = EffectInstance {
        id: parse_uuid_value(original.get("id")).unwrap_or_else(uuid::Uuid::new_v4),
        name: unavailable_item_name(original, "effect"),
        kind: EffectKind::Plugin {
            plugin_id: "unavailable".to_owned(),
            effect_id,
        },
        enabled: PropertyTrack::option(0),
        params: BTreeMap::new(),
        preserved: preserved_original_map(original),
    };
    serialized(&effect)
}

fn damaged_object_value(original: &serde_json::Value) -> serde_json::Value {
    let original_type = original
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .filter(|kind| !kind.is_empty())
        .map(str::to_owned);
    let mut object = Object3D::new(
        unavailable_item_name(original, "3D object"),
        Object3DKind::Dummy {
            original_type,
            payload: original
                .get("kind")
                .cloned()
                .unwrap_or(serde_json::Value::Null),
        },
    );
    if let Some(id) = parse_uuid_value(original.get("id")) {
        object.id = id;
    }
    object.enabled = PropertyTrack::option(0);
    object.preserved = preserved_original_map(original);
    serialized(&object)
}

fn damaged_material_value(original: &serde_json::Value) -> serde_json::Value {
    let material_type = original
        .get("kind")
        .and_then(serde_json::Value::as_str)
        .filter(|kind| !kind.is_empty())
        .unwrap_or("damaged");
    serde_json::json!({
        "kind": "unknown",
        "material_type": material_type,
        "payload": original,
    })
}

fn damaged_video_clip_value(original: &serde_json::Value) -> serde_json::Value {
    let length = original
        .get("length")
        .and_then(serde_json::Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0);
    let layer_original = original
        .get("layer")
        .cloned()
        .unwrap_or_else(|| original.clone());
    serde_json::json!({
        "id": parse_uuid_value(original.get("id")).unwrap_or_else(uuid::Uuid::new_v4),
        "name": unavailable_item_name(original, "clip"),
        "start": original.get("start").and_then(serde_json::Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0),
        "length": length,
        "link": original.get("link").cloned().unwrap_or(serde_json::Value::Null),
        "media": original.get("media").cloned().unwrap_or(serde_json::Value::Null),
        "time_curve": serialized(&PropertyTrack::linear_time_curve(length, 30)),
        "layer": damaged_layer_value(&layer_original),
        "preserved": preserved_original_map(original),
    })
}

fn damaged_audio_clip_value(original: &serde_json::Value) -> serde_json::Value {
    let length = original
        .get("length")
        .and_then(serde_json::Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0);
    let audio = AudioClipData {
        name: unavailable_item_name(original, "audio"),
        preserved: preserved_original_map(original),
        ..AudioClipData::default()
    };
    serde_json::json!({
        "id": parse_uuid_value(original.get("id")).unwrap_or_else(uuid::Uuid::new_v4),
        "name": unavailable_item_name(original, "audio clip"),
        "start": original.get("start").and_then(serde_json::Value::as_f64).filter(|v| v.is_finite()).unwrap_or(0.0),
        "length": length,
        "link": original.get("link").cloned().unwrap_or(serde_json::Value::Null),
        "media": original.get("media").cloned().unwrap_or(serde_json::Value::Null),
        "time_curve": serialized(&PropertyTrack::linear_time_curve(length, 30)),
        "audio": serialized(&audio),
        "preserved": preserved_original_map(original),
    })
}

fn damaged_track_value(original: &serde_json::Value, video: bool) -> serde_json::Value {
    if video {
        let track = VideoTrack {
            id: parse_uuid_value(original.get("id")).unwrap_or_else(uuid::Uuid::new_v4),
            name: unavailable_item_name(original, "video track"),
            enabled: false,
            solo: false,
            locked: false,
            is_3d: false,
            clips: Vec::new(),
            preserved: preserved_original_map(original),
        };
        serialized(&track)
    } else {
        let track = AudioTrack {
            id: parse_uuid_value(original.get("id")).unwrap_or_else(uuid::Uuid::new_v4),
            name: unavailable_item_name(original, "audio track"),
            enabled: false,
            muted: true,
            solo: false,
            locked: false,
            clips: Vec::new(),
            preserved: preserved_original_map(original),
        };
        serialized(&track)
    }
}

fn json_array_mut_or_replaced<'a>(
    obj: &'a mut serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Option<&'a mut Vec<serde_json::Value>> {
    let wrong_type = obj.get(key).is_some_and(|value| !value.is_array());
    if wrong_type {
        let damaged = obj.remove(key).unwrap_or(serde_json::Value::Null);
        preserved_map_mut(obj).insert(format!("damaged_{key}"), damaged);
        obj.insert(key.to_owned(), serde_json::Value::Array(Vec::new()));
    }
    obj.get_mut(key).and_then(serde_json::Value::as_array_mut)
}

fn preprocess_sequence_value(sequence: &mut serde_json::Value) {
    let Some(obj) = sequence.as_object_mut() else {
        return;
    };
    preserve_unknown_keys(
        obj,
        &[
            "id",
            "name",
            "resolution",
            "fps",
            "length_frames",
            "background_color",
            "motion_blur",
            "markers",
            "controls",
            "video_tracks",
            "audio_tracks",
            "clip_links",
            "exact_fps",
            "layer_masks",
            "precomp_offsets",
            "camera_layer_objects",
            "scene_backdrops",
            "layer_3d_props",
            "track_layer_input_ids",
            "bypassed_effects",
            "preserved",
        ],
    );
    if let Some(tracks) = json_array_mut_or_replaced(obj, "video_tracks") {
        for track in tracks {
            preprocess_track_value(track, true);
            if serde_json::from_value::<VideoTrack>(track.clone()).is_err() {
                *track = damaged_track_value(track, true);
            }
        }
    }
    if let Some(tracks) = json_array_mut_or_replaced(obj, "audio_tracks") {
        for track in tracks {
            preprocess_track_value(track, false);
            if serde_json::from_value::<AudioTrack>(track.clone()).is_err() {
                *track = damaged_track_value(track, false);
            }
        }
    }
    if let Some(objects) = obj
        .get_mut("camera_layer_objects")
        .and_then(serde_json::Value::as_object_mut)
    {
        for object_list in objects.values_mut() {
            if let Some(items) = object_list.as_array_mut() {
                for object in items {
                    preprocess_object_or_placeholder(object);
                }
            }
        }
    }
}

fn preprocess_track_value(track: &mut serde_json::Value, video: bool) {
    let Some(obj) = track.as_object_mut() else {
        return;
    };
    if video {
        preserve_unknown_keys(
            obj,
            &[
                "id",
                "name",
                "enabled",
                "solo",
                "locked",
                "is_3d",
                "clips",
                "preserved",
            ],
        );
    } else {
        preserve_unknown_keys(
            obj,
            &[
                "id",
                "name",
                "enabled",
                "muted",
                "solo",
                "locked",
                "clips",
                "preserved",
            ],
        );
    }
    if let Some(clips) = json_array_mut_or_replaced(obj, "clips") {
        for clip in clips {
            preprocess_clip_value(clip, video);
            let valid = if video {
                serde_json::from_value::<VideoClip>(clip.clone()).is_ok()
            } else {
                serde_json::from_value::<AudioClip>(clip.clone()).is_ok()
            };
            if !valid {
                *clip = if video {
                    damaged_video_clip_value(clip)
                } else {
                    damaged_audio_clip_value(clip)
                };
            }
        }
    }
}

fn preprocess_clip_value(clip: &mut serde_json::Value, video: bool) {
    let Some(obj) = clip.as_object_mut() else {
        return;
    };
    preserve_unknown_keys(
        obj,
        &[
            "id",
            "name",
            "start",
            "length",
            "link",
            "media",
            "time_curve",
            if video { "layer" } else { "audio" },
            "effects",
            "preserved",
        ],
    );
    // Audio clips carry their plugin effect chain directly on the clip; the chain uses the
    // same `EffectInstance` model (and the same damaged-on-load policy) as layer effects.
    if let Some(effects) = obj
        .get_mut("effects")
        .and_then(serde_json::Value::as_array_mut)
    {
        for effect in effects {
            preprocess_effect_or_placeholder(effect);
        }
    }
    if video {
        if let Some(layer) = obj.get_mut("layer") {
            preprocess_layer_or_placeholder(layer);
        }
    } else if let Some(audio) = obj.get_mut("audio")
        && serde_json::from_value::<AudioClipData>(audio.clone()).is_err()
    {
        let original = audio.clone();
        let repaired = AudioClipData {
            name: unavailable_item_name(&original, "audio"),
            preserved: preserved_original_map(&original),
            ..AudioClipData::default()
        };
        *audio = serialized(&repaired);
    }
}

fn preprocess_layer_value(layer: &mut serde_json::Value) {
    let Some(obj) = layer.as_object_mut() else {
        return;
    };
    preserve_unknown_keys(
        obj,
        &[
            "id",
            "name",
            "kind",
            "resolution",
            "position",
            "scale",
            "rotation",
            "anchor",
            "opacity",
            "blending",
            "effects",
            "preserved",
        ],
    );
    if let Some(effects) = json_array_mut_or_replaced(obj, "effects") {
        for effect in effects {
            preprocess_effect_or_placeholder(effect);
        }
    }

    let layer_type = obj
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    const KNOWN_LAYER_TYPES: &[&str] = &[
        "video",
        "adjustment",
        "composite",
        "image",
        "scene3_d",
        "scene3d",
        "scene_3d",
        "generator",
        "shape2_d",
        "shape2d",
        "shape_2d",
        "text2_d",
        "text2d",
        "text_2d",
        "preset_shape2_d",
        "preset_shape2d",
        "preset_shape_2d",
        "camera_layer",
        "precomp_ref",
        "plugin",
    ];
    if !layer_type.is_empty()
        && !KNOWN_LAYER_TYPES.contains(&layer_type.as_str())
        && let Some(kind) = obj
            .get_mut("kind")
            .and_then(serde_json::Value::as_object_mut)
    {
        let original = serde_json::Value::Object(kind.clone());
        kind.clear();
        kind.insert(
            "type".to_owned(),
            serde_json::Value::String("plugin".to_owned()),
        );
        kind.insert(
            "plugin_type".to_owned(),
            serde_json::Value::String(layer_type.clone()),
        );
        kind.insert("payload".to_owned(), original);
    }

    if let Some(kind) = obj.get_mut("kind") {
        match layer_type.as_str() {
            "composite" => {
                if let Some(children) = kind
                    .get_mut("layers")
                    .and_then(serde_json::Value::as_array_mut)
                {
                    for child in children {
                        preprocess_layer_or_placeholder(child);
                    }
                }
            }
            "scene3_d" | "scene3d" | "scene_3d" => {
                if let Some(objects) = kind
                    .get_mut("objects")
                    .and_then(serde_json::Value::as_array_mut)
                {
                    for object in objects {
                        preprocess_object_or_placeholder(object);
                    }
                }
            }
            "camera_layer" => {
                if let Some(camera) = kind.get_mut("camera") {
                    preprocess_nested_value_objects(camera);
                }
            }
            _ => {}
        }
    }
}

fn preprocess_effect_value(effect: &mut serde_json::Value) {
    let Some(obj) = effect.as_object_mut() else {
        return;
    };
    preserve_unknown_keys(
        obj,
        &["id", "name", "kind", "enabled", "params", "preserved"],
    );
    let effect_type = obj
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    let replacement_kind = if !effect_type.is_empty()
        && !matches!(
            effect_type.as_str(),
            "standard" | "custom_shader" | "effect_group" | "plugin"
        ) {
        let original = obj.get("kind").cloned().unwrap_or(serde_json::Value::Null);
        preserved_map_mut(obj).insert("kind_payload".to_owned(), original);
        Some(serde_json::json!({
            "type": "plugin",
            "plugin_id": "unknown",
            "effect_id": effect_type,
        }))
    } else {
        None
    };
    if let Some(replacement) = replacement_kind
        && let Some(kind) = obj.get_mut("kind")
    {
        *kind = replacement;
    }
    if let Some(children) = obj
        .get_mut("kind")
        .and_then(|kind| kind.get_mut("children"))
        .and_then(serde_json::Value::as_array_mut)
    {
        for child in children {
            preprocess_effect_or_placeholder(child);
        }
    }
}

fn preprocess_object_value(object: &mut serde_json::Value) {
    let Some(obj) = object.as_object_mut() else {
        return;
    };
    preserve_unknown_keys(
        obj,
        &[
            "id",
            "name",
            "enabled",
            "position",
            "rotation",
            "scale",
            "euler_order",
            "kind",
            "material",
            "material_slots",
            "constraints",
            "zoidium_uv_mode",
            "zoidium_shadow_mode",
            "preserved",
        ],
    );
    if let Some(material) = obj.get_mut("material") {
        preprocess_material_value(material);
    }
    if let Some(slots) = obj
        .get_mut("material_slots")
        .and_then(serde_json::Value::as_object_mut)
    {
        for material in slots.values_mut() {
            preprocess_material_value(material);
        }
    }

    let object_type = obj
        .get("kind")
        .and_then(|kind| kind.get("type"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned();
    const KNOWN_OBJECT_TYPES: &[&str] = &[
        "group",
        "text3_d",
        "text3d",
        "text_3d",
        "shape3_d",
        "shape3d",
        "shape_3d",
        "light",
        "camera",
        "particles",
        "model",
        "dummy",
    ];
    if !object_type.is_empty()
        && !KNOWN_OBJECT_TYPES.contains(&object_type.as_str())
        && let Some(kind) = obj
            .get_mut("kind")
            .and_then(serde_json::Value::as_object_mut)
    {
        let original = serde_json::Value::Object(kind.clone());
        kind.clear();
        kind.insert(
            "type".to_owned(),
            serde_json::Value::String("dummy".to_owned()),
        );
        kind.insert(
            "original_type".to_owned(),
            serde_json::Value::String(object_type.clone()),
        );
        kind.insert("payload".to_owned(), original);
    }
    if object_type == "group"
        && let Some(children) = obj
            .get_mut("kind")
            .and_then(|kind| kind.get_mut("children"))
            .and_then(serde_json::Value::as_array_mut)
    {
        for child in children {
            preprocess_object_or_placeholder(child);
        }
    }
}

fn preprocess_material_value(material: &mut serde_json::Value) {
    if !material.is_object() {
        *material = damaged_material_value(material);
        return;
    }
    {
        let obj = material
            .as_object_mut()
            .expect("object checked before material preprocessing");
        let material_kind = obj
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned();
        if !material_kind.is_empty()
            && !matches!(
                material_kind.as_str(),
                "single_color"
                    | "texture"
                    | "video"
                    | "custom_pbr"
                    | "custom_shader"
                    | "pbr_plus"
                    | "matcap"
                    | "image_plus"
                    | "node_material"
                    | "unknown"
            )
        {
            let original = serde_json::Value::Object(obj.clone());
            obj.clear();
            obj.insert(
                "kind".to_owned(),
                serde_json::Value::String("unknown".to_owned()),
            );
            obj.insert(
                "material_type".to_owned(),
                serde_json::Value::String(material_kind),
            );
            obj.insert("payload".to_owned(), original);
        }
    }
    if serde_json::from_value::<MaterialSpec>(material.clone()).is_err() {
        *material = damaged_material_value(material);
    }
}

fn preprocess_layer_or_placeholder(layer: &mut serde_json::Value) {
    preprocess_layer_value(layer);
    if serde_json::from_value::<Layer>(layer.clone()).is_err() {
        *layer = damaged_layer_value(layer);
    }
}

fn preprocess_effect_or_placeholder(effect: &mut serde_json::Value) {
    preprocess_effect_value(effect);
    if serde_json::from_value::<EffectInstance>(effect.clone()).is_err() {
        *effect = damaged_effect_value(effect);
    }
}

fn preprocess_object_or_placeholder(object: &mut serde_json::Value) {
    preprocess_object_value(object);
    if serde_json::from_value::<Object3D>(object.clone()).is_err() {
        *object = damaged_object_value(object);
    }
}

fn preprocess_nested_value_objects(value: &mut serde_json::Value) {
    let is_object3d = value.as_object().is_some_and(|obj| {
        obj.contains_key("kind") && obj.contains_key("position") && obj.contains_key("scale")
    });
    if is_object3d {
        preprocess_object_value(value);
        return;
    }
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                preprocess_nested_value_objects(item);
            }
        }
        serde_json::Value::Object(obj) => {
            for child in obj.values_mut() {
                preprocess_nested_value_objects(child);
            }
        }
        _ => {}
    }
}

fn prepare_project_document_for_load(bytes: &[u8]) -> Result<serde_json::Value, ProjectError> {
    let mut document: serde_json::Value = serde_json::from_slice(bytes)?;
    let Some(obj) = document.as_object_mut() else {
        return Err(ProjectError::UnsupportedFormat(
            "project.json must contain a JSON object".to_owned(),
        ));
    };
    preserve_unknown_keys(
        obj,
        &[
            "version",
            "name",
            "assets",
            "media",
            "sequence",
            "compositions",
            "composition_ids",
            "plugin_requirements",
            "plugin_versions",
            "imported_from_pz_version",
            "preserved",
        ],
    );
    if let Some(assets) = obj
        .get_mut("assets")
        .and_then(serde_json::Value::as_object_mut)
    {
        for asset in assets.values_mut() {
            if let Some(asset_obj) = asset.as_object_mut() {
                preserve_unknown_keys(
                    asset_obj,
                    &[
                        "id",
                        "kind",
                        "source",
                        "filename",
                        "url",
                        "external",
                        "missing",
                        "sha256",
                        "size",
                        "preserved",
                    ],
                );
            }
        }
    }
    if let Some(media) = obj
        .get_mut("media")
        .and_then(serde_json::Value::as_array_mut)
    {
        for item in media {
            if let Some(item_obj) = item.as_object_mut() {
                preserve_unknown_keys(item_obj, &["id", "name", "asset_id", "kind", "preserved"]);
            }
        }
    }
    if let Some(sequence) = obj.get_mut("sequence") {
        preprocess_sequence_value(sequence);
    }
    if let Some(compositions) = obj
        .get_mut("compositions")
        .and_then(serde_json::Value::as_object_mut)
    {
        for sequence in compositions.values_mut() {
            preprocess_sequence_value(sequence);
        }
    }
    Ok(document)
}

fn sanitize_layer(layer: &mut Layer) {
    layer.resolution[0] = layer.resolution[0].max(1);
    layer.resolution[1] = layer.resolution[1].max(1);
    if let LayerKind::Composite { layers } = &mut layer.kind {
        for child in layers {
            sanitize_layer(child);
        }
    }
}

fn sanitize_sequence(seq: &mut Sequence) {
    seq.fps = seq.fps.clamp(1, 240);
    seq.resolution[0] = seq.resolution[0].max(1);
    seq.resolution[1] = seq.resolution[1].max(1);
    if !seq.length_frames.is_finite() || seq.length_frames < 1.0 {
        seq.length_frames = 1.0;
    }
    for track in &mut seq.video_tracks {
        for clip in &mut track.clips {
            sanitize_layer(&mut clip.layer);
        }
    }
}

fn map_limit_err(
    err: ProjectError,
    exceeded: &AtomicBool,
    raw_exceeded: &AtomicBool,
    max_uncompressed: u64,
) -> ProjectError {
    if exceeded.load(Ordering::SeqCst) || raw_exceeded.load(Ordering::SeqCst) {
        ProjectError::ArchiveTooLarge {
            limit_bytes: max_uncompressed,
        }
    } else {
        err
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AssetKind, AssetRecord, AssetSource, EffectKind};
    use std::fs;

    struct TestDir(std::path::PathBuf);

    impl TestDir {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("zc-zcraft-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(&path).expect("create test dir");
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn build_raw_tgz(entries: &[(&str, tar::EntryType, &[u8])]) -> Vec<u8> {
        let encoder = GzEncoder::new(Vec::new(), Compression::default());
        let mut builder = tar::Builder::new(encoder);
        for (path, kind, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(*kind);
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            if *kind == tar::EntryType::Symlink {
                header.set_link_name("/etc/passwd").expect("set link");
                header.set_size(0);
                header.set_cksum();
                builder
                    .append_data(&mut header, *path, io::empty())
                    .expect("append symlink");
            } else {
                header.set_cksum();
                builder
                    .append_data(&mut header, *path, *data)
                    .expect("append file");
            }
        }
        builder
            .into_inner()
            .expect("finish tar")
            .finish()
            .expect("finish gzip")
    }

    #[test]
    fn zcraft_disk_roundtrip_with_binary_assets_and_atomic_replace() {
        let dir = TestDir::new();
        let archive_path = dir.0.join("demo.zcraft");

        let mut project = Project::new_cm3_default();
        project.name = "RoundTrip".to_owned();
        let payload = vec![0x89, 0x50, 0x4E, 0x47, 1, 2, 3, 4, 5];
        let asset_key = project.insert_binary_asset(AssetKind::Image, "logo.png", payload.clone());

        save_zcraft(&project, &archive_path).expect("save v1");
        let loaded = load_zcraft(&archive_path).expect("load v1");
        assert_eq!(loaded.name, "RoundTrip");
        assert_eq!(
            loaded.assets[&asset_key].bytes.as_deref(),
            Some(payload.as_slice())
        );
        assert!(!loaded.assets[&asset_key].missing);

        // Atomic replace with modified project
        project.name = "RoundTrip v2".to_owned();
        save_zcraft(&project, &archive_path).expect("save v2");
        let loaded2 = load_zcraft(&archive_path).expect("load v2");
        assert_eq!(loaded2.name, "RoundTrip v2");
    }

    #[test]
    fn missing_asset_in_archive_is_tolerated_and_flagged() {
        let mut project = Project::new_cm3_default();
        project.assets.insert(
            "deadbeef".to_owned(),
            AssetRecord {
                id: "deadbeef".to_owned(),
                kind: AssetKind::Image,
                source: AssetSource::File,
                filename: "missing.png".to_owned(),
                url: None,
                external: false,
                bytes: None,
                missing: true,
                sha256: "deadbeef".to_owned(),
                size: 42,
                preserved: BTreeMap::new(),
            },
        );

        let bytes = save_zcraft_to_bytes(&project).expect("save");
        let loaded = load_zcraft_from_bytes(&bytes).expect("load with missing asset");
        let rec = &loaded.assets["deadbeef"];
        assert!(rec.missing);
        assert!(rec.bytes.is_none());
        assert_eq!(rec.filename, "missing.png");
    }

    #[test]
    fn attached_asset_without_readable_bytes_stops_save_and_names_asset() {
        let mut project = Project::new_cm3_default();
        project.assets.insert(
            "unreadable".to_owned(),
            AssetRecord {
                id: "unreadable".to_owned(),
                kind: AssetKind::Image,
                source: AssetSource::File,
                filename: "broken-image.png".to_owned(),
                url: None,
                external: false,
                bytes: None,
                missing: false,
                sha256: String::new(),
                size: 0,
                preserved: BTreeMap::new(),
            },
        );

        let err = save_zcraft_to_bytes(&project).expect_err("save must fail");
        let msg = err.to_string();
        assert!(
            msg.contains("broken-image.png"),
            "error must name the unreadable asset: {msg}"
        );
        assert!(
            msg.contains("bytes could not be read"),
            "error must explain why saving stopped: {msg}"
        );
    }

    #[test]
    fn cancelled_save_never_replaces_existing_file() {
        let dir = TestDir::new();
        let target = dir.0.join("cancelled.zcraft");
        fs::write(&target, b"original bytes").expect("seed original");
        let project = Project::new_cm3_default();
        let err = save_zcraft_cancellable(&project, &target, || true)
            .expect_err("cancelled save must fail");
        assert!(matches!(err, ProjectError::Cancelled));
        assert_eq!(fs::read(&target).expect("read original"), b"original bytes");
    }

    #[test]
    fn damaged_parts_become_placeholders_and_survive_load_save_load() {
        let project = Project::new_cm3_default();
        let mut document = serde_json::to_value(&project).expect("serialize valid project");

        let mut malformed_layer = serde_json::json!({
            "id": null,
            "name": "Broken text",
            "kind": { "type": "text2_d", "text": 42 },
        });

        let mut effect_host = serde_json::to_value(Layer::new(
            "Effect host",
            LayerKind::Generator,
            [1920, 1080],
        ))
        .expect("serialize effect host");
        effect_host["effects"] = serde_json::json!([
            {
                "id": null,
                "name": "Broken effect",
                "kind": { "type": "standard", "id": 7 },
                "custom_future_field": { "nested": true },
            }
        ]);

        let mut object = Object3D::new(
            "Material host",
            Object3DKind::Dummy {
                original_type: None,
                payload: serde_json::json!({"kept": true}),
            },
        );
        object.id = uuid::Uuid::new_v4();
        let mut object_json = serde_json::to_value(&object).expect("serialize object");
        object_json["material"] = serde_json::json!({
            "kind": "single_color",
            "color": "not-a-property-track",
        });
        let mut scene_host = serde_json::to_value(Layer::new_scene_3d([1920, 1080], Vec::new()))
            .expect("serialize scene host");
        scene_host["kind"]["objects"] = serde_json::Value::Array(vec![object_json]);

        malformed_layer["resolution"] = serde_json::json!([1920, 1080]);
        document["sequence"]["video_tracks"][0]["clips"][0]["layer"]["kind"] = serde_json::json!({
            "type": "composite",
            "layers": [malformed_layer, effect_host, scene_host],
        });

        let project_json = serde_json::to_vec(&document).expect("encode damaged document");
        let archive = build_raw_tgz(&[("project.json", tar::EntryType::Regular, &project_json)]);
        let loaded = load_zcraft_from_bytes(&archive).expect("damaged parts must not fail open");

        let layer = &loaded.sequence.video_tracks[0].clips[0].layer;
        let LayerKind::Composite { layers } = &layer.kind else {
            panic!("composite host must remain readable");
        };
        assert_eq!(layers.len(), 3);

        assert!(
            layers[0].name.starts_with("Unavailable:"),
            "damaged layer must become an unavailable placeholder"
        );
        let LayerKind::Plugin { payload, .. } = &layers[0].kind else {
            panic!("damaged layer must use a preserved plugin placeholder");
        };
        assert!(
            payload.get("kind").is_some(),
            "original layer data is retained"
        );

        let effect = &layers[1].effects[0];
        assert!(effect.name.starts_with("Unavailable:"));
        assert_eq!(effect.enabled.value, crate::model::PropertyValue::Option(0));
        assert!(
            effect.preserved.contains_key("damaged_payload"),
            "damaged effect payload must be retained for resave"
        );

        let LayerKind::Scene3D { objects, .. } = &layers[2].kind else {
            panic!("scene host must remain readable");
        };
        let material = objects[0].material.as_ref().expect("material retained");
        assert!(
            matches!(material, crate::model::MaterialSpec::Unknown { .. }),
            "damaged material must become a preserved Unknown material"
        );

        let resaved = save_zcraft_to_bytes(&loaded).expect("resave repaired project");
        let reloaded = load_zcraft_from_bytes(&resaved).expect("reload resaved project");
        let resaved_twice = save_zcraft_to_bytes(&reloaded).expect("second resave");
        let third = load_zcraft_from_bytes(&resaved_twice).expect("third load");
        assert_eq!(
            serde_json::to_value(&reloaded).expect("serialize second load"),
            serde_json::to_value(&third).expect("serialize third load"),
            "load-save-load must be stable once placeholders and archive metadata are materialized"
        );
    }

    fn deterministic_next(state: &mut u64) -> u64 {
        *state ^= *state << 13;
        *state ^= *state >> 7;
        *state ^= *state << 17;
        *state
    }

    fn mutate_json_at_pointer(document: &mut serde_json::Value, case: u64) {
        const LAYER: &str = "/sequence/video_tracks/0/clips/0/layer";
        match case % 12 {
            0 => {
                if let Some(v) = document.pointer_mut(&format!("{LAYER}/kind/type")) {
                    *v = serde_json::json!("future_plugin_layer");
                }
            }
            1 => {
                if let Some(v) = document.pointer_mut(&format!("{LAYER}/kind")) {
                    *v = serde_json::json!({"type":"text2_d","text":9});
                }
            }
            2 => {
                if let Some(v) = document.pointer_mut(&format!("{LAYER}/effects")) {
                    *v = serde_json::json!({"not":"a list"});
                }
            }
            3 => {
                if let Some(v) = document.pointer_mut("/sequence/video_tracks") {
                    *v = serde_json::json!({"not":"a list"});
                }
            }
            4 => {
                if let Some(v) = document.pointer_mut("/sequence/video_tracks/0/clips/0/length") {
                    *v = serde_json::json!(-25.0);
                }
            }
            5 => {
                if let Some(v) = document.pointer_mut("/sequence/video_tracks/0/clips/0/start") {
                    *v = serde_json::json!("bad start");
                }
            }
            6 => {
                if let Some(v) = document.pointer_mut("/sequence/fps") {
                    *v = serde_json::json!(0);
                }
            }
            7 => {
                if let Some(v) = document.pointer_mut("/sequence/exact_fps") {
                    *v = serde_json::json!(0.0);
                }
            }
            8 => {
                if let Some(v) = document.pointer_mut("/sequence/video_tracks/0/clips/0/time_curve")
                {
                    *v = serde_json::Value::Null;
                }
            }
            9 => {
                if let Some(v) = document.pointer_mut(&format!("{LAYER}/opacity")) {
                    *v = serde_json::json!("bad opacity");
                }
            }
            10 => {
                if let Some(v) = document.pointer_mut("/sequence/video_tracks/0/clips") {
                    *v = serde_json::json!([null, {"name":"missing almost everything"}]);
                }
            }
            _ => {
                if let Some(v) = document.pointer_mut("/sequence/video_tracks/0") {
                    *v = serde_json::json!({"name":"damaged track","clips":"bad"});
                }
            }
        }
    }

    #[test]
    fn deterministic_project_mutation_fuzz_never_panics_and_resaves_stably() {
        let valid = Project::new_cm3_default();
        let valid_document = serde_json::to_value(&valid).expect("serialize seed project");
        let mut rng = 0x5a49_c3d2_e1f0_1122_u64;

        for iteration in 0..30_u64 {
            let mut document = valid_document.clone();
            let case = deterministic_next(&mut rng);
            mutate_json_at_pointer(&mut document, case);
            if iteration % 3 == 2 {
                // Exercise two simultaneous repairs without making iteration order dependent on HashMap state.
                mutate_json_at_pointer(&mut document, case / 7 + 1);
            }
            let project_json =
                serde_json::to_vec(&document).expect("mutated document remains JSON");
            let archive =
                build_raw_tgz(&[("project.json", tar::EntryType::Regular, &project_json)]);
            if let Ok(first) = load_zcraft_from_bytes(&archive) {
                let saved_once = save_zcraft_to_bytes(&first).expect("save mutated load");
                let second = load_zcraft_from_bytes(&saved_once).expect("reload mutated save");
                let saved_twice = save_zcraft_to_bytes(&second).expect("resave mutated project");
                let third = load_zcraft_from_bytes(&saved_twice).expect("third load");
                assert_eq!(
                    serde_json::to_value(&second).expect("serialize second"),
                    serde_json::to_value(&third).expect("serialize third"),
                    "load-save-load must be stable for mutation iteration {iteration}"
                );
            }
        }

        let valid_archive = save_zcraft_to_bytes(&valid).expect("save valid seed");
        for iteration in 0..24_usize {
            let mut corrupted = valid_archive.clone();
            let pos = (deterministic_next(&mut rng) as usize) % corrupted.len();
            corrupted[pos] ^= 1 << (iteration % 8);
            // Must return normally (normally an error); panicking or aborting fails this test.
            let _ = load_zcraft_from_bytes(&corrupted);
        }
    }

    #[test]
    fn rejects_path_traversal_and_symlinks() {
        assert!(matches!(
            validate_archive_path("../evil.json", false),
            Err(ProjectError::InvalidArchivePath(_))
        ));
        assert!(matches!(
            validate_archive_path("assets/../../etc/passwd", false),
            Err(ProjectError::InvalidArchivePath(_))
        ));
        assert!(matches!(
            validate_archive_path("/etc/passwd", false),
            Err(ProjectError::InvalidArchivePath(_))
        ));
        assert!(matches!(
            validate_archive_path("foo\0bar", false),
            Err(ProjectError::InvalidArchivePath(_))
        ));

        let bad_symlink = build_raw_tgz(&[("assets/link", tar::EntryType::Symlink, b"")]);
        assert!(matches!(
            load_zcraft_from_bytes(&bad_symlink),
            Err(ProjectError::DisallowedEntryType { .. })
        ));
    }

    #[test]
    fn rejects_integrity_mismatch_and_deep_json_and_size_limits() {
        let project = Project::new_cm3_default();
        let project_json = serde_json::to_vec(&project).expect("json");
        let mut integrity = BTreeMap::new();
        integrity.insert(
            "project.json".to_owned(),
            IntegrityEntry {
                size: project_json.len() as u64,
                sha256: "0000000000000000000000000000000000000000000000000000000000000000".into(),
            },
        );
        let meta = ZcraftMeta {
            format: "zoidcraft".into(),
            schema_version: 1,
            app_version: "0.1.0".into(),
            project_name: "Bad".into(),
            created_utc: "2026-11-24T00:00:00Z".into(),
            modified_utc: "2026-11-24T00:00:00Z".into(),
            imported_from_pz_version: None,
            required_plugins: Vec::new(),
            missing_assets: Vec::new(),
            integrity,
        };
        let meta_json = serde_json::to_vec(&meta).expect("meta");
        let corrupted = build_raw_tgz(&[
            ("manifest.json", tar::EntryType::Regular, &meta_json),
            ("project.json", tar::EntryType::Regular, &project_json),
        ]);
        assert!(matches!(
            load_zcraft_from_bytes(&corrupted),
            Err(ProjectError::IntegrityMismatch { .. })
        ));

        let deep = format!("{}{}", "[".repeat(130), "]".repeat(130));
        assert!(matches!(
            check_json_depth(deep.as_bytes(), MAX_JSON_NESTING_DEPTH),
            Err(ProjectError::JsonNestingTooDeep { .. })
        ));

        let valid_bytes = save_zcraft_to_bytes(&project).expect("valid");
        assert!(matches!(
            load_zcraft_with_limits(&valid_bytes, 64, MAX_JSON_ENTRY_BYTES, MAX_ARCHIVE_ENTRIES),
            Err(ProjectError::ArchiveTooLarge { .. })
        ));
    }

    #[test]
    fn writer_emits_spec03_manifest_and_validates_before_clobbering_existing_file() {
        let dir = TestDir::new();
        let archive_path = dir.0.join("guarded.zcraft");

        let mut project = Project::new_cm3_default();
        project.name = "SafeOriginal".to_owned();
        project
            .plugin_requirements
            .insert("expressions-plus".to_owned());
        save_zcraft(&project, &archive_path).expect("initial save");

        // Verify manifest.json is written with {id, features} objects and UTC timestamps.
        let raw = fs::read(&archive_path).expect("read archive");
        let mut tar_archive = tar::Archive::new(GzDecoder::new(raw.as_slice()));
        let mut manifest_raw = None;
        for entry in tar_archive.entries().expect("entries") {
            let mut e = entry.expect("entry");
            if e.path().expect("path").to_string_lossy() == "manifest.json" {
                let mut buf = Vec::new();
                e.read_to_end(&mut buf).expect("read manifest");
                manifest_raw = Some(buf);
            }
        }
        let manifest_bytes = manifest_raw.expect("manifest.json must exist in archive");
        let manifest_val: serde_json::Value =
            serde_json::from_slice(&manifest_bytes).expect("parse manifest json");
        assert!(
            manifest_val["created_utc"]
                .as_str()
                .is_some_and(|s| s.ends_with('Z'))
        );
        assert!(
            manifest_val["modified_utc"]
                .as_str()
                .is_some_and(|s| s.ends_with('Z'))
        );
        assert_eq!(
            manifest_val["required_plugins"][0]["id"],
            "expressions-plus"
        );
        assert!(manifest_val["required_plugins"][0]["features"].is_array());

        // Pre-write validation rejects oversized JSON before touching disk.
        let too_small_limit = save_zcraft_to_bytes_with_limits(
            &project,
            MAX_UNCOMPRESSED_ARCHIVE_BYTES,
            128,
            MAX_ARCHIVE_ENTRIES,
            MAX_JSON_NESTING_DEPTH,
        );
        assert!(matches!(
            too_small_limit,
            Err(ProjectError::JsonEntryTooLarge { .. })
        ));

        // Existing readable archive on disk remains untouched and readable.
        let reloaded = load_zcraft(&archive_path).expect("original archive intact");
        assert_eq!(reloaded.name, "SafeOriginal");

        // Manifest metadata (created_utc + plugin features) survives open -> save -> open.
        let mut custom_manifest = serde_json::json!({
            "format": "zoidcraft",
            "schema_version": 1,
            "app_version": "0.1.0",
            "project_name": "FeatureTest",
            "created_utc": "2025-01-02T03:04:05Z",
            "modified_utc": "2025-01-02T03:04:05Z",
            "required_plugins": [
                { "id": "expressions-plus", "features": ["expressions", "sequence-controls"] }
            ],
            "missing_assets": [],
            "integrity": {}
        });
        let p_json = serde_json::to_vec(&Project::new_cm3_default()).expect("project json");
        custom_manifest["integrity"]["project.json"] = serde_json::json!({
            "size": p_json.len(),
            "sha256": sha256_hex(&p_json)
        });
        let m_json = serde_json::to_vec(&custom_manifest).expect("manifest json");
        let tgz = build_raw_tgz(&[
            ("manifest.json", tar::EntryType::Regular, &m_json),
            ("project.json", tar::EntryType::Regular, &p_json),
        ]);
        let opened = load_zcraft_from_bytes(&tgz).expect("load spec03 manifest");
        assert!(opened.plugin_requirements.contains("expressions-plus"));
        let resaved = save_zcraft_to_bytes(&opened).expect("resave");
        let mut tar2 = tar::Archive::new(GzDecoder::new(resaved.as_slice()));
        let mut resaved_manifest: Option<serde_json::Value> = None;
        for e in tar2.entries().expect("entries") {
            let mut e = e.expect("entry");
            if e.path().expect("path").to_string_lossy() == "manifest.json" {
                let mut buf = Vec::new();
                e.read_to_end(&mut buf).expect("read");
                resaved_manifest = Some(serde_json::from_slice(&buf).expect("parse"));
            }
        }
        let rm = resaved_manifest.expect("manifest preserved");
        assert_eq!(rm["created_utc"], "2025-01-02T03:04:05Z");
        assert_eq!(rm["required_plugins"][0]["id"], "expressions-plus");
        assert_eq!(
            rm["required_plugins"][0]["features"],
            serde_json::json!(["expressions", "sequence-controls"])
        );

        // If manifest later clears features to [], stale features in project.json are cleared on resave.
        let mut stale_project = opened.clone();
        stale_project.preserved.insert(
            "manifest_plugin_features".to_owned(),
            serde_json::json!({ "expressions-plus": ["stale-feature"] }),
        );
        let p_stale_json = serde_json::to_vec(&stale_project).expect("stale project json");
        let empty_feat_manifest = serde_json::json!({
            "format": "zoidcraft",
            "schema_version": 1,
            "app_version": "0.1.0",
            "project_name": "EmptyFeat",
            "created_utc": "2025-01-02T03:04:05Z",
            "modified_utc": "2025-01-02T03:04:05Z",
            "required_plugins": [{ "id": "expressions-plus", "features": [] }],
            "missing_assets": [],
            "integrity": {
                "project.json": { "size": p_stale_json.len(), "sha256": sha256_hex(&p_stale_json) }
            }
        });
        let m_empty_json = serde_json::to_vec(&empty_feat_manifest).expect("empty manifest");
        let tgz_empty = build_raw_tgz(&[
            ("manifest.json", tar::EntryType::Regular, &m_empty_json),
            ("project.json", tar::EntryType::Regular, &p_stale_json),
        ]);
        let opened_empty = load_zcraft_from_bytes(&tgz_empty).expect("load empty features");
        let resaved_empty = save_zcraft_to_bytes(&opened_empty).expect("resave empty features");
        let mut tar3 = tar::Archive::new(GzDecoder::new(resaved_empty.as_slice()));
        let mut rm3: Option<serde_json::Value> = None;
        for e in tar3.entries().expect("entries") {
            let mut e = e.expect("entry");
            if e.path().expect("path").to_string_lossy() == "manifest.json" {
                let mut buf = Vec::new();
                e.read_to_end(&mut buf).expect("read");
                rm3 = Some(serde_json::from_slice(&buf).expect("parse"));
            }
        }
        assert_eq!(
            rm3.expect("manifest")["required_plugins"][0]["features"],
            serde_json::json!([])
        );

        // Long asset path triggering GNU @LongLink header obeys exact uncompressed TAR limit.
        let mut long_proj = Project::new_cm3_default();
        let long_key = "a".repeat(140);
        long_proj.assets.insert(
            long_key.clone(),
            AssetRecord {
                id: long_key,
                kind: AssetKind::Misc,
                source: AssetSource::File,
                filename: "long.bin".to_owned(),
                url: None,
                external: false,
                bytes: Some(vec![7u8; 512].into()),
                missing: false,
                sha256: sha256_hex(&[7u8; 512]),
                size: 512,
                preserved: BTreeMap::new(),
            },
        );
        let full_bytes = save_zcraft_to_bytes(&long_proj).expect("save long path");
        let mut raw_tar = Vec::new();
        GzDecoder::new(full_bytes.as_slice())
            .read_to_end(&mut raw_tar)
            .expect("gunzip");
        // Exact limit succeeds, limit - 1 fails with ArchiveTooLarge.
        assert!(
            save_zcraft_to_bytes_with_limits(
                &long_proj,
                raw_tar.len() as u64,
                MAX_JSON_ENTRY_BYTES,
                MAX_ARCHIVE_ENTRIES,
                MAX_JSON_NESTING_DEPTH,
            )
            .is_ok()
        );
        assert!(matches!(
            save_zcraft_to_bytes_with_limits(
                &long_proj,
                raw_tar.len() as u64 - 1,
                MAX_JSON_ENTRY_BYTES,
                MAX_ARCHIVE_ENTRIES,
                MAX_JSON_NESTING_DEPTH,
            ),
            Err(ProjectError::ArchiveTooLarge { .. })
        ));
    }

    #[test]
    fn zcraft_roundtrips_standard_and_namespaced_plugin_effects() {
        let dir = TestDir::new();
        let archive_path = dir.0.join("effects.zcraft");

        let mut project = Project::new_cm3_default();
        let layer = &mut project.sequence.video_tracks[0].clips[0].layer;
        layer
            .effects
            .push(crate::effects::create_standard_effect("bloom").expect("bloom"));
        layer
            .effects
            .push(crate::effects::create_zoidium_effect("vhs").expect("vhs"));
        project
            .plugin_requirements
            .insert("openzoid-legacy".to_owned());

        save_zcraft(&project, &archive_path).expect("save project with standard and plugin fx");
        let loaded = load_zcraft(&archive_path).expect("load project with standard and plugin fx");
        let loaded_fx = &loaded.sequence.video_tracks[0].clips[0].layer.effects;
        assert_eq!(loaded_fx.len(), 2);
        assert_eq!(loaded_fx[0].kind, EffectKind::Standard("bloom".to_owned()));
        assert_eq!(
            loaded_fx[1].kind,
            EffectKind::Plugin {
                plugin_id: "openzoid-legacy".to_owned(),
                effect_id: "vhs".to_owned(),
            }
        );
    }

    #[test]
    fn save_rejects_non_finite_floats_without_clobbering_existing_file() {
        let dir = TestDir::new();
        let archive_path = dir.0.join("finite.zcraft");

        let valid = Project::new_cm3_default();
        save_zcraft(&valid, &archive_path).expect("initial save");

        let mut bad = Project::new_cm3_default();
        bad.sequence.video_tracks[0].clips[0].layer.opacity =
            crate::model::PropertyTrack::number(f64::NAN);
        assert!(save_zcraft(&bad, &archive_path).is_err());

        let reloaded = load_zcraft(&archive_path).expect("existing file must remain readable");
        assert_eq!(reloaded.name, valid.name);
    }

    #[test]
    fn loader_sanitizes_compositions_and_enforces_integrity_versions_and_duplicates() {
        // 1. Sanitizes compositions and nested layer resolutions.
        let mut proj = Project::new_cm3_default();
        let comp_id = uuid::Uuid::new_v4();
        let mut comp = Sequence {
            fps: 0,
            resolution: [0, 0],
            length_frames: -5.0,
            ..Sequence::default()
        };
        let mut nested_child = Layer::new("Child", LayerKind::Generator, [0, 0]);
        nested_child.resolution = [0, 0];
        let mut parent_layer = Layer::new(
            "Parent",
            LayerKind::Composite {
                layers: vec![nested_child],
            },
            [0, 0],
        );
        parent_layer.resolution = [0, 0];
        comp.video_tracks.push(crate::model::VideoTrack {
            id: uuid::Uuid::new_v4(),
            name: "V1".into(),
            enabled: true,
            solo: false,
            locked: false,
            is_3d: false,
            clips: vec![crate::model::VideoClip {
                id: uuid::Uuid::new_v4(),
                name: "CompClip".into(),
                start: 0.0,
                length: 10.0,
                link: None,
                media: None,
                time_curve: crate::model::PropertyTrack::linear_time_curve(10.0, 30),
                layer: parent_layer,
                preserved: BTreeMap::new(),
            }],
            preserved: BTreeMap::new(),
        });
        proj.compositions.insert(comp_id, comp);
        let bytes = save_zcraft_to_bytes(&proj).expect("save");
        let loaded = load_zcraft_from_bytes(&bytes).expect("load");
        let loaded_comp = &loaded.compositions[&comp_id];
        assert_eq!(loaded_comp.fps, 1);
        assert_eq!(loaded_comp.resolution, [1, 1]);
        assert!((loaded_comp.length_frames - 1.0).abs() < 1e-9);
        let loaded_layer = &loaded_comp.video_tracks[0].clips[0].layer;
        assert_eq!(loaded_layer.resolution, [1, 1]);
        let LayerKind::Composite { ref layers } = loaded_layer.kind else {
            panic!("expected composite");
        };
        assert_eq!(layers[0].resolution, [1, 1]);

        // 2. Rejects duplicate manifest.json and duplicate project.json.
        let base_proj = Project::new_cm3_default();
        let p_json = serde_json::to_vec(&base_proj).expect("json");
        let valid_meta = serde_json::to_vec(&ZcraftMeta {
            format: "zoidcraft".into(),
            schema_version: PROJECT_SCHEMA_VERSION,
            app_version: "0.1.0".into(),
            project_name: "Dup".into(),
            created_utc: String::new(),
            modified_utc: String::new(),
            imported_from_pz_version: None,
            required_plugins: Vec::new(),
            missing_assets: Vec::new(),
            integrity: BTreeMap::new(),
        })
        .expect("meta");
        let dup_manifest = build_raw_tgz(&[
            ("manifest.json", tar::EntryType::Regular, &valid_meta),
            ("manifest.json", tar::EntryType::Regular, &valid_meta),
            ("project.json", tar::EntryType::Regular, &p_json),
        ]);
        assert!(matches!(
            load_zcraft_from_bytes(&dup_manifest),
            Err(ProjectError::UnsupportedFormat(_))
        ));
        let dup_project = build_raw_tgz(&[
            ("manifest.json", tar::EntryType::Regular, &valid_meta),
            ("project.json", tar::EntryType::Regular, &p_json),
            ("project.json", tar::EntryType::Regular, &p_json),
        ]);
        assert!(matches!(
            load_zcraft_from_bytes(&dup_project),
            Err(ProjectError::UnsupportedFormat(_))
        ));

        // 3. Rejects future schema_version and project.version.
        let future_meta = serde_json::to_vec(&ZcraftMeta {
            format: "zoidcraft".into(),
            schema_version: PROJECT_SCHEMA_VERSION + 1,
            app_version: "9.9.9".into(),
            project_name: "Future".into(),
            created_utc: String::new(),
            modified_utc: String::new(),
            imported_from_pz_version: None,
            required_plugins: Vec::new(),
            missing_assets: Vec::new(),
            integrity: BTreeMap::new(),
        })
        .expect("future meta");
        let future_manifest_tgz = build_raw_tgz(&[
            ("manifest.json", tar::EntryType::Regular, &future_meta),
            ("project.json", tar::EntryType::Regular, &p_json),
        ]);
        assert!(matches!(
            load_zcraft_from_bytes(&future_manifest_tgz),
            Err(ProjectError::UnsupportedFormat(_))
        ));

        let mut future_proj = Project::new_cm3_default();
        future_proj.version = PROJECT_SCHEMA_VERSION + 1;
        let fp_json = serde_json::to_vec(&future_proj).expect("fp json");
        let future_proj_tgz = build_raw_tgz(&[("project.json", tar::EntryType::Regular, &fp_json)]);
        assert!(matches!(
            load_zcraft_from_bytes(&future_proj_tgz),
            Err(ProjectError::UnsupportedFormat(_))
        ));

        // 4. Rejects IntegrityEntry size mismatch even when sha256 matches.
        let mut bad_size_integrity = BTreeMap::new();
        bad_size_integrity.insert(
            "project.json".to_owned(),
            IntegrityEntry {
                size: p_json.len() as u64 + 1,
                sha256: sha256_hex(&p_json),
            },
        );
        let bad_size_meta = serde_json::to_vec(&ZcraftMeta {
            format: "zoidcraft".into(),
            schema_version: PROJECT_SCHEMA_VERSION,
            app_version: "0.1.0".into(),
            project_name: "BadSize".into(),
            created_utc: String::new(),
            modified_utc: String::new(),
            imported_from_pz_version: None,
            required_plugins: Vec::new(),
            missing_assets: Vec::new(),
            integrity: bad_size_integrity,
        })
        .expect("bad size meta");
        let bad_size_tgz = build_raw_tgz(&[
            ("manifest.json", tar::EntryType::Regular, &bad_size_meta),
            ("project.json", tar::EntryType::Regular, &p_json),
        ]);
        assert!(matches!(
            load_zcraft_from_bytes(&bad_size_tgz),
            Err(ProjectError::IntegrityMismatch { .. })
        ));

        // 5. Rejects tampered asset against record.sha256 even without manifest.json.
        let mut asset_proj = Project::new_cm3_default();
        let key = asset_proj.insert_binary_asset(AssetKind::Image, "a.png", b"good".to_vec());
        let ap_json = serde_json::to_vec(&asset_proj).expect("ap json");
        let asset_path = format!("assets/{key}");
        let tampered_no_manifest = build_raw_tgz(&[
            ("project.json", tar::EntryType::Regular, &ap_json),
            (&asset_path, tar::EntryType::Regular, b"evil"),
        ]);
        assert!(matches!(
            load_zcraft_from_bytes(&tampered_no_manifest),
            Err(ProjectError::IntegrityMismatch { .. })
        ));
    }

    #[test]
    fn raw_compressed_limit_maps_to_archive_too_large_during_entry_read() {
        let mut proj = Project::new_cm3_default();
        // Incompressible pseudo-random bytes so compressed stream is larger than raw limit.
        let mut blob = Vec::with_capacity(8192);
        let mut state: u32 = 0x1234_5678;
        for _ in 0..8192 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            blob.push((state >> 24) as u8);
        }
        proj.insert_binary_asset(AssetKind::Misc, "noise.bin", blob);
        let bytes = save_zcraft_to_bytes(&proj).expect("save");
        // Set max_uncompressed smaller than compressed size so `raw_exceeded` triggers mid-entry.
        let limit = (bytes.len() / 2) as u64;
        assert!(matches!(
            load_zcraft_from_reader_with_limits(
                bytes.as_slice(),
                limit,
                MAX_JSON_ENTRY_BYTES,
                MAX_ARCHIVE_ENTRIES,
                MAX_RETAINED_ASSET_BYTES,
            ),
            Err(ProjectError::ArchiveTooLarge { .. })
        ));
    }

    #[test]
    fn rejects_truncated_gzip_trailer_on_load() {
        let proj = Project::new_cm3_default();
        let bytes = save_zcraft_to_bytes(&proj).expect("save valid .zcraft");
        // Strip the last 4 bytes (inside the 8-byte gzip CRC32/ISIZE trailer) so the TAR
        // entries themselves decompress completely, but the gzip stream is truncated.
        let truncated = &bytes[..bytes.len().saturating_sub(4)];
        let err = load_zcraft_from_bytes(truncated).expect_err("truncated gzip must fail");
        assert!(
            matches!(err, ProjectError::Io(_)),
            "expected Io error on truncated gzip trailer, got: {err:?}"
        );

        // Also reject a corrupted CRC byte in the gzip trailer.
        let mut bad_crc = bytes.clone();
        let idx = bad_crc.len() - 6;
        bad_crc[idx] ^= 0xFF;
        let err_crc = load_zcraft_from_bytes(&bad_crc).expect_err("corrupt gzip CRC must fail");
        assert!(
            matches!(err_crc, ProjectError::Io(_)),
            "expected Io error on corrupt gzip CRC, got: {err_crc:?}"
        );
    }

    #[test]
    fn adaptive_gzip_compression_selects_stored_for_large_media_and_fast_otherwise() {
        let two_mib = vec![0x42u8; 2 * 1024 * 1024];
        let half_mib = vec![0x11u8; 512 * 1024];
        let one_mib = vec![0x22u8; 1024 * 1024];

        // Empty or small assets -> Compression::fast()
        assert_eq!(choose_archive_gzip_compression(&[]), Compression::fast());
        assert_eq!(
            choose_archive_gzip_compression(&[("logo.png".to_owned(), half_mib.as_slice())]),
            Compression::fast()
        );

        // >= 1 MiB and > 50% already-compressed extension -> Compression::none()
        assert_eq!(
            choose_archive_gzip_compression(&[("clip.MP4".to_owned(), one_mib.as_slice())]),
            Compression::none()
        );
        assert_eq!(
            choose_archive_gzip_compression(&[
                ("clip.mp4".to_owned(), two_mib.as_slice()),
                ("raw.wav".to_owned(), one_mib.as_slice()),
            ]),
            Compression::none()
        );

        // <= 50% already-compressed -> Compression::fast()
        assert_eq!(
            choose_archive_gzip_compression(&[
                ("clip.mp4".to_owned(), one_mib.as_slice()),
                ("raw.wav".to_owned(), one_mib.as_slice()),
            ]),
            Compression::fast()
        );
        assert_eq!(
            choose_archive_gzip_compression(&[("audio.wav".to_owned(), two_mib.as_slice())]),
            Compression::fast()
        );

        // Full disk roundtrip with >1 MiB MP4 exercises stored-block single-member gzip streaming.
        let dir = TestDir::new();
        let path = dir.0.join("large_video.zcraft");
        let mut proj = Project::new_cm3_default();
        let key = proj.insert_binary_asset(AssetKind::Av, "footage.mp4", two_mib.clone());
        save_zcraft(&proj, &path).expect("save streaming stored-block zcraft");
        let loaded = load_zcraft(&path).expect("load stored-block zcraft");
        assert_eq!(
            loaded.assets[&key].bytes.as_deref(),
            Some(two_mib.as_slice())
        );
    }
}
