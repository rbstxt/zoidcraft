//! API-1 plugin archive loading, validation, persistence, and lazy startup indexing.
//!
//! This module is intentionally execution-free: `.wasm` bytes are validated as bounded
//! opaque module inputs and never instantiated here. Every folder/archive is treated as
//! hostile input and constrained by the same file-count and byte limits as shader packs.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use thiserror::Error;

use crate::descriptor::{PluginCategory, PluginDescriptor, PluginKind};
use crate::manifest::{
    ContributionRun, FunctionContribution, PLUGIN_MANIFEST_FILENAME, PluginManifest,
    PluginPropertySchema, PluginPropertyType, SkippedContribution, parse_plugin_manifest_bytes,
};
use crate::pack::{
    ImportedShaderEffect, InstalledShaderPack, MAX_PACK_FILES, MAX_PACK_SHADER_BYTES,
    MAX_PACK_SINGLE_FILE_BYTES, MAX_PACK_TOTAL_BYTES, PackImportError,
    normalize_relative_pack_path,
};
use crate::pack_zip::extract_zip_plugin_files;

pub const PLUGIN_SUMMARY_FILENAME: &str = "zc-plugin-summary.json";
pub const MAX_PLUGIN_FILES: usize = MAX_PACK_FILES;
pub const MAX_PLUGIN_TOTAL_BYTES: u64 = MAX_PACK_TOTAL_BYTES;
pub const MAX_PLUGIN_SINGLE_FILE_BYTES: u64 = MAX_PACK_SINGLE_FILE_BYTES;
pub const MAX_PLUGIN_MODULE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_PLUGIN_FONT_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_PLUGIN_TEMPLATE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_PLUGIN_PRESET_BYTES: u64 = 8 * 1024 * 1024;
pub const MAX_PLUGIN_MACRO_STEPS: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ApiPluginError {
    #[error("I/O error: {0}")]
    Io(String),
    #[error("invalid plugin archive: {0}")]
    InvalidArchive(String),
    #[error("invalid or unsafe path in plugin: {0}")]
    InvalidPath(String),
    #[error("missing plugin.json")]
    MissingManifest,
    #[error("{0}")]
    Manifest(String),
    #[error("module '{name}' file '{path}' is missing or invalid: {reason}")]
    InvalidModule {
        name: String,
        path: String,
        reason: String,
    },
    #[error("plugin ID '{id}' conflicts with a built-in engine plugin")]
    ReservedPluginId { id: String },
}

impl From<PackImportError> for ApiPluginError {
    fn from(value: PackImportError) -> Self {
        match value {
            PackImportError::Io(e) => Self::Io(e),
            PackImportError::InvalidArchive(e) => Self::InvalidArchive(e),
            PackImportError::InvalidPath(e) => Self::InvalidPath(e),
            other => Self::InvalidArchive(other.to_string()),
        }
    }
}

fn io_err(msg: impl Into<String>) -> ApiPluginError {
    ApiPluginError::Io(msg.into())
}

pub type ShaderValidationHook<'a> = &'a dyn Fn(&str) -> Result<(), String>;
/// Gets a function and the valid functions that stand before it, which it may call.
pub type FunctionValidationHook<'a> =
    &'a dyn Fn(&FunctionContribution, &[FunctionContribution]) -> Result<(), String>;

/// Validation callbacks supplied by higher layers so `zc-plugin` stays execution-free
/// and does not depend on the shader or expression crates.
pub struct PluginValidationHooks<'a> {
    pub validate_shader: ShaderValidationHook<'a>,
    pub validate_function: Option<FunctionValidationHook<'a>>,
}

impl<'a> PluginValidationHooks<'a> {
    pub fn new(validate_shader: ShaderValidationHook<'a>) -> Self {
        Self {
            validate_shader,
            validate_function: None,
        }
    }

    pub fn with_functions(mut self, validate_function: FunctionValidationHook<'a>) -> Self {
        self.validate_function = Some(validate_function);
        self
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedPreset {
    pub id: String,
    pub name: String,
    pub kind: crate::manifest::PresetKind,
    pub file: String,
    pub bytes: Arc<[u8]>,
    pub json: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedTheme {
    pub id: String,
    pub name: String,
    pub file: String,
    pub json: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedFont {
    pub id: String,
    pub name: String,
    pub file: String,
    pub bytes: Arc<[u8]>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedTemplate {
    pub id: String,
    pub name: String,
    pub file: String,
    pub bytes: Arc<[u8]>,
}

/// Fully loaded API-1 plugin. Module bytes are retained for the host crate but never run here.
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedApiPlugin {
    pub manifest: PluginManifest,
    pub effects: Vec<ImportedShaderEffect>,
    pub presets: Vec<LoadedPreset>,
    pub themes: Vec<LoadedTheme>,
    pub fonts: Vec<LoadedFont>,
    pub templates: Vec<LoadedTemplate>,
    /// command contribution id -> parsed macro steps JSON array.
    pub macro_steps: BTreeMap<String, Value>,
    /// declared module name -> bounded wasm bytes.
    pub module_bytes: BTreeMap<String, Arc<[u8]>>,
    pub source_dir: Option<PathBuf>,
}

impl LoadedApiPlugin {
    #[must_use]
    pub fn needs_module_runtime(&self) -> bool {
        !self.module_bytes.is_empty() || self.manifest.contributes.module_requiring_count() > 0
    }

    /// Geometry and audio contributions are the remaining kinds without a wired runtime.
    #[must_use]
    pub fn needs_geometry_audio_runtime(&self) -> bool {
        !self.manifest.contributes.geometry.is_empty()
            || !self.manifest.contributes.audio.is_empty()
    }

    #[must_use]
    pub fn summary(&self) -> InstalledPluginSummary {
        InstalledPluginSummary {
            descriptor: self.descriptor(),
            api: crate::manifest::PLUGIN_API_VERSION,
            effect_count: self.effects.len(),
            preset_count: self.presets.len(),
            theme_count: self.themes.len(),
            font_count: self.fonts.len(),
            template_count: self.templates.len(),
            function_count: self.manifest.contributes.functions.len(),
            command_count: self.manifest.contributes.commands.len(),
            geometry_count: self.manifest.contributes.geometry.len(),
            importer_count: self.manifest.contributes.importers.len(),
            audio_count: self.manifest.contributes.audio.len(),
            module_count: self.module_bytes.len(),
            skipped_count: self.manifest.contributes.skipped.len(),
            needs_module_runtime: self.needs_module_runtime(),
            source_dir: None,
        }
    }

    #[must_use]
    pub fn descriptor(&self) -> PluginDescriptor {
        descriptor_for_manifest(&self.manifest)
    }
}

/// Lightweight disk summary read at startup. No shader, font, template, or module payloads
/// are parsed until the plugin is actually enabled/used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstalledPluginSummary {
    pub descriptor: PluginDescriptor,
    pub api: u32,
    #[serde(default)]
    pub effect_count: usize,
    #[serde(default)]
    pub preset_count: usize,
    #[serde(default)]
    pub theme_count: usize,
    #[serde(default)]
    pub font_count: usize,
    #[serde(default)]
    pub template_count: usize,
    #[serde(default)]
    pub function_count: usize,
    #[serde(default)]
    pub command_count: usize,
    #[serde(default)]
    pub geometry_count: usize,
    #[serde(default)]
    pub importer_count: usize,
    #[serde(default)]
    pub audio_count: usize,
    #[serde(default)]
    pub module_count: usize,
    #[serde(default)]
    pub skipped_count: usize,
    #[serde(default)]
    pub needs_module_runtime: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_dir: Option<PathBuf>,
}

/// Validated import plus sanitized files ready for atomic installation.
#[derive(Debug, Clone)]
pub struct PreparedApiPluginImport {
    pub plugin: LoadedApiPlugin,
    pub sanitized_files: BTreeMap<String, Arc<[u8]>>,
}

/// Unified public representation of both installable plugin formats.
#[derive(Debug, Clone, PartialEq)]
pub enum InstalledPluginData {
    Api1(Box<LoadedApiPlugin>),
    ShaderPack(Box<InstalledShaderPack>),
}

/// Unified installed-plugin view. Legacy shader packs are normalized into the same
/// user-visible model as API-1 plugins while keeping their existing runtime format.
#[derive(Debug, Clone, PartialEq)]
pub struct InstalledPlugin {
    pub descriptor: PluginDescriptor,
    pub data: InstalledPluginData,
}

impl InstalledPlugin {
    #[must_use]
    pub fn api1(plugin: LoadedApiPlugin) -> Self {
        let descriptor = plugin.descriptor();
        Self {
            descriptor,
            data: InstalledPluginData::Api1(Box::new(plugin)),
        }
    }

    #[must_use]
    pub fn shader_pack(pack: InstalledShaderPack) -> Self {
        let descriptor = pack.descriptor.clone();
        Self {
            descriptor,
            data: InstalledPluginData::ShaderPack(Box::new(pack)),
        }
    }

    #[must_use]
    pub const fn is_api1(&self) -> bool {
        matches!(self.data, InstalledPluginData::Api1(_))
    }
}

/// Whether `source` refers to a function called `name` that it does not define itself.
fn uses_function(source: &str, name: &str) -> bool {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut used = false;
    for (start, _) in source.match_indices(name) {
        let (before, after) = (&source[..start], &source[start + name.len()..]);
        if before.ends_with(is_ident) || after.starts_with(is_ident) {
            continue;
        }
        let before = before.trim_end();
        let word = before
            .rsplit(|c: char| !is_ident(c))
            .next()
            .unwrap_or_default();
        if matches!(word, "function" | "let" | "const" | "var") {
            return false;
        }
        used |= !before.ends_with('.');
    }
    used
}

/// Adds the definitions of the functions that `expression` needs, and of no others: expressions
/// are evaluated for every property on every frame, and an existing expression may use the name of
/// a plugin function for a variable of its own. The first plugin that has a function wins.
pub fn add_expression_functions<'a, 'f>(
    expression: &'a str,
    plugins: impl Iterator<Item = &'f [FunctionContribution]>,
) -> Cow<'a, str> {
    let mut needed: Vec<&FunctionContribution> = Vec::new();
    for functions in plugins {
        let first = needed.len();
        // A function can only use the ones that stand before it.
        for function in functions.iter().rev() {
            if needed.iter().all(|other| other.name != function.name)
                && (uses_function(expression, &function.name)
                    || needed[first..]
                        .iter()
                        .any(|later| uses_function(&later.body, &function.name)))
            {
                needed.push(function);
            }
        }
        needed[first..].reverse();
    }
    if needed.is_empty() {
        return Cow::Borrowed(expression);
    }
    let mut out = String::new();
    for function in needed {
        out.push_str(&format!(
            "function {}({}){{\nreturn (\n{}\n);\n}}\n",
            function.name,
            function.params.join(","),
            function.body
        ));
    }
    out.push(';');
    out.push_str(expression);
    Cow::Owned(out)
}

fn descriptor_for_manifest(manifest: &PluginManifest) -> PluginDescriptor {
    let mut features = Vec::new();
    let c = &manifest.contributes;
    if !c.effects.is_empty() {
        features.push("effects".to_owned());
    }
    if !c.presets.is_empty() {
        features.push("presets".to_owned());
    }
    if !c.themes.is_empty() {
        features.push("themes".to_owned());
    }
    if !c.fonts.is_empty() {
        features.push("fonts".to_owned());
    }
    if !c.templates.is_empty() {
        features.push("templates".to_owned());
    }
    if !c.functions.is_empty() {
        features.push("expression-functions".to_owned());
    }
    if !c.commands.is_empty() {
        features.push("commands".to_owned());
    }
    if !c.geometry.is_empty() {
        features.push("geometry".to_owned());
    }
    if !c.importers.is_empty() {
        features.push("importers".to_owned());
    }
    if !c.audio.is_empty() {
        features.push("audio".to_owned());
    }
    if !manifest.modules.is_empty() {
        features.push("wasm-modules".to_owned());
    }
    PluginDescriptor {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        author: manifest.author.clone(),
        version: manifest.version.clone(),
        category: PluginCategory::Utilities,
        kind: PluginKind::Api1,
        tagline: if manifest.description.is_empty() {
            "API-1 plugin".to_owned()
        } else {
            manifest.description.chars().take(96).collect()
        },
        description: manifest.description.clone(),
        default_enabled: false,
        always_enabled: false,
        visible: true,
        warning: if !manifest.contributes.geometry.is_empty()
            || !manifest.contributes.audio.is_empty()
        {
            Some("contains geometry or audio contributions that need the module runtime".to_owned())
        } else {
            None
        },
        accent_color: accent_color(&manifest.id),
        features,
    }
}

fn accent_color(id: &str) -> [u8; 3] {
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

/// Reads an untrusted API plugin folder into a normalized bounded file map. Unlike the
/// legacy shader-pack reader, `.wasm` files are preserved as module inputs.
pub fn read_plugin_folder_files(
    root: &Path,
) -> Result<BTreeMap<String, Arc<[u8]>>, ApiPluginError> {
    let canonical_root =
        fs::canonicalize(root).map_err(|e| io_err(format!("cannot open plugin folder: {e}")))?;
    if !canonical_root.is_dir() {
        return Err(io_err("path is not a directory"));
    }
    let mut raw_files: BTreeMap<String, Arc<[u8]>> = BTreeMap::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(canonical_root.clone(), String::new())];
    let mut total_bytes = 0u64;
    while let Some((dir_path, rel_prefix)) = stack.pop() {
        let entries = fs::read_dir(&dir_path)
            .map_err(|e| io_err(format!("failed reading directory: {e}")))?;
        for entry_res in entries {
            let entry = entry_res.map_err(|e| io_err(format!("failed reading entry: {e}")))?;
            let file_name_os = entry.file_name();
            let Some(file_name) = file_name_os.to_str() else {
                return Err(ApiPluginError::InvalidPath(
                    "non-UTF-8 file name in plugin folder".to_owned(),
                ));
            };
            if file_name == ".DS_Store" || file_name == "Thumbs.db" || file_name == "__MACOSX" {
                continue;
            }
            let full_path = entry.path();
            let meta = fs::symlink_metadata(&full_path)
                .map_err(|e| io_err(format!("failed inspecting {file_name}: {e}")))?;
            if meta.file_type().is_symlink() {
                return Err(ApiPluginError::InvalidPath(format!(
                    "symlinks are not allowed in plugins: {file_name}"
                )));
            }
            let rel = if rel_prefix.is_empty() {
                file_name.to_owned()
            } else {
                format!("{rel_prefix}/{file_name}")
            };
            let normalized = normalize_relative_pack_path(&rel)?;
            if meta.is_dir() {
                let canon_dir = fs::canonicalize(&full_path)
                    .map_err(|e| io_err(format!("cannot resolve {normalized}: {e}")))?;
                if !canon_dir.starts_with(&canonical_root) {
                    return Err(ApiPluginError::InvalidPath(normalized));
                }
                stack.push((canon_dir, normalized));
                continue;
            }
            if !meta.is_file() {
                continue;
            }
            if raw_files.len() >= MAX_PLUGIN_FILES {
                return Err(ApiPluginError::InvalidArchive(format!(
                    "plugin exceeds maximum file count ({MAX_PLUGIN_FILES})"
                )));
            }
            if meta.len() > MAX_PLUGIN_SINGLE_FILE_BYTES {
                return Err(ApiPluginError::InvalidArchive(format!(
                    "file '{normalized}' exceeds maximum size ({MAX_PLUGIN_SINGLE_FILE_BYTES} bytes)"
                )));
            }
            let file = fs::File::open(&full_path)
                .map_err(|e| io_err(format!("failed opening {normalized}: {e}")))?;
            let mut buf = Vec::new();
            file.take(MAX_PLUGIN_SINGLE_FILE_BYTES + 1)
                .read_to_end(&mut buf)
                .map_err(|e| io_err(format!("failed reading {normalized}: {e}")))?;
            total_bytes = total_bytes.saturating_add(buf.len() as u64);
            if total_bytes > MAX_PLUGIN_TOTAL_BYTES {
                return Err(ApiPluginError::InvalidArchive(format!(
                    "plugin exceeds maximum total size ({MAX_PLUGIN_TOTAL_BYTES} bytes)"
                )));
            }
            raw_files.insert(normalized, Arc::from(buf));
        }
    }
    Ok(raw_files)
}

fn get_file<'a>(
    files: &'a BTreeMap<String, Arc<[u8]>>,
    path: &str,
    contribution_kind: &str,
    contribution_id: &str,
) -> Result<&'a Arc<[u8]>, String> {
    files.get(path).ok_or_else(|| {
        format!("{contribution_kind} '{contribution_id}' references missing file '{path}'")
    })
}

fn utf8_file(
    files: &BTreeMap<String, Arc<[u8]>>,
    path: &str,
    kind: &str,
    id: &str,
    max_bytes: usize,
) -> Result<String, String> {
    let bytes = get_file(files, path, kind, id)?;
    if bytes.len() > max_bytes {
        return Err(format!(
            "{kind} '{id}' file '{path}' exceeds {max_bytes} bytes"
        ));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| format!("{kind} '{id}' file '{path}' is not valid UTF-8"))?;
    if text.trim().is_empty() {
        return Err(format!("{kind} '{id}' file '{path}' is empty"));
    }
    Ok(text.to_owned())
}

fn zoidium_shader_kind(kind: PluginPropertyType) -> &'static str {
    match kind {
        PluginPropertyType::Number => "slider",
        PluginPropertyType::Vector2 => "vec2",
        PluginPropertyType::Vector3 => "vec3",
        PluginPropertyType::Color => "color",
        PluginPropertyType::Boolean => "toggle",
        PluginPropertyType::Choice => "dropdown",
        PluginPropertyType::Text => "text",
        PluginPropertyType::Gradient => "gradient",
        PluginPropertyType::Curve => "curve",
        PluginPropertyType::Asset => "asset",
        PluginPropertyType::Layer => "layer",
    }
}

fn custom_property_json(prop: &PluginPropertySchema) -> Value {
    let mut shader_meta = Map::new();
    shader_meta.insert("kind".to_owned(), json!(zoidium_shader_kind(prop.kind)));
    shader_meta.insert("label".to_owned(), json!(prop.name));
    if let Some(min) = prop.min {
        shader_meta.insert("min".to_owned(), json!(min));
    }
    if let Some(max) = prop.max {
        shader_meta.insert("max".to_owned(), json!(max));
    }
    if let Some(step) = prop.step {
        shader_meta.insert("step".to_owned(), json!(step));
    }
    if !prop.options.is_empty() {
        shader_meta.insert("items".to_owned(), json!(prop.options));
    }
    let mut type_meta = Map::new();
    type_meta.insert("custom".to_owned(), json!(true));
    type_meta.insert("dynamic".to_owned(), json!(true));
    type_meta.insert("type".to_owned(), json!(0));
    type_meta.insert("zoidiumShader".to_owned(), Value::Object(shader_meta));
    json!({
        "type": Value::Object(type_meta),
        "properties": { "name": prop.name },
        "animated": prop.animated,
        "keyframes": [{ "frame": 0, "value": prop.default, "tween": 1 }],
        "zoidcraftPluginProperty": {
            "id": prop.id,
            "type": prop.kind.as_str(),
            "group": prop.group,
            "help": prop.help,
        }
    })
}

fn synth_effect_preset(name: &str, glsl: &str, properties: &[PluginPropertySchema]) -> Value {
    json!({
        "type": 1,
        "properties": {
            "name": name,
            "fragShader": glsl,
        },
        "customProperties": properties.iter().map(custom_property_json).collect::<Vec<_>>(),
    })
}

fn validate_macro_steps(bytes: &[u8], path: &str, command_id: &str) -> Result<Value, String> {
    if bytes.len() > 1024 * 1024 {
        return Err(format!(
            "command '{command_id}' macro '{path}' exceeds 1 MiB"
        ));
    }
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|e| format!("command '{command_id}' macro '{path}' is invalid JSON: {e}"))?;
    let arr = value
        .as_array()
        .ok_or_else(|| format!("command '{command_id}' macro '{path}' must be an array"))?;
    if arr.is_empty() || arr.len() > MAX_PLUGIN_MACRO_STEPS {
        return Err(format!(
            "command '{command_id}' macro '{path}' must contain 1..{MAX_PLUGIN_MACRO_STEPS} steps"
        ));
    }
    for (i, step) in arr.iter().enumerate() {
        let obj = step
            .as_object()
            .ok_or_else(|| format!("macro step {i} must be an object"))?;
        for key in obj.keys() {
            if key != "command" && key != "params" {
                return Err(format!("macro step {i} has unknown key '{key}'"));
            }
        }
        if !obj
            .get("command")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
        {
            return Err(format!("macro step {i}.command must be a non-empty string"));
        }
        if let Some(params) = obj.get("params")
            && !params.is_object()
            && !params.is_null()
        {
            return Err(format!("macro step {i}.params must be an object"));
        }
    }
    Ok(value)
}

fn valid_font_magic(bytes: &[u8]) -> bool {
    bytes.len() >= 4
        && (bytes[0..4] == [0x00, 0x01, 0x00, 0x00]
            || &bytes[0..4] == b"OTTO"
            || &bytes[0..4] == b"ttcf"
            || &bytes[0..4] == b"true")
}

/// Parses and validates an API-1 plugin from a bounded normalized file map.
pub fn parse_api_plugin_files(
    files: BTreeMap<String, Arc<[u8]>>,
    hooks: &PluginValidationHooks<'_>,
) -> Result<PreparedApiPluginImport, ApiPluginError> {
    let manifest_bytes = files
        .get(PLUGIN_MANIFEST_FILENAME)
        .ok_or(ApiPluginError::MissingManifest)?;
    let mut manifest = parse_plugin_manifest_bytes(manifest_bytes)
        .map_err(|e| ApiPluginError::Manifest(e.to_string()))?;

    for (module_name, path) in &manifest.modules {
        let Some(bytes) = files.get(path) else {
            return Err(ApiPluginError::InvalidModule {
                name: module_name.clone(),
                path: path.clone(),
                reason: "file missing".to_owned(),
            });
        };
        if bytes.len() < 8 || bytes.len() as u64 > MAX_PLUGIN_MODULE_BYTES {
            return Err(ApiPluginError::InvalidModule {
                name: module_name.clone(),
                path: path.clone(),
                reason: format!(
                    "size {} outside 8..{MAX_PLUGIN_MODULE_BYTES} bytes",
                    bytes.len()
                ),
            });
        }
        if bytes[0..4] != [0x00, 0x61, 0x73, 0x6d] || bytes[4..8] != [0x01, 0x00, 0x00, 0x00] {
            return Err(ApiPluginError::InvalidModule {
                name: module_name.clone(),
                path: path.clone(),
                reason: "not a wasm binary version-1 module".to_owned(),
            });
        }
    }

    let mut effects = Vec::new();
    let effect_contributions = manifest.contributes.effects.clone();
    for effect in &effect_contributions {
        let result = (|| -> Result<ImportedShaderEffect, String> {
            let glsl = utf8_file(
                &files,
                &effect.shader,
                "effect",
                &effect.id,
                MAX_PACK_SHADER_BYTES,
            )?;
            (hooks.validate_shader)(&glsl)
                .map_err(|e| format!("effect '{}' shader failed validation: {e}", effect.id))?;
            let preset_json = synth_effect_preset(&effect.name, &glsl, &effect.properties);
            Ok(ImportedShaderEffect {
                id: effect.id.clone(),
                plugin_id: manifest.id.clone(),
                name: effect.name.clone(),
                category: if effect.category.is_empty() {
                    manifest.name.clone()
                } else {
                    effect.category.clone()
                },
                description: effect.description.clone(),
                frag_shader: glsl,
                preset_json,
                thumbnail_bytes: None,
                thumbnail_ext: None,
            })
        })();
        match result {
            Ok(effect) => effects.push(effect),
            Err(reason) => manifest.contributes.skipped.push(SkippedContribution {
                kind: "effects".to_owned(),
                id: effect.id.clone(),
                reason,
            }),
        }
    }

    let mut presets = Vec::new();
    let preset_contributions = manifest.contributes.presets.clone();
    for preset in &preset_contributions {
        let result = (|| -> Result<LoadedPreset, String> {
            let bytes = get_file(&files, &preset.file, "preset", &preset.id)?;
            if bytes.len() as u64 > MAX_PLUGIN_PRESET_BYTES {
                return Err(format!(
                    "preset '{}' file exceeds {MAX_PLUGIN_PRESET_BYTES} bytes",
                    preset.id
                ));
            }
            let json = if preset.file.ends_with(".json") || preset.file.ends_with(".zcraft") {
                match serde_json::from_slice::<Value>(bytes) {
                    Ok(v) => Some(v),
                    Err(e) if preset.file.ends_with(".json") => {
                        return Err(format!(
                            "preset '{}' file '{}' is invalid JSON: {e}",
                            preset.id, preset.file
                        ));
                    }
                    Err(_) => None,
                }
            } else {
                None
            };
            Ok(LoadedPreset {
                id: preset.id.clone(),
                name: preset.name.clone(),
                kind: preset.kind,
                file: preset.file.clone(),
                bytes: Arc::clone(bytes),
                json,
            })
        })();
        match result {
            Ok(preset) => presets.push(preset),
            Err(reason) => manifest.contributes.skipped.push(SkippedContribution {
                kind: "presets".to_owned(),
                id: preset.id.clone(),
                reason,
            }),
        }
    }

    let mut themes = Vec::new();
    let theme_contributions = manifest.contributes.themes.clone();
    for theme in &theme_contributions {
        let result = (|| -> Result<LoadedTheme, String> {
            let bytes = get_file(&files, &theme.file, "theme", &theme.id)?;
            let json: Value = serde_json::from_slice(bytes)
                .map_err(|e| format!("theme '{}' is invalid JSON: {e}", theme.id))?;
            if !json.is_object() {
                return Err(format!("theme '{}' root must be an object", theme.id));
            }
            Ok(LoadedTheme {
                id: theme.id.clone(),
                name: theme.name.clone(),
                file: theme.file.clone(),
                json,
            })
        })();
        match result {
            Ok(theme) => themes.push(theme),
            Err(reason) => manifest.contributes.skipped.push(SkippedContribution {
                kind: "themes".to_owned(),
                id: theme.id.clone(),
                reason,
            }),
        }
    }

    let mut fonts = Vec::new();
    let font_contributions = manifest.contributes.fonts.clone();
    for font in &font_contributions {
        let result = (|| -> Result<LoadedFont, String> {
            let bytes = get_file(&files, &font.file, "font", &font.id)?;
            if bytes.len() as u64 > MAX_PLUGIN_FONT_BYTES {
                return Err(format!(
                    "font '{}' exceeds {MAX_PLUGIN_FONT_BYTES} bytes",
                    font.id
                ));
            }
            if !valid_font_magic(bytes) {
                return Err(format!("font '{}' is not a TTF/OTF/TTC file", font.id));
            }
            Ok(LoadedFont {
                id: font.id.clone(),
                name: font.name.clone(),
                file: font.file.clone(),
                bytes: Arc::clone(bytes),
            })
        })();
        match result {
            Ok(font) => fonts.push(font),
            Err(reason) => manifest.contributes.skipped.push(SkippedContribution {
                kind: "fonts".to_owned(),
                id: font.id.clone(),
                reason,
            }),
        }
    }

    let mut templates = Vec::new();
    let template_contributions = manifest.contributes.templates.clone();
    for template in &template_contributions {
        let result = (|| -> Result<LoadedTemplate, String> {
            let bytes = get_file(&files, &template.file, "template", &template.id)?;
            if bytes.len() as u64 > MAX_PLUGIN_TEMPLATE_BYTES {
                return Err(format!(
                    "template '{}' exceeds {MAX_PLUGIN_TEMPLATE_BYTES} bytes",
                    template.id
                ));
            }
            Ok(LoadedTemplate {
                id: template.id.clone(),
                name: template.name.clone(),
                file: template.file.clone(),
                bytes: Arc::clone(bytes),
            })
        })();
        match result {
            Ok(template) => templates.push(template),
            Err(reason) => manifest.contributes.skipped.push(SkippedContribution {
                kind: "templates".to_owned(),
                id: template.id.clone(),
                reason,
            }),
        }
    }

    if let Some(validate_function) = hooks.validate_function {
        let mut valid_functions = Vec::new();
        let function_contributions = manifest.contributes.functions.clone();
        for function in &function_contributions {
            match validate_function(function, &valid_functions) {
                Ok(()) => valid_functions.push(function.clone()),
                Err(reason) => manifest.contributes.skipped.push(SkippedContribution {
                    kind: "functions".to_owned(),
                    id: function.name.clone(),
                    reason: format!("function '{}' failed validation: {reason}", function.name),
                }),
            }
        }
        manifest.contributes.functions = valid_functions;
    }

    let mut macro_steps = BTreeMap::new();
    let mut valid_commands = Vec::new();
    let command_contributions = manifest.contributes.commands.clone();
    for command in &command_contributions {
        match &command.run {
            ContributionRun::Macro { steps } => {
                match get_file(&files, steps, "command", &command.id)
                    .and_then(|bytes| validate_macro_steps(bytes, steps, &command.id))
                {
                    Ok(value) => {
                        macro_steps.insert(command.id.clone(), value);
                        valid_commands.push(command.clone());
                    }
                    Err(reason) => manifest.contributes.skipped.push(SkippedContribution {
                        kind: "commands".to_owned(),
                        id: command.id.clone(),
                        reason,
                    }),
                }
            }
            ContributionRun::Module(_) => valid_commands.push(command.clone()),
        }
    }
    manifest.contributes.commands = valid_commands;

    let module_bytes = manifest
        .modules
        .iter()
        .filter_map(|(name, path)| files.get(path).map(|b| (name.clone(), Arc::clone(b))))
        .collect();
    let source_dir = None;
    let plugin = LoadedApiPlugin {
        manifest,
        effects,
        presets,
        themes,
        fonts,
        templates,
        macro_steps,
        module_bytes,
        source_dir,
    };
    Ok(PreparedApiPluginImport {
        plugin,
        sanitized_files: files,
    })
}

/// Imports and validates an API-1 plugin from raw `.zcplugin`/`.zip` bytes.
pub fn import_api_plugin_from_zip_bytes(
    bytes: &[u8],
    hooks: &PluginValidationHooks<'_>,
) -> Result<PreparedApiPluginImport, ApiPluginError> {
    let files = extract_zip_plugin_files(bytes)?;
    parse_api_plugin_files(files, hooks)
}

/// Imports and validates an API-1 plugin from a folder or `.zcplugin`/`.zip` archive.
pub fn import_api_plugin_from_path(
    path: &Path,
    hooks: &PluginValidationHooks<'_>,
) -> Result<PreparedApiPluginImport, ApiPluginError> {
    let meta =
        fs::metadata(path).map_err(|e| io_err(format!("cannot read '{}': {e}", path.display())))?;
    if meta.is_dir() {
        let files = read_plugin_folder_files(path)?;
        parse_api_plugin_files(files, hooks)
    } else if meta.is_file() {
        if meta.len() > MAX_PLUGIN_TOTAL_BYTES {
            return Err(ApiPluginError::InvalidArchive(format!(
                "plugin exceeds maximum total size ({MAX_PLUGIN_TOTAL_BYTES} bytes)"
            )));
        }
        let file = fs::File::open(path)
            .map_err(|e| io_err(format!("cannot open '{}': {e}", path.display())))?;
        let mut buf = Vec::new();
        file.take(MAX_PLUGIN_TOTAL_BYTES + 1)
            .read_to_end(&mut buf)
            .map_err(|e| io_err(format!("cannot read '{}': {e}", path.display())))?;
        import_api_plugin_from_zip_bytes(&buf, hooks)
    } else {
        Err(io_err("expected a plugin folder or .zcplugin archive"))
    }
}

/// Atomically persists a validated API-1 plugin into `<plugins_root>/<plugin-id>/`.
pub fn persist_plugin_to_dir(
    plugins_root: &Path,
    prepared: &mut PreparedApiPluginImport,
) -> Result<PathBuf, ApiPluginError> {
    let plugin_id = prepared.plugin.manifest.id.clone();
    fs::create_dir_all(plugins_root)
        .map_err(|e| io_err(format!("cannot create plugins folder: {e}")))?;
    let target_dir = plugins_root.join(&plugin_id);
    static STAGING_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = STAGING_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let unique_suffix = format!("{}-{seq}", std::process::id());
    let staging_dir = plugins_root.join(format!(".{plugin_id}.staging-{unique_suffix}"));
    let backup_dir = plugins_root.join(format!(".{plugin_id}.backup-{unique_suffix}"));
    if staging_dir.exists() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    fs::create_dir_all(&staging_dir)
        .map_err(|e| io_err(format!("cannot create staging folder: {e}")))?;
    let write_res = (|| -> Result<(), ApiPluginError> {
        for (rel_path, bytes) in &prepared.sanitized_files {
            let norm = normalize_relative_pack_path(rel_path)?;
            let dest = staging_dir.join(&norm);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| io_err(format!("cannot create directory for {norm}: {e}")))?;
            }
            fs::write(&dest, bytes.as_ref())
                .map_err(|e| io_err(format!("cannot write {norm}: {e}")))?;
        }
        let mut summary = prepared.plugin.summary();
        summary.source_dir = None;
        let summary_bytes = serde_json::to_vec_pretty(&summary)
            .map_err(|e| io_err(format!("cannot serialize plugin summary: {e}")))?;
        fs::write(staging_dir.join(PLUGIN_SUMMARY_FILENAME), summary_bytes)
            .map_err(|e| io_err(format!("cannot write plugin summary: {e}")))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }
    let had_existing = target_dir.exists();
    if had_existing && let Err(err) = fs::rename(&target_dir, &backup_dir) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(io_err(format!(
            "cannot replace existing plugin '{plugin_id}': {err}"
        )));
    }
    if let Err(err) = fs::rename(&staging_dir, &target_dir) {
        if had_existing {
            let _ = fs::rename(&backup_dir, &target_dir);
        }
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(io_err(format!(
            "cannot finalize plugin '{plugin_id}': {err}"
        )));
    }
    if had_existing {
        let _ = fs::remove_dir_all(&backup_dir);
    }
    prepared.plugin.source_dir = Some(target_dir.clone());
    Ok(target_dir)
}

/// Removes one installed API-1 plugin folder.
pub fn remove_installed_plugin_dir(
    plugins_root: &Path,
    plugin_id: &str,
) -> Result<(), ApiPluginError> {
    if !crate::manifest::is_valid_plugin_id(plugin_id) {
        return Err(ApiPluginError::InvalidPath(plugin_id.to_owned()));
    }
    let dir = plugins_root.join(plugin_id);
    if !dir.exists() {
        return Ok(());
    }
    let meta = fs::symlink_metadata(&dir)
        .map_err(|e| io_err(format!("cannot inspect plugin dir: {e}")))?;
    if meta.file_type().is_symlink() {
        return Err(ApiPluginError::InvalidPath(plugin_id.to_owned()));
    }
    fs::remove_dir_all(&dir).map_err(|e| io_err(format!("cannot remove plugin '{plugin_id}': {e}")))
}

fn read_plugin_summary_from_dir(dir: &Path) -> Option<InstalledPluginSummary> {
    let summary_path = dir.join(PLUGIN_SUMMARY_FILENAME);
    let bytes = fs::read(summary_path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Fast startup scan of installed API-1 plugins: reads only `zc-plugin-summary.json`.
pub fn scan_installed_plugin_summaries(plugins_root: &Path) -> Vec<InstalledPluginSummary> {
    let Ok(entries) = fs::read_dir(plugins_root) else {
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
        if name.starts_with('.') || !crate::manifest::is_valid_plugin_id(&name) {
            continue;
        }
        if let Some(mut summary) = read_plugin_summary_from_dir(&path)
            && summary.descriptor.id == name
        {
            summary.source_dir = Some(path);
            out.push(summary);
        }
    }
    out.sort_by(|a, b| a.descriptor.id.cmp(&b.descriptor.id));
    out
}

/// Fully loads one installed API-1 plugin from its folder. Intended for the lazy background
/// loader immediately before first use/enable.
pub fn load_installed_plugin_from_dir(
    dir: &Path,
    hooks: &PluginValidationHooks<'_>,
) -> Result<LoadedApiPlugin, ApiPluginError> {
    let files = read_plugin_folder_files(dir)?;
    let mut prepared = parse_api_plugin_files(files, hooks)?;
    prepared.plugin.source_dir = Some(dir.to_path_buf());
    Ok(prepared.plugin)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const GLSL: &str =
        "precision mediump float; varying vec2 vUv; void main(){gl_FragColor=vec4(vUv,0.0,1.0);}";

    fn hooks() -> PluginValidationHooks<'static> {
        PluginValidationHooks::new(&|_src| Ok(()))
    }

    fn starter_files() -> BTreeMap<String, Arc<[u8]>> {
        let manifest = json!({
            "format":"zoidcraft-plugin",
            "api":1,
            "id":"acme.test",
            "name":"Test",
            "version":"1.0.0",
            "author":"Acme",
            "contributes":{
                "effects":[{"id":"gain","name":"Gain","category":"Color","shader":"gain.glsl","properties":[{"id":"gain","name":"Gain","type":"number","default":1.0,"min":0.0,"max":4.0}]}],
                "themes":[{"id":"dusk","name":"Dusk","file":"dusk.json"}],
                "commands":[{"id":"hello","name":"Hello","properties":[],"run":{"steps":"steps.json"}}],
                "mystery":[{"id":"future"}]
            }
        });
        BTreeMap::from([
            (
                "plugin.json".to_owned(),
                Arc::from(serde_json::to_vec(&manifest).unwrap()),
            ),
            ("gain.glsl".to_owned(), Arc::from(GLSL.as_bytes())),
            (
                "dusk.json".to_owned(),
                Arc::from(br#"{"name":"Dusk"}"#.as_slice()),
            ),
            (
                "steps.json".to_owned(),
                Arc::from(
                    br#"[{"command":"project.set_name","params":{"name":"${name}"}}]"#.as_slice(),
                ),
            ),
        ])
    }

    #[test]
    fn expressions_get_only_the_functions_that_they_use() {
        let function = |name: &str, body: &str| FunctionContribution {
            name: name.to_owned(),
            params: vec!["t".to_owned()],
            body: body.to_owned(),
        };
        let first = [
            function("half", "t / 2"),
            function("unused", "t"),
            function("soft", "half(t) + 1"),
        ];
        let second = [function("half", "0"), function("other", "t")];
        let add = |expression: &'static str| {
            add_expression_functions(expression, [&first[..], &second[..]].into_iter())
        };
        for own in [
            "time * 2",
            "const soft = 1; soft + 1",
            "function soft(a) { return a } soft(1)",
            "softer(1) + layer.soft",
        ] {
            assert!(matches!(add(own), Cow::Borrowed(_)), "{own}");
        }
        let text = add("soft(time)").into_owned();
        assert!(text.find("function half").unwrap() < text.find("function soft").unwrap());
        assert_eq!(text.matches("function ").count(), 2);
        assert!(text.ends_with(";soft(time)"));
        assert!(add("half(1) + other(2)").contains("t / 2"));
    }

    #[test]
    fn parses_data_contributions_and_skips_unknown_kind() {
        let prepared = parse_api_plugin_files(starter_files(), &hooks()).unwrap();
        assert_eq!(prepared.plugin.effects.len(), 1);
        assert_eq!(prepared.plugin.themes.len(), 1);
        assert_eq!(prepared.plugin.macro_steps.len(), 1);
        assert!(
            prepared
                .plugin
                .manifest
                .contributes
                .skipped
                .iter()
                .any(|s| s.kind == "mystery")
        );
        assert!(!prepared.plugin.needs_module_runtime());
    }

    #[test]
    fn missing_shader_skips_only_that_effect() {
        let mut files = starter_files();
        files.remove("gain.glsl");
        let prepared = parse_api_plugin_files(files, &hooks()).unwrap();
        assert!(prepared.plugin.effects.is_empty());
        assert!(
            prepared
                .plugin
                .manifest
                .contributes
                .skipped
                .iter()
                .any(|s| s.id == "gain")
        );
    }

    #[test]
    fn invalid_module_fails_closed() {
        let mut files = starter_files();
        let manifest = json!({
            "format":"zoidcraft-plugin","api":1,"id":"acme.mod","name":"Mod","version":"1.0.0","author":"A",
            "modules":{"main":"main.wasm"}
        });
        files.insert(
            "plugin.json".into(),
            Arc::from(serde_json::to_vec(&manifest).unwrap()),
        );
        files.insert("main.wasm".into(), Arc::from(b"not wasm".as_slice()));
        assert!(parse_api_plugin_files(files, &hooks()).is_err());
    }

    #[test]
    fn macro_shape_is_strictly_validated() {
        let mut files = starter_files();
        files.insert(
            "steps.json".into(),
            Arc::from(br#"[{"command":42}]"#.as_slice()),
        );
        let prepared = parse_api_plugin_files(files, &hooks()).unwrap();
        assert!(prepared.plugin.macro_steps.is_empty());
        assert!(prepared.plugin.manifest.contributes.commands.is_empty());
        assert!(
            prepared
                .plugin
                .manifest
                .contributes
                .skipped
                .iter()
                .any(|s| s.id == "hello")
        );
    }
}
