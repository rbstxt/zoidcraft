//! Clean-room declarative shader pack importer, validator, and disk persistence.
//!
//! Treats every imported folder or `.zip` archive as untrusted:
//! - Rejects path traversal, symlinks, absolute paths, and non-UTF-8 paths.
//! - Enforces strict file count, per-file size, shader size, thumbnail size, and total pack byte limits.
//! - Never executes scripts; script files are ignored and script-only manifests are rejected.
//! - Reuses the caller-provided custom-shader compiler callback to validate every shader.
//! - Skips broken individual effects or group presets with explicit reasons while loading valid entries.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::descriptor::{PluginCategory, PluginDescriptor, PluginKind};
use crate::pack_zip::{extract_zip_pack_files, strip_single_wrapper_folder};

/// Maximum number of files allowed in a single shader pack folder or archive.
pub const MAX_PACK_FILES: usize = 2_000;
/// Maximum total uncompressed size across all files in a single pack (64 MiB).
pub const MAX_PACK_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum size of any single file inside a pack (4 MiB).
pub const MAX_PACK_SINGLE_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum GLSL shader source size (512 KiB, matching `zc_shader::MAX_GLSL_SOURCE_BYTES`).
pub const MAX_PACK_SHADER_BYTES: usize = 512 * 1024;
/// Maximum size of a single effect/group thumbnail image (512 KiB).
pub const MAX_PACK_THUMBNAIL_BYTES: usize = 512 * 1024;
/// Maximum combined number of effects + group presets in a single pack.
pub const MAX_PACK_ENTRIES: usize = 1_000;
/// Maximum nesting depth for EffectGroup presets (matches `zc-session` limit).
pub const MAX_PACK_GROUP_DEPTH: usize = 16;

/// Lightweight summary filename written beside an installed pack for zero-cost lazy startup.
pub const PACK_SUMMARY_FILENAME: &str = "zc-pack-summary.json";

/// Errors returned when importing or loading a shader pack.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PackImportError {
    #[error("I/O error: {0}")]
    Io(String),
    #[error("invalid archive: {0}")]
    InvalidArchive(String),
    #[error("invalid or unsafe path in pack: {0}")]
    InvalidPath(String),
    #[error("pack exceeds maximum file count ({limit})")]
    TooManyFiles { limit: usize },
    #[error("file '{path}' exceeds maximum size ({limit_bytes} bytes)")]
    FileTooLarge { path: String, limit_bytes: u64 },
    #[error("pack exceeds maximum total size ({limit_bytes} bytes)")]
    PackTooLarge { limit_bytes: u64 },
    #[error("pack exceeds maximum entry count ({limit})")]
    TooManyEntries { limit: usize },
    #[error("missing manifest.json (or bundle.json) in shader pack")]
    MissingManifest,
    #[error("invalid manifest.json: {0}")]
    InvalidManifest(String),
    #[error("script plugins are not supported; only declarative shader packs can be imported")]
    ScriptsUnsupported,
    #[error("pack ID '{id}' conflicts with a built-in engine plugin")]
    ReservedPluginId { id: String },
    #[error("no valid effects or group presets found in pack ({reason})")]
    NoValidEntries { reason: String },
}

/// Reason a single effect or group entry inside a pack was skipped while the rest loaded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkippedPackEntry {
    pub id: String,
    pub kind: String,
    pub reason: String,
}

/// One validated standalone shader effect imported from a user shader pack.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedShaderEffect {
    pub id: String,
    pub plugin_id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    pub frag_shader: String,
    /// Normalized CM3 / Zoidium CustomShader effect preset JSON with `fragShader` hydrated
    /// and any sidecar `controls.json` metadata merged into `customProperties`.
    pub preset_json: Value,
    pub thumbnail_bytes: Option<Arc<[u8]>>,
    pub thumbnail_ext: Option<String>,
}

impl ImportedShaderEffect {
    /// Canonical namespaced effect ID (`"zoidcraft:<plugin_id>/<id>"`).
    #[must_use]
    pub fn namespaced_id(&self) -> String {
        format!("zoidcraft:{}/{}", self.plugin_id, self.id)
    }
}

/// One validated group preset imported from a user shader pack.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedGroupPreset {
    pub id: String,
    pub plugin_id: String,
    pub name: String,
    pub category: String,
    pub description: String,
    /// Normalized CM3 / Zoidium EffectGroup JSON (`type: 0`) with all child `_zoidiumShader`
    /// references recursively hydrated into `properties.fragShader` and validated.
    pub preset_json: Value,
    pub child_count: usize,
    pub thumbnail_bytes: Option<Arc<[u8]>>,
    pub thumbnail_ext: Option<String>,
}

impl ImportedGroupPreset {
    /// Canonical namespaced group preset ID (`"zoidcraft:<plugin_id>/group/<id>"`).
    #[must_use]
    pub fn namespaced_id(&self) -> String {
        format!("zoidcraft:{}/group/{}", self.plugin_id, self.id)
    }
}

/// Lightweight persisted metadata read off the UI thread on startup without parsing or
/// compiling shaders until the pack is enabled/used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledPackSummary {
    pub descriptor: PluginDescriptor,
    #[serde(default)]
    pub pack_category: String,
    #[serde(default)]
    pub effect_count: usize,
    #[serde(default)]
    pub group_count: usize,
    #[serde(default)]
    pub skipped_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_dir: Option<PathBuf>,
}

/// Fully loaded, validated user-imported shader pack.
#[derive(Debug, Clone, PartialEq)]
pub struct InstalledShaderPack {
    pub descriptor: PluginDescriptor,
    pub pack_category: String,
    pub effects: Vec<ImportedShaderEffect>,
    pub groups: Vec<ImportedGroupPreset>,
    pub skipped: Vec<SkippedPackEntry>,
    pub source_dir: Option<PathBuf>,
}

impl InstalledShaderPack {
    /// Builds the lightweight startup summary for this pack.
    #[must_use]
    pub fn summary(&self) -> InstalledPackSummary {
        InstalledPackSummary {
            descriptor: self.descriptor.clone(),
            pack_category: self.pack_category.clone(),
            effect_count: self.effects.len(),
            group_count: self.groups.len(),
            skipped_count: self.skipped.len(),
            source_dir: self.source_dir.clone(),
        }
    }
}

/// Result of importing a pack from disk or archive bytes, including sanitized files ready to persist.
#[derive(Debug, Clone)]
pub struct PreparedShaderPackImport {
    pub pack: InstalledShaderPack,
    pub sanitized_files: BTreeMap<String, Arc<[u8]>>,
}

/// Validates a safe pack/entry identifier (`^[a-z0-9][a-z0-9_-]*$`, max 64 chars).
pub fn is_valid_pack_identifier(id: &str) -> bool {
    if id.is_empty() || id.len() > 64 {
        return false;
    }
    let bytes = id.as_bytes();
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return false;
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// Returns `true` for executable/script file extensions that are never stored or executed.
pub fn is_forbidden_script_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let Some((_, ext)) = lower.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext,
        "js" | "mjs"
            | "cjs"
            | "ts"
            | "tsx"
            | "jsx"
            | "wasm"
            | "sh"
            | "bash"
            | "zsh"
            | "bat"
            | "cmd"
            | "ps1"
            | "exe"
            | "dll"
            | "so"
            | "dylib"
            | "py"
            | "rb"
            | "pl"
            | "php"
    )
}

/// Validates and normalizes a relative path inside a pack, stripping optional `?query`/`#fragment`
/// suffixes and leading `./` segments while rejecting traversal (`..`), absolute paths,
/// backslashes, drive prefixes, NUL bytes, and control characters.
pub fn normalize_relative_pack_path(raw: &str) -> Result<String, PackImportError> {
    let trimmed = raw.trim();
    let no_frag = trimmed.split('#').next().unwrap_or(trimmed);
    let path_part = no_frag.split('?').next().unwrap_or(no_frag).trim();
    if path_part.is_empty() {
        return Err(PackImportError::InvalidPath("empty path".to_owned()));
    }
    if path_part.len() > 512 {
        return Err(PackImportError::InvalidPath("path too long".to_owned()));
    }
    if path_part.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7f) {
        return Err(PackImportError::InvalidPath(
            "control characters in path".to_owned(),
        ));
    }
    if path_part.contains('\\') || path_part.starts_with('/') {
        return Err(PackImportError::InvalidPath(path_part.to_owned()));
    }
    // Reject Windows drive letter prefixes like `C:` or URL schemes like `http:`.
    if path_part
        .split('/')
        .next()
        .is_some_and(|first| first.contains(':'))
    {
        return Err(PackImportError::InvalidPath(path_part.to_owned()));
    }

    let mut segments = Vec::new();
    let mut allow_leading_dot = true;
    for seg in path_part.split('/') {
        if seg == "." && allow_leading_dot {
            continue;
        }
        allow_leading_dot = false;
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(PackImportError::InvalidPath(path_part.to_owned()));
        }
        segments.push(seg);
    }
    if segments.is_empty() {
        return Err(PackImportError::InvalidPath(path_part.to_owned()));
    }
    Ok(segments.join("/"))
}

type ResolvedPackFile<'a> = (String, &'a Arc<[u8]>);
type SidecarControlsMap = BTreeMap<String, BTreeMap<String, Value>>;

fn resolve_pack_file<'a>(
    files: &'a BTreeMap<String, Arc<[u8]>>,
    raw_ref: &str,
) -> Result<Option<ResolvedPackFile<'a>>, PackImportError> {
    let normalized = normalize_relative_pack_path(raw_ref)?;
    if let Some(bytes) = files.get(&normalized) {
        return Ok(Some((normalized, bytes)));
    }
    // Support Zoidium's `./plugins/<pack-dir>/<subpath>` reference convention cleanly
    // against the already-isolated in-memory pack file map.
    if let Some(after_plugins) = normalized.strip_prefix("plugins/")
        && let Some((_, rest)) = after_plugins.split_once('/')
        && !rest.is_empty()
        && let Some(bytes) = files.get(rest)
    {
        return Ok(Some((rest.to_owned(), bytes)));
    }
    Ok(None)
}

fn looks_like_supported_thumbnail(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("jpg");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    None
}

fn resolve_entry_thumbnail(
    files: &BTreeMap<String, Arc<[u8]>>,
    explicit_ref: Option<&str>,
    entry_id: &str,
) -> (Option<Arc<[u8]>>, Option<String>) {
    if let Some(raw_ref) = explicit_ref
        && let Ok(Some((_, bytes))) = resolve_pack_file(files, raw_ref)
        && bytes.len() <= MAX_PACK_THUMBNAIL_BYTES
        && let Some(ext) = looks_like_supported_thumbnail(bytes)
    {
        return (Some(Arc::clone(bytes)), Some(ext.to_owned()));
    }
    for dir in ["thumbnails", "thumbs", "icons", "previews"] {
        for ext in ["png", "jpg", "jpeg", "webp"] {
            let candidate = format!("{dir}/{entry_id}.{ext}");
            if let Some(bytes) = files.get(&candidate)
                && bytes.len() <= MAX_PACK_THUMBNAIL_BYTES
                && let Some(detected_ext) = looks_like_supported_thumbnail(bytes)
            {
                return (Some(Arc::clone(bytes)), Some(detected_ext.to_owned()));
            }
        }
    }
    (None, None)
}

fn sanitize_text_field(raw: &str, max_len: usize) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
        .take(max_len)
        .collect();
    cleaned.trim().to_owned()
}

fn pack_accent_color(id: &str) -> [u8; 3] {
    let mut hash = 2_166_136_261u32;
    for b in id.as_bytes() {
        hash ^= u32::from(*b);
        hash = hash.wrapping_mul(16_777_619);
    }
    let palette: [[u8; 3]; 6] = [
        [126, 200, 227],
        [174, 148, 240],
        [244, 158, 122],
        [134, 212, 166],
        [235, 198, 118],
        [224, 142, 178],
    ];
    palette[(hash as usize) % palette.len()]
}

#[derive(Debug, Deserialize)]
struct RawManifest {
    id: Option<String>,
    name: Option<String>,
    author: Option<String>,
    version: Option<String>,
    description: Option<String>,
    category: Option<String>,
    #[serde(rename = "sourceFormat")]
    source_format: Option<String>,
    #[serde(default)]
    effects: Vec<Value>,
    #[serde(default)]
    groups: Vec<Value>,
    #[serde(default)]
    modules: Vec<Value>,
    #[serde(rename = "coreScripts", default)]
    core_scripts: Vec<Value>,
    #[serde(rename = "nativeEffects", default)]
    native_effects: Vec<Value>,
}

fn read_sidecar_string_map(
    files: &BTreeMap<String, Arc<[u8]>>,
    filename: &str,
) -> BTreeMap<String, String> {
    files
        .get(filename)
        .and_then(|bytes| serde_json::from_slice::<BTreeMap<String, String>>(bytes).ok())
        .unwrap_or_default()
}

fn read_sidecar_controls_map(files: &BTreeMap<String, Arc<[u8]>>) -> SidecarControlsMap {
    files
        .get("controls.json")
        .and_then(|bytes| {
            serde_json::from_slice::<BTreeMap<String, BTreeMap<String, Value>>>(bytes).ok()
        })
        .unwrap_or_default()
}

/// Merges optional sidecar `controls.json` definitions (e.g. `kind: "dropdown"` + `items`,
/// `kind: "checkbox"`) into matching `customProperties` entries' `type.zoidiumShader`.
fn apply_controls_overrides(preset: &mut Value, controls: &BTreeMap<String, Value>) {
    if controls.is_empty() {
        return;
    }
    let Some(obj) = preset.as_object_mut() else {
        return;
    };
    let Some(cps) = obj
        .get_mut("customProperties")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for cp in cps {
        let Some(cp_obj) = cp.as_object_mut() else {
            continue;
        };
        let prop_name = cp_obj
            .get("properties")
            .and_then(Value::as_object)
            .and_then(|p| p.get("name"))
            .and_then(Value::as_str)
            .or_else(|| cp_obj.get("name").and_then(Value::as_str))
            .map(str::to_owned);
        let Some(name) = prop_name else {
            continue;
        };
        let Some(ctrl_def) = controls.get(&name).and_then(Value::as_object) else {
            continue;
        };
        let type_entry = cp_obj
            .entry("type".to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !type_entry.is_object() {
            let prev = type_entry.clone();
            let mut m = Map::new();
            m.insert("custom".to_owned(), Value::Bool(true));
            m.insert("dynamic".to_owned(), Value::Bool(true));
            m.insert("type".to_owned(), prev);
            *type_entry = Value::Object(m);
        }
        if let Some(type_map) = type_entry.as_object_mut() {
            let z_entry = type_map
                .entry("zoidiumShader".to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if !z_entry.is_object() {
                *z_entry = Value::Object(Map::new());
            }
            if let Some(z_map) = z_entry.as_object_mut() {
                for (k, v) in ctrl_def {
                    z_map.entry(k.clone()).or_insert_with(|| v.clone());
                }
            }
        }
    }
}

fn hydrate_group_effect_node<F>(
    node: &mut Value,
    files: &BTreeMap<String, Arc<[u8]>>,
    validate_shader: &F,
    depth: usize,
) -> Result<(), String>
where
    F: Fn(&str) -> Result<(), String>,
{
    if depth > MAX_PACK_GROUP_DEPTH {
        return Err(format!(
            "group preset nesting depth exceeds limit ({MAX_PACK_GROUP_DEPTH})"
        ));
    }
    let Some(obj) = node.as_object_mut() else {
        return Err("group child entry must be a JSON object".to_owned());
    };

    // Hydrate external shader reference (`_zoidiumShader` or `shader`) into `properties.fragShader`.
    let external_shader_ref = obj
        .remove("_zoidiumShader")
        .or_else(|| {
            // Only treat top-level `shader` as a file path when it does not look like inline GLSL.
            obj.get("shader")
                .and_then(Value::as_str)
                .filter(|s| !s.contains('\n') && !s.contains("gl_FragColor"))
                .map(|s| Value::String(s.to_owned()))
        })
        .and_then(|v| v.as_str().map(str::to_owned));

    if let Some(shader_ref) = external_shader_ref {
        let (_, bytes) = resolve_pack_file(files, &shader_ref)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("missing shader file '{shader_ref}'"))?;
        if bytes.len() > MAX_PACK_SHADER_BYTES {
            return Err(format!(
                "shader '{shader_ref}' exceeds {MAX_PACK_SHADER_BYTES} byte limit"
            ));
        }
        let glsl = std::str::from_utf8(bytes)
            .map_err(|_| format!("shader '{shader_ref}' is not valid UTF-8"))?;
        if glsl.trim().is_empty() {
            return Err(format!("shader '{shader_ref}' is empty"));
        }
        validate_shader(glsl)
            .map_err(|e| format!("shader '{shader_ref}' failed validation: {e}"))?;
        obj.insert("type".to_owned(), json!(1));
        let props = obj
            .entry("properties".to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(pmap) = props.as_object_mut() {
            pmap.insert("fragShader".to_owned(), Value::String(glsl.to_owned()));
        }
    } else if let Some(inline_glsl) = obj
        .get("properties")
        .and_then(Value::as_object)
        .and_then(|p| p.get("fragShader"))
        .and_then(Value::as_str)
    {
        if inline_glsl.len() > MAX_PACK_SHADER_BYTES {
            return Err(format!(
                "inline shader exceeds {MAX_PACK_SHADER_BYTES} byte limit"
            ));
        }
        validate_shader(inline_glsl)
            .map_err(|e| format!("inline child shader failed validation: {e}"))?;
    }

    // Recurse into child effects (`objects` or `effects`).
    for key in ["objects", "effects"] {
        if let Some(children) = obj.get_mut(key).and_then(Value::as_array_mut) {
            for child in children {
                hydrate_group_effect_node(child, files, validate_shader, depth + 1)?;
            }
        }
    }
    Ok(())
}

/// Reads all non-script files from an untrusted directory on disk into a normalized map,
/// rejecting symlinks, path traversal, and files/packs exceeding resource limits.
pub fn read_pack_folder_files(root: &Path) -> Result<BTreeMap<String, Arc<[u8]>>, PackImportError> {
    let canonical_root = fs::canonicalize(root)
        .map_err(|e| PackImportError::Io(format!("cannot open pack folder: {e}")))?;
    if !canonical_root.is_dir() {
        return Err(PackImportError::Io("path is not a directory".to_owned()));
    }

    let mut raw_files: BTreeMap<String, Arc<[u8]>> = BTreeMap::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(canonical_root.clone(), String::new())];
    let mut total_bytes = 0u64;

    while let Some((dir_path, rel_prefix)) = stack.pop() {
        let entries = fs::read_dir(&dir_path)
            .map_err(|e| PackImportError::Io(format!("failed reading directory: {e}")))?;
        for entry_res in entries {
            let entry =
                entry_res.map_err(|e| PackImportError::Io(format!("failed reading entry: {e}")))?;
            let file_name_os = entry.file_name();
            let Some(file_name) = file_name_os.to_str() else {
                return Err(PackImportError::InvalidPath(
                    "non-UTF-8 file name in pack folder".to_owned(),
                ));
            };
            if file_name == ".DS_Store" || file_name == "Thumbs.db" || file_name == "__MACOSX" {
                continue;
            }
            let full_path = entry.path();
            let meta = fs::symlink_metadata(&full_path)
                .map_err(|e| PackImportError::Io(format!("failed inspecting {file_name}: {e}")))?;
            if meta.file_type().is_symlink() {
                return Err(PackImportError::InvalidPath(format!(
                    "symlinks are not allowed in packs: {file_name}"
                )));
            }

            let rel = if rel_prefix.is_empty() {
                file_name.to_owned()
            } else {
                format!("{rel_prefix}/{file_name}")
            };
            let normalized = normalize_relative_pack_path(&rel)?;

            if meta.is_dir() {
                let canon_dir = fs::canonicalize(&full_path).map_err(|e| {
                    PackImportError::Io(format!("cannot resolve {normalized}: {e}"))
                })?;
                if !canon_dir.starts_with(&canonical_root) {
                    return Err(PackImportError::InvalidPath(normalized));
                }
                stack.push((canon_dir, normalized));
                continue;
            }
            if !meta.is_file() || is_forbidden_script_path(&normalized) {
                continue;
            }
            if raw_files.len() >= MAX_PACK_FILES {
                return Err(PackImportError::TooManyFiles {
                    limit: MAX_PACK_FILES,
                });
            }
            if meta.len() > MAX_PACK_SINGLE_FILE_BYTES {
                return Err(PackImportError::FileTooLarge {
                    path: normalized,
                    limit_bytes: MAX_PACK_SINGLE_FILE_BYTES,
                });
            }

            let file = fs::File::open(&full_path)
                .map_err(|e| PackImportError::Io(format!("failed opening {normalized}: {e}")))?;
            let mut buf = Vec::new();
            file.take(MAX_PACK_SINGLE_FILE_BYTES + 1)
                .read_to_end(&mut buf)
                .map_err(|e| PackImportError::Io(format!("failed reading {normalized}: {e}")))?;
            if buf.len() as u64 > MAX_PACK_SINGLE_FILE_BYTES {
                return Err(PackImportError::FileTooLarge {
                    path: normalized,
                    limit_bytes: MAX_PACK_SINGLE_FILE_BYTES,
                });
            }
            total_bytes = total_bytes.saturating_add(buf.len() as u64);
            if total_bytes > MAX_PACK_TOTAL_BYTES {
                return Err(PackImportError::PackTooLarge {
                    limit_bytes: MAX_PACK_TOTAL_BYTES,
                });
            }
            raw_files.insert(normalized, Arc::from(buf));
        }
    }

    Ok(strip_single_wrapper_folder(raw_files))
}

/// Parses and validates a shader pack from an already-bounded virtual file map.
///
/// `validate_shader` should invoke the custom-shader compiler (e.g. `zc_shader::translate_glsl_es100`)
/// so every shader respects ZoidCraft's compiler and size limits.
pub fn parse_shader_pack_files<F>(
    mut files: BTreeMap<String, Arc<[u8]>>,
    validate_shader: F,
) -> Result<PreparedShaderPackImport, PackImportError>
where
    F: Fn(&str) -> Result<(), String>,
{
    // Extract manifest either from `manifest.json` or from `bundle.json` (merging bundled assets).
    let manifest_value: Value = if let Some(manifest_bytes) = files.get("manifest.json") {
        serde_json::from_slice(manifest_bytes)
            .map_err(|e| PackImportError::InvalidManifest(e.to_string()))?
    } else if let Some(bundle_bytes) = files.get("bundle.json").cloned() {
        let bundle_val: Value = serde_json::from_slice(&bundle_bytes)
            .map_err(|e| PackImportError::InvalidManifest(format!("invalid bundle.json: {e}")))?;
        let manifest = bundle_val.get("manifest").cloned().ok_or_else(|| {
            PackImportError::InvalidManifest("bundle.json missing manifest".to_owned())
        })?;
        if let Some(assets) = bundle_val.get("assets").and_then(Value::as_object) {
            if let Some(text_map) = assets.get("text").and_then(Value::as_object) {
                for (raw_key, val) in text_map {
                    if let Ok(norm) = normalize_relative_pack_path(raw_key)
                        && !is_forbidden_script_path(&norm)
                        && let Some(s) = val.as_str()
                    {
                        let stripped = norm
                            .strip_prefix("plugins/")
                            .and_then(|r| r.split_once('/').map(|(_, rest)| rest.to_owned()))
                            .unwrap_or(norm);
                        files
                            .entry(stripped)
                            .or_insert_with(|| Arc::from(s.as_bytes()));
                    }
                }
            }
            if let Some(json_map) = assets.get("json").and_then(Value::as_object) {
                for (raw_key, val) in json_map {
                    if let Ok(norm) = normalize_relative_pack_path(raw_key)
                        && !is_forbidden_script_path(&norm)
                        && let Ok(encoded) = serde_json::to_vec(val)
                    {
                        let stripped = norm
                            .strip_prefix("plugins/")
                            .and_then(|r| r.split_once('/').map(|(_, rest)| rest.to_owned()))
                            .unwrap_or(norm);
                        files.entry(stripped).or_insert_with(|| Arc::from(encoded));
                    }
                }
            }
        }
        manifest
    } else {
        return Err(PackImportError::MissingManifest);
    };

    let raw: RawManifest = serde_json::from_value(manifest_value)
        .map_err(|e| PackImportError::InvalidManifest(e.to_string()))?;

    let pack_id = raw
        .id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| PackImportError::InvalidManifest("missing required 'id'".to_owned()))?
        .to_owned();
    if !is_valid_pack_identifier(&pack_id) {
        return Err(PackImportError::InvalidManifest(format!(
            "invalid pack id '{pack_id}' (use lowercase letters, digits, '-' or '_')"
        )));
    }

    // Reject script-only / guest-script plugins so untrusted packs can never run code.
    let has_scripts = raw.source_format.as_deref() == Some("guest-script-v1")
        || !raw.modules.is_empty()
        || !raw.core_scripts.is_empty()
        || !raw.native_effects.is_empty();
    if raw.effects.is_empty() && raw.groups.is_empty() {
        if has_scripts {
            return Err(PackImportError::ScriptsUnsupported);
        }
        return Err(PackImportError::InvalidManifest(
            "pack manifest must declare at least one effect or group preset".to_owned(),
        ));
    }

    let declared_total = raw.effects.len().saturating_add(raw.groups.len());
    if declared_total > MAX_PACK_ENTRIES {
        return Err(PackImportError::TooManyEntries {
            limit: MAX_PACK_ENTRIES,
        });
    }

    let pack_name = raw
        .name
        .as_deref()
        .map(|s| sanitize_text_field(s, 128))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| pack_id.clone());
    let pack_author = raw
        .author
        .as_deref()
        .map(|s| sanitize_text_field(s, 128))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Imported".to_owned());
    let pack_version = raw
        .version
        .as_deref()
        .map(|s| sanitize_text_field(s, 64))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "1.0.0".to_owned());
    let pack_description = raw
        .description
        .as_deref()
        .map(|s| sanitize_text_field(s, 512))
        .unwrap_or_default();
    let pack_category = raw
        .category
        .as_deref()
        .map(|s| sanitize_text_field(s, 96))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| pack_name.clone());

    let sidecar_categories = read_sidecar_string_map(&files, "categories.json");
    let sidecar_descriptions = read_sidecar_string_map(&files, "descriptions.json");
    let sidecar_display_names = read_sidecar_string_map(&files, "display-names.json");
    let sidecar_controls = read_sidecar_controls_map(&files);

    let mut effects = Vec::new();
    let mut groups = Vec::new();
    let mut skipped = Vec::new();
    let mut seen_effect_ids = BTreeSet::new();
    let mut seen_group_ids = BTreeSet::new();

    for (idx, entry_val) in raw.effects.iter().enumerate() {
        let Some(entry_obj) = entry_val.as_object() else {
            skipped.push(SkippedPackEntry {
                id: format!("effect#{idx}"),
                kind: "effect".to_owned(),
                reason: "effect entry is not a JSON object".to_owned(),
            });
            continue;
        };
        let entry_id = entry_obj
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        if !is_valid_pack_identifier(&entry_id) {
            skipped.push(SkippedPackEntry {
                id: if entry_id.is_empty() {
                    format!("effect#{idx}")
                } else {
                    entry_id
                },
                kind: "effect".to_owned(),
                reason: "invalid effect id".to_owned(),
            });
            continue;
        }
        if !seen_effect_ids.insert(entry_id.clone()) {
            skipped.push(SkippedPackEntry {
                id: entry_id,
                kind: "effect".to_owned(),
                reason: "duplicate effect id".to_owned(),
            });
            continue;
        }

        let display_name = sidecar_display_names
            .get(&entry_id)
            .map(String::as_str)
            .or_else(|| entry_obj.get("name").and_then(Value::as_str))
            .map(|s| sanitize_text_field(s, 128))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| entry_id.clone());

        let category = sidecar_categories
            .get(&entry_id)
            .map(String::as_str)
            .or_else(|| entry_obj.get("category").and_then(Value::as_str))
            .map(|s| sanitize_text_field(s, 96))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| pack_category.clone());

        let description = sidecar_descriptions
            .get(&entry_id)
            .map(String::as_str)
            .or_else(|| entry_obj.get("description").and_then(Value::as_str))
            .map(|s| sanitize_text_field(s, 256))
            .unwrap_or_default();

        let Some(shader_ref) = entry_obj.get("shader").and_then(Value::as_str) else {
            skipped.push(SkippedPackEntry {
                id: entry_id,
                kind: "effect".to_owned(),
                reason: "missing 'shader' path".to_owned(),
            });
            continue;
        };
        let shader_bytes = match resolve_pack_file(&files, shader_ref) {
            Ok(Some((_, bytes))) => bytes,
            Ok(None) => {
                skipped.push(SkippedPackEntry {
                    id: entry_id,
                    kind: "effect".to_owned(),
                    reason: format!("missing shader file '{shader_ref}'"),
                });
                continue;
            }
            Err(err) => {
                skipped.push(SkippedPackEntry {
                    id: entry_id,
                    kind: "effect".to_owned(),
                    reason: err.to_string(),
                });
                continue;
            }
        };
        if shader_bytes.len() > MAX_PACK_SHADER_BYTES {
            skipped.push(SkippedPackEntry {
                id: entry_id,
                kind: "effect".to_owned(),
                reason: format!("shader exceeds {MAX_PACK_SHADER_BYTES} byte limit"),
            });
            continue;
        }
        let Ok(glsl_str) = std::str::from_utf8(shader_bytes) else {
            skipped.push(SkippedPackEntry {
                id: entry_id,
                kind: "effect".to_owned(),
                reason: "shader file is not valid UTF-8".to_owned(),
            });
            continue;
        };
        if glsl_str.trim().is_empty() {
            skipped.push(SkippedPackEntry {
                id: entry_id,
                kind: "effect".to_owned(),
                reason: "shader source is empty".to_owned(),
            });
            continue;
        }
        if let Err(err) = validate_shader(glsl_str) {
            skipped.push(SkippedPackEntry {
                id: entry_id,
                kind: "effect".to_owned(),
                reason: format!("shader validation failed: {err}"),
            });
            continue;
        }

        // Load optional preset JSON (or synthesize a clean CustomShader preset).
        let mut preset_json: Value =
            if let Some(preset_ref) = entry_obj.get("preset").and_then(Value::as_str) {
                match resolve_pack_file(&files, preset_ref) {
                    Ok(Some((_, bytes))) => match serde_json::from_slice::<Value>(bytes) {
                        Ok(v) if v.is_object() => v,
                        Ok(_) => {
                            skipped.push(SkippedPackEntry {
                                id: entry_id,
                                kind: "effect".to_owned(),
                                reason: format!("preset '{preset_ref}' must be a JSON object"),
                            });
                            continue;
                        }
                        Err(e) => {
                            skipped.push(SkippedPackEntry {
                                id: entry_id,
                                kind: "effect".to_owned(),
                                reason: format!("invalid preset JSON '{preset_ref}': {e}"),
                            });
                            continue;
                        }
                    },
                    Ok(None) => {
                        skipped.push(SkippedPackEntry {
                            id: entry_id,
                            kind: "effect".to_owned(),
                            reason: format!("missing preset file '{preset_ref}'"),
                        });
                        continue;
                    }
                    Err(err) => {
                        skipped.push(SkippedPackEntry {
                            id: entry_id,
                            kind: "effect".to_owned(),
                            reason: err.to_string(),
                        });
                        continue;
                    }
                }
            } else {
                json!({
                    "type": 1,
                    "properties": { "name": display_name },
                    "customProperties": []
                })
            };

        if let Some(p_obj) = preset_json.as_object_mut() {
            p_obj.insert("type".to_owned(), json!(1));
            let props = p_obj
                .entry("properties".to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(pmap) = props.as_object_mut() {
                pmap.insert("fragShader".to_owned(), Value::String(glsl_str.to_owned()));
                pmap.insert("name".to_owned(), Value::String(display_name.clone()));
            }
        }
        if let Some(ctrl_map) = sidecar_controls.get(&entry_id) {
            apply_controls_overrides(&mut preset_json, ctrl_map);
        }

        let explicit_thumb = entry_obj
            .get("thumbnail")
            .or_else(|| entry_obj.get("icon"))
            .or_else(|| entry_obj.get("preview"))
            .and_then(Value::as_str);
        let (thumbnail_bytes, thumbnail_ext) =
            resolve_entry_thumbnail(&files, explicit_thumb, &entry_id);

        effects.push(ImportedShaderEffect {
            id: entry_id,
            plugin_id: pack_id.clone(),
            name: display_name,
            category,
            description,
            frag_shader: glsl_str.to_owned(),
            preset_json,
            thumbnail_bytes,
            thumbnail_ext,
        });
    }

    for (idx, entry_val) in raw.groups.iter().enumerate() {
        let Some(entry_obj) = entry_val.as_object() else {
            skipped.push(SkippedPackEntry {
                id: format!("group#{idx}"),
                kind: "group".to_owned(),
                reason: "group entry is not a JSON object".to_owned(),
            });
            continue;
        };
        let entry_id = entry_obj
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        if !is_valid_pack_identifier(&entry_id) {
            skipped.push(SkippedPackEntry {
                id: if entry_id.is_empty() {
                    format!("group#{idx}")
                } else {
                    entry_id
                },
                kind: "group".to_owned(),
                reason: "invalid group id".to_owned(),
            });
            continue;
        }
        if !seen_group_ids.insert(entry_id.clone()) {
            skipped.push(SkippedPackEntry {
                id: entry_id,
                kind: "group".to_owned(),
                reason: "duplicate group id".to_owned(),
            });
            continue;
        }

        let display_name = entry_obj
            .get("name")
            .and_then(Value::as_str)
            .map(|s| sanitize_text_field(s, 128))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| entry_id.clone());
        let category = entry_obj
            .get("category")
            .and_then(Value::as_str)
            .map(|s| sanitize_text_field(s, 96))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Groups".to_owned());
        let description = entry_obj
            .get("description")
            .and_then(Value::as_str)
            .map(|s| sanitize_text_field(s, 256))
            .unwrap_or_default();

        let Some(preset_ref) = entry_obj.get("preset").and_then(Value::as_str) else {
            skipped.push(SkippedPackEntry {
                id: entry_id,
                kind: "group".to_owned(),
                reason: "missing group 'preset' path".to_owned(),
            });
            continue;
        };
        let mut preset_json: Value = match resolve_pack_file(&files, preset_ref) {
            Ok(Some((_, bytes))) => match serde_json::from_slice::<Value>(bytes) {
                Ok(v) if v.is_object() => v,
                Ok(_) => {
                    skipped.push(SkippedPackEntry {
                        id: entry_id,
                        kind: "group".to_owned(),
                        reason: format!("group preset '{preset_ref}' must be a JSON object"),
                    });
                    continue;
                }
                Err(e) => {
                    skipped.push(SkippedPackEntry {
                        id: entry_id,
                        kind: "group".to_owned(),
                        reason: format!("invalid group preset JSON '{preset_ref}': {e}"),
                    });
                    continue;
                }
            },
            Ok(None) => {
                skipped.push(SkippedPackEntry {
                    id: entry_id,
                    kind: "group".to_owned(),
                    reason: format!("missing group preset file '{preset_ref}'"),
                });
                continue;
            }
            Err(err) => {
                skipped.push(SkippedPackEntry {
                    id: entry_id,
                    kind: "group".to_owned(),
                    reason: err.to_string(),
                });
                continue;
            }
        };

        if let Err(reason) =
            hydrate_group_effect_node(&mut preset_json, &files, &validate_shader, 0)
        {
            skipped.push(SkippedPackEntry {
                id: entry_id,
                kind: "group".to_owned(),
                reason,
            });
            continue;
        }

        let child_count = preset_json
            .get("objects")
            .and_then(Value::as_array)
            .map_or(0, Vec::len)
            + preset_json
                .get("effects")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
        if child_count == 0 {
            skipped.push(SkippedPackEntry {
                id: entry_id,
                kind: "group".to_owned(),
                reason: "group preset has no child effects".to_owned(),
            });
            continue;
        }

        if let Some(g_obj) = preset_json.as_object_mut() {
            g_obj.insert("type".to_owned(), json!(0));
            let props = g_obj
                .entry("properties".to_owned())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(pmap) = props.as_object_mut() {
                pmap.insert("name".to_owned(), Value::String(display_name.clone()));
            }
        }

        let explicit_thumb = entry_obj
            .get("thumbnail")
            .or_else(|| entry_obj.get("icon"))
            .or_else(|| entry_obj.get("preview"))
            .and_then(Value::as_str);
        let (thumbnail_bytes, thumbnail_ext) =
            resolve_entry_thumbnail(&files, explicit_thumb, &entry_id);

        groups.push(ImportedGroupPreset {
            id: entry_id,
            plugin_id: pack_id.clone(),
            name: display_name,
            category,
            description,
            preset_json,
            child_count,
            thumbnail_bytes,
            thumbnail_ext,
        });
    }

    if effects.is_empty() && groups.is_empty() {
        let reason = skipped
            .first()
            .map(|s| format!("{}: {}", s.id, s.reason))
            .unwrap_or_else(|| "no valid entries".to_owned());
        return Err(PackImportError::NoValidEntries { reason });
    }

    let tagline = if !pack_description.is_empty() {
        pack_description.clone()
    } else if groups.is_empty() {
        format!(
            "Imported shader pack ({} {})",
            effects.len(),
            if effects.len() == 1 {
                "effect"
            } else {
                "effects"
            }
        )
    } else {
        format!(
            "Imported shader pack ({} effects, {} groups)",
            effects.len(),
            groups.len()
        )
    };

    let descriptor = PluginDescriptor {
        id: pack_id.clone(),
        name: pack_name,
        author: pack_author,
        version: pack_version,
        category: PluginCategory::Adjustment,
        kind: PluginKind::ShaderPack,
        tagline,
        description: pack_description,
        default_enabled: true,
        always_enabled: false,
        visible: true,
        warning: None,
        accent_color: pack_accent_color(&pack_id),
        features: vec![
            "shader-pack".to_owned(),
            "custom-shaders".to_owned(),
            "preset-groups".to_owned(),
        ],
    };

    // Strip any previously written summary file from sanitized source files before re-persisting.
    files.remove(PACK_SUMMARY_FILENAME);

    Ok(PreparedShaderPackImport {
        pack: InstalledShaderPack {
            descriptor,
            pack_category,
            effects,
            groups,
            skipped,
            source_dir: None,
        },
        sanitized_files: files,
    })
}

/// Imports and validates a shader pack from raw `.zip` bytes.
pub fn import_pack_from_zip_bytes<F>(
    bytes: &[u8],
    validate_shader: F,
) -> Result<PreparedShaderPackImport, PackImportError>
where
    F: Fn(&str) -> Result<(), String>,
{
    let files = extract_zip_pack_files(bytes)?;
    parse_shader_pack_files(files, validate_shader)
}

/// Imports and validates a shader pack from either a folder or a `.zip` file on disk.
pub fn import_pack_from_path<F>(
    path: &Path,
    validate_shader: F,
) -> Result<PreparedShaderPackImport, PackImportError>
where
    F: Fn(&str) -> Result<(), String>,
{
    let meta = fs::metadata(path)
        .map_err(|e| PackImportError::Io(format!("cannot read '{}': {e}", path.display())))?;
    if meta.is_dir() {
        let files = read_pack_folder_files(path)?;
        parse_shader_pack_files(files, validate_shader)
    } else if meta.is_file() {
        if meta.len() > MAX_PACK_TOTAL_BYTES {
            return Err(PackImportError::PackTooLarge {
                limit_bytes: MAX_PACK_TOTAL_BYTES,
            });
        }
        let file = fs::File::open(path)
            .map_err(|e| PackImportError::Io(format!("cannot open '{}': {e}", path.display())))?;
        let mut buf = Vec::new();
        file.take(MAX_PACK_TOTAL_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| PackImportError::Io(format!("cannot read '{}': {e}", path.display())))?;
        if buf.len() as u64 > MAX_PACK_TOTAL_BYTES {
            return Err(PackImportError::PackTooLarge {
                limit_bytes: MAX_PACK_TOTAL_BYTES,
            });
        }
        import_pack_from_zip_bytes(&buf, validate_shader)
    } else {
        Err(PackImportError::Io(
            "expected a shader pack folder or .zip archive".to_owned(),
        ))
    }
}

/// Atomically persists a validated shader pack's sanitized files and lightweight startup summary
/// into `<packs_root>/<pack_id>/`.
pub fn persist_pack_to_dir(
    packs_root: &Path,
    prepared: &mut PreparedShaderPackImport,
) -> Result<PathBuf, PackImportError> {
    let pack_id = &prepared.pack.descriptor.id;
    if !is_valid_pack_identifier(pack_id) {
        return Err(PackImportError::InvalidPath(pack_id.clone()));
    }
    fs::create_dir_all(packs_root)
        .map_err(|e| PackImportError::Io(format!("cannot create packs folder: {e}")))?;

    let target_dir = packs_root.join(pack_id);
    static STAGING_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = STAGING_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let unique_suffix = format!("{}-{seq}", std::process::id());
    let staging_dir = packs_root.join(format!(".{pack_id}.staging-{unique_suffix}"));
    let backup_dir = packs_root.join(format!(".{pack_id}.backup-{unique_suffix}"));

    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir)
        .map_err(|e| PackImportError::Io(format!("cannot create staging folder: {e}")))?;

    let write_res = (|| -> Result<(), PackImportError> {
        for (rel_path, bytes) in &prepared.sanitized_files {
            let norm = normalize_relative_pack_path(rel_path)?;
            let dest = staging_dir.join(&norm);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    PackImportError::Io(format!("cannot create directory for {norm}: {e}"))
                })?;
            }
            fs::write(&dest, bytes.as_ref())
                .map_err(|e| PackImportError::Io(format!("cannot write {norm}: {e}")))?;
        }
        let mut summary = prepared.pack.summary();
        summary.source_dir = None;
        let summary_bytes = serde_json::to_vec_pretty(&summary)
            .map_err(|e| PackImportError::Io(format!("cannot serialize pack summary: {e}")))?;
        fs::write(staging_dir.join(PACK_SUMMARY_FILENAME), summary_bytes)
            .map_err(|e| PackImportError::Io(format!("cannot write pack summary: {e}")))?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    let had_existing = target_dir.exists();
    if had_existing && let Err(err) = fs::rename(&target_dir, &backup_dir) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(PackImportError::Io(format!(
            "cannot replace existing pack '{pack_id}': {err}"
        )));
    }
    if let Err(err) = fs::rename(&staging_dir, &target_dir) {
        if had_existing {
            let _ = fs::rename(&backup_dir, &target_dir);
        }
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(PackImportError::Io(format!(
            "cannot finalize pack '{pack_id}': {err}"
        )));
    }
    if had_existing {
        let _ = fs::remove_dir_all(&backup_dir);
    }

    prepared.pack.source_dir = Some(target_dir.clone());
    Ok(target_dir)
}

/// Removes an installed shader pack folder from `<packs_root>/<pack_id>`.
pub fn remove_installed_pack_dir(packs_root: &Path, pack_id: &str) -> Result<(), PackImportError> {
    if !is_valid_pack_identifier(pack_id) {
        return Err(PackImportError::InvalidPath(pack_id.to_owned()));
    }
    let dir = packs_root.join(pack_id);
    if !dir.exists() {
        return Ok(());
    }
    let meta = fs::symlink_metadata(&dir)
        .map_err(|e| PackImportError::Io(format!("cannot inspect pack dir: {e}")))?;
    if meta.file_type().is_symlink() {
        return Err(PackImportError::InvalidPath(pack_id.to_owned()));
    }
    fs::remove_dir_all(&dir)
        .map_err(|e| PackImportError::Io(format!("cannot remove pack '{pack_id}': {e}")))
}

/// Fast startup scan: reads ONLY lightweight `zc-pack-summary.json` (or fallback `manifest.json`
/// header) for each installed pack folder without reading/compiling any shaders or presets.
pub fn scan_installed_pack_summaries(packs_root: &Path) -> Vec<InstalledPackSummary> {
    let Ok(entries) = fs::read_dir(packs_root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') || !is_valid_pack_identifier(&name) {
            continue;
        }
        if let Some(mut summary) = read_pack_summary_from_dir(&path)
            && summary.descriptor.id == name
        {
            summary.source_dir = Some(path);
            out.push(summary);
        }
    }
    out.sort_by(|a, b| a.descriptor.id.cmp(&b.descriptor.id));
    out
}

fn read_pack_summary_from_dir(dir: &Path) -> Option<InstalledPackSummary> {
    let summary_path = dir.join(PACK_SUMMARY_FILENAME);
    if let Ok(bytes) = fs::read(&summary_path)
        && bytes.len() <= 256 * 1024
        && let Ok(summary) = serde_json::from_slice::<InstalledPackSummary>(&bytes)
        && is_valid_pack_identifier(&summary.descriptor.id)
    {
        return Some(summary);
    }

    // Fallback: inspect only `manifest.json` header without loading shaders.
    let manifest_bytes = fs::read(dir.join("manifest.json")).ok()?;
    if manifest_bytes.len() as u64 > MAX_PACK_SINGLE_FILE_BYTES {
        return None;
    }
    let raw: RawManifest = serde_json::from_slice(&manifest_bytes).ok()?;
    let id = raw.id?.trim().to_owned();
    if !is_valid_pack_identifier(&id) {
        return None;
    }
    let name = raw
        .name
        .as_deref()
        .map(|s| sanitize_text_field(s, 128))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| id.clone());
    let author = raw
        .author
        .as_deref()
        .map(|s| sanitize_text_field(s, 128))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Imported".to_owned());
    let version = raw
        .version
        .as_deref()
        .map(|s| sanitize_text_field(s, 64))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "1.0.0".to_owned());
    let description = raw
        .description
        .as_deref()
        .map(|s| sanitize_text_field(s, 512))
        .unwrap_or_default();
    let pack_category = raw
        .category
        .as_deref()
        .map(|s| sanitize_text_field(s, 96))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| name.clone());
    let tagline = if !description.is_empty() {
        description.clone()
    } else {
        format!("Imported shader pack ({} effects)", raw.effects.len())
    };
    Some(InstalledPackSummary {
        descriptor: PluginDescriptor {
            id: id.clone(),
            name,
            author,
            version,
            category: PluginCategory::Adjustment,
            kind: PluginKind::ShaderPack,
            tagline,
            description,
            default_enabled: true,
            always_enabled: false,
            visible: true,
            warning: None,
            accent_color: pack_accent_color(&id),
            features: vec![
                "shader-pack".to_owned(),
                "custom-shaders".to_owned(),
                "preset-groups".to_owned(),
            ],
        },
        pack_category,
        effect_count: raw.effects.len(),
        group_count: raw.groups.len(),
        skipped_count: 0,
        source_dir: Some(dir.to_path_buf()),
    })
}

/// Lazily loads and validates a previously installed pack from its directory in the app data folder.
pub fn load_installed_pack_from_dir<F>(
    dir: &Path,
    validate_shader: F,
) -> Result<InstalledShaderPack, PackImportError>
where
    F: Fn(&str) -> Result<(), String>,
{
    let files = read_pack_folder_files(dir)?;
    let mut prepared = parse_shader_pack_files(files, validate_shader)?;
    prepared.pack.source_dir = Some(dir.to_path_buf());
    Ok(prepared.pack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack_zip::write_zip_entries;

    const CLEAN_SHADER_GLSL: &str = r#"
precision highp float;
varying vec2 vUvScaled;
uniform sampler2D tDiffuse;
uniform float Gain;
void main() {
    vec4 c = texture2D(tDiffuse, vUvScaled);
    gl_FragColor = vec4(c.rgb * Gain, c.a);
}
"#;

    const TINY_PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, b'I', b'H', b'D',
        b'R',
    ];

    fn ok_shader_validator(src: &str) -> Result<(), String> {
        if src.contains("gl_FragColor") {
            Ok(())
        } else {
            Err("missing gl_FragColor".to_owned())
        }
    }

    #[test]
    fn imports_zip_pack_with_wrapper_folder_controls_categories_group_and_thumbnail() {
        let manifest = json!({
            "schemaVersion": 1,
            "id": "demo-pack",
            "name": "Demo Pack",
            "author": "Tester",
            "version": "1.2.0",
            "kind": "shader-pack",
            "category": "DEMO PACK",
            "effects": [
                {
                    "id": "gain-fx",
                    "name": "Gain FX",
                    "category": "Tone",
                    "description": "Simple gain adjustment",
                    "shader": "./plugins/demo-pack/shaders/gain.glsl?v=1.2.0",
                    "preset": "./plugins/demo-pack/effects/gain.json?v=1.2.0"
                }
            ],
            "groups": [
                {
                    "id": "gain-stack",
                    "name": "Gain Stack",
                    "category": "Stacks",
                    "description": "Two-step stack",
                    "preset": "./groups/gain-stack.json"
                }
            ]
        });
        let effect_preset = json!({
            "type": 1,
            "properties": { "name": "Gain FX" },
            "customProperties": [
                {
                    "type": { "custom": true, "dynamic": true, "type": 0 },
                    "properties": { "name": "Gain" },
                    "animated": false,
                    "keyframes": [{ "frame": 0, "value": 1.25, "tween": 1 }]
                }
            ]
        });
        let controls = json!({
            "gain-fx": {
                "Gain": { "kind": "slider", "min": 0.0, "max": 4.0 }
            }
        });
        let group_preset = json!({
            "type": 0,
            "properties": { "name": "Gain Stack" },
            "objects": [
                {
                    "type": 1,
                    "properties": { "name": "Step 1" },
                    "_zoidiumShader": "./plugins/demo-pack/shaders/gain.glsl",
                    "customProperties": []
                },
                {
                    "type": "blur",
                    "properties": { "name": "Step 2" }
                }
            ]
        });

        let m_bytes = serde_json::to_vec(&manifest).unwrap();
        let e_bytes = serde_json::to_vec(&effect_preset).unwrap();
        let c_bytes = serde_json::to_vec(&controls).unwrap();
        let g_bytes = serde_json::to_vec(&group_preset).unwrap();

        let zip = write_zip_entries(
            &[
                ("wrapper/manifest.json", &m_bytes),
                ("wrapper/shaders/gain.glsl", CLEAN_SHADER_GLSL.as_bytes()),
                ("wrapper/effects/gain.json", &e_bytes),
                ("wrapper/controls.json", &c_bytes),
                ("wrapper/groups/gain-stack.json", &g_bytes),
                ("wrapper/thumbnails/gain-fx.png", TINY_PNG),
                ("wrapper/evil.js", b"alert('nope')"),
            ],
            true,
        );

        let prepared =
            import_pack_from_zip_bytes(&zip, ok_shader_validator).expect("pack should import");
        assert_eq!(prepared.pack.descriptor.id, "demo-pack");
        assert_eq!(prepared.pack.effects.len(), 1);
        assert_eq!(prepared.pack.groups.len(), 1);
        assert!(prepared.pack.skipped.is_empty());
        assert!(!prepared.sanitized_files.contains_key("evil.js"));

        let fx = &prepared.pack.effects[0];
        assert_eq!(fx.namespaced_id(), "zoidcraft:demo-pack/gain-fx");
        assert_eq!(fx.category, "Tone");
        assert_eq!(fx.thumbnail_ext.as_deref(), Some("png"));
        assert!(fx.thumbnail_bytes.is_some());
        assert_eq!(
            fx.preset_json["customProperties"][0]["type"]["zoidiumShader"]["kind"],
            json!("slider")
        );

        let grp = &prepared.pack.groups[0];
        assert_eq!(grp.namespaced_id(), "zoidcraft:demo-pack/group/gain-stack");
        assert_eq!(grp.child_count, 2);
        assert!(
            grp.preset_json["objects"][0]["properties"]["fragShader"]
                .as_str()
                .is_some_and(|s| s.contains("gl_FragColor"))
        );
    }

    #[test]
    fn rejects_path_traversal_and_script_only_packs() {
        let traversal_zip = write_zip_entries(&[("../escape.txt", b"bad")], false);
        assert!(matches!(
            import_pack_from_zip_bytes(&traversal_zip, ok_shader_validator),
            Err(PackImportError::InvalidPath(_))
        ));

        let script_manifest = serde_json::to_vec(&json!({
            "schemaVersion": 1,
            "id": "script-only",
            "name": "Script Only",
            "author": "Tester",
            "version": "1.0.0",
            "modules": [{ "id": "main", "source": "./main.js" }]
        }))
        .unwrap();
        let script_zip = write_zip_entries(&[("manifest.json", &script_manifest)], false);
        assert!(matches!(
            import_pack_from_zip_bytes(&script_zip, ok_shader_validator),
            Err(PackImportError::ScriptsUnsupported)
        ));
    }

    #[test]
    fn skips_broken_entries_with_reasons_and_loads_valid_entries() {
        let manifest = serde_json::to_vec(&json!({
            "schemaVersion": 1,
            "id": "partial-pack",
            "name": "Partial Pack",
            "author": "Tester",
            "version": "1.0.0",
            "effects": [
                {
                    "id": "good-fx",
                    "name": "Good FX",
                    "shader": "shaders/good.glsl"
                },
                {
                    "id": "bad-glsl",
                    "name": "Bad GLSL",
                    "shader": "shaders/bad.glsl"
                },
                {
                    "id": "escape-fx",
                    "name": "Escape FX",
                    "shader": "../../etc/passwd"
                }
            ],
            "groups": [
                {
                    "id": "broken-group",
                    "name": "Broken Group",
                    "preset": "groups/missing.json"
                }
            ]
        }))
        .unwrap();
        let zip = write_zip_entries(
            &[
                ("manifest.json", &manifest),
                ("shaders/good.glsl", CLEAN_SHADER_GLSL.as_bytes()),
                ("shaders/bad.glsl", b"broken shader without output"),
            ],
            false,
        );

        let prepared =
            import_pack_from_zip_bytes(&zip, ok_shader_validator).expect("valid entry must load");
        assert_eq!(prepared.pack.effects.len(), 1);
        assert_eq!(prepared.pack.effects[0].id, "good-fx");
        assert_eq!(prepared.pack.skipped.len(), 3);
        assert!(
            prepared
                .pack
                .skipped
                .iter()
                .any(|s| s.id == "bad-glsl" && s.reason.contains("validation"))
        );
        assert!(
            prepared
                .pack
                .skipped
                .iter()
                .any(|s| s.id == "escape-fx" && s.reason.contains("unsafe path"))
        );
        assert!(
            prepared
                .pack
                .skipped
                .iter()
                .any(|s| s.id == "broken-group" && s.reason.contains("missing"))
        );
    }

    #[test]
    fn persists_scans_reloads_and_removes_pack_from_data_dir() {
        let tmp = std::env::temp_dir().join(format!(
            "zc_pack_persist_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let manifest = serde_json::to_vec(&json!({
            "schemaVersion": 1,
            "id": "stored-pack",
            "name": "Stored Pack",
            "author": "Tester",
            "version": "1.0.0",
            "effects": [{ "id": "tint", "name": "Tint", "shader": "shaders/tint.glsl" }]
        }))
        .unwrap();
        let zip = write_zip_entries(
            &[
                ("manifest.json", &manifest),
                ("shaders/tint.glsl", CLEAN_SHADER_GLSL.as_bytes()),
            ],
            true,
        );
        let mut prepared = import_pack_from_zip_bytes(&zip, ok_shader_validator).unwrap();
        let stored_dir = persist_pack_to_dir(&tmp, &mut prepared).unwrap();
        assert!(stored_dir.join(PACK_SUMMARY_FILENAME).is_file());

        let summaries = scan_installed_pack_summaries(&tmp);
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].descriptor.id, "stored-pack");
        assert_eq!(summaries[0].effect_count, 1);

        let reloaded = load_installed_pack_from_dir(&stored_dir, ok_shader_validator).unwrap();
        assert_eq!(reloaded.effects.len(), 1);
        assert_eq!(reloaded.effects[0].id, "tint");

        remove_installed_pack_dir(&tmp, "stored-pack").unwrap();
        assert!(scan_installed_pack_summaries(&tmp).is_empty());

        let _ = fs::remove_dir_all(&tmp);
    }
}
